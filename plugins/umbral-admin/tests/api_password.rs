//! Setting a password through the record endpoints: a write-only `password` in
//! the body of a record's `POST` or `PATCH` (gaps8 #78), and what a changed
//! password does to the account's other credentials (gaps8 #79).
//!
//! These tests drive the real router with real sessions and read the effect
//! back: they sign in with the new password, try the old one, and use the old
//! sessions. What they pin:
//!
//! - the schema lists a write-only `password` where the hash column is, and the
//!   hash column itself stays absent;
//! - a create hashes it; a `PATCH` sets it; an absent key leaves it alone; a blank,
//!   mismatched or weak one is a `422` on its own field;
//! - the answer carries `password: { changed, sessions_revoked, tokens_revoked }`
//!   and never the password, never its hash;
//! - another user's password ends ALL of their sessions; your own keeps the one you
//!   are using; a model that is not the user model reports only `changed`;
//! - the audit entry says the password changed and never to what;
//! - it takes `change` (and `add` for a create), and a model without a password
//!   field still refuses the key.

#![allow(dead_code)]

mod api_support;

use api_support::{Browser, get, grant_perm, make_user, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_permissions::PermissionsPlugin;
use umbral_sessions::SessionsPlugin;

/// Not the user model, but it also keeps a password hash.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "pwcredential")]
struct PwCredential {
    id: i64,
    #[umbral(string)]
    login: String,
    password_hash: String,
}

/// A model with no password field.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "pwnote")]
struct PwNote {
    id: i64,
    #[umbral(string)]
    title: String,
}

struct Fixture {
    router: axum::Router,
    root: Browser,
}

static BOOT: OnceCell<Fixture> = OnceCell::const_new();

/// A password that passes the default strength policy for any of these accounts.
const STRONG: &str = "Correct-Horse-9-Battery!";
const STRONG_TOO: &str = "Another-Long-Phrase-77!";

async fn boot() -> &'static Fixture {
    BOOT.get_or_init(|| async {
        let settings = umbral::Settings::from_env().expect("settings");
        let pool = sqlite_pool("api_password").await;
        let app = umbral::App::builder()
            .settings(settings)
            .database("default", pool)
            .plugin(AuthPlugin::<AuthUser>::default())
            .plugin(SessionsPlugin::default().without_auto_layer())
            .plugin(PermissionsPlugin)
            .plugin(
                AdminPlugin::default()
                    .register(AdminModel::new("auth_user").password_field("password_hash"))
                    .register(AdminModel::new("pwcredential").password_field("password_hash")),
            )
            .model::<PwCredential>()
            .model::<PwNote>()
            .build()
            .expect("App::build");
        let migration_dir = tempfile::tempdir().expect("migration dir");
        let migration_dir_path = migration_dir.path().to_path_buf();
        std::mem::forget(migration_dir);
        umbral::migrate::make_in(&migration_dir_path)
            .await
            .expect("make migrations");
        umbral::migrate::run_in(&migration_dir_path)
            .await
            .expect("run migrations");
        umbral_permissions::seed_standard_permissions_for_tests()
            .await
            .expect("seed standard permissions");
        let router = app.into_router();
        let root = signed_in(&router, "pw_root", true, true).await;
        Fixture { router, root }
    })
    .await
}

async fn id_of(username: &str) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT id FROM auth_user WHERE username = ?")
        .bind(username)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("user id")
}

async fn hash_of(username: &str) -> String {
    sqlx::query_scalar::<_, String>("SELECT password_hash FROM auth_user WHERE username = ?")
        .bind(username)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("password hash")
}

async fn can_sign_in(username: &str, password: &str) -> bool {
    umbral_auth::authenticate::<AuthUser>(username, password)
        .await
        .is_ok()
}

/// A user (staff) holding `sessions` live sessions, as their cookies.
async fn user_with_sessions(username: &str, sessions: usize) -> (i64, Vec<String>) {
    let id = make_user(username, true, false).await;
    let mut cookies = Vec::new();
    for _ in 0..sessions {
        let token = umbral_sessions::create_session(Some(id.to_string()), None)
            .await
            .expect("create a session");
        cookies.push(format!("umbral_session={token}"));
    }
    (id, cookies)
}

async fn session_works(cookie: &str) -> bool {
    let f = boot().await;
    get(&f.router, "/admin/api/bootstrap", Some(cookie))
        .await
        .status
        .as_u16()
        == 200
}

