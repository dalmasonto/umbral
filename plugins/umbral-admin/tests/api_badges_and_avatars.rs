//! Choice badges and avatars, through the Data API.
//!
//! Three things the template admin's `assets_badges_and_avatars` test pinned that
//! have nothing to do with templates, and one it pinned only through HTML:
//!
//! - `#[derive(Choices)]` emits a tone and an icon for each value (the derive's
//!   own metadata, read by every plugin);
//! - the schema carries each field's badges, the derive's and the ones an
//!   `AdminModel::field_badge` overrides, so a client draws a status or a boolean
//!   as the same labelled, toned badge (this was only checked in rendered HTML);
//! - an avatar URL is only ever a safe one (`http(s)` or an absolute path, never
//!   `javascript:` or `data:`), and the bootstrap hands the signed-in operator's
//!   to the client;
//! - the monogram a missing avatar falls back to is deterministic.

#![allow(dead_code, private_interfaces)]

mod api_support;

use api_support::{Browser, signed_in, sqlite_pool};
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;

use umbral::orm::{ChoiceField, ForeignKey};
use umbral_admin::{
    AdminBranding, AdminModel, AdminPlugin, BadgeMap, Tone, avatar_monogram, avatar_tint_class,
    resolve_user_avatars, sanitize_avatar_url,
};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

#[derive(Debug, Clone, Copy, PartialEq, Eq, umbral::orm::Choices)]
enum OrderStatus {
    #[umbral(label = "Pending", tone = "warning", icon = "clock")]
    Pending,
    #[umbral(label = "Paid", tone = "success", icon = "check-circle")]
    Paid,
    #[umbral(label = "Refunded", tone = "destructive", icon = "rotate-ccw")]
    Refunded,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "avatar_account")]
struct AvatarAccount {
    id: i64,
    username: String,
    avatar_url: Option<String>,
}

#[derive(Debug, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "order_item")]
struct OrderItem {
    id: i64,
    code: String,
    #[umbral(choices)]
    status: OrderStatus,
    expedited: bool,
    owner: Option<ForeignKey<AvatarAccount>>,
}

struct Fixture {
    router: axum::Router,
    staff: Browser,
    staff_id: i64,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

/// The operator's avatar, and the two accounts that must never resolve to one.
const OPS_AVATAR: &str = "https://cdn.example.test/avatars/ops.png";
const SCRIPT_ACCOUNT: i64 = 10;
const NULL_ACCOUNT: i64 = 11;

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_badges_and_avatars").await;

        let order_cfg = AdminModel::new("order_item")
            .list_display(&["code", "status", "expedited", "owner"])
            .field_badge(
                "expedited",
                BadgeMap::bool()
                    .when_true("Express", Tone::Info, "zap")
                    .when_false("Standard", Tone::Muted, "package"),
            );
        let branding =
            AdminBranding::new("Self-Hosted Ops").user_avatar_field("avatar_account", "avatar_url");

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .branding(branding)
                    .register(order_cfg),
            )
            .model::<AvatarAccount>()
            .model::<OrderItem>()
            .build()
            .expect("App::build");
        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");
        let router = app.into_router();
        let staff = signed_in(&router, "ops_admin", true, true).await;

        let pool = umbral::db::pool();
        let staff_id: i64 = sqlx::query_scalar("SELECT id FROM auth_user WHERE username = ?")
            .bind("ops_admin")
            .fetch_one(&pool)
            .await
            .expect("staff id");
        // The operator has a valid https avatar; one account carries a `javascript:`
        // URL (must be dropped), another has none.
        sqlx::query(
            "INSERT INTO avatar_account (id, username, avatar_url) \
             VALUES (?, ?, ?), (?, ?, ?), (?, ?, ?)",
        )
        .bind(staff_id)
        .bind("ops_admin")
        .bind(OPS_AVATAR)
        .bind(SCRIPT_ACCOUNT)
        .bind("malicious")
        .bind("javascript:alert(1)")
        .bind(NULL_ACCOUNT)
        .bind("bob")
        .bind(Option::<String>::None)
        .execute(&pool)
        .await
        .expect("seed avatar accounts");

        Fixture {
            router,
            staff,
            staff_id,
        }
    })
    .await
}

