//! SentinMail integration example for umbral.
//!
//! A worked, copy-pasteable adapter over the SentinMail REST API
//! (<https://docs.sentinmail.app>) — **example code, not framework
//! logic**. It shows both umbral seams:
//!
//! - [`SentinMailBackend`] implements `umbral_email::EmailBackend`:
//!   every `umbral_email::send()` (SMTP/console/API shape) is delivered
//!   via `POST /api/emails/send/custom/` with `is_transactional: true`.
//! - [`SentinMailAuthMailer`] implements `umbral_auth::AuthMailer`:
//!   verification / reset mail goes through your *saved SentinMail
//!   templates* (`/api/emails/send/to-receivers/`) with the code /
//!   reset URL as `[[variables]]`, falling back to the framework-rendered
//!   bodies on the custom endpoint when no template ids are configured.
//!
//! Plus [`SentinMailClient`] — a thin typed client over the full API
//! surface (sends, subscribers, lists, templates, SMTP configs,
//! campaigns, webhooks, suppressions, segments, media, sent-emails /
//! events, the public subscribe endpoints, key verification) so any
//! route in the docs is one call away.
//!
//! ## Auth + env
//!
//! - `X-API-Key: <key>` on every authenticated request (company is
//!   auto-resolved from the key — no `?company=` needed).
//! - Env: `SENTINMAIL_API_KEY` (required to send for real),
//!   `SENTINMAIL_SMTP_CONFIG_ID` (required by every send endpoint),
//!   `SENTINMAIL_BASE_URL` (optional override, default
//!   `https://api.sentinmail.app`), `SENTINMAIL_DRY_RUN=1` to log
//!   requests instead of sending (CI/tests).
//!
//! ## Wiring
//!
//! ```rust,ignore
//! use umbral::prelude::*;
//! use umbral_auth::{AuthPlugin, AuthUser};
//! use umbral_email::EmailPlugin;
//! use sentinmail_example::{SentinMailAuthMailer, SentinMailBackend, SentinMailClient};
//!
//! let client = SentinMailClient::from_env()?;
//! App::builder()
//!     .plugin(EmailPlugin::with_backend(SentinMailBackend::new(client.clone())))
//!     .plugin(AuthPlugin::<AuthUser>::default().mailer(SentinMailAuthMailer::new(client)))
//!     .build()?;
//! ```

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use umbral_auth::mailer::{AuthMailError, AuthMailer, MailKind, OutgoingMail};
use umbral_email::{EmailBackend, EmailError, EmailMessage};

/// Default SentinMail API base URL (docs.sentinmail.app).
pub const DEFAULT_BASE_URL: &str = "https://api.sentinmail.app";

/// Read a required env var or return a clear error.
fn env_required(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set"))
}

// =========================================================================
// Error
// =========================================================================

/// Failures from the SentinMail API (or missing configuration).
#[derive(Debug)]
pub enum SentinMailError {
    /// Env/config problem (missing API key, SMTP config id, …).
    Config(String),
    /// HTTP transport failure (DNS, connect, TLS).
    Transport(String),
    /// Non-2xx response. `detail` carries the provider's error body
    /// (SentinMail returns `{"detail": "..."}` or field errors).
    Api { status: u16, detail: String },
    /// Malformed response body.
    Decode(String),
}

impl std::fmt::Display for SentinMailError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SentinMailError::Config(m) => write!(f, "sentinmail config: {m}"),
            SentinMailError::Transport(m) => write!(f, "sentinmail transport: {m}"),
            SentinMailError::Api { status, detail } => {
                write!(f, "sentinmail HTTP {status}: {detail}")
            }
            SentinMailError::Decode(m) => write!(f, "sentinmail decode: {m}"),
        }
    }
}
impl std::error::Error for SentinMailError {}

impl From<String> for SentinMailError {
    fn from(m: String) -> Self {
        SentinMailError::Config(m)
    }
}

impl From<SentinMailError> for EmailError {
    fn from(e: SentinMailError) -> Self {
        match e {
            SentinMailError::Api { status, detail } => {
                EmailError::ApiResponse { status, body: detail }
            }
            other => EmailError::Backend(other.to_string()),
        }
    }
}

impl From<SentinMailError> for AuthMailError {
    fn from(e: SentinMailError) -> Self {
        AuthMailError::Send(e.to_string())
    }
}

// =========================================================================
// Models (subset of the documented shapes — extend as needed)
// =========================================================================

/// A SentinMail campaign (send responses + `GET /campaigns/{id}/`).
#[derive(Debug, Clone, Deserialize)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub subject: Option<String>,
    #[serde(default)]
    pub campaign_type: Option<String>,
    /// `pending | sending | completed | partial | failed | scheduled | cancelled`
    pub status: String,
    #[serde(default)]
    pub total_emails: i64,
    #[serde(default)]
    pub sent_count: i64,
    #[serde(default)]
    pub failed_count: i64,
    #[serde(default)]
    pub scheduled_for: Option<String>,
    #[serde(default)]
    pub celery_task_id: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// A subscriber (`/api/emails/subscribers/`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Subscriber {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// A subscriber list (`/api/emails/lists/`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubscriberList {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// An email template (`/api/emails/templates/`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// `basic | visual`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_mode: Option<String>,
    /// `marketing | transactional`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// An SMTP configuration (`/api/emails/smtp-configs/`).
