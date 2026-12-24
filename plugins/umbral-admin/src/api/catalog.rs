//! The schema catalog: `GET <admin base>/api/schema/graph`,
//! `GET <admin base>/api/schema/views` and
//! `GET <admin base>/api/models/{table}/typescript`.
//!
//! All three describe the app's data model and are derived from the model
//! registry alone: no table is read, nothing is written, and no SQL is run.
//!
//! What a viewer is told is limited to what they may open. A model they may not
//! view is absent from the graph and from the view list, and an edge that
//! points at one is dropped with it, so the relationship screen cannot be used
//! to learn what the sidebar hides. A secret or private column is never
//! described: not as a relation, not as a view field, not in the generated
//! TypeScript.

use std::collections::HashSet;

use axum::Router;
use axum::extract::{Path, State};
use axum::routing::get;
use serde_json::{Value, json};
use umbral::migrate::ModelMeta;
use umbral::orm::audit::AUDIT_TABLE;
use umbral::orm::{FkAction, SqlType};
use umbral::routes::RouteSpec;
use umbral::web::{HeaderMap, Json};

use super::error::ApiError;
use super::{gate, labels, model};
use crate::AdminState;
use crate::discovery::{discover_models, is_trail_table, pk_column};
use crate::permcheck::{Action as Perm, AdminPerms, viewer_codenames};
use crate::view::sql_type_name;

/// Mount the schema catalog's routes under `<base>/api/`.
pub(crate) fn mount(router: Router<AdminState>, base: &str) -> Router<AdminState> {
    router
        .route(
            &format!("{base}/api/models/{{table}}/typescript"),
            get(typescript),
        )
        .route(&format!("{base}/api/schema/graph"), get(graph))
        .route(&format!("{base}/api/schema/views"), get(views))
}

/// This module's routes for the dev-mode route list (the companion of [`mount`]).
pub(crate) fn route_specs(base: &str) -> Vec<RouteSpec> {
    let at = |suffix: &str| format!("{base}/api{suffix}");
    vec![
        RouteSpec::new(at("/models/{table}/typescript"), vec!["GET"]),
        RouteSpec::new(at("/schema/graph"), vec!["GET"]),
        RouteSpec::new(at("/schema/views"), vec!["GET"]),
    ]
}

/// The signed-in viewer and what they may open.
pub(super) struct Viewer {
    codenames: Option<HashSet<String>>,
}

impl Viewer {
    pub(super) async fn load(headers: &HeaderMap) -> Result<Self, ApiError> {
        let user = gate::staff(headers).await?;
        let codenames = viewer_codenames(&user).await;
        Ok(Self { codenames })
    }

    fn may_view(&self, owner: &str, table: &str) -> bool {
        AdminPerms::for_viewer(self.codenames.as_ref(), owner, table).can_view
    }

    /// Every model the viewer may view, with its owning plugin, ordered by
    /// plugin then table so the response is stable.
    pub(super) fn visible_models(&self) -> Vec<(String, ModelMeta)> {
        let mut models: Vec<(String, ModelMeta)> = discover_models()
            .into_iter()
            .filter(|(owner, meta)| self.may_view(owner, &meta.table))
            .collect();
        models.sort_by(|a, b| (&a.0, &a.1.table).cmp(&(&b.0, &b.1.table)));
        models
    }
}

/// The database a model is declared to live in: its own `database`, else its
/// plugin's, else `"default"`. This is the static routing the framework folds in
/// at build; a custom `DatabaseRouter` can still send a given request elsewhere.
pub(super) fn database_of(meta: &ModelMeta) -> String {
    umbral::migrate::model_alias(&meta.name).unwrap_or_else(|| "default".to_string())
}