#[test]
fn choices_derive_emits_tones_and_icons_metadata() {
    assert_eq!(OrderStatus::TONES, &["warning", "success", "destructive"]);
    assert_eq!(OrderStatus::ICONS, &["clock", "check-circle", "rotate-ccw"]);

    assert_eq!(
        <OrderItem as umbral::orm::Model>::CHOICE_BADGES,
        &[(
            "status",
            &["warning", "success", "destructive"][..],
            &["clock", "check-circle", "rotate-ccw"][..]
        )]
    );
}

#[tokio::test]
async fn the_schema_carries_each_fields_badges() {
    let f = boot().await;
    let r = f
        .staff
        .get(&f.router, "/admin/api/models/order_item/schema")
        .await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    let badges = &r.body["badges"];

    // The derive's tones and icons, by raw value, with the label a person reads.
    for (value, label, tone, icon) in [
        ("pending", "Pending", "warning", "clock"),
        ("paid", "Paid", "success", "check-circle"),
        ("refunded", "Refunded", "destructive", "rotate-ccw"),
    ] {
        let badge = &badges["status"][value];
        assert_eq!(badge["label"], label, "{value}: {}", r.raw);
        assert_eq!(badge["tone"], tone, "{value}: {}", r.raw);
        assert_eq!(badge["icon"], icon, "{value}: {}", r.raw);
        assert!(
            badge["classes"].as_str().is_some_and(|c| !c.is_empty()),
            "{value} carries the classes that draw its tone: {}",
            r.raw
        );
    }

    // What `AdminModel::field_badge` declared for a boolean.
    assert_eq!(badges["expedited"]["true"]["label"], "Express", "{}", r.raw);
    assert_eq!(badges["expedited"]["true"]["tone"], "info", "{}", r.raw);
    assert_eq!(badges["expedited"]["true"]["icon"], "zap", "{}", r.raw);
    assert_eq!(
        badges["expedited"]["false"]["label"], "Standard",
        "{}",
        r.raw
    );
    assert_eq!(badges["expedited"]["false"]["tone"], "muted", "{}", r.raw);
}

#[test]
fn avatar_helpers_sanitize_and_compute_deterministic_monograms() {
    assert_eq!(avatar_monogram("Dalmas Onto"), "DO");
    assert_eq!(avatar_monogram("alice"), "AL");
    assert_eq!(avatar_monogram("a"), "A");
    assert_eq!(avatar_monogram(""), "?");
    assert_eq!(avatar_tint_class("alice"), avatar_tint_class("alice"));

    assert_eq!(
        sanitize_avatar_url("https://example.com/a.png").as_deref(),
        Some("https://example.com/a.png")
    );
    assert_eq!(
        sanitize_avatar_url("/media/a.png").as_deref(),
        Some("/media/a.png")
    );
    assert_eq!(sanitize_avatar_url("javascript:alert(1)"), None);
    assert_eq!(sanitize_avatar_url("data:image/svg+xml,<svg/>"), None);
    assert_eq!(sanitize_avatar_url("  "), None);
}

#[tokio::test]
async fn the_resolver_never_returns_a_script_url_or_a_missing_one() {
    let f = boot().await;
    let ids = [
        f.staff_id.to_string(),
        SCRIPT_ACCOUNT.to_string(),
        NULL_ACCOUNT.to_string(),
    ];
    let map = resolve_user_avatars(&ids).await;
    assert_eq!(
        map.get(&f.staff_id.to_string()).map(String::as_str),
        Some(OPS_AVATAR)
    );
    assert!(
        !map.contains_key(&SCRIPT_ACCOUNT.to_string()),
        "a javascript: URL must never resolve"
    );
    assert!(
        !map.contains_key(&NULL_ACCOUNT.to_string()),
        "a NULL avatar must not resolve"
    );
}

#[tokio::test]
async fn the_bootstrap_hands_the_operator_their_avatar_and_a_monogram() {
    let f = boot().await;
    let r = f.staff.get(&f.router, "/admin/api/bootstrap").await;
    assert_eq!(r.status.as_u16(), 200, "{}", r.raw);
    assert_eq!(r.body["user"]["avatar"]["url"], OPS_AVATAR, "{}", r.raw);
    // `ops_admin` is two words (the monogram splits on `_`, `-`, `.` and spaces), so it is
    // their initials, as `"Dalmas Onto"` is `"DO"`; one word would be its first two letters.
    assert_eq!(r.body["user"]["avatar"]["monogram"], "OA", "{}", r.raw);
}