async fn patch_user(who: &Browser, id: i64, body: Value) -> api_support::Reply {
    let f = boot().await;
    who.send(
        &f.router,
        Method::PATCH,
        &format!("/admin/api/models/auth_user/{id}"),
        Some(body),
    )
    .await
}

fn fields(r: &api_support::Reply) -> Value {
    assert_eq!(r.status.as_u16(), 422, "body: {}", r.raw);
    assert_eq!(r.body["error"]["code"], "validation_failed", "{}", r.raw);
    r.body["error"]["fields"].clone()
}

#[tokio::test]
async fn the_schema_lists_a_write_only_password_in_place_of_the_hash() {
    let f = boot().await;

    let r = f
        .root
        .get(&f.router, "/admin/api/models/auth_user/schema")
        .await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    let all = r.body["fields"].as_array().expect("fields");
    let password = all
        .iter()
        .find(|f| f["name"] == "password")
        .unwrap_or_else(|| panic!("no password field: {}", r.raw));
    assert_eq!(password["kind"], "password");
    assert_eq!(password["write_only"], true);
    assert_eq!(password["in_form"], true);
    assert_eq!(password["readonly"], false);
    assert_eq!(
        password["required"], true,
        "the hash column is not nullable"
    );
    // The hash column stays absent, and no other field is marked write-only.
    assert!(
        all.iter().all(|f| f["name"] != "password_hash"),
        "{}",
        r.raw
    );
    assert!(
        all.iter()
            .filter(|f| f["name"] != "password")
            .all(|f| f.get("write_only").is_none()),
        "{}",
        r.raw
    );
}

/// The hash `pwcredential` stores for `login`, read straight from the table.
async fn credential_hash(login: &str) -> String {
    sqlx::query_scalar::<_, String>("SELECT password_hash FROM pwcredential WHERE login = ?")
        .bind(login)
        .fetch_one(&umbral::db::pool())
        .await
        .expect("credential hash")
}

/// A create through a model that is not the user model: the answer says only that
/// the password changed. (The user model itself is created in the next test.)
#[tokio::test]
async fn a_password_sent_on_create_is_hashed_and_never_comes_back() {
    let f = boot().await;

    let r = f
        .root
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/pwcredential",
            Some(json!({ "login": "pw_created", "password": STRONG })),
        )
        .await;

    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    assert_eq!(r.body["password"], json!({ "changed": true }), "{}", r.raw);
    assert!(!r.raw.contains(STRONG), "the password is echoed: {}", r.raw);
    assert!(!r.raw.contains("argon2"), "the hash is echoed: {}", r.raw);
    assert!(r.body["record"].get("password_hash").is_none(), "{}", r.raw);
    // It is stored hashed, as the hash of exactly what was sent.
    let stored = credential_hash("pw_created").await;
    assert!(stored.starts_with("$argon2"), "{stored}");
    assert!(
        umbral_auth::verify_password_async(STRONG, &stored)
            .await
            .expect("verify"),
        "the stored hash is not the hash of the password that was sent"
    );
    assert!(
        !umbral_auth::verify_password_async(STRONG_TOO, &stored)
            .await
            .expect("verify"),
        "the stored hash accepts a password that was not sent"
    );
}

/// The user model can be created through the Data API with a password: its
/// `email` is `noedit` (supplied once, when the record is created), so a create
/// writes it, and the account can sign in with the password it was given (gaps8
/// #87, closed by the write-once rule).
#[tokio::test]
async fn the_user_model_is_created_with_a_password_it_can_sign_in_with() {
    let f = boot().await;

    let r = f
        .root
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/auth_user",
            Some(json!({
                "username": "pw_newuser", "email": "pw_newuser@example.com",
                "is_active": true, "date_joined": "2026-12-23T09:00:00Z",
                "password": STRONG
            })),
        )
        .await;

    assert_eq!(r.status.as_u16(), 201, "body: {}", r.raw);
    assert_eq!(r.body["password"], json!({ "changed": true }), "{}", r.raw);
    assert!(!r.raw.contains(STRONG), "the password is echoed: {}", r.raw);
    assert_eq!(
        r.body["record"]["email"], "pw_newuser@example.com",
        "a `noedit` column is written on create: {}",
        r.raw
    );
    assert!(
        can_sign_in("pw_newuser", STRONG).await,
        "the new account cannot sign in with the password it was created with"
    );
}

