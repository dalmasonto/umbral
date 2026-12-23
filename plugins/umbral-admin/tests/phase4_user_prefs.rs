//! Phase 4 user-prefs tests.
//!
//! 1. GET /admin/api/prefs returns defaults for a new user.
//! 2. PUT /admin/api/prefs updates them.
//! 3. Invalid theme values are ignored (not rejected).

#![allow(dead_code)]

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tokio::sync::{Mutex, OnceCell};

use umbral_admin::AdminPlugin;
use umbral_auth::{AuthPlugin, AuthUser, create_user_with_flags};
use umbral_sessions::SessionsPlugin;

static BOOT: OnceCell<axum::Router> = OnceCell::const_new();
static LOCK: Mutex<()> = Mutex::const_new(());

async fn boot() -> &'static axum::Router {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let tmp = tempfile::tempdir().expect("tempdir");
        let path = tmp.path().join("phase4_prefs.sqlite");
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

        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(AdminPlugin::default())
            .build()
            .expect("App::build");

        umbral::migrate::create_tables_for_tests()
            .await
            .expect("create the test schema");

        app.into_router()
    })
    .await
}

// =========================================================================
// Tests
// =========================================================================

// =========================================================================
// gaps2 #11 — per-table preference round-trip via the JSON blob column
// =========================================================================

async fn fresh_test_user(username: &str) -> i64 {
    let pool = umbral::db::pool();
    // Lazily create; reuse if a prior test in this run already made it.
    if let Ok(row) = sqlx::query_as::<_, umbral_auth::AuthUser>(
        "SELECT id, username, email, password_hash, is_active, is_staff, \
         is_superuser, date_joined, last_login, email_verified_at FROM auth_user WHERE username = ?",
    )
    .bind(username)
    .fetch_one(&pool)
    .await
    {
        return row.id;
    }
    create_user_with_flags(
        username,
        &format!("{username}@example.com"),
        "pw",
        true,
        false,
    )
    .await
    .expect("create user")
    .id
}

#[tokio::test]
async fn table_pref_returns_none_for_user_with_no_prefs_row() {
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_none").await;

    // No prefs row yet — read should be `None` (not a panic, not a
    // parse error, not an empty TablePref).
    let pref = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .expect("read");
    assert!(pref.is_none(), "no row yet → None: got {pref:?}");
}

#[tokio::test]
async fn table_pref_round_trips_filters_search_sort_per_page() {
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_round_trip").await;

    let mut filters = std::collections::HashMap::new();
    filters.insert("status".to_string(), "active".to_string());
    filters.insert("brand".to_string(), "acme".to_string());
    let original = umbral_admin::models::TablePref {
        filters,
        search: "widget".to_string(),
        sort: "-price".to_string(),
        per_page: Some(50),
        hidden_cols: vec![],
    };

    umbral_admin::models::set_table_pref(uid, "product", &original)
        .await
        .expect("save");

    let loaded = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .expect("read")
        .expect("pref present after save");

    assert_eq!(loaded.search, "widget");
    assert_eq!(loaded.sort, "-price");
    assert_eq!(loaded.per_page, Some(50));
    assert_eq!(
        loaded.filters.get("status").map(|s| s.as_str()),
        Some("active")
    );
    assert_eq!(
        loaded.filters.get("brand").map(|s| s.as_str()),
        Some("acme")
    );
}

#[tokio::test]
async fn table_pref_per_table_namespaces_dont_collide() {
    // Setting prefs on `product` must NOT affect `order`. The JSON
    // blob nests by table key; the read for a different table
    // returns `None`.
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_namespace").await;

    let pref_a = umbral_admin::models::TablePref {
        search: "table_a_search".to_string(),
        ..Default::default()
    };
    umbral_admin::models::set_table_pref(uid, "product", &pref_a)
        .await
        .expect("save product");

    let product = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .unwrap()
        .expect("product pref present");
    assert_eq!(product.search, "table_a_search");

    let order = umbral_admin::models::get_table_pref(uid, "order")
        .await
        .unwrap();
    assert!(
        order.is_none(),
        "order pref must be None (prefs not set for that table)"
    );

    // Now write a different pref for `order`; product survives.
    let pref_b = umbral_admin::models::TablePref {
        search: "table_b_search".to_string(),
        ..Default::default()
    };
    umbral_admin::models::set_table_pref(uid, "order", &pref_b)
        .await
        .expect("save order");

    let product_again = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .unwrap()
        .expect("product still set");
    assert_eq!(
        product_again.search, "table_a_search",
        "writing `order` must not clobber `product`"
    );
    let order_loaded = umbral_admin::models::get_table_pref(uid, "order")
        .await
        .unwrap()
        .expect("order now present");
    assert_eq!(order_loaded.search, "table_b_search");
}

