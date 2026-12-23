//! End-to-end tests for gaps8 #15 (self-hosted vendor assets + SRI),
//! #27 (declarative Choices & boolean semantic badges), and
//! #29 (declarative user avatar field binding + monogram fallbacks).

// `restore_last_path` is deprecated (gaps8 #93). This test is template-admin only and still drives
// it; the admin flip deletes the template admin and this file with it.
#![allow(dead_code, deprecated, private_interfaces)]

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use umbral::orm::{ChoiceField, ForeignKey};
use umbral_admin::{
    AdminBranding, AdminModel, AdminPlugin, BadgeMap, Tone, avatar_monogram, avatar_tint_class,
    resolve_user_avatars, sanitize_avatar_url,
};
use umbral_auth::{AuthPlugin, AuthUser, create_user};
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

static BOOT: OnceCell<(axum::Router, String)> = OnceCell::const_new();

async fn boot() -> &'static (axum::Router, String) {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("admin_b4.sqlite");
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
            .expect("sqlite pool");

        let order_cfg = AdminModel::new("order_item")
            .list_display(&["code", "status", "expedited", "owner"])
            .field_badge(
                "expedited",
                BadgeMap::bool()
                    .when_true("Express", Tone::Info, "zap")
                    .when_false("Standard", Tone::Muted, "package"),
            );

        let branding = AdminBranding::new("Self-Hosted Ops")
            .user_avatar_field("avatar_account", "avatar_url");

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(
                AdminPlugin::default()
                    .branding(branding)
                    .restore_last_path(false)
                    .register(order_cfg),
            )
            .model::<AvatarAccount>()
            .model::<OrderItem>()
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create tables");

        // Create staff user & sign in.
        let staff = create_user("ops_admin", "ops@example.com", "supersecret123")
            .await
            .expect("create staff");
        let pool = umbral::db::pool();
        sqlx::query("UPDATE auth_user SET is_staff = 1, is_superuser = 1 WHERE id = ?")
            .bind(staff.id)
            .execute(&pool)
            .await
            .expect("promote staff");

        // Seed avatar accounts:
        // - id = staff.id gets a valid HTTPS avatar URL (operator avatar in sidebar/topbar + row FK)
        // - id = 10 gets an XSS javascript: URL (must be rejected → monogram fallback)
        // - id = 11 gets NULL (monogram fallback)
        sqlx::query(
            "INSERT INTO avatar_account (id, username, avatar_url) VALUES (?, ?, ?), (?, ?, ?), (?, ?, ?)",
        )
        .bind(staff.id)
        .bind("ops_admin")
        .bind("https://cdn.example.test/avatars/ops.png")
        .bind(10i64)
        .bind("malicious")
        .bind("javascript:alert(1)")
        .bind(11i64)
        .bind("bob")
        .bind(Option::<String>::None)
        .execute(&pool)
        .await
        .expect("seed avatar accounts");

        // Seed orders covering all badge states + avatar FK values.
        sqlx::query(
            "INSERT INTO order_item (code, status, expedited, owner) VALUES (?, ?, ?, ?), (?, ?, ?, ?)",
        )
        .bind("ORD-100")
        .bind("paid")
        .bind(1i64)
        .bind(staff.id)
        .bind("ORD-101")
        .bind("refunded")
        .bind(0i64)
        .bind(10i64)
        .execute(&pool)
        .await
        .expect("seed orders");

        let router = app.into_router();
        // GET login page to obtain session cookie + CSRF token
        let get_login = router
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/admin/login")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let anon_cookie = get_login
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or(s).to_string())
            .collect::<Vec<_>>()
            .join("; ");
        let login_html = String::from_utf8_lossy(
            &get_login.into_body().collect().await.unwrap().to_bytes(),
        )
        .to_string();
        let csrf = login_html
            .find(r#"name="csrf_token""#)
            .and_then(|pos| {
                let win = &login_html[pos..login_html.len().min(pos + 200)];
                let vpos = win.find(r#"value=""#)?;
                let after = &win[vpos + 7..];
                let end = after.find('"')?;
                Some(after[..end].to_string())
            })
            .unwrap_or_default();

        let form_body = serde_urlencoded::to_string([
            ("username", "ops_admin"),
            ("password", "supersecret123"),
            ("csrf_token", csrf.as_str()),
            ("next", "/admin/"),
        ])
        .unwrap();
        let login_req = Request::builder()
            .method("POST")
            .uri("/admin/login")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::COOKIE, &anon_cookie)
            .body(Body::from(form_body))
            .unwrap();
        let login_res = router.clone().oneshot(login_req).await.unwrap();
        assert_eq!(login_res.status(), StatusCode::SEE_OTHER);
        let cookie = login_res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(|s| s.split(';').next().unwrap_or(s).to_string())
            .collect::<Vec<_>>()
            .join("; ");
        (router, cookie)
    })
    .await
}

async fn get_body(
    router: &axum::Router,
    uri: &str,
    cookie: Option<&str>,
    htmx: bool,
) -> (StatusCode, String) {
    let mut b = Request::builder().method("GET").uri(uri);
    if let Some(c) = cookie {
        b = b.header(header::COOKIE, c);
    }
    if htmx {
        b = b.header("HX-Request", "true");
    }
    let res = router
        .clone()
        .oneshot(b.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).to_string())
}

// ── #15: Self-hosted vendor assets & SRI ────────────────────────────────────