#[tokio::test]
async fn a_create_without_a_password_is_refused_when_the_column_requires_one() {
    let f = boot().await;

    let r = f
        .root
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/auth_user",
            Some(json!({
                "username": "pw_nopass", "email": "pw_nopass@example.com",
                "is_active": true, "date_joined": "2026-12-23T09:00:00Z"
            })),
        )
        .await;

    let fields = fields(&r);
    assert_eq!(fields["password"][0], "This field is required.", "{fields}");
    // The password is the only thing wrong with this body.
    assert_eq!(
        fields.as_object().map(|o| o.len()),
        Some(1),
        "only `password` should be refused: {fields}"
    );
    let made: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM auth_user WHERE username = 'pw_nopass'")
            .fetch_one(&umbral::db::pool())
            .await
            .expect("count");
    assert_eq!(made, 0, "nothing was created");
}

/// Nothing a refused password does may touch the account.
async fn assert_account_untouched(username: &str, before: &str) {
    assert_eq!(hash_of(username).await, before, "the hash changed");
    assert!(
        can_sign_in(username, api_support::PASSWORD).await,
        "the old password no longer works"
    );
}

#[tokio::test]
async fn a_blank_password_is_refused_on_its_own_field() {
    let f = boot().await;
    let (id, _) = user_with_sessions("pw_blank", 0).await;
    let before = hash_of("pw_blank").await;

    let blank = patch_user(&f.root, id, json!({ "password": "" })).await;

    assert!(fields(&blank)["password"].is_array(), "{}", blank.raw);
    assert_account_untouched("pw_blank", &before).await;
}

#[tokio::test]
async fn a_password_that_does_not_match_its_confirmation_is_refused_on_the_confirmation() {
    let f = boot().await;
    let (id, _) = user_with_sessions("pw_mismatch", 0).await;
    let before = hash_of("pw_mismatch").await;

    let mismatch = patch_user(
        &f.root,
        id,
        json!({ "password": STRONG, "password_confirm": "something else" }),
    )
    .await;

    let refused = fields(&mismatch);
    assert!(refused["password_confirm"].is_array(), "{}", mismatch.raw);
    assert!(
        refused.get("password").is_none(),
        "the password itself is fine: {}",
        mismatch.raw
    );
    assert_account_untouched("pw_mismatch", &before).await;
}

#[tokio::test]
async fn a_weak_password_is_refused_with_the_policys_reasons() {
    let f = boot().await;
    let (id, _) = user_with_sessions("pw_weak", 0).await;
    let before = hash_of("pw_weak").await;

    let weak = patch_user(&f.root, id, json!({ "password": "123" })).await;

    assert!(
        fields(&weak)["password"]
            .as_array()
            .is_some_and(|reasons| !reasons.is_empty()),
        "the policy's reasons are listed: {}",
        weak.raw
    );
    assert_account_untouched("pw_weak", &before).await;
}

#[tokio::test]
async fn an_absent_password_leaves_the_hash_alone_and_the_answer_says_nothing_of_it() {
    let f = boot().await;
    let (id, _) = user_with_sessions("pw_absent", 0).await;
    let before = hash_of("pw_absent").await;

    // Any editable field will do: the point is that a body without `password` leaves the hash
    // alone. It used to be `email`, but `email` is `noedit` (a login identifier is not changed
    // through the admin), so an update that changes it is refused (gaps8 #104).
    let r = patch_user(&f.root, id, json!({ "is_active": true })).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert!(r.body.get("password").is_none(), "{}", r.raw);
    assert_eq!(hash_of("pw_absent").await, before);
}

#[tokio::test]
async fn changing_another_users_password_ends_all_their_sessions() {
    let f = boot().await;
    let (id, cookies) = user_with_sessions("pw_target", 2).await;
    assert!(session_works(&cookies[0]).await && session_works(&cookies[1]).await);

    let r = patch_user(&f.root, id, json!({ "password": STRONG })).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["password"]["changed"], true, "{}", r.raw);
    assert_eq!(r.body["password"]["sessions_revoked"], 2, "{}", r.raw);
    assert_eq!(r.body["password"]["tokens_revoked"], 0, "{}", r.raw);
    assert!(!r.raw.contains(STRONG), "{}", r.raw);
    // The old sessions are gone and the old password stopped working.
    assert!(!session_works(&cookies[0]).await);
    assert!(!session_works(&cookies[1]).await);
    assert!(can_sign_in("pw_target", STRONG).await);
    assert!(!can_sign_in("pw_target", api_support::PASSWORD).await);
}