#[tokio::test]
async fn table_pref_malformed_json_in_db_reads_as_none() {
    // Pre-existing rows might carry stale or hand-edited JSON. The
    // read path must treat malformed payload as "no prefs" (None) so
    // the next write overwrites with a valid shape — not crash the
    // handler.
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_malformed").await;

    // Manually insert a row with garbage in `preferences` (the upsert
    // path can't produce this; this models a stale row).
    let pool = umbral::db::pool();
    sqlx::query(
        "INSERT INTO admin_user_pref \
         (user_id, theme, density, sidebar_collapsed, dashboard_layout, preferences, updated_at) \
         VALUES (?, 'dark', 'comfortable', 0, '[]', 'not json at all {', datetime('now'))",
    )
    .bind(uid)
    .execute(&pool)
    .await
    .expect("seed malformed row");

    let pref = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .expect("read should not error on garbage");
    assert!(
        pref.is_none(),
        "malformed JSON → None (not panic, not parse error)"
    );
}

// =========================================================================
// gaps2 #11 round 2 — last_path + hidden_cols toggle
// =========================================================================

#[tokio::test]
async fn toggle_table_col_flips_visibility_idempotently() {
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_toggle_col").await;

    // First toggle hides the column.
    let visible = umbral_admin::models::toggle_table_col(uid, "product", "cost")
        .await
        .expect("toggle 1");
    assert!(!visible, "first toggle hides (now_visible = false)");
    let pref = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .unwrap()
        .expect("pref written");
    assert_eq!(pref.hidden_cols, vec!["cost".to_string()]);

    // Second toggle restores it.
    let visible = umbral_admin::models::toggle_table_col(uid, "product", "cost")
        .await
        .expect("toggle 2");
    assert!(visible, "second toggle shows (now_visible = true)");
    let pref = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .unwrap()
        .expect("pref written");
    assert!(
        pref.hidden_cols.is_empty(),
        "cost removed from hidden_cols: {:?}",
        pref.hidden_cols,
    );
}

#[tokio::test]
async fn widget_period_round_trips_through_preferences_blob() {
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_widget_period").await;

    assert!(
        umbral_admin::models::get_widget_period(uid, "shop_daily_sales_chart")
            .await
            .unwrap()
            .is_none(),
        "no override yet → None"
    );

    umbral_admin::models::set_widget_period(uid, "shop_daily_sales_chart", "7d")
        .await
        .expect("save 7d");
    assert_eq!(
        umbral_admin::models::get_widget_period(uid, "shop_daily_sales_chart")
            .await
            .unwrap()
            .as_deref(),
        Some("7d"),
    );

    // Two widgets coexist independently.
    umbral_admin::models::set_widget_period(uid, "shop_activity_chart", "30d")
        .await
        .unwrap();
    assert_eq!(
        umbral_admin::models::get_widget_period(uid, "shop_daily_sales_chart")
            .await
            .unwrap()
            .as_deref(),
        Some("7d"),
        "first widget unaffected by second widget's save"
    );
    assert_eq!(
        umbral_admin::models::get_widget_period(uid, "shop_activity_chart")
            .await
            .unwrap()
            .as_deref(),
        Some("30d"),
    );
}

#[tokio::test]
async fn toggle_table_col_preserves_other_pref_fields() {
    // Writing hidden_cols must not destroy filters/search/sort/
    // per_page already set by the changelist render path.
    let _guard = LOCK.lock().await;
    let _router = boot().await;
    let uid = fresh_test_user("pref_toggle_preserve").await;

    let mut filters = std::collections::HashMap::new();
    filters.insert("status".to_string(), "active".to_string());
    umbral_admin::models::set_table_pref(
        uid,
        "product",
        &umbral_admin::models::TablePref {
            filters,
            search: "widget".to_string(),
            sort: "-price".to_string(),
            per_page: Some(50),
            hidden_cols: vec![],
        },
    )
    .await
    .unwrap();

    umbral_admin::models::toggle_table_col(uid, "product", "cost")
        .await
        .unwrap();

    let pref = umbral_admin::models::get_table_pref(uid, "product")
        .await
        .unwrap()
        .expect("pref still there");
    assert_eq!(pref.search, "widget", "search survived the toggle");
    assert_eq!(pref.sort, "-price", "sort survived the toggle");
    assert_eq!(pref.per_page, Some(50), "per_page survived the toggle");
    assert_eq!(
        pref.filters.get("status").map(|s| s.as_str()),
        Some("active"),
        "filters survived the toggle"
    );
    assert_eq!(pref.hidden_cols, vec!["cost".to_string()]);
}
