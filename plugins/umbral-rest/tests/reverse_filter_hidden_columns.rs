//! gaps8 #31 follow-up: a column that is never returned must not be filterable
//! through a REVERSE relation either.
//!
//! `?members__password_hash__startswith=zz` filters the PARENT (`rf_org`) by the
//! existence of a CHILD row (`rf_member`) whose `password_hash` starts with `zz`.
//! The parent list then answers "yes" or "no" per prefix, and a client binary-
//! searches the hidden value through the row count, exactly the blind-extraction
//! oracle the main filter path already closes (`password_hash_never_exposed.rs`).
//!
//! The reverse branch decided which child columns were filterable with
//! `!c.secret && !c.private`: it skipped the hard-denied NAME backstop
//! (`password_hash` with no annotation at all) and the developer's own `.hide(..)`.
//! It must use the same rule as every other filter path.
//!
//! Each hidden column is asked about with two different prefixes: the status and
//! body must be IDENTICAL, so there is no difference by prefix to read a value from.

#![allow(dead_code, private_interfaces)]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;
use umbral::orm::ForeignKey;
use umbral_rest::{AllowAny, ResourceConfig, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "rf_org")]
struct RfOrg {
    id: i64,
    #[umbral(string)]
    name: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "rf_member")]
struct RfMember {
    id: i64,
    org: ForeignKey<RfOrg>,
    nickname: String,
    /// Hard-denied by NAME only: no annotation.
    password_hash: String,
    /// Annotated `secret`: the control that was already refused.
    #[umbral(secret, max_length = 32)]
    pin: String,
    /// Hidden by the developer's `.hide("rf_member", "ssn")`, not by the model.
    ssn: String,
}

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("figment defaults");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("reverse_filter_hidden_columns.sqlite");
        std::mem::forget(tmp);
        let pool = SqlitePoolOptions::new()
            .max_connections(5)
            .connect_with(
                SqliteConnectOptions::new()
                    .busy_timeout(std::time::Duration::from_secs(5))
                    .filename(&path)
                    .create_if_missing(true),
            )
            .await
            .expect("pool");

        let rest = RestPlugin::default()
            .default_permission(AllowAny)
            .hide("rf_member", "ssn")
            .resource(ResourceConfig::for_::<RfOrg>().embed("members", "rf_member"));

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .model::<RfOrg>()
            .model::<RfMember>()
            .plugin(rest)
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        let alpha = RfOrg::objects()
            .create(RfOrg {
                id: 0,
                name: "Alpha Org".into(),
            })
            .await
            .unwrap();
        let beta = RfOrg::objects()
            .create(RfOrg {
                id: 0,
                name: "Beta Org".into(),
            })
            .await
            .unwrap();
        for (org, nick, hash, pin, ssn) in [
            (&alpha, "al", "zz-alpha-hash", "1111", "SSN-ALPHA"),
            (&beta, "bo", "aa-beta-hash", "2222", "SSN-BETA"),
        ] {
            RfMember::objects()
                .create(RfMember {
                    id: 0,
                    org: ForeignKey::new(org.id),
                    nickname: nick.into(),
                    password_hash: hash.into(),
                    pin: pin.into(),
                    ssn: ssn.into(),
                })
                .await
                .unwrap();
        }
        app.into_router()
    })
    .await
}

async fn get(uri: &str) -> (StatusCode, String) {
    let req = Request::builder()
        .method("GET")
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let resp = boot().await.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

/// Two prefixes that match DIFFERENT rows must produce the same refusal.
async fn assert_not_an_oracle(col: &str, prefix_a: &str, prefix_b: &str) {
    let (status_a, body_a) = get(&format!(
        "/api/rf_org/?members__{col}__startswith={prefix_a}"
    ))
    .await;
    let (status_b, body_b) = get(&format!(
        "/api/rf_org/?members__{col}__startswith={prefix_b}"
    ))
    .await;
    assert_eq!(
        status_a,
        StatusCode::BAD_REQUEST,
        "filtering a parent through the child's hidden `{col}` must be refused, not applied: {body_a}"
    );
    assert_eq!(
        (status_a, &body_a),
        (status_b, &body_b),
        "`{col}`: the answer differs by prefix, so a client can read the value out of it"
    );
    let error = serde_json::from_str::<Value>(&body_a)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_string))
        .unwrap_or_default();
    assert!(
        error.contains("unknown field"),
        "a hidden child column must read as an unknown field, got: {body_a}"
    );
    assert!(
        !body_a.contains("Alpha Org") && !body_a.contains("Beta Org"),
        "the refusal listed parent rows: {body_a}"
    );
}

#[tokio::test]
async fn control_a_visible_child_column_filters_the_parent() {
    let (status, body) = get("/api/rf_org/?members__nickname=al").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["count"], 1, "{body}");
    assert!(
        body.contains("Alpha Org") && !body.contains("Beta Org"),
        "{body}"
    );
}

#[tokio::test]
async fn control_an_annotated_secret_child_column_is_refused() {
    assert_not_an_oracle("pin", "1", "2").await;
}

#[tokio::test]
async fn a_hard_denied_name_on_a_child_is_not_a_filter_oracle() {
    // `password_hash` carries no annotation: only the name backstop protects it.
    assert_not_an_oracle("password_hash", "zz", "aa").await;
}

#[tokio::test]
async fn a_child_column_the_developer_hid_is_not_a_filter_oracle() {
    assert_not_an_oracle("ssn", "SSN-A", "SSN-B").await;
}