/// What a reference to `table` opens in the admin, so a client can link it
/// without guessing: `"model"` is the generic model screens, `"audit"` is the
/// audit log screen (`GET audit`), and `"none"` is a table that is listed but has
/// no screen to open. The audit trails are not served as ordinary models (gaps8
/// #68): core's `umbral_audit` is read through the audit log, and the admin's own
/// `admin_audit_log` is read only as each record's history, so a link to either
/// as a model would be a 404. Every endpoint that names a table builds its
/// `target` here, so the answer cannot differ between them, and the set of trail
/// tables is the one the generic admin refuses, [`is_trail_table`].
pub(super) fn target_of(table: &str) -> &'static str {
    if table == AUDIT_TABLE {
        "audit"
    } else if is_trail_table(table) {
        "none"
    } else {
        "model"
    }
}

pub(super) fn fk_action_key(action: FkAction) -> &'static str {
    match action {
        FkAction::NoAction => "no_action",
        FkAction::Cascade => "cascade",
        FkAction::Restrict => "restrict",
        FkAction::SetNull => "set_null",
    }
}

/// The relation edges among `models` (the models the viewer may view).
///
/// One edge per foreign-key or one-to-one column and per many-to-many field,
/// `{ from, from_target, field, to, to_target, kind, nullable, on_delete }`,
/// ordered by `from` then `field`. An edge whose target is not among `models` is dropped, and so is a
/// column the API hides (secret or private).
fn relation_edges(models: &[(String, ModelMeta)]) -> Vec<Value> {
    let visible: HashSet<&str> = models.iter().map(|(_, m)| m.table.as_str()).collect();
    let mut edges: Vec<(String, String, Value)> = Vec::new();
    for (_, meta) in models {
        for col in &meta.fields {
            if !matches!(col.ty, SqlType::ForeignKey) || labels::is_hidden_column(col) {
                continue;
            }
            let Some(target) = col.fk_target.as_deref() else {
                continue;
            };
            if !visible.contains(target) {
                continue;
            }
            edges.push((
                meta.table.clone(),
                col.name.clone(),
                json!({
                    "from": meta.table,
                    "from_target": target_of(&meta.table),
                    "field": col.name,
                    "to": target,
                    "to_target": target_of(target),
                    // A unique foreign key is a one-to-one.
                    "kind": if col.unique { "o2o" } else { "fk" },
                    "nullable": col.nullable,
                    "on_delete": fk_action_key(col.on_delete),
                }),
            ));
        }
        for rel in &meta.m2m_relations {
            if !visible.contains(rel.target_table.as_str()) {
                continue;
            }
            edges.push((
                meta.table.clone(),
                rel.field_name.clone(),
                json!({
                    "from": meta.table,
                    "from_target": target_of(&meta.table),
                    "field": rel.field_name,
                    "to": rel.target_table,
                    "to_target": target_of(&rel.target_table),
                    "kind": "m2m",
                    "nullable": null,
                    "on_delete": null,
                }),
            ));
        }
    }
    edges.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    edges.into_iter().map(|(_, _, edge)| edge).collect()
}

/// `GET schema/graph` — the models the viewer may open and how they relate.
///
/// `nodes` are `{ table, target, label, plugin, database, view, primary_key }`
/// and `edges` are `{ from, from_target, field, to, to_target, kind, nullable,
/// on_delete }` with `kind` one of `fk`, `o2o` or `m2m` (`nullable` and
/// `on_delete` are `null` for `m2m`). Every `target` is `"model"`, `"audit"` or
/// `"none"` (see [`target_of`]).
pub(crate) async fn graph(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let viewer = Viewer::load(&headers).await?;
    let models = viewer.visible_models();

    let nodes: Vec<Value> = models
        .iter()
        .map(|(owner, meta)| {
            json!({
                "table": meta.table,
                "target": target_of(&meta.table),
                "label": state.registry.label_for(meta),
                "plugin": owner,
                "database": database_of(meta),
                "view": meta.view.is_some(),
                "primary_key": pk_column(meta).map(|c| c.name.clone()),
            })
        })
        .collect();

    Ok(Json(
        json!({ "nodes": nodes, "edges": relation_edges(&models) }),
    ))
}