#[tokio::test]
async fn changing_your_own_password_keeps_the_session_you_are_using() {
    let f = boot().await;
    let me = signed_in(&f.router, "pw_self", true, false).await;
    let id = id_of("pw_self").await;
    let pool = umbral::db::pool();
    grant_perm(&pool, id, "auth", "view", "auth_user").await;
    grant_perm(&pool, id, "auth", "change", "auth_user").await;
    // Another device, signed in as the same person.
    let other = umbral_sessions::create_session(Some(id.to_string()), None)
        .await
        .expect("a second session");
    let other = format!("umbral_session={other}");
    assert!(session_works(&other).await);

    let r = patch_user(&me, id, json!({ "password": STRONG_TOO })).await;

    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);
    assert_eq!(r.body["password"]["sessions_revoked"], 1, "{}", r.raw);
    assert!(
        !session_works(&other).await,
        "the other device is signed out"
    );
    // The session that made the change is still valid.
    let still = me.get(&f.router, "/admin/api/bootstrap").await;
    assert_eq!(still.status.as_u16(), 200, "{}", still.raw);
    assert!(can_sign_in("pw_self", STRONG_TOO).await);
}

#[tokio::test]
async fn the_audit_entry_says_the_password_changed_and_never_to_what() {
    let f = boot().await;
    let (id, _) = user_with_sessions("pw_audited", 0).await;
    let r = patch_user(&f.root, id, json!({ "password": STRONG })).await;
    assert_eq!(r.status.as_u16(), 200, "body: {}", r.raw);

    let history = f
        .root
        .get(
            &f.router,
            &format!("/admin/api/models/auth_user/{id}/history"),
        )
        .await;

    assert_eq!(history.status.as_u16(), 200, "body: {}", history.raw);
    assert_eq!(
        history.body["entries"][0]["summary"], "changed password",
        "the entry says it changed: {}",
        history.raw
    );
    assert!(!history.raw.contains(STRONG), "{}", history.raw);
    assert!(!history.raw.contains("argon2"), "{}", history.raw);
}

#[tokio::test]
async fn a_user_without_change_permission_cannot_set_a_password() {
    let f = boot().await;
    let viewer = signed_in(&f.router, "pw_viewer", true, false).await;
    let viewer_id = id_of("pw_viewer").await;
    grant_perm(&umbral::db::pool(), viewer_id, "auth", "view", "auth_user").await;
    let (id, _) = user_with_sessions("pw_protected", 0).await;
    let before = hash_of("pw_protected").await;

    let r = patch_user(&viewer, id, json!({ "password": STRONG })).await;

    assert_eq!(r.status.as_u16(), 403, "body: {}", r.raw);
    assert_eq!(hash_of("pw_protected").await, before);
}

#[tokio::test]
async fn a_model_that_is_not_the_user_model_reports_only_that_it_changed() {
    let f = boot().await;

    let created = f
        .root
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/pwcredential",
            Some(json!({ "login": "svc", "password": STRONG })),
        )
        .await;
    assert_eq!(created.status.as_u16(), 201, "body: {}", created.raw);
    assert_eq!(created.body["password"], json!({ "changed": true }));
    assert!(!created.raw.contains(STRONG), "{}", created.raw);
    let id = created.body["id"]
        .as_i64()
        .or_else(|| created.body["record"]["id"].as_i64())
        .unwrap_or_else(|| panic!("no id: {}", created.raw));

    let changed = f
        .root
        .send(
            &f.router,
            Method::PATCH,
            &format!("/admin/api/models/pwcredential/{id}"),
            Some(json!({ "password": STRONG_TOO })),
        )
        .await;

    assert_eq!(changed.status.as_u16(), 200, "body: {}", changed.raw);
    // No sessions or tokens belong to a credential record, so no counts.
    assert_eq!(changed.body["password"], json!({ "changed": true }));
}

#[tokio::test]
async fn a_model_without_a_password_field_still_refuses_the_key() {
    let f = boot().await;

    let r = f
        .root
        .send(
            &f.router,
            Method::POST,
            "/admin/api/models/pwnote",
            Some(json!({ "title": "note", "password": STRONG })),
        )
        .await;

    let fields = fields(&r);
    assert_eq!(fields["password"][0], "Unknown field.", "{fields}");
}