#[test]
fn wrapper_template_has_no_public_cdns_or_floating_versions() {
    let wrapper = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates/wrapper.html"),
    )
    .expect("read wrapper.html");
    for forbidden in [
        "unpkg.com",
        "cdn.tailwindcss.com",
        "cdn.jsdelivr.net",
        "fonts.googleapis.com",
        "@latest",
    ] {
        assert!(
            !wrapper.contains(forbidden),
            "wrapper.html must not reference `{forbidden}` (gaps8 #15)"
        );
    }
    for required in [
        "admin/admin.css",
        "admin/vendor/htmx.min.js",
        "admin/vendor/lucide.min.js",
        "admin/vendor/apexcharts.min.js",
    ] {
        assert!(
            wrapper.contains(required),
            "wrapper.html must serve bundled asset `{required}`"
        );
    }

    let admin_js = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/assets/admin.js"),
    )
    .expect("read admin.js");
    // Every optional rich-editor CDN asset in admin.js carries a pinned SHA-384 SRI hash.
    assert!(
        admin_js.matches("sha384-").count() >= 8,
        "expected >= 8 SRI sha384 hashes in admin.js for optional rich-editor loaders"
    );
    assert!(admin_js.contains("crossOrigin = 'anonymous'"));
}

#[tokio::test]
async fn bundled_vendor_assets_are_served_locally() {
    let (router, _) = boot().await;
    for path in [
        "/static/admin/admin.css",
        "/static/admin/admin.js",
        "/static/admin/vendor/htmx.min.js",
        "/static/admin/vendor/lucide.min.js",
        "/static/admin/vendor/apexcharts.min.js",
    ] {
        let (status, body) = get_body(router, path, None, false).await;
        assert_eq!(status, StatusCode::OK, "expected 200 for {path}");
        assert!(body.len() > 1_000, "asset {path} looks unexpectedly empty");
    }
}

// ── #27: Choices tones/icons + BadgeMap semantic badges ─────────────────────

#[test]
fn choices_derive_emits_tones_and_icons_metadata() {
    assert_eq!(OrderStatus::TONES, &["warning", "success", "destructive"]);
    assert_eq!(OrderStatus::ICONS, &["clock", "check-circle", "rotate-ccw"]);

    let meta = umbral::migrate::model_meta_for_table("order_item");
    // ModelMeta is populated by Model::meta() even before App::build.
    let _ = meta;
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
async fn changelist_and_rows_fragment_render_semantic_badges() {
    let (router, cookie) = boot().await;

    let (status, raw_html) = get_body(
        router,
        "/admin/order_item/?page_size=25",
        Some(cookie),
        false,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let html = raw_html.replace("&#x2f;", "/").replace("&#47;", "/");
    // Choices enum badges (tone + icon + label):
    assert!(
        html.contains("data-lucide=\"check-circle\""),
        "Paid icon missing"
    );
    assert!(html.contains("bg-emerald-500/15"), "Success tone missing");
    assert!(html.contains("Paid"), "Paid label missing");
    assert!(
        html.contains("data-lucide=\"rotate-ccw\""),
        "Refunded icon missing"
    );
    assert!(html.contains("bg-error/15"), "Destructive tone missing");
    // AdminModel::field_badge bool override:
    assert!(html.contains("data-lucide=\"zap\""), "Express icon missing");
    assert!(html.contains("Express"), "Express label missing");
    assert!(html.contains("Standard"), "Standard label missing");

    // HTMX partial rows swap also renders the exact same badges.
    let (frag_status, frag_html) =
        get_body(router, "/admin/order_item/rows", Some(cookie), true).await;
    assert_eq!(frag_status, StatusCode::OK);
    assert!(frag_html.contains("data-lucide=\"check-circle\""));
    assert!(frag_html.contains("Express"));
}

// ── #29: Declarative user_avatar_field + monogram fallbacks ─────────────────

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
async fn avatars_render_in_sidebar_topbar_and_fk_cells_with_xss_sanitization() {
    let (router, cookie) = boot().await;

    // Direct batched resolver: valid HTTPS resolves, javascript: and NULL are dropped.
    let map = resolve_user_avatars(&["1".to_string(), "10".to_string(), "11".to_string()]).await;
    assert_eq!(
        map.get("1").map(String::as_str),
        Some("https://cdn.example.test/avatars/ops.png")
    );
    assert!(
        !map.contains_key("10"),
        "javascript: URL must never resolve"
    );
    assert!(!map.contains_key("11"), "NULL avatar must not resolve");

    // Dashboard renders operator avatar in sidebar footer + topbar.
    let (dash_status, dash_raw) = get_body(router, "/admin/", Some(cookie), false).await;
    assert_eq!(dash_status, StatusCode::OK);
    let dash_html = dash_raw.replace("&#x2f;", "/").replace("&#47;", "/");
    assert!(
        dash_html.contains("src=\"https://cdn.example.test/avatars/ops.png\""),
        "operator avatar <img> missing from dashboard"
    );

    // Changelist renders FK avatar <img> for owner=1 and safe monogram (NOT javascript:) for owner=10.
    let (list_status, list_raw) = get_body(
        router,
        "/admin/order_item/?page_size=25",
        Some(cookie),
        false,
    )
    .await;
    assert_eq!(list_status, StatusCode::OK);
    let list_html = list_raw.replace("&#x2f;", "/").replace("&#47;", "/");
    assert!(list_html.contains("src=\"https://cdn.example.test/avatars/ops.png\""));
    assert!(
        !list_html.contains("javascript:alert(1)"),
        "malicious avatar URL leaked into HTML"
    );
}
