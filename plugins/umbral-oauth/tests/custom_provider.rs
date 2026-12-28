//! Integration test proving an external/custom `OAuthProvider` can be
//! registered alongside built-in providers using only the public API, reusing
//! discovery, PKCE, CSRF state validation, account linking,
//! `allow_auto_create`, token sealing (`Masked`), and session issuance.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::body::{Body, to_bytes};
use http::{Request, StatusCode, header};
use serde_json::Value;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use tower::ServiceExt;
use umbral::orm::{MaskKeyring, set_mask_keyring};
use umbral::plugin::Plugin;
use umbral_auth::{AuthUser, auth_user};
use umbral_oauth::models::{SocialAccount, social_account};
use umbral_oauth::pkce::challenge_s256;
use umbral_oauth::providers::GoogleProvider;
use umbral_oauth::{Identity, OAuthError, OAuthPlugin, OAuthProvider, TokenSet};
use umbral_sessions::SessionsPlugin;

#[derive(Clone)]
struct AcmeProvider {
    seen_verifiers: Arc<Mutex<Vec<String>>>,
    next_access_token: Arc<Mutex<String>>,
    email: String,
    uid: String,
}

impl AcmeProvider {
    fn new(uid: &str, email: &str, token: &str) -> Self {
        Self {
            seen_verifiers: Arc::new(Mutex::new(Vec::new())),
            next_access_token: Arc::new(Mutex::new(token.to_string())),
            email: email.to_string(),
            uid: uid.to_string(),
        }
    }

    fn set_next_token(&self, token: &str) {
        *self.next_access_token.lock().unwrap() = token.to_string();
    }

    fn verifiers(&self) -> Vec<String> {
        self.seen_verifiers.lock().unwrap().clone()
    }
}

#[async_trait]
impl OAuthProvider for AcmeProvider {
    fn key(&self) -> &'static str {
        "acme"
    }

    fn label(&self) -> &'static str {
        "Acme SSO"
    }

    fn authorize_url(&self, state: &str, redirect_uri: &str, code_challenge: &str) -> String {
        let mut url = url::Url::parse("https://sso.acme.example/authorize").unwrap();
        url.query_pairs_mut()
            .append_pair("client_id", "acme-client")
            .append_pair("state", state)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256");
        url.to_string()
    }

    async fn exchange_code(
        &self,
        code: &str,
        _redirect_uri: &str,
        code_verifier: &str,
    ) -> Result<TokenSet, OAuthError> {
        assert_eq!(code, "valid-code");
        self.seen_verifiers
            .lock()
            .unwrap()
            .push(code_verifier.to_string());
        Ok(TokenSet {
            access_token: self.next_access_token.lock().unwrap().clone(),
            refresh_token: Some("acme-refresh-1".to_string()),
            expires_in: Some(3600),
            scopes: "openid profile".to_string(),
        })
    }

    async fn fetch_identity(&self, _tokens: &TokenSet) -> Result<Identity, OAuthError> {
        Ok(Identity {
            uid: self.uid.clone(),
            email: Some(self.email.clone()),
            // Even if an untrusted provider claims email_verified=true, the
            // default `trusts_verified_email() == false` protects local users.
            email_verified: true,
            display_name: Some("Acme Engineer".to_string()),
        })
    }
}

async fn boot() {
    let (public, secret) = MaskKeyring::generate();
    set_mask_keyring(MaskKeyring::from_base64(&public, Some(&secret)).unwrap());

    let settings = umbral::Settings::from_env().expect("settings");
    let tmp = tempfile::tempdir().expect("tempdir");
    let path = tmp.path().join("custom_provider.sqlite");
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

    umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(SessionsPlugin::default())
        .plugin(umbral_auth::AuthPlugin::new())
        .plugin(OAuthPlugin::new("https://app.example.com"))
        .build()
        .expect("app build");

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("schema");
}

fn cookie_pair(resp: &http::Response<Body>) -> String {
    resp.headers()
        .get(header::SET_COOKIE)
        .expect("Set-Cookie header")
        .to_str()
        .expect("ascii Set-Cookie")
        .split(';')
        .next()
        .expect("cookie name=value")
        .to_string()
}

fn query_map(location: &str) -> std::collections::HashMap<String, String> {
    url::Url::parse(location)
        .expect("absolute url")
        .query_pairs()
        .into_owned()
        .collect()
}