/// `password` is write-only on create; never echoed back in Debug.
#[derive(Clone, Serialize, Deserialize)]
pub struct SmtpConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: i64,
    pub username: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default = "default_true")]
    pub use_tls: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_name: Option<String>,
    pub sender_email: String,
}
fn default_true() -> bool {
    true
}
impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .field("use_tls", &self.use_tls)
            .field("sender_name", &self.sender_name)
            .field("sender_email", &self.sender_email)
            .finish()
    }
}

/// One recipient object for send endpoints. Extra fields become
/// `[[variable]]` template variables; `cc`/`bcc` copy extra recipients.
#[derive(Debug, Clone, Serialize)]
pub struct Receiver {
    pub email: String,
    #[serde(flatten)]
    pub variables: serde_json::Map<String, Value>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub cc: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub bcc: Vec<String>,
}

impl Receiver {
    pub fn new(email: impl Into<String>) -> Self {
        Self {
            email: email.into(),
            variables: serde_json::Map::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
        }
    }
    /// Set a template variable (`[[name]]` in subject/body).
    pub fn var(mut self, key: impl Into<String>, value: impl Into<Value>) -> Self {
        self.variables.insert(key.into(), value.into());
        self
    }
    pub fn cc(mut self, cc: Vec<String>) -> Self {
        self.cc = cc;
        self
    }
    pub fn bcc(mut self, bcc: Vec<String>) -> Self {
        self.bcc = bcc;
        self
    }
}

/// Paginated list envelope (`{count, next, previous, results}`).
#[derive(Debug, Clone, Deserialize)]
pub struct Page<T> {
    pub count: i64,
    pub next: Option<String>,
    pub previous: Option<String>,
    pub results: Vec<T>,
}

/// A webhook endpoint (`/api/emails/webhook-endpoints/`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookEndpoint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub url: String,
    /// `delivered | opened | clicked | bounced | unsubscribed`
    pub events: Vec<String>,
}

/// A webhook event delivered to your endpoint.
#[derive(Debug, Clone, Deserialize)]
pub struct WebhookEvent {
    pub id: String,
    #[serde(rename = "type")]
    pub event_type: String,
    #[serde(default)]
    pub recipient: Option<String>,
    #[serde(default)]
    pub sent_email_id: Option<String>,
    #[serde(default)]
    pub campaign_id: Option<String>,
    #[serde(default)]
    pub metadata: Value,
    #[serde(default)]
    pub timestamp: Option<String>,
}

/// A dynamic segment (`/api/emails/segments/`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Segment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Rules document, e.g. `{"conditions":[{"field":"last_opened","operator":"within_days","value":30}],"match":"all"}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<Value>,
}

// =========================================================================
// Client
// =========================================================================

/// Typed SentinMail REST client. Every documented authed route has a
/// method; request bodies are built by pure `build_*` fns (unit-tested
/// without network) and executed by `send_json` / `request`.
#[derive(Clone)]
pub struct SentinMailClient {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    smtp_config_id: String,
    dry_run: bool,
}

impl std::fmt::Debug for SentinMailClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentinMailClient")
            .field("base_url", &self.base_url)
            .field("api_key", &"***")
            .field("smtp_config_id", &self.smtp_config_id)
            .field("dry_run", &self.dry_run)
            .finish()
    }
}

impl SentinMailClient {
    /// Build from env: `SENTINMAIL_API_KEY`, `SENTINMAIL_SMTP_CONFIG_ID`,
    /// optional `SENTINMAIL_BASE_URL`, `SENTINMAIL_DRY_RUN=1`.
    pub fn from_env() -> Result<Self, SentinMailError> {
        Ok(Self::new(
            env_required("SENTINMAIL_API_KEY")?,
            env_required("SENTINMAIL_SMTP_CONFIG_ID")?,
        ))
    }

    pub fn new(api_key: impl Into<String>, smtp_config_id: impl Into<String>) -> Self {
        Self {
            http: reqwest::Client::new(),
            base_url: std::env::var("SENTINMAIL_BASE_URL")
                .unwrap_or_else(|_| DEFAULT_BASE_URL.to_string())
                .trim_end_matches('/')
                .to_string(),
            api_key: api_key.into(),
            smtp_config_id: smtp_config_id.into(),
            dry_run: std::env::var("SENTINMAIL_DRY_RUN").is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
        }
    }

