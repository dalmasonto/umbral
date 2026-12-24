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
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::OnceCell;
use umbral::plugin::Plugin;
use umbral::storage::{Storage, StorageError, StoredFile, set_storage};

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

/// The operator's avatar is a stored picture (an `ImageField` key) on a backend
/// that serves it from another origin. gaps8 #113: the admin hands the browser
/// the same-origin file route, signed for the viewer, never the CDN's URL.
const OPS_AVATAR: &str = "avatars/ops.png";
const OPS_PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nnot really a png";
/// Accounts whose value must never resolve to a picture: a script URL, none, and
/// an absolute URL on another origin (the browser would block it under
/// `img-src 'self'`, and the server does not fetch it).
const SCRIPT_ACCOUNT: i64 = 10;
const NULL_ACCOUNT: i64 = 11;
const CDN_URL_ACCOUNT: i64 = 12;
/// A path on this origin is already a URL the browser may load, and is kept.
const PATH_ACCOUNT: i64 = 13;
const PATH_AVATAR: &str = "/media/avatars/path.png";

/// A CDN-style backend: bytes in memory, its own URLs on another origin.
#[derive(Debug, Default)]
struct CdnStorage {
    files: Mutex<HashMap<String, Vec<u8>>>,
}

#[umbral::storage::async_trait]
impl Storage for CdnStorage {
    async fn store(
        &self,
        filename: &str,
        _content_type: &str,
        bytes: &[u8],
    ) -> Result<StoredFile, StorageError> {
        let key = format!("avatars/{filename}");
        self.files
            .lock()
            .unwrap()
            .insert(key.clone(), bytes.to_vec());
        Ok(StoredFile {
            url: self.url(&key),
            key,
            size: bytes.len() as u64,
        })
    }
    async fn retrieve(&self, key: &str) -> Result<Vec<u8>, StorageError> {
        self.files
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .ok_or(StorageError::NotFound)
    }
    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.files.lock().unwrap().remove(key);
        Ok(())
    }
    fn url(&self, key: &str) -> String {
        format!("https://cdn.example.test/{key}")
    }
}

static BACKEND: OnceCell<Arc<CdnStorage>> = OnceCell::const_new();

struct CdnMediaPlugin;

impl Plugin for CdnMediaPlugin {
    fn name(&self) -> &'static str {
        "cdn_media"
    }
    fn provides_storage(&self) -> bool {
        true
    }
    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        set_storage(BACKEND.get().cloned().expect("backend set before build"));
        Ok(())
    }
}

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

        let backend = Arc::new(CdnStorage::default());
        backend
            .files
            .lock()
            .unwrap()
            .insert(OPS_AVATAR.to_string(), OPS_PICTURE.to_vec());
        BACKEND.set(backend).expect("backend set once");
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(CdnMediaPlugin)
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
        // The operator's avatar is a stored key; the other accounts carry a
        // `javascript:` URL, nothing, a CDN URL and a same-origin path.
        sqlx::query(
            "INSERT INTO avatar_account (id, username, avatar_url) \
             VALUES (?, ?, ?), (?, ?, ?), (?, ?, ?), (?, ?, ?), (?, ?, ?)",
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
        .bind(CDN_URL_ACCOUNT)
        .bind("carol")
        .bind("https://cdn.example.test/avatars/carol.png")
        .bind(PATH_ACCOUNT)
        .bind("dan")
        .bind(PATH_AVATAR)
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

    // gaps8 #113: only a path on this origin is a URL the admin hands the browser.
    assert_eq!(sanitize_avatar_url("https://example.com/a.png"), None);
    assert_eq!(sanitize_avatar_url("http://example.com/a.png"), None);
    assert_eq!(sanitize_avatar_url("//example.com/a.png"), None);
    assert_eq!(sanitize_avatar_url("/\\example.com/a.png"), None);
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
    let ids = [
        ids.as_slice(),
        &[CDN_URL_ACCOUNT.to_string(), PATH_ACCOUNT.to_string()],
    ]
    .concat();
    let map = resolve_user_avatars(&ids, f.staff_id).await;
    let ops = map
        .get(&f.staff_id.to_string())
        .expect("the stored picture resolves");
    assert!(
        ops.starts_with("/admin/api/files/avatars/ops.png?exp=") && ops.contains("&sig="),
        "a stored key is the admin's own file route, signed: {ops}"
    );
    assert!(
        !ops.contains("cdn.example.test"),
        "never the backend's own URL: {ops}"
    );
    assert!(
        !map.contains_key(&CDN_URL_ACCOUNT.to_string()),
        "an absolute URL on another origin is not a picture the admin can show"
    );
    assert_eq!(
        map.get(&PATH_ACCOUNT.to_string()).map(String::as_str),
        Some(PATH_AVATAR)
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
    let url = r.body["user"]["avatar"]["url"]
        .as_str()
        .expect("a url")
        .to_string();
    assert!(
        url.starts_with("/admin/api/files/avatars/ops.png?exp="),
        "{}",
        r.raw
    );
    // The signed URL is one the operator's browser can actually load.
    let picture = f.staff.get(&f.router, &url).await;
    assert_eq!(picture.status.as_u16(), 200, "{}", picture.raw);
    // `ops_admin` is two words (the monogram splits on `_`, `-`, `.` and spaces), so it is
    // their initials, as `"Dalmas Onto"` is `"DO"`; one word would be its first two letters.
    assert_eq!(r.body["user"]["avatar"]["monogram"], "OA", "{}", r.raw);
}