/// `GET schema/views` — the models that are database views, read-only.
///
/// Each is `{ table, target, label, plugin, database, materialized, definition,
/// fields }`:
/// `definition` is the view's `SELECT`, as the developer wrote it, and `fields`
/// are its visible columns. Only views the viewer may view are listed. Nothing
/// here refreshes or changes a view.
pub(crate) async fn views(
    State(state): State<AdminState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let viewer = Viewer::load(&headers).await?;

    let views: Vec<Value> = viewer
        .visible_models()
        .iter()
        .filter(|(_, meta)| meta.view.is_some())
        .map(|(owner, meta)| {
            let fields: Vec<Value> = meta
                .fields
                .iter()
                .filter(|c| !labels::is_hidden_column(c))
                .map(|c| {
                    json!({
                        "name": c.name,
                        "type": sql_type_name(c.ty),
                        "nullable": c.nullable,
                    })
                })
                .collect();
            json!({
                "table": meta.table,
                "target": target_of(&meta.table),
                "label": state.registry.label_for(meta),
                "plugin": owner,
                "database": database_of(meta),
                "materialized": meta.materialized,
                "definition": meta.view,
                "fields": fields,
            })
        })
        .collect();

    Ok(Json(json!({ "views": views })))
}

/// `GET models/{table}/typescript` — the TypeScript interface for one model, as
/// `umbral typegen` would emit it, for a viewer who may view that model.
///
/// Secret and private columns are left out, as they are from the schema and the
/// rows. Foreign keys and many-to-many fields are typed against the whole
/// registry, so a key to a `String` or `Uuid` primary key is `string`, while
/// only the requested model's interface is emitted.
///
/// Errors, in order: 401/403 from the staff gate, 404 for an unknown model, 403
/// when the viewer may not view it.
pub(crate) async fn typescript(
    headers: HeaderMap,
    Path(table): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let cx = model::resolve(&headers, &table, Perm::View).await?;
    let mut shown = cx.meta.clone();
    shown.fields.retain(|c| !labels::is_hidden_column(c));
    let context = umbral::migrate::registered_models();
    let typescript =
        umbral::typegen::typescript_resolving(std::slice::from_ref(&shown), &context, |_, _| false);
    Ok(Json(json!({
        "table": cx.meta.table,
        "name": cx.meta.name,
        "typescript": typescript,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use umbral::migrate::{Column, M2MRelation};

    fn column(name: &str) -> Column {
        Column {
            name: name.to_string(),
            ..Column::default()
        }
    }

    fn fk(name: &str, target: &str) -> Column {
        Column {
            ty: SqlType::ForeignKey,
            fk_target: Some(target.to_string()),
            ..column(name)
        }
    }

    fn model(table: &str, fields: Vec<Column>) -> (String, ModelMeta) {
        (
            "app".to_string(),
            ModelMeta {
                name: table.to_string(),
                table: table.to_string(),
                fields,
                ..ModelMeta::default()
            },
        )
    }

    #[test]
    fn a_foreign_key_between_visible_models_is_an_edge() {
        let models = vec![
            model("author", vec![column("id")]),
            model(
                "post",
                vec![
                    column("id"),
                    Column {
                        nullable: true,
                        on_delete: FkAction::SetNull,
                        ..fk("author", "author")
                    },
                ],
            ),
        ];
        assert_eq!(
            relation_edges(&models),
            vec![json!({
                "from": "post",
                "from_target": "model",
                "field": "author",
                "to": "author",
                "to_target": "model",
                "kind": "fk",
                "nullable": true,
                "on_delete": "set_null",
            })],
        );
    }

    #[test]
    fn a_unique_foreign_key_is_a_one_to_one() {
        let models = vec![
            model("user", vec![column("id")]),
            model(
                "profile",
                vec![
                    column("id"),
                    Column {
                        unique: true,
                        ..fk("user", "user")
                    },
                ],
            ),
        ];
        assert_eq!(relation_edges(&models)[0]["kind"], "o2o");
    }

    #[test]
    fn a_many_to_many_field_is_an_edge_without_nullability() {
        let mut post = model("post", vec![column("id")]);
        post.1.m2m_relations.push(M2MRelation {
            field_name: "tags".to_string(),
            target_table: "tag".to_string(),
            target_name: "Tag".to_string(),
        });
        let models = vec![post, model("tag", vec![column("id")])];
        assert_eq!(
            relation_edges(&models),
            vec![json!({
                "from": "post",
                "from_target": "model",
                "field": "tags",
                "to": "tag",
                "to_target": "model",
                "kind": "m2m",
                "nullable": null,
                "on_delete": null,
            })],
        );
    }

    #[test]
    fn an_edge_to_a_model_the_viewer_may_not_view_is_dropped() {
        // `vault` is not in the list the viewer may open.
        let models = vec![
            model("author", vec![column("id")]),
            model(
                "post",
                vec![column("id"), fk("author", "author"), fk("vault", "vault")],
            ),
        ];
        let edges = relation_edges(&models);
        assert_eq!(edges.len(), 1, "{edges:?}");
        assert_eq!(edges[0]["field"], "author");
    }

    #[test]
    fn a_hidden_foreign_key_column_is_not_described() {
        let models = vec![
            model("author", vec![column("id")]),
            model(
                "post",
                vec![
                    column("id"),
                    Column {
                        secret: true,
                        ..fk("author", "author")
                    },
                ],
            ),
        ];
        assert!(relation_edges(&models).is_empty());
    }

    #[test]
    fn edges_are_ordered_by_model_then_field() {
        let models = vec![
            model("b", vec![column("id"), fk("z", "a"), fk("y", "a")]),
            model("a", vec![column("id"), fk("self_ref", "a")]),
        ];
        let order: Vec<(String, String)> = relation_edges(&models)
            .iter()
            .map(|e| {
                (
                    e["from"].as_str().expect("from").to_string(),
                    e["field"].as_str().expect("field").to_string(),
                )
            })
            .collect();
        assert_eq!(
            order,
            vec![
                ("a".to_string(), "self_ref".to_string()),
                ("b".to_string(), "y".to_string()),
                ("b".to_string(), "z".to_string()),
            ],
        );
    }

    /// The core audit table is opened through the audit log screen, so every
    /// reference to it, on either end of an edge, says so.
    #[test]
    fn a_reference_to_the_audit_table_targets_the_audit_screen() {
        assert_eq!(target_of(AUDIT_TABLE), "audit");
        assert_eq!(target_of("post"), "model");
        // A look-alike is an ordinary model, not the audit table.
        assert_eq!(target_of("umbral_audit_note"), "model");
        // The admin's own trail is listed but has no screen: neither a model
        // nor the audit log. Every trail table is decided by the one predicate
        // the generic admin refuses them by, so the two cannot drift.
        assert_eq!(target_of("admin_audit_log"), "none");
        for trail in crate::discovery::TRAIL_TABLES {
            let expected = if trail == AUDIT_TABLE {
                "audit"
            } else {
                "none"
            };
            assert_eq!(target_of(trail), expected, "{trail}");
        }

        let models = vec![
            model(AUDIT_TABLE, vec![column("id")]),
            model("post", vec![column("id"), fk("trail", AUDIT_TABLE)]),
        ];
        let edges = relation_edges(&models);
        let edge = &edges[0];
        assert_eq!(edge["from"], "post");
        assert_eq!(edge["from_target"], "model");
        assert_eq!(edge["to"], AUDIT_TABLE);
        assert_eq!(edge["to_target"], "audit");

        let reverse = vec![
            model("post", vec![column("id")]),
            model(AUDIT_TABLE, vec![column("id"), fk("post", "post")]),
        ];
        let edges = relation_edges(&reverse);
        let edge = &edges[0];
        assert_eq!(edge["from_target"], "audit");
        assert_eq!(edge["to_target"], "model");
    }

    #[test]
    fn every_delete_action_has_a_stable_key() {
        assert_eq!(fk_action_key(FkAction::NoAction), "no_action");
        assert_eq!(fk_action_key(FkAction::Cascade), "cascade");
        assert_eq!(fk_action_key(FkAction::Restrict), "restrict");
        assert_eq!(fk_action_key(FkAction::SetNull), "set_null");
    }
}