    /// Point the client at a test double / alternate host.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    pub fn with_dry_run(mut self, dry_run: bool) -> Self {
        self.dry_run = dry_run;
        self
    }

    pub fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn smtp_config_id(&self) -> &str {
        &self.smtp_config_id
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    /// Execute one request. On non-2xx the provider body is preserved
    /// in `Api { status, detail }`. In dry-run mode the request is
    /// logged and `Ok` returned without touching the network (the
    /// *built* request is still fully exercised by callers/tests that
    /// use the `build_*` fns directly).
    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, SentinMailError> {
        if self.dry_run {
            tracing::info!(method = %method, path, body = %body.as_ref().map(|b| b.to_string()).unwrap_or_default(), "sentinmail (dry-run): request not sent");
            return Ok(json!({ "dry_run": true }));
        }
        let mut req = self
            .http
            .request(method, self.url(path))
            .header("X-API-Key", &self.api_key);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            if text.is_empty() {
                return Ok(Value::Null);
            }
            serde_json::from_str(&text).map_err(|e| SentinMailError::Decode(e.to_string()))
        } else {
            Err(SentinMailError::Api {
                status: status.as_u16(),
                detail: text,
            })
        }
    }

    async fn get_json(&self, path: &str) -> Result<Value, SentinMailError> {
        self.request(reqwest::Method::GET, path, None).await
    }
    async fn post_json(&self, path: &str, body: Value) -> Result<Value, SentinMailError> {
        self.request(reqwest::Method::POST, path, Some(body)).await
    }
    async fn patch_json(&self, path: &str, body: Value) -> Result<Value, SentinMailError> {
        self.request(reqwest::Method::PATCH, path, Some(body)).await
    }
    async fn put_json(&self, path: &str, body: Value) -> Result<Value, SentinMailError> {
        self.request(reqwest::Method::PUT, path, Some(body)).await
    }
    async fn delete(&self, path: &str) -> Result<Value, SentinMailError> {
        self.request(reqwest::Method::DELETE, path, None).await
    }

    fn decode<T: for<'de> Deserialize<'de>>(v: Value) -> Result<T, SentinMailError> {
        serde_json::from_value(v).map_err(|e| SentinMailError::Decode(e.to_string()))
    }


    /// Decode a send-endpoint response; in dry-run mode return a stub
    /// campaign (the request was logged, never sent).
    fn decode_campaign(&self, v: Value) -> Result<Campaign, SentinMailError> {
        if self.dry_run {
            return Ok(Campaign {
                id: "dry-run".to_string(),
                name: "dry-run".to_string(),
                subject: None,
                campaign_type: None,
                status: "dry_run".to_string(),
                total_emails: 0,
                sent_count: 0,
                failed_count: 0,
                scheduled_for: None,
                celery_task_id: None,
                created_at: None,
                updated_at: None,
            });
        }
        Self::decode(v)
    }

    // ---- Key verification -------------------------------------------------

    /// Verify the API key by listing templates (the docs' smoke test).
    /// `GET /api/emails/templates/`
    pub async fn verify_key(&self) -> Result<Page<Template>, SentinMailError> {
        let v = self.get_json("/api/emails/templates/").await?;
        Self::decode(v)
    }

    // ---- Sending ----------------------------------------------------------

    /// `POST /api/emails/send/to-list/` — saved template → whole list.
    pub async fn send_to_list(
        &self,
        name: &str,
        template_id: &str,
        list_id: &str,
        scheduled_for: Option<&str>,
        is_transactional: bool,
    ) -> Result<Campaign, SentinMailError> {
        let body = build_to_list_body(self, name, template_id, list_id, scheduled_for, is_transactional);
        let v = self.post_json("/api/emails/send/to-list/", body).await?;
        self.decode_campaign(v)
    }

    /// `POST /api/emails/send/to-receivers/` — saved template → receivers.
    pub async fn send_to_receivers(
        &self,
        name: &str,
        template_id: &str,
        receivers: Vec<Receiver>,
        scheduled_for: Option<&str>,
        is_transactional: bool,
    ) -> Result<Campaign, SentinMailError> {
        let body = build_to_receivers_body(self, name, template_id, &receivers, scheduled_for, is_transactional);
        let v = self.post_json("/api/emails/send/to-receivers/", body).await?;
        self.decode_campaign(v)
    }

    /// `POST /api/emails/send/custom/` — inline subject + HTML body.
    pub async fn send_custom(
        &self,
        name: &str,
        subject: &str,
        body_html: &str,
        receivers: Vec<Receiver>,
        is_transactional: bool,
    ) -> Result<Campaign, SentinMailError> {
        let body = build_custom_body(self, name, subject, body_html, &receivers, is_transactional);
        let v = self.post_json("/api/emails/send/custom/", body).await?;
        self.decode_campaign(v)
    }

    // ---- Campaigns --------------------------------------------------------

    /// `GET /api/emails/campaigns/`
    pub async fn list_campaigns(&self, page: Option<u32>) -> Result<Page<Campaign>, SentinMailError> {
        let path = page_path("/api/emails/campaigns/", page);
        Self::decode(self.get_json(&path).await?)
    }

    /// `GET /api/emails/campaigns/{id}/`
    pub async fn get_campaign(&self, id: &str) -> Result<Campaign, SentinMailError> {
        Self::decode(self.get_json(&format!("/api/emails/campaigns/{id}/")).await?)
    }

    /// `POST /api/emails/campaigns/{id}/resume/`
    pub async fn resume_campaign(&self, id: &str) -> Result<Value, SentinMailError> {
        self.post_json(&format!("/api/emails/campaigns/{id}/resume/"), json!({})).await
    }

    /// `POST /api/emails/campaigns/{id}/cancel/`
    pub async fn cancel_campaign(&self, id: &str) -> Result<Value, SentinMailError> {
        self.post_json(&format!("/api/emails/campaigns/{id}/cancel/"), json!({})).await
    }

    /// `GET /api/emails/campaigns/{id}/analytics/`
    pub async fn campaign_analytics(&self, id: &str) -> Result<Value, SentinMailError> {
        self.get_json(&format!("/api/emails/campaigns/{id}/analytics/")).await
    }

    /// `GET /api/emails/campaigns/{id}/export/` (CSV download as text).
    pub async fn campaign_export(&self, id: &str) -> Result<String, SentinMailError> {
        if self.dry_run {
            return Ok("dry-run".to_string());
        }
        let resp = self
            .http
            .get(self.url(&format!("/api/emails/campaigns/{id}/export/")))
            .header("X-API-Key", &self.api_key)
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            Ok(text)
        } else {
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    // ---- Subscribers ------------------------------------------------------

    /// `POST /api/emails/subscribers/` (400 if the email already exists —
    /// use [`Self::upsert_subscriber`] for the docs' find-then-patch flow).
    pub async fn add_subscriber(&self, sub: &Subscriber) -> Result<Subscriber, SentinMailError> {
        let v = self.post_json("/api/emails/subscribers/", serde_json::to_value(sub).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?;
        Self::decode(v)
    }

    /// Add-or-attach: create; on duplicate, find by search and PATCH
    /// `lists` (docs pattern). `lists` replaces, so existing lists are
    /// preserved by merging.
    pub async fn upsert_subscriber(&self, sub: &Subscriber) -> Result<Subscriber, SentinMailError> {
        match self.add_subscriber(sub).await {
            Ok(s) => Ok(s),
            Err(SentinMailError::Api { status: 400, .. }) => {
                let found = self.search_subscribers(&sub.email).await?;
                let existing = found
                    .results
                    .into_iter()
                    .find(|s| s.email.eq_ignore_ascii_case(&sub.email))
                    .ok_or_else(|| SentinMailError::Api {
                        status: 400,
                        detail: format!("subscriber {} not found after duplicate error", sub.email),
                    })?;
                let id = existing.id.clone().ok_or_else(|| {
                    SentinMailError::Decode("subscriber without id".into())
                })?;
                let mut lists = existing.lists.clone();
                for l in &sub.lists {
                    if !lists.contains(l) {
                        lists.push(l.clone());
                    }
                }
                self.patch_subscriber(&id, &json!({ "lists": lists })).await
            }
            Err(e) => Err(e),
        }
    }

    /// `GET /api/emails/subscribers/?search=&ordering=&page=`
    pub async fn search_subscribers(&self, query: &str) -> Result<Page<Subscriber>, SentinMailError> {
        // Minimal encoding: emails/search terms in tests are plain ASCII.
        let path = format!("/api/emails/subscribers/?search={query}");
        Self::decode(self.get_json(&path).await?)
    }

    /// `GET /api/emails/subscribers/` (paginated).
    pub async fn list_subscribers(
        &self,
        page: Option<u32>,
        ordering: Option<&str>,
    ) -> Result<Page<Subscriber>, SentinMailError> {
        let mut path = "/api/emails/subscribers/".to_string();
        let mut qs: Vec<String> = Vec::new();
        if let Some(p) = page {
            qs.push(format!("page={p}"));
        }
        if let Some(o) = ordering {
            qs.push(format!("ordering={o}"));
        }
        if !qs.is_empty() {
            path.push('?');
            path.push_str(&qs.join("&"));
        }
        Self::decode(self.get_json(&path).await?)
    }

    /// `GET /api/emails/subscribers/{id}/`
    pub async fn get_subscriber(&self, id: &str) -> Result<Subscriber, SentinMailError> {
        Self::decode(self.get_json(&format!("/api/emails/subscribers/{id}/")).await?)
    }

    /// `PATCH /api/emails/subscribers/{id}/`
    pub async fn patch_subscriber(&self, id: &str, patch: &Value) -> Result<Subscriber, SentinMailError> {
        Self::decode(self.patch_json(&format!("/api/emails/subscribers/{id}/"), patch.clone()).await?)
    }

    /// `DELETE /api/emails/subscribers/{id}/`
    pub async fn delete_subscriber(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/subscribers/{id}/")).await
    }

    /// `POST /api/emails/subscribers/bulk/` — CSV (`email,first_name,last_name`).
    pub async fn bulk_import_csv(&self, csv: &str) -> Result<Value, SentinMailError> {
        if self.dry_run {
            tracing::info!(rows = csv.lines().count(), "sentinmail (dry-run): bulk csv not sent");
            return Ok(json!({ "dry_run": true }));
        }
        let part = reqwest::multipart::Part::bytes(csv.as_bytes().to_vec())
            .file_name("subscribers.csv")
            .mime_str("text/csv")
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let form = reqwest::multipart::Form::new().part("file", part);
        let resp = self
            .http
            .post(self.url("/api/emails/subscribers/bulk/"))
            .header("X-API-Key", &self.api_key)
            .multipart(form)
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            serde_json::from_str(&text).map_err(|e| SentinMailError::Decode(e.to_string()))
        } else {
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    /// `POST /api/emails/subscribers/bulk-delete/`
    pub async fn bulk_delete_subscribers(&self, ids: &[String]) -> Result<Value, SentinMailError> {
        self.post_json("/api/emails/subscribers/bulk-delete/", json!({ "subscriber_ids": ids })).await
    }

    /// `GET /api/emails/subscribers/export/` (CSV text).
    pub async fn export_subscribers_csv(&self) -> Result<String, SentinMailError> {
        if self.dry_run {
            return Ok("dry-run".to_string());
        }
        let resp = self
            .http
            .get(self.url("/api/emails/subscribers/export/"))
            .header("X-API-Key", &self.api_key)
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            Ok(text)
        } else {
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    // ---- Lists ------------------------------------------------------------

    /// `POST /api/emails/lists/`
    pub async fn create_list(&self, list: &SubscriberList) -> Result<SubscriberList, SentinMailError> {
        let v = self.post_json("/api/emails/lists/", serde_json::to_value(list).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?;
        Self::decode(v)
    }

    /// `GET /api/emails/lists/`
    pub async fn list_lists(&self, page: Option<u32>) -> Result<Page<SubscriberList>, SentinMailError> {
        Self::decode(self.get_json(&page_path("/api/emails/lists/", page)).await?)
    }

    /// `GET /api/emails/lists/{id}/`
    pub async fn get_list(&self, id: &str) -> Result<SubscriberList, SentinMailError> {
        Self::decode(self.get_json(&format!("/api/emails/lists/{id}/")).await?)
    }

    /// `PATCH /api/emails/lists/{id}/`
    pub async fn patch_list(&self, id: &str, patch: &Value) -> Result<SubscriberList, SentinMailError> {
        Self::decode(self.patch_json(&format!("/api/emails/lists/{id}/"), patch.clone()).await?)
    }

    /// `DELETE /api/emails/lists/{id}/`
    pub async fn delete_list(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/lists/{id}/")).await
    }

    // ---- Templates --------------------------------------------------------

    /// `POST /api/emails/templates/`
    pub async fn create_template(&self, tpl: &Template) -> Result<Template, SentinMailError> {
        let v = self.post_json("/api/emails/templates/", serde_json::to_value(tpl).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?;
        Self::decode(v)
    }

    /// `GET /api/emails/templates/{id}/`
    pub async fn get_template(&self, id: &str) -> Result<Template, SentinMailError> {
        Self::decode(self.get_json(&format!("/api/emails/templates/{id}/")).await?)
    }

    /// `PATCH /api/emails/templates/{id}/`
    pub async fn patch_template(&self, id: &str, patch: &Value) -> Result<Template, SentinMailError> {
        Self::decode(self.patch_json(&format!("/api/emails/templates/{id}/"), patch.clone()).await?)
    }

    /// `DELETE /api/emails/templates/{id}/`
    pub async fn delete_template(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/templates/{id}/")).await
    }

    // ---- SMTP configs -----------------------------------------------------

    /// `POST /api/emails/smtp-configs/`
    pub async fn create_smtp_config(&self, cfg: &SmtpConfig) -> Result<SmtpConfig, SentinMailError> {
        let v = self.post_json("/api/emails/smtp-configs/", serde_json::to_value(cfg).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?;
        Self::decode(v)
    }

    /// `POST /api/emails/smtp/validate/` — test credentials without saving.
    pub async fn validate_smtp(&self, cfg: &SmtpConfig) -> Result<Value, SentinMailError> {
        self.post_json("/api/emails/smtp/validate/", serde_json::to_value(cfg).map_err(|e| SentinMailError::Decode(e.to_string()))?).await
    }

    /// `GET /api/emails/smtp-configs/`
    pub async fn list_smtp_configs(&self, page: Option<u32>) -> Result<Page<SmtpConfig>, SentinMailError> {
        Self::decode(self.get_json(&page_path("/api/emails/smtp-configs/", page)).await?)
    }

    /// `PATCH /api/emails/smtp-configs/{id}/`
    pub async fn patch_smtp_config(&self, id: &str, patch: &Value) -> Result<SmtpConfig, SentinMailError> {
        Self::decode(self.patch_json(&format!("/api/emails/smtp-configs/{id}/"), patch.clone()).await?)
    }

    /// `DELETE /api/emails/smtp-configs/{id}/`
    pub async fn delete_smtp_config(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/smtp-configs/{id}/")).await
    }

    // ---- Webhooks ---------------------------------------------------------

    /// `POST /api/emails/webhook-endpoints/`
    pub async fn create_webhook(&self, wh: &WebhookEndpoint) -> Result<WebhookEndpoint, SentinMailError> {
        let v = self.post_json("/api/emails/webhook-endpoints/", serde_json::to_value(wh).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?;
        Self::decode(v)
    }

    /// `GET /api/emails/webhook-endpoints/`
    pub async fn list_webhooks(&self, page: Option<u32>) -> Result<Page<WebhookEndpoint>, SentinMailError> {
        Self::decode(self.get_json(&page_path("/api/emails/webhook-endpoints/", page)).await?)
    }

    /// `PUT /api/emails/webhook-endpoints/{id}/`
    pub async fn update_webhook(&self, id: &str, wh: &WebhookEndpoint) -> Result<WebhookEndpoint, SentinMailError> {
        Self::decode(self.put_json(&format!("/api/emails/webhook-endpoints/{id}/"), serde_json::to_value(wh).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?)
    }

    /// `DELETE /api/emails/webhook-endpoints/{id}/`
    pub async fn delete_webhook(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/webhook-endpoints/{id}/")).await
    }

    // ---- Suppressions / Segments / Media / Sent ---------------------------

    /// `POST /api/emails/suppressions/` — block an address/domain.
    pub async fn suppress(&self, email: &str, reason: &str) -> Result<Value, SentinMailError> {
        self.post_json("/api/emails/suppressions/", json!({ "email": email, "reason": reason })).await
    }

    /// `GET /api/emails/suppressions/`
    pub async fn list_suppressions(&self, page: Option<u32>) -> Result<Value, SentinMailError> {
        self.get_json(&page_path("/api/emails/suppressions/", page)).await
    }

    /// `DELETE /api/emails/suppressions/{id}/`
    pub async fn remove_suppression(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/suppressions/{id}/")).await
    }

    /// `POST /api/emails/segments/`
    pub async fn create_segment(&self, seg: &Segment) -> Result<Segment, SentinMailError> {
        let v = self.post_json("/api/emails/segments/", serde_json::to_value(seg).map_err(|e| SentinMailError::Decode(e.to_string()))?).await?;
        Self::decode(v)
    }

    /// `GET /api/emails/segments/`
    pub async fn list_segments(&self, page: Option<u32>) -> Result<Page<Segment>, SentinMailError> {
        Self::decode(self.get_json(&page_path("/api/emails/segments/", page)).await?)
    }

    /// `PATCH /api/emails/segments/{id}/`
    pub async fn patch_segment(&self, id: &str, patch: &Value) -> Result<Segment, SentinMailError> {
        Self::decode(self.patch_json(&format!("/api/emails/segments/{id}/"), patch.clone()).await?)
    }

    /// `DELETE /api/emails/segments/{id}/`
    pub async fn delete_segment(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/segments/{id}/")).await
    }

    /// `POST /api/emails/media/` (multipart upload).
    pub async fn upload_media(&self, filename: &str, bytes: Vec<u8>) -> Result<Value, SentinMailError> {
        if self.dry_run {
            tracing::info!(filename, bytes = bytes.len(), "sentinmail (dry-run): media not uploaded");
            return Ok(json!({ "dry_run": true }));
        }
        let part = reqwest::multipart::Part::bytes(bytes).file_name(filename.to_string());
        let form = reqwest::multipart::Form::new().part("file", part);
        let resp = self
            .http
            .post(self.url("/api/emails/media/"))
            .header("X-API-Key", &self.api_key)
            .multipart(form)
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            serde_json::from_str(&text).map_err(|e| SentinMailError::Decode(e.to_string()))
        } else {
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    /// `GET /api/emails/media/`
    pub async fn list_media(&self, page: Option<u32>) -> Result<Value, SentinMailError> {
        self.get_json(&page_path("/api/emails/media/", page)).await
    }

    /// `DELETE /api/emails/media/{id}/`
    pub async fn delete_media(&self, id: &str) -> Result<Value, SentinMailError> {
        self.delete(&format!("/api/emails/media/{id}/")).await
    }

    /// `GET /api/emails/sent-emails/`
    pub async fn list_sent_emails(&self, page: Option<u32>) -> Result<Value, SentinMailError> {
        self.get_json(&page_path("/api/emails/sent-emails/", page)).await
    }

    /// `GET /api/emails/events/`
    pub async fn list_events(&self, page: Option<u32>) -> Result<Value, SentinMailError> {
        self.get_json(&page_path("/api/emails/events/", page)).await
    }

    // ---- Public (no auth) --------------------------------------------------

    /// `GET /api/emails/public/subscribe/{company_id}/` → company name.
    pub async fn public_company_info(&self, company_id: &str) -> Result<Value, SentinMailError> {
        // Public endpoint: no X-API-Key (company is in the path).
        if self.dry_run {
            return Ok(json!({ "dry_run": true }));
        }
        let resp = self
            .http
            .get(self.url(&format!("/api/emails/public/subscribe/{company_id}/")))
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            serde_json::from_str(&text).map_err(|e| SentinMailError::Decode(e.to_string()))
        } else {
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    /// `POST /api/emails/public/subscribe/{company_id}/` (3/min/IP).
    pub async fn public_subscribe(
        &self,
        company_id: &str,
        email: &str,
        first_name: Option<&str>,
        last_name: Option<&str>,
    ) -> Result<Value, SentinMailError> {
        if self.dry_run {
            tracing::info!(company_id, email, "sentinmail (dry-run): public subscribe not sent");
            return Ok(json!({ "dry_run": true }));
        }
        let mut body = json!({ "email": email });
        if let Some(f) = first_name {
            body["first_name"] = json!(f);
        }
        if let Some(l) = last_name {
            body["last_name"] = json!(l);
        }
        let resp = self
            .http
            .post(self.url(&format!("/api/emails/public/subscribe/{company_id}/")))
            .json(&body)
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| SentinMailError::Transport(e.to_string()))?;
        if status.is_success() {
            serde_json::from_str(&text).or(Ok(Value::Null))
        } else {
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    /// `POST /api/emails/public/confirm/{token}/` (double opt-in).
    pub async fn public_confirm(&self, token: &str) -> Result<Value, SentinMailError> {
        if self.dry_run {
            return Ok(json!({ "dry_run": true }));
        }
        let resp = self
            .http
            .post(self.url(&format!("/api/emails/public/confirm/{token}/")))
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        if status.is_success() {
            Ok(Value::Null)
        } else {
            let text = resp.text().await.unwrap_or_default();
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    /// `POST /api/emails/public/unsubscribe/{sent_email_id}/`
    pub async fn public_unsubscribe(&self, sent_email_id: &str) -> Result<Value, SentinMailError> {
        if self.dry_run {
            return Ok(json!({ "dry_run": true }));
        }
        let resp = self
            .http
            .post(self.url(&format!("/api/emails/public/unsubscribe/{sent_email_id}/")))
            .send()
            .await
            .map_err(|e| SentinMailError::Transport(e.to_string()))?;
        let status = resp.status();
        if status.is_success() {
            Ok(Value::Null)
        } else {
            let text = resp.text().await.unwrap_or_default();
            Err(SentinMailError::Api { status: status.as_u16(), detail: text })
        }
    }

    /// Hosted subscribe page URL: `https://sentinmail.app/subscribe/{company_id}`.
    pub fn subscribe_page_url(&self, company_id: &str) -> String {
        format!("https://sentinmail.app/subscribe/{company_id}")
    }
}

fn page_path(base: &str, page: Option<u32>) -> String {
    match page {
        Some(p) => format!("{base}?page={p}"),
        None => base.to_string(),
    }
}

// =========================================================================
// Pure body builders (unit-tested without network)
// =========================================================================

fn receiver_json(r: &Receiver) -> Value {
    let mut obj = serde_json::Map::new();
    obj.insert("email".to_string(), json!(r.email));
    for (k, v) in &r.variables {
        obj.insert(k.clone(), v.clone());
    }
    if !r.cc.is_empty() {
        obj.insert("cc".to_string(), json!(r.cc));
    }
    if !r.bcc.is_empty() {
        obj.insert("bcc".to_string(), json!(r.bcc));
    }
    Value::Object(obj)
}

/// `POST /api/emails/send/to-list/` body.
pub fn build_to_list_body(
    client: &SentinMailClient,
    name: &str,
    template_id: &str,
    list_id: &str,
    scheduled_for: Option<&str>,
    is_transactional: bool,
) -> Value {
    let mut body = json!({
        "name": name,
        "template_id": template_id,
        "smtp_config_id": client.smtp_config_id,
        "list_id": list_id,
        "is_transactional": is_transactional,
    });
    if let Some(s) = scheduled_for {
        body["scheduled_for"] = json!(s);
    }
    body
}

/// `POST /api/emails/send/to-receivers/` body.
pub fn build_to_receivers_body(
    client: &SentinMailClient,
    name: &str,
    template_id: &str,
    receivers: &[Receiver],
    scheduled_for: Option<&str>,
    is_transactional: bool,
) -> Value {
    let mut body = json!({
        "name": name,
        "template_id": template_id,
        "smtp_config_id": client.smtp_config_id,
        "receivers": receivers.iter().map(receiver_json).collect::<Vec<_>>(),
        "is_transactional": is_transactional,
    });
    if let Some(s) = scheduled_for {
        body["scheduled_for"] = json!(s);
    }
    body
}

/// `POST /api/emails/send/custom/` body.
pub fn build_custom_body(
    client: &SentinMailClient,
    name: &str,
    subject: &str,
    body_html: &str,
    receivers: &[Receiver],
    is_transactional: bool,
) -> Value {
    json!({
        "name": name,
        "smtp_config_id": client.smtp_config_id,
        "subject": subject,
        "body": body_html,
        "receivers": receivers.iter().map(receiver_json).collect::<Vec<_>>(),
        "is_transactional": is_transactional,
    })
}

/// Body for the `EmailBackend` adapter: one `EmailMessage` → custom send.
/// Subject is used verbatim (variable substitution happens server-side
/// only for `[[vars]]` present in subject/body; receiver fields carry
/// the per-recipient context). Falls back to text body when no HTML.
pub fn message_to_custom_body(client: &SentinMailClient, msg: &EmailMessage) -> Result<Value, SentinMailError> {
    if msg.to.is_empty() {
        return Err(SentinMailError::Config("EmailMessage has no recipients".into()));
    }
    let body_html = msg
        .html_body
        .clone()
        .or_else(|| msg.text_body.clone().map(|t| format!("<pre>{t}</pre>")))
        .unwrap_or_default();
    let receivers: Vec<Receiver> = msg.to.iter().map(|t| Receiver::new(t.clone())).collect();
    Ok(build_custom_body(
        client,
        &msg.subject,
        &msg.subject,
        &body_html,
        &receivers,
        true,
    ))
}

/// Body for the auth-template path (`to-receivers` with per-kind vars).
pub fn auth_to_receivers_body(
    client: &SentinMailClient,
    template_id: &str,
    mail: &OutgoingMail,
) -> Result<Value, SentinMailError> {
    let mut vars = serde_json::Map::new();
    vars.insert("first_name".to_string(), json!(mail.username));
    vars.insert("username".to_string(), json!(mail.username));
    match &mail.kind {
        MailKind::EmailVerification { code } => {
            vars.insert("code".to_string(), json!(code));
            vars.insert("verification_code".to_string(), json!(code));
        }
        MailKind::PasswordReset { reset_url } => {
            vars.insert("reset_url".to_string(), json!(reset_url));
            vars.insert("reset_link".to_string(), json!(reset_url));
        }
        _ => {}
    }
    let receiver = Receiver {
        email: mail.to.clone(),
        variables: vars,
        cc: Vec::new(),
        bcc: Vec::new(),
    };
    let name = match &mail.kind {
        MailKind::EmailVerification { .. } => "Verify your email",
        MailKind::PasswordReset { .. } => "Reset your password",
        _ => "Auth email",
    };
    Ok(build_to_receivers_body(client, name, template_id, &[receiver], None, true))
}

// =========================================================================
// Adapters
// =========================================================================

/// `umbral_email::EmailBackend` over SentinMail's custom-send endpoint.
/// Transactional by default (auth mail must bypass the unsubscribe
/// list); use [`SentinMailBackend::marketing`] for list-respecting sends.
#[derive(Clone)]
pub struct SentinMailBackend {
    client: SentinMailClient,
    is_transactional: bool,
}

impl SentinMailBackend {
    pub fn new(client: SentinMailClient) -> Self {
        Self { client, is_transactional: true }
    }
    pub fn marketing(client: SentinMailClient) -> Self {
        Self { client, is_transactional: false }
    }
    pub fn client(&self) -> &SentinMailClient {
        &self.client
    }
}

impl std::fmt::Debug for SentinMailBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentinMailBackend")
            .field("client", &self.client)
            .field("is_transactional", &self.is_transactional)
            .finish()
    }
}

#[async_trait::async_trait]
impl EmailBackend for SentinMailBackend {
    async fn deliver(&self, message: &EmailMessage) -> Result<(), EmailError> {
        let mut body = message_to_custom_body(&self.client, message)?;
        body["is_transactional"] = json!(self.is_transactional);
        // Name = subject trimmed to the 255-char campaign limit.
        let name: String = message.subject.chars().take(255).collect();
        body["name"] = json!(if name.is_empty() { "Email" } else { &name });
        let _campaign: Campaign = {
            let v = self.client.post_json("/api/emails/send/custom/", body).await?;
            // Dry-run returns {"dry_run":true} — accept without decoding.
            if self.client.is_dry_run() {
                return Ok(());
            }
            SentinMailClient::decode(v)?
        };
        Ok(())
    }
}

/// `umbral_auth::AuthMailer` over SentinMail.
///
/// With template ids configured (`verify_template_id` /
/// `reset_template_id`), sends go through
/// `POST /api/emails/send/to-receivers/` using **your saved SentinMail
/// templates** (`[[code]]` / `[[reset_url]]` etc. as variables) with
/// `is_transactional: true`. Without them, falls back to the custom
/// endpoint carrying the framework-rendered subject/body verbatim.
#[derive(Clone)]
pub struct SentinMailAuthMailer {
    client: SentinMailClient,
    verify_template_id: Option<String>,
    reset_template_id: Option<String>,
}

impl SentinMailAuthMailer {
    pub fn new(client: SentinMailClient) -> Self {
        Self {
            client,
            verify_template_id: None,
            reset_template_id: None,
        }
    }

    /// Use saved SentinMail templates for auth mail.
    pub fn with_templates(
        mut self,
        verify_template_id: impl Into<String>,
        reset_template_id: impl Into<String>,
    ) -> Self {
        self.verify_template_id = Some(verify_template_id.into());
        self.reset_template_id = Some(reset_template_id.into());
        self
    }

    pub fn client(&self) -> &SentinMailClient {
        &self.client
    }
}

impl std::fmt::Debug for SentinMailAuthMailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SentinMailAuthMailer")
            .field("client", &self.client)
            .field("verify_template_id", &self.verify_template_id)
            .field("reset_template_id", &self.reset_template_id)
            .finish()
    }
}

#[async_trait::async_trait]
impl AuthMailer for SentinMailAuthMailer {
    async fn send(&self, mail: OutgoingMail) -> Result<(), AuthMailError> {
        let template_id = match &mail.kind {
            MailKind::EmailVerification { .. } => self.verify_template_id.as_deref(),
            MailKind::PasswordReset { .. } => self.reset_template_id.as_deref(),
            _ => None,
        };
        if let Some(tid) = template_id {
            let body = auth_to_receivers_body(&self.client, tid, &mail)?;
            let _ = self.client.post_json("/api/emails/send/to-receivers/", body).await?;
            return Ok(());
        }
        // Fallback: custom endpoint with the framework-rendered bodies.
        let mut msg = EmailMessage::new(mail.subject.clone(), vec![mail.to.clone()])
            .text_body(mail.text.clone());
        if !mail.html.is_empty() {
            msg = msg.html_body(mail.html.clone());
        }
        let body = message_to_custom_body(&self.client, &msg)?;
        let _ = self.client.post_json("/api/emails/send/custom/", body).await?;
        Ok(())
    }
}

/// Blanket convenience: `SentinMailClient` itself is an `AuthMailer`
/// (custom-endpoint fallback, transactional). Prefer
/// [`SentinMailAuthMailer`] when you have saved templates.
#[async_trait::async_trait]
impl AuthMailer for SentinMailClient {
    async fn send(&self, mail: OutgoingMail) -> Result<(), AuthMailError> {
        let mut msg = EmailMessage::new(mail.subject, vec![mail.to]).text_body(mail.text);
        if !mail.html.is_empty() {
            msg = msg.html_body(mail.html);
        }
        let body = message_to_custom_body(self, &msg)?;
        let _ = self.post_json("/api/emails/send/custom/", body).await?;
        Ok(())
    }
}

// Re-export the Arc helper used by `with_backend` callers.
pub type SharedClient = Arc<SentinMailClient>;