#[tokio::test]
async fn custom_provider_reuses_discovery_pkce_csrf_linking_and_policy() {
    boot().await;

    // Seed a local verified user with the same email the untrusted custom
    // provider will claim. Because `trusts_verified_email()` defaults to
    // false, AcmeProvider MUST NOT hijack this local account.
    let mut local = umbral_auth::create_user("alice", "alice@corp.example", "StrongPass!99")
        .await
        .unwrap();
    let mut patch = serde_json::Map::new();
    patch.insert(
        "email_verified_at".to_string(),
        serde_json::json!(chrono::Utc::now().to_rfc3339()),
    );
    AuthUser::objects()
        .filter(auth_user::ID.eq(local.id))
        .update_values(patch)
        .await
        .unwrap();
    local.email_verified_at = Some(chrono::Utc::now());

    let acme = AcmeProvider::new("acme-uid-1", "alice@corp.example", "acme-access-1");
    let oauth = OAuthPlugin::new("https://app.example.com")
        .login_redirect("/dashboard")
        .provider(GoogleProvider::new("google-id", "google-secret"))
        .provider(acme.clone());

    let router = SessionsPlugin::default().wrap_router(oauth.routes());

    // 1. Discovery lists both the built-in and custom providers.
    let resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/oauth/providers")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value =
        serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    let keys: Vec<&str> = body["providers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["key"].as_str())
        .collect();
    assert_eq!(keys, vec!["google", "acme"]);

    // 2. Start custom provider login flow -> redirect with state + PKCE S256.
    let login_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/oauth/acme/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(login_resp.status().is_redirection());
    let location = login_resp
        .headers()
        .get(header::LOCATION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let session_cookie = cookie_pair(&login_resp);
    let q = query_map(&location);
    let state = q["state"].clone();
    let challenge = q["code_challenge"].clone();
    assert_eq!(q["code_challenge_method"], "S256");

    // 3. Complete callback -> verifies state, sends matching PKCE verifier,
    //    creates isolated AuthUser + sealed SocialAccount, sets session.
    let cb_resp = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/oauth/acme/callback?code=valid-code&state={state}"
                ))
                .header(header::COOKIE, &session_cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(cb_resp.status().is_redirection());
    assert_eq!(
        cb_resp
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap(),
        "/dashboard"
    );
    assert!(cb_resp.headers().get(header::SET_COOKIE).is_some());

    let seen = acme.verifiers();
    assert_eq!(seen.len(), 1);
    assert_eq!(challenge_s256(&seen[0]), challenge);

    let sa = SocialAccount::objects()
        .filter(social_account::PROVIDER.eq("acme"))
        .filter(social_account::PROVIDER_UID.eq("acme-uid-1"))
        .first()
        .await
        .unwrap()
        .expect("social account persisted");
    assert_ne!(
        sa.user.id(),
        local.id,
        "untrusted custom provider must not auto-link to existing local user"
    );
    assert_eq!(sa.access_token.reveal().unwrap(), "acme-access-1");

    let created_user = AuthUser::objects()
        .filter(auth_user::ID.eq(sa.user.id()))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert!(
        created_user.email.ends_with("@users.noreply.umbral"),
        "untrusted provider gets placeholder email, got {}",
        created_user.email
    );

    // 4. Re-login refreshes tokens in place without creating a second user.
    acme.set_next_token("acme-access-2");
    let login2 = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/oauth/acme/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let cookie2 = cookie_pair(&login2);
    let state2 = query_map(
        login2
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap(),
    )["state"]
        .clone();
    let cb2 = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/oauth/acme/callback?code=valid-code&state={state2}"
                ))
                .header(header::COOKIE, &cookie2)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(cb2.status().is_redirection());
    let sa2 = SocialAccount::objects()
        .filter(social_account::PROVIDER.eq("acme"))
        .filter(social_account::PROVIDER_UID.eq("acme-uid-1"))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sa2.user.id(), sa.user.id());
    assert_eq!(sa2.access_token.reveal().unwrap(), "acme-access-2");

    // 5. allow_auto_create(false) rejects unknown identities for the custom provider.
    let closed_provider = AcmeProvider::new("acme-uid-new", "new@corp.example", "tok");
    let closed = OAuthPlugin::new("https://app.example.com")
        .allow_auto_create(false)
        .provider_dyn(Arc::new(closed_provider));
    let closed_router = SessionsPlugin::default().wrap_router(closed.routes());
    let l3 = closed_router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/oauth/acme/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let c3 = cookie_pair(&l3);
    let s3 = query_map(
        l3.headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap(),
    )["state"]
        .clone();
    let cb3 = closed_router
        .oneshot(
            Request::builder()
                .uri(format!("/oauth/acme/callback?code=valid-code&state={s3}"))
                .header(header::COOKIE, &c3)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cb3.status(), StatusCode::CONFLICT);
}
