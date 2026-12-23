//! The password wire's contract fixtures: the real answers the single-page admin
//! depends on to draw a write-only password field and to say what a password
//! write did, written to `ui/src/__contracts__/` and compared on every run.
//!
//! Its own generator (like `api_contracts_audit` and `api_contracts_files`) so the
//! main fixture app does not grow a model only these exchanges need. One fixed app
//! on a fresh database, driven in ONE fixed order, so every id is the same every
//! run. The model is not the user model, so the answers carry `{ "changed": true }`
//! and never the session counts (`api_password.rs` pins those against real sessions).
//!
//! `UPDATE_CONTRACTS=1 cargo test -p umbral-admin --test api_contracts_password`
//! rewrites the fixtures after a deliberate change to the wire.

#![allow(dead_code)]

mod api_support;

use api_support::{Contracts, signed_in, sqlite_pool};
use axum::http::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;

use umbral_admin::{AdminModel, AdminPlugin};
use umbral_auth::{AuthPlugin, AuthUser};
use umbral_sessions::SessionsPlugin;

/// A model that keeps a password hash in a column the API never describes.
#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "cpassword")]
struct CPassword {
    id: i64,
    #[umbral(string)]
    login: String,
    password_hash: String,
}

const STRONG: &str = "Correct-Horse-9-Battery!";
const STRONG_TOO: &str = "Another-Long-Phrase-77!";

#[tokio::test]
async fn the_password_contract_fixtures_match_the_api() {
    let settings = umbral::Settings::from_env().expect("settings");
    let pool = sqlite_pool("api_contracts_password").await;
    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(AuthPlugin::<AuthUser>::default())
        .plugin(SessionsPlugin::default().without_auto_layer())
        .plugin(
            AdminPlugin::default()
                .register(AdminModel::new("cpassword").password_field("password_hash")),
        )
        .model::<CPassword>()
        .build()
        .expect("App::build");
    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create the test schema");
    let router = app.into_router();
    let root = signed_in(&router, "password_root", true, true).await;

    let mut contracts = Contracts::new();
    let table = "/admin/api/models/cpassword";

    // The schema lists one write-only `password` where the hash column is.
    let r = root.get(&router, &format!("{table}/schema")).await;
    contracts.record(
        "schema.password_field",
        &format!("GET {table}/schema"),
        200,
        &r,
    );

    // A create hashes it, and the answer says it changed without echoing it.
    let r = root
        .send(
            &router,
            Method::POST,
            table,
            Some(json!({ "login": "ada", "password": STRONG, "password_confirm": STRONG })),
        )
        .await;
    contracts.record("record.password_created", &format!("POST {table}"), 201, &r);

    // A PATCH sets a new one; leaving `password` out would leave it alone.
    let r = root
        .send(
            &router,
            Method::PATCH,
            &format!("{table}/1"),
            Some(json!({ "password": STRONG_TOO })),
        )
        .await;
    contracts.record(
        "record.password_updated",
        &format!("PATCH {table}/1"),
        200,
        &r,
    );

    // The password policy's refusal lands on `password`, listing its reasons.
    let r = root
        .send(
            &router,
            Method::PATCH,
            &format!("{table}/1"),
            Some(json!({ "password": "short" })),
        )
        .await;
    contracts.record(
        "record.password_weak",
        &format!("PATCH {table}/1 (a password the policy refuses)"),
        422,
        &r,
    );

    // A confirmation that does not match lands on `password_confirm`.
    let r = root
        .send(
            &router,
            Method::PATCH,
            &format!("{table}/1"),
            Some(json!({ "password": STRONG, "password_confirm": "something else" })),
        )
        .await;
    contracts.record(
        "record.password_mismatch",
        &format!("PATCH {table}/1 (a confirmation that does not match)"),
        422,
        &r,
    );

    contracts.finish();
}
