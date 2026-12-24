//! Contract fixtures for the widget payload fields the default "At a glance" section needs: a card
//! with a link, a card in each state, a gauge with each kind of status line, a horizontal bar, an area
//! line, a feed item with nobody behind it, and a footer link with its own label on a table, a feed,
//! a bar and a gauge.
//!
//! They are written to `ui/src/__contracts__/` next to the other dashboard fixtures and compared on
//! every run (see `api_contracts.rs`), so the single-page admin's types are checked against the
//! answer the server really gives, field by field. The widgets here are fixed, on purpose: the
//! real default widgets draw today's date, which is no contract.
//!
//! `UPDATE_CONTRACTS=1 cargo test -p umbral-admin --test api_contracts_widgets` rewrites the
//! fixtures after a deliberate change to the wire.

#![allow(dead_code)]

mod api_support;

use api_support::{Contracts, signed_in, sqlite_pool};

use umbral_admin::{
    AdminPlugin, BarPayload, CardPayload, CardState, ChartPoint, ColumnKind, FeedItem, FeedPayload,
    LinePayload, RadialPayload, Series, StatusTone, TableColumn, TablePayload, Widget,
    WidgetDataFn, WidgetKind, WidgetPayload, admin_model_url, admin_system_url,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// A widget that always answers `payload`.
fn fixed(key: &'static str, kind: WidgetKind, payload: WidgetPayload) -> Widget {
    Widget::new(
        key,
        key,
        kind,
        WidgetDataFn::new(move |_user| {
            let payload = payload.clone();
            async move { payload }
        }),
    )
}

fn points(pairs: &[(&str, f64)]) -> Vec<ChartPoint> {
    pairs
        .iter()
        .map(|(x, y)| ChartPoint::new((*x).to_string(), *y))
        .collect()
}

fn widgets() -> Vec<Widget> {
    vec![
        // A card's title is its link.
        fixed(
            "card_href",
            WidgetKind::Card,
            WidgetPayload::Card(
                CardPayload::new("38")
                    .icon("monitor-smartphone")
                    .subtitle("Active sessions")
                    .href(admin_model_url("session", None)),
            ),
        ),
        // A card with no number: its source could not be read, or cannot count.
        fixed(
            "card_unreadable",
            WidgetKind::Card,
            WidgetPayload::Card(
                CardPayload::new("—")
                    .icon("users")
                    .state(CardState::Unreadable),
            ),
        ),
        fixed(
            "card_uncountable",
            WidgetKind::Card,
            WidgetPayload::Card(
                CardPayload::new("—")
                    .icon("monitor-smartphone")
                    .state(CardState::Uncountable)
                    .href(admin_model_url("session", None)),
            ),
        ),
        // A gauge with a status line, in each tone, and a footer link.
        fixed(
            "radial_ok",
            WidgetKind::Radial,
            WidgetPayload::Radial(
                RadialPayload::goal("24 of 24 applied", 24.0, 24.0)
                    .status(StatusTone::Ok, "All caught up")
                    .view_all_url(admin_system_url("databases"))
                    .view_all_label("Open databases"),
            ),
        ),
        fixed(
            "radial_warning",
            WidgetKind::Radial,
            WidgetPayload::Radial(
                RadialPayload::goal("22 of 24 applied", 22.0, 24.0)
                    .status(StatusTone::Warning, "2 waiting"),
            ),
        ),
        fixed(
            "radial_error",
            WidgetKind::Radial,
            WidgetPayload::Radial(
                RadialPayload::single("Could not be read", 0.0)
                    .status(StatusTone::Error, "Could not be read"),
            ),
        ),
        // Horizontal bars, with a footer link.
        fixed(
            "bar_horizontal",
            WidgetKind::Bar,
            WidgetPayload::Bar(
                BarPayload::new(vec![Series::new(
                    "models",
                    points(&[("auth", 3.0), ("sessions", 1.0), ("app", 2.0)]),
                )])
                .x_type("plugin")
                .horizontal()
                .view_all_url(admin_system_url("plugins"))
                .view_all_label("Open plugins"),
            ),
        ),
        // A line drawn as an area.
        fixed(
            "line_area",
            WidgetKind::Line,
            WidgetPayload::Line(
                LinePayload::new(vec![Series::new(
                    "New users per day",
                    points(&[
                        ("2026-12-21", 2.0),
                        ("2026-12-22", 0.0),
                        ("2026-12-23", 5.0),
                    ]),
                )])
                .x_type("date")
                .area(),
            ),
        ),
        // A feed whose first item has nobody behind it, with a footer link and its label.
        fixed(
            "feed_no_actor",
            WidgetKind::Feed,
            WidgetPayload::Feed(
                FeedPayload::new(vec![
                    FeedItem::new(String::new(), "created", "note #2", "2026-12-23T10:00:00Z")
                        .object_link(admin_model_url("note", Some("2"))),
                    FeedItem::new("ada", "deleted", "note #1", "2026-12-23T09:00:00Z"),
                ])
                .view_all_url(admin_system_url("audit"))
                .view_all_label("Open audit log"),
            ),
        ),
        // A table with a labelled footer link.
        fixed(
            "table_label",
            WidgetKind::Table,
            WidgetPayload::Table(
                TablePayload::new(
                    vec![
                        TableColumn::new("username", "User"),
                        TableColumn::new("joined", "Joined").kind(ColumnKind::Date),
                    ],
                    // A `date` column carries an RFC 3339 instant; the browser shows it in the viewer's zone.
                    vec![
                        serde_json::json!({ "username": "ada", "joined": "2026-12-23T10:00:00Z" }),
                    ],
                )
                .view_all_url(admin_model_url("auth_user", None))
                .view_all_label("View all users"),
            ),
        ),
    ]
}

#[tokio::test]
async fn the_widget_payload_fields_the_default_section_needs_are_pinned() {
    let settings = umbral::Settings::from_env().expect("settings");
    let pool = sqlite_pool("api_contracts_widgets").await;
    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(AuthPlugin::<AuthUser>::default())
        .plugin(SessionsPlugin::default().without_auto_layer())
        .plugin(
            AdminPlugin::default()
                .no_default_widgets()
                .register_widgets(widgets()),
        )
        .build()
        .expect("App::build");
    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");
    let router = app.into_router();
    let root = signed_in(&router, "cw_root", true, true).await;

    let mut contracts = Contracts::new();
    for widget in widgets() {
        let key = widget.key;
        let uri = format!("/admin/api/dashboard/widgets/{key}/data");
        let reply = root.get(&router, &uri).await;
        contracts.record(
            &format!("dashboard.widget_{key}"),
            &format!("GET {uri}"),
            200,
            &reply,
        );
    }
    contracts.finish();
}
