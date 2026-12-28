//! A **real** GraphQL API, derived from your models.
//!
//! ```rust,ignore
//! GraphqlPlugin::default()
//!     .expose("post")
//!     .expose("auth_user")
//!     .hide("auth_user", "email")   // exposing a model exposes EVERY column of it
//! ```
//!
//! ```graphql
//! { post(id: "1") { title author { username } comments { body } } }
//! ```
//!
//! `password_hash` needs no `hide`: it is denied in core and no builder call can bring it
//! back ([`umbral::orm::HARD_DENIED_FIELDS`]). Everything else on a model you expose is
//! public the moment you name it, so read the model before you expose it.
//!
//! # Why not convert the OpenAPI spec
//!
//! Because that produces `getPost` / `listPosts` — GraphQL in name only. Nobody adopts
//! GraphQL to make the same call with different syntax; they adopt it to traverse a graph.
//! And umbral already has the graph: `Column::fk_target` names the table a foreign key
//! points at, inverting those edges gives every reverse relation, and it is the same model
//! registry `typegen` and OpenAPI already read. See `schema.rs`.
//!
//! # Deny by default
//!
//! Nothing is exposed until you name it. That is not politeness — a GraphQL endpoint is
//! the most efficient data-exfiltration tool you can hand an attacker, because *they*
//! choose the query shape. An auto-exposed schema would put every column of every model
//! (password hashes, session tokens, internal costs) one query away, and the framework
//! would have done it on your behalf.
//!
//! A relation is only traversable when BOTH ends are exposed. Otherwise `post.author`
//! would be a side door into a model you deliberately withheld.
//!
//! # Writes are a second opt-in
//!
//! `expose` makes a model readable. `mutable` makes it writable. Two calls, because a read
//! you got wrong leaks data and a write you got wrong destroys it.
//!
//! Mutations go through the ORM's dynamic write path, so they inherit the mass-assignment
//! guard, validators, cleaners, defaults and signals — see `mutation.rs`. And because the
//! endpoint now accepts writes over a `POST` that CSRF middleware is typically told to
//! exempt, it enforces its own CSRF defence: see [`GraphqlPlugin`] and `is_csrf_safe`.

use std::sync::Arc;

use async_graphql::dynamic::Schema;
use async_graphql::http::GraphiQLSource;
use async_graphql_axum::{GraphQLProtocol, GraphQLRequest, GraphQLResponse, GraphQLWebSocket};
use axum::response::{Html, IntoResponse};
use futures_util::StreamExt;
use umbral::migrate::ModelMeta;
use umbral::plugin::Plugin;
use umbral::web::Router;

mod connection;
mod loader;
mod mutation;
mod privacy;
mod schema;
mod subscription;

pub use schema::{AccessFn, Exposed, NestedConfig};

/// Default page size for a list query when the client does not say.
pub const DEFAULT_LIMIT: u64 = 50;
/// Hard cap. The client picks the query shape, so the client picks your query cost —
/// which is exactly why they do not get to pick it without a ceiling.
pub const MAX_LIMIT: u64 = 200;

pub(crate) use schema::id_string as schema_id_string;

/// Test-only: the number of database reads this plugin has performed.
#[doc(hidden)]
pub use loader::DB_READS;
pub use schema::QUERY_PARSE_CACHE_HITS;

/// Test-only: build a schema from an explicit `Exposed` list.
#[doc(hidden)]
pub fn build_schema_for_tests(
    exposed: &[Exposed],
) -> Result<Schema, async_graphql::dynamic::SchemaError> {
    schema::build(exposed)
}

/// Test-only: build a schema from an explicit `Exposed` list and [`NestedConfig`].
#[doc(hidden)]
pub fn build_schema_with_nested_for_tests(
    exposed: &[Exposed],
    nested: &NestedConfig,
) -> Result<Schema, async_graphql::dynamic::SchemaError> {
    schema::build_with_config(
        exposed,
        Some(schema::DEFAULT_MAX_DEPTH),
        Some(schema::DEFAULT_MAX_COMPLEXITY),
        nested,
    )
}

/// Test-only: a fresh per-request loader set.
#[doc(hidden)]
pub fn new_loaders_for_tests() -> loader::Loaders {
    loader::Loaders::default()
}

/// Test-only: publish a change event without performing a write.
#[doc(hidden)]
pub use subscription::publish_for_tests;

/// Test-only: subscribe to the ORM write signals for a table (what `on_ready` does).
#[doc(hidden)]
pub fn wire_signals_for_tests(table: &str) {
    subscription::wire_signals(table);
}

/// Test-only: the plural query-field name for a model type name.
#[doc(hidden)]
pub fn plural_for_tests(model_name: &str) -> String {
    schema::plural(model_name)
}

/// Would a browser have been *forced* to preflight this request?
///
/// # The hole mutations open
///
/// GraphQL speaks POST for reads, so every umbral app puts `/graphql` in
/// `csrf_exempt_paths` — otherwise every query 403s. That was defensible while the endpoint
/// was read-only. It stops being defensible the moment a mutation exists: a cross-site page
/// can submit a plain HTML `<form>` at your endpoint, the browser attaches the victim's
/// session cookie, and the write happens. Classic CSRF, with the token check turned off by
/// the very exemption that made queries work.
///
/// # Why a content-type check is a real defence and not a fig leaf
///
/// An HTML form can only send three content types: `application/x-www-form-urlencoded`,
/// `multipart/form-data`, `text/plain`. None of them is `application/json`. And a `fetch()`
/// with `Content-Type: application/json` is NOT a CORS "simple request", so the browser must
/// preflight it with `OPTIONS` — which an attacker's origin fails, because we never answer it
/// with permissive CORS headers.
///
/// So: require `application/json`, and the set of requests a hostile page can *forge* becomes
/// exactly the set we reject. This is the same defence Apollo Server ships as its built-in
/// CSRF prevention, for the same reason.
///
/// Note what this does NOT depend on: a token, a session, or any state. It is a property of
/// what browsers are willing to send cross-origin.
pub(crate) fn is_csrf_safe(headers: &umbral::web::HeaderMap) -> bool {
    headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| {
            let ct = ct.split(';').next().unwrap_or("").trim();
            ct.eq_ignore_ascii_case("application/json")
                || ct.eq_ignore_ascii_case("application/graphql+json")
        })
}

/// Default HTTP request body limit for the GraphQL endpoint (1 MiB, gaps9 #26).
const DEFAULT_MAX_BODY_BYTES: usize = 1024 * 1024;

/// Reject cross-origin or cookied-without-Origin WebSocket upgrade requests
/// (gaps7 #14 / GRAPHQL-1, gaps9 #42).
fn ws_origin_allowed(headers: &umbral::web::HeaderMap) -> bool {
    let Some(origin_val) = headers.get(axum::http::header::ORIGIN) else {
        // Under cookie auth, browsers always include `Origin` on WS upgrades;
        // rejecting missing `Origin` when cookies are present blocks CSWSH.
        return headers.get(axum::http::header::COOKIE).is_none();
    };
    let (Ok(origin), Some(host)) = (
        origin_val.to_str(),
        headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok()),
    ) else {
        return false;
    };
    let Ok(origin_uri) = origin.parse::<axum::http::Uri>() else {
        return false;
    };
    let Some(scheme) = origin_uri.scheme_str() else {
        return false;
    };
    let default_port = if scheme.eq_ignore_ascii_case("https") {
        443
    } else if scheme.eq_ignore_ascii_case("http") {
        80
    } else {
        return false;
    };
    let Some(origin_host) = origin_uri.host() else {
        return false;
    };
    let origin_port = origin_uri.port_u16().unwrap_or(default_port);

    let (host_name, host_port) = split_host_port(host);
    if !origin_host.eq_ignore_ascii_case(host_name) {
        return false;
    }
    origin_port == host_port.unwrap_or(default_port)
}

fn split_host_port(host: &str) -> (&str, Option<u16>) {
    if let Some(rest) = host.strip_prefix('[')
        && let Some((ipv6, after)) = rest.split_once(']')
    {
        let port = after.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
        return (ipv6, port);
    }
    if let Some((name, port_str)) = host.rsplit_once(':')
        && let Ok(port) = port_str.parse::<u16>()
    {
        return (name, Some(port));
    }
    (host, None)
}

/// Reject any POST that a cross-site HTML form could have produced. See [`is_csrf_safe`].
async fn csrf_content_type_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    if req.method() == axum::http::Method::POST && !is_csrf_safe(req.headers()) {
        return (
            axum::http::StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "graphql requires `Content-Type: application/json`. This is a CSRF defence, not a \
             formality: `/graphql` must be CSRF-exempt for queries to work at all (GraphQL \
             reads are POSTs), so the content type is what stands between a hostile page's \
             <form> and a mutation carrying your user's session cookie. A form cannot send \
             this content type, and a cross-origin fetch that does gets preflighted.",
        )
            .into_response();
    }
    next.run(req).await
}

/// gaps4 #12: resolve the per-request GraphQL context — identity, the
/// `private`-column unlocks that identity earns, and a fresh per-caller loader
/// keyed to those unlocks.
///
/// ONE builder for all three transports (POST, SSE, WebSocket). Before this the
/// POST path resolved the full context while SSE injected a bare default loader
/// and WebSocket injected nothing — so an authenticated subscription couldn't
/// authenticate and a private field a query would unlock stayed hidden over a
/// subscription. A subscription IS a read; it must see the same context a query
/// does.
async fn resolve_request_ctx(
    headers: &umbral::web::HeaderMap,
    auth: &Option<Arc<dyn umbral::auth::Authentication>>,
    exposed: &[Exposed],
) -> (
    Option<umbral::auth::Identity>,
    Arc<privacy::PrivateUnlocks>,
    loader::Loaders,
) {
    let identity: Option<umbral::auth::Identity> = match auth {
        Some(a) => a.authenticate(headers).await,
        None => None,
    };
    // Which `private` columns THIS caller unlocked — computed here because this
    // is the only place the identity exists; the schema is built once at boot.
    let unlocks = Arc::new(privacy::PrivateUnlocks::resolve(exposed, identity.as_ref()));
    // Fresh loaders PER request/connection, keyed to this caller's unlocks. A
    // shared cache would serve one caller's rows — and now their UNLOCKED
    // columns — to another.
    let loaders = loader::Loaders::new(unlocks.clone());
    (identity, unlocks, loaders)
}

/// Guard a top-level query field.
pub(crate) fn guard(
    ctx: &async_graphql::dynamic::ResolverContext<'_>,
    access: Option<&AccessFn>,
    meta: &ModelMeta,
) -> async_graphql::Result<()> {
    let Some(check) = access else {
        return Ok(());
    };
    let identity = ctx.data_opt::<Option<umbral::auth::Identity>>();
    let id = identity.and_then(|o| o.as_ref());
    if check(id) {
        Ok(())
    } else {
        // Deliberately not "you are not allowed to read Post" — that confirms Post exists
        // and is exposed. The client learns nothing it did not already know.
        Err(async_graphql::Error::new(format!(
            "not authorized to read `{}`",
            meta.name
        )))
    }
}

/// Guard a mutation field.
///
/// Separate from [`guard`] because the failure has to be separate: a read denial can afford
/// to be vague, but a write denial the caller cannot distinguish from "it worked" is how
/// data silently does not get saved.
pub(crate) fn guard_write(
    ctx: &async_graphql::dynamic::ResolverContext<'_>,
    e: &Exposed,
) -> async_graphql::Result<()> {
    let Some(check) = e.writable.as_ref() else {
        // Unreachable in a well-formed schema (the field would not exist), but a mutation
        // that falls through to "allowed" because of a future refactor is not a failure mode
        // worth leaving open.
        return Err(async_graphql::Error::new("not writable"));
    };
    let identity = ctx.data_opt::<Option<umbral::auth::Identity>>();
    if check(identity.and_then(|o| o.as_ref())) {
        Ok(())
    } else {
        Err(async_graphql::Error::new(format!(
            "not authorized to write `{}`",
            mutation::meta_name(&e.meta)
        )))
    }
}

/// Mounts a GraphQL endpoint (and GraphiQL) over the models you expose.
#[derive(Default, Clone)]
pub struct GraphqlPlugin {
    path: Option<String>,
    exposed: Vec<(String, Option<AccessFn>)>,
    writable: Vec<(String, AccessFn)>,
    private_unlocks: Vec<(String, String, AccessFn)>,
    subscribable: Vec<String>,
    hidden: Vec<(String, String)>,
    /// gaps4 #9: `(table, owner_column)` — row-level mutation scope. A mutation
    /// on a listed table also filters `WHERE owner_column = <caller's pk>`.
    owned_by: Vec<(String, String)>,
    /// Acknowledgement markers for the `security.object_scope` boot check
    /// (IDOR design spec): tables whose mutations are intentionally left
    /// without an `owned_by` row scope — row security is enforced by a Postgres
    /// RLS policy (which this crate can't read across the crate boundary) or
    /// the rows are genuinely public. Set via [`Self::unscoped_ok`] /
    /// [`Self::rls_backed`]. A table here is exempt from the warning.
    unscoped_ok: Vec<String>,
    graphiql: Option<bool>,
    auth: Option<Arc<dyn umbral::auth::Authentication>>,
    /// Query depth / complexity budget (gaps4 #10). `None` uses the
    /// conservative built-in defaults; a public endpoint should not accept an
    /// unbounded query, so these are ON by default.
    max_depth: Option<usize>,
    max_complexity: Option<usize>,
    /// Declared nested mutation relations & natural-key lookup specs (gaps8 #25).
    nested_cfg: NestedConfig,
}

/// Accepts `"cost"`, `["cost", "supplier"]`, or a `Vec<String>` — the same shape
/// `RestPlugin::hide` takes, so the two plugins read alike.
pub trait HideFields {
    fn into_fields(self) -> Vec<String>;
}

impl HideFields for &str {
    fn into_fields(self) -> Vec<String> {
        vec![self.to_string()]
    }
}

impl HideFields for String {
    fn into_fields(self) -> Vec<String> {
        vec![self]
    }
}

impl<T: Into<String>, const N: usize> HideFields for [T; N] {
    fn into_fields(self) -> Vec<String> {
        self.into_iter().map(Into::into).collect()
    }
}

impl<T: Into<String>> HideFields for Vec<T> {
    fn into_fields(self) -> Vec<String> {
        self.into_iter().map(Into::into).collect()
    }
}

impl GraphqlPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// Mount at a different path. Default `/graphql`.
    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Expose a model, readable by anyone.
    ///
    /// Nothing is exposed until you call this. Take the same care you would with
    /// `RestPlugin::resource` — more, in fact: a REST endpoint returns the shape you
    /// designed, and a GraphQL endpoint returns the shape the *caller* designed.
    pub fn expose(mut self, table: impl Into<String>) -> Self {
        self.exposed.push((table.into(), None));
        self
    }

    /// Expose a model only to callers your closure approves.
    ///
    /// ```rust,ignore
    /// .expose_if("order", |id| id.is_some_and(|i| i.is_staff))
    /// ```
    pub fn expose_if(
        mut self,
        table: impl Into<String>,
        access: impl Fn(Option<&umbral::auth::Identity>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.exposed.push((table.into(), Some(Arc::new(access))));
        self
    }

    /// Make a model **writable**: `createProduct`, `updateProduct`, `deleteProduct`.
    ///
    /// A second opt-in, on top of `expose`. A read you got wrong leaks data; a write you got
    /// wrong destroys it, so exposing a model does not make it writable — you say so again.
    ///
    /// ```rust,ignore
    /// .expose("review").mutable("review")     // anyone may post a review
    /// ```
    ///
    /// The model must also be exposed: a mutation returns the row it wrote, and returning a
    /// type that is not in the schema is not a thing that can be done.
    ///
    /// Writes go through the ORM's dynamic write path, so they inherit the mass-assignment
    /// guard (`#[umbral(privileged)]` columns cannot be set by a client that did not
    /// authorize them), validators, cleaners, defaults and signals.
    pub fn mutable(mut self, table: impl Into<String>) -> Self {
        self.writable.push((table.into(), Arc::new(|_| true)));
        self
    }

    /// Make a model writable only by callers your closure approves.
    ///
    /// ```rust,ignore
    /// .mutable_if("product", |id| id.is_some_and(|i| i.is_staff))
    /// ```
    ///
    /// Needs [`Self::authenticate`], or every caller is anonymous and the gate can only deny.
    pub fn mutable_if(
        mut self,
        table: impl Into<String>,
        access: impl Fn(Option<&umbral::auth::Identity>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.writable.push((table.into(), Arc::new(access)));
        self
    }

    /// Scope mutations on a model to the caller's OWN rows (gaps4 #9).
    ///
    /// `owner_column` is the column that holds the owning user's primary key
    /// (e.g. `"author"` on a post, `"user"` on an order). With it set, an
    /// `update`/`delete` mutation on this model runs
    /// `WHERE <pk> = <id> AND <owner_column> = <caller's pk>`, so an
    /// authenticated caller can only mutate rows they own — even though the
    /// model is `mutable`. A caller trying to update someone else's row simply
    /// affects zero rows (the mutation returns `null` / `false`), which leaks
    /// nothing about whether that row exists.
    ///
    /// Without this, `mutable` is TABLE-level: any authorized caller may update
    /// or delete any row by guessing its id. Reach for this on any user- or
    /// tenant-owned record.
    ///
    /// ```rust,ignore
    /// GraphqlPlugin::new()
    ///     .expose("post").mutable("post")
    ///     .owned_by("post", "author")   // a user edits only their own posts
    ///     .authenticate(session_auth)
    /// ```
    ///
    /// Needs [`Self::authenticate`]: an owner scope with no identity denies
    /// every mutation (there is no "self" to match), which is the safe default.
    /// Complements Postgres RLS rather than replacing it — belt and suspenders.
    pub fn owned_by(mut self, table: impl Into<String>, owner_column: impl Into<String>) -> Self {
        self.owned_by.push((table.into(), owner_column.into()));
        self
    }

    /// Acknowledge that a `mutable` model is intentionally NOT row-scoped,
    /// silencing the `security.object_scope` boot check for it (IDOR design
    /// spec). A mutation with no `owned_by` scope lets any authorized caller
    /// update or delete ANY row by id — an IDOR hole — so the check warns
    /// unless you either scope it or mark it here.
    ///
    /// Use this when the rows are genuinely public, or when row security is
    /// enforced one layer down by a Postgres RLS policy (this crate can't read
    /// RLS policies across the crate boundary — [`Self::rls_backed`] is the
    /// sugar for that case).
    ///
    /// ```rust,ignore
    /// .expose("tag").mutable("tag").unscoped_ok("tags are shared, public vocabulary")
    /// ```
    pub fn unscoped_ok(mut self, table: impl Into<String>) -> Self {
        self.unscoped_ok.push(table.into());
        self
    }

    /// Sugar for [`Self::unscoped_ok`] declaring that row security for a
    /// `mutable` model is enforced by a Postgres RLS policy (IDOR design spec).
    /// Pair it with an actual `umbral-rls` policy on the table; the marker only
    /// silences the app-layer warning.
    ///
    /// ```rust,ignore
    /// .expose("invoice").mutable("invoice").rls_backed("invoice")
    /// ```
    pub fn rls_backed(self, table: impl Into<String>) -> Self {
        self.unscoped_ok(table)
    }

    /// Stream live changes to this model over WebSocket or SSE.
    ///
    /// ```graphql
    /// subscription { productChanged(id: "1") { name price } }
    /// subscription { productDeleted }
    /// ```
    ///
    /// Events come from the ORM's `post_save` / `post_delete` signals, so a row changed by
    /// ANY write path — a mutation, a REST call, an admin form, a background task — reaches
    /// subscribers. No write path can forget to publish, because publishing was never its job.
    ///
    /// The row a subscriber receives is **re-read through the ORM**, not lifted from the
    /// signal payload. The payload is a serde dump of the model and knows nothing about
    /// `private` / `secret` / `hide`; forwarding it would defeat the entire field policy
    /// merely because the data left over a socket instead of a response body.
    ///
    /// Gated by the same `expose_if` closure as reads — a subscription IS a read, just a long
    /// one. Note the gate is checked when the subscription is ESTABLISHED, not per event: a
    /// caller who is demoted mid-stream keeps receiving until they reconnect. If that matters,
    /// keep the streams short-lived.
    pub fn subscribable(mut self, table: impl Into<String>) -> Self {
        self.subscribable.push(table.into());
        self
    }

    /// Let approved callers read a `#[umbral(private)]` column.
    ///
    /// ```rust,ignore
    /// .expose("product")
    /// .allow_private_if("product", "cost", |id| id.is_some_and(|i| i.is_staff))
    /// ```
    ///
    /// Without this, a `private` column is absent from the schema entirely — which makes it
    /// indistinguishable from `#[umbral(secret)]`. This is the unlock that gives `private` its
    /// second tier.
    ///
    /// The field is emitted as **nullable**, whatever the database says: a caller without the
    /// unlock does not receive it, and "not there" has to be a legal value. It is one schema
    /// for everyone; who gets a value is decided per request.
    ///
    /// **Reads only.** The unlock governs who may SEE the column, not who may SET it —
    /// `private` is a read policy. The field stays in the mutation's *input* type for everyone
    /// who may write the model, so a caller can set `cost` and read back `null` for it. That is
    /// a write-only column, and GraphQL models it natively: an input field need not exist on
    /// the object type. Use `#[umbral(privileged)]` to stop a column being set from an
    /// untrusted body — a different question with a different answer.
    ///
    /// Needs [`Self::authenticate`], or every caller is anonymous and the unlock never opens.
    /// Cannot unlock a `secret` column; that tier has no unlock.
    pub fn allow_private_if(
        mut self,
        table: impl Into<String>,
        field: impl Into<String>,
        access: impl Fn(Option<&umbral::auth::Identity>) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.private_unlocks
            .push((table.into(), field.into(), Arc::new(access)));
        self
    }

    /// Omit columns from the schema.
    ///
    /// ```rust,ignore
    /// .expose("product")
    /// .hide("product", "cost")                 // wholesale cost is not the public's business
    /// .hide("product", ["cost", "supplier"])
    /// ```
    ///
    /// The column is absent from the schema — not present-but-null. A field that exists and
    /// always returns null still confirms the column to anyone reading introspection.
    ///
    /// Hiding a foreign-key column also removes the relation it forms, in BOTH directions.
    /// Otherwise hiding `product.category` would be decorative: the client could still ask
    /// for `product { category { id } }` and get the id you hid.
    ///
    /// This is a *presentation* choice, and it is per-plugin on purpose — `RestPlugin::hide`
    /// is a separate list, because REST and GraphQL are swappable and each owns its own
    /// surface. What is NOT per-plugin is data that must never ship at all: `password_hash`
    /// is denied in core (`umbral::orm::HARD_DENIED_FIELDS`) and no `expose` call here can
    /// bring it back.
    pub fn hide(mut self, table: impl Into<String>, fields: impl HideFields) -> Self {
        let table = table.into();
        for f in fields.into_fields() {
            self.hidden.push((table.clone(), f));
        }
        self
    }

    /// How to identify the caller — the same `Authentication` backends `RestPlugin` takes
    /// (session cookie, bearer token, a chain of both).
    ///
    /// Without this, EVERY request is anonymous, and `expose_if` can only ever deny — a
    /// gate that cannot be opened is not a gate, it is a wall with a lock painted on it.
    /// The endpoint still works; only the guarded models become unreachable.
    pub fn authenticate<A: umbral::auth::Authentication>(mut self, auth: A) -> Self {
        self.auth = Some(Arc::new(auth));
        self
    }

    /// Serve the GraphiQL IDE on `GET <path>`. Defaults to ON in `Dev`, OFF otherwise —
    /// an interactive schema explorer on a production endpoint is a gift to whoever is
    /// enumerating your API.
    pub fn graphiql(mut self, on: bool) -> Self {
        self.graphiql = Some(on);
        self
    }

    /// Cap the nesting depth of an accepted query (gaps4 #10). A deeply nested
    /// query over relations is the cheapest GraphQL DoS: one request fans out
    /// into thousands of resolver calls. Defaults to [`DEFAULT_MAX_DEPTH`].
    /// Raise it if a legitimate query is being rejected; you almost never want
    /// to remove the cap on a public endpoint.
    pub fn max_depth(mut self, depth: usize) -> Self {
        self.max_depth = Some(depth);
        self
    }

    /// Cap the total complexity (roughly, field count) of an accepted query
    /// (gaps4 #10). Complements [`Self::max_depth`]: a wide query with many
    /// aliased fields is as expensive as a deep one. Defaults to
    /// [`DEFAULT_MAX_COMPLEXITY`].
    pub fn max_complexity(mut self, complexity: usize) -> Self {
        self.max_complexity = Some(complexity);
        self
    }

    /// Declare a writable reverse-FK nested relation on `parent_table` under
    /// `field_name` targeting `child_table` (gaps8 #25).
    ///
    /// Both `parent_table` and `child_table` must be `.expose(...)` + `.mutable(...)`.
    /// When `child_table`'s FK to `parent_table` is `unique` (`OneToOneField`), the
    /// generated input field is a single object; otherwise it is a list of child
    /// input objects (use [`Self::nested_one`] to force single-object shape on a
    /// non-unique FK).
    ///
    /// Writes execute atomically on a single transaction via
    /// `umbral::orm::nested::write_nested_tree_gated` / `update_nested_tree_gated`.
    pub fn nested(
        mut self,
        parent_table: impl Into<String>,
        field_name: impl Into<String>,
        child_table: impl Into<String>,
    ) -> Self {
        self.nested_cfg
            .nested
            .entry(parent_table.into())
            .or_default()
            .push((field_name.into(), child_table.into()));
        self
    }

    /// Like [`Self::nested`], explicitly marking `(parent_table, field_name)` as
    /// a 1:1 single-object nested input rather than a list (gaps8 #25).
    pub fn nested_one(
        mut self,
        parent_table: impl Into<String>,
        field_name: impl Into<String>,
        child_table: impl Into<String>,
    ) -> Self {
        let p = parent_table.into();
        let f = field_name.into();
        let c = child_table.into();
        self.nested_cfg
            .nested_singles
            .insert((p.clone(), f.clone()));
        self.nested_cfg.nested.entry(p).or_default().push((f, c));
        self
    }

    /// Declare natural-key lookup columns for idempotent get-or-create on `table`
    /// when passed as a nested forward-FK `<fk>_input` object or as an M2M object
    /// item inside a GraphQL mutation (gaps8 #25).
    ///
    /// ```rust,ignore
    /// GraphqlPlugin::new()
    ///     .expose("category").mutable("category")
    ///     .lookup_by("category", &["name"])
    /// ```
    pub fn lookup_by(mut self, table: impl Into<String>, columns: &[&str]) -> Self {
        self.nested_cfg.lookups.insert(
            table.into(),
            columns.iter().map(|s| (*s).to_string()).collect(),
        );
        self
    }

    fn resolve_exposed(&self) -> Vec<Exposed> {
        let registry = umbral::migrate::registered_models();

        // A typo in `.hide(...)` is a SECURITY typo: `.hide("product", "costt")` silently
        // leaves `cost` in the schema, and the operator believes they hid it. Say so.
        for (table, field) in &self.hidden {
            let known = registry
                .iter()
                .find(|m| &m.table == table)
                .is_some_and(|m| m.fields.iter().any(|c| &c.name == field));
            if !known {
                tracing::error!(
                    table = %table, field = %field,
                    "umbral-graphql: .hide(\"{table}\", \"{field}\") names a column that does not \
                     exist on that model — NOTHING is being hidden. Check the column name."
                );
            }
        }

        let mut out = Vec::new();
        for (table, access) in &self.exposed {
            match registry.iter().find(|m| &m.table == table) {
                Some(meta) => out.push(Exposed {
                    meta: meta.clone(),
                    access: access.clone(),
                    writable: self
                        .writable
                        .iter()
                        .find(|(t, _)| t == table)
                        .map(|(_, f)| f.clone()),
                    subscribable: self.subscribable.iter().any(|t| t == table),
                    private_unlocks: self
                        .private_unlocks
                        .iter()
                        .filter(|(t, _, _)| t == table)
                        .map(|(_, f, func)| (f.clone(), func.clone()))
                        .collect(),
                    hidden: self
                        .hidden
                        .iter()
                        .filter(|(t, _)| t == table)
                        .map(|(_, f)| f.clone())
                        .collect(),
                    owner_field: self
                        .owned_by
                        .iter()
                        .find(|(t, _)| t == table)
                        .map(|(_, col)| col.clone()),
                }),
                None => {
                    // A typo here silently produces a schema missing the type you thought
                    // you exposed, and you find out from a client. Say so at boot.
                    tracing::error!(
                        table = %table,
                        "umbral-graphql: .expose(\"{table}\") names a table that is not a registered \
                         model — it will be MISSING from the schema. Check the table name (it is \
                         `Model::TABLE`, not the struct name)."
                    );
                }
            }
        }
        out
    }
}

impl Plugin for GraphqlPlugin {
    fn name(&self) -> &'static str {
        "graphql"
    }

    fn title(&self) -> String {
        "GraphQL".to_string()
    }

    /// `security.object_scope` — flag every `mutable` model left without an
    /// `owned_by` row scope and without an acknowledgement marker (the IDOR
    /// design spec, gaps5 #101). A GraphQL mutation with no row scope lets any
    /// authorized caller update/delete ANY row by id. Read-only exposed models
    /// are unaffected — a mutation is the write surface, so the check keys off
    /// `mutable`, not `expose`. Warns by default; errors under
    /// `strict_object_scope`.
    ///
    /// Snapshots the plugin's `writable` / `owned_by` / ack lists into the
    /// returned closure (the reason `SystemCheck.run` is an owned closure).
    fn system_checks(&self) -> Vec<umbral::check::SystemCheck> {
        let graphql_path = self.path.clone().unwrap_or_else(|| "/graphql".to_string());
        let owned: std::collections::HashSet<String> =
            self.owned_by.iter().map(|(t, _)| t.clone()).collect();
        let acked: std::collections::HashSet<String> = self.unscoped_ok.iter().cloned().collect();
        // A model can be `.mutable(...)` more than once; dedupe.
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let unscoped: Vec<String> = self
            .writable
            .iter()
            .map(|(t, _)| t.clone())
            .filter(|t| seen.insert(t.clone()))
            .filter(|t| !owned.contains(t) && !acked.contains(t))
            .collect();

        vec![umbral::check::SystemCheck {
            id: "security.object_scope",
            run: Box::new(move |ctx: &umbral::check::CheckContext<'_>| {
                let severity = if ctx.strict_object_scope {
                    umbral::check::Severity::Error
                } else {
                    umbral::check::Severity::Warning
                };
                unscoped
                    .iter()
                    .map(|table| umbral::check::SystemCheckFinding {
                        check_id: "security.object_scope",
                        severity,
                        location: umbral::check::CheckLocation::Route {
                            path: format!("{graphql_path} (mutation {table})"),
                        },
                        message: format!(
                            "GraphQL model `{table}` is `mutable` but has no row-level scope — any \
                             authorized caller can update or delete ANY row by id (IDOR)."
                        ),
                        hint: Some(format!(
                            "scope it: `.owned_by(\"{table}\", \"owner_column\")`. If row security \
                             lives in a Postgres RLS policy, `.rls_backed(\"{table}\")`; if the rows \
                             are intentionally public, `.unscoped_ok(\"{table}\")`."
                        )),
                    })
                    .collect()
            }),
        }]
    }

    /// Subscribe to the ORM's write signals for every subscribable model.
    ///
    /// In `on_ready`, not `routes()`: the model registry has to be populated first, and the
    /// signal subscription is a runtime side effect rather than part of building the router.
    fn on_ready(
        &self,
        _ctx: &umbral::plugin::AppContext,
    ) -> Result<(), umbral::plugin::PluginError> {
        for table in &self.subscribable {
            subscription::wire_signals(table);
        }
        Ok(())
    }

    fn routes(&self) -> Router {
        let path = self.path.clone().unwrap_or_else(|| "/graphql".to_string());
        let exposed = self.resolve_exposed();

        if exposed.is_empty() {
            tracing::warn!(
                "umbral-graphql: no models exposed — the schema is empty. Call \
                 `.expose(\"<table>\")` for each model the API should serve."
            );
        }

        // gaps4 #10: apply this plugin's query budget (or the conservative
        // defaults) so a public endpoint can't be DoS'd by an unbounded query.
        let max_depth = self.max_depth.or(Some(schema::DEFAULT_MAX_DEPTH));
        let max_complexity = self.max_complexity.or(Some(schema::DEFAULT_MAX_COMPLEXITY));
        let schema: Schema = match schema::build_with_config(
            &exposed,
            max_depth,
            max_complexity,
            &self.nested_cfg,
        ) {
            Ok(s) => s,
            Err(e) => {
                tracing::error!(error = %e, "umbral-graphql: failed to build the schema");
                return Router::new();
            }
        };

        // `get_opt`, not `get`: settings are not published when `routes()` runs during
        // `App::build`, and `get()` panics. Absent settings => not Dev => no IDE, which is
        // the safe direction to be wrong in.
        let dev = umbral::settings::get_opt()
            .is_some_and(|s| matches!(s.environment, umbral::Environment::Dev));
        let show_ide = self.graphiql.unwrap_or(dev);

        let post_schema = schema.clone();
        let post_exposed = Arc::new(exposed.clone());
        let post_path = path.clone();
        let ide_path = path.clone();
        // gaps4 #42: fall back to the app-wide default authentication when
        // this plugin has no `.authenticate(...)` of its own — one builder
        // line serves REST and GraphQL instead of the same chain pasted
        // into each. `App::build` publishes the default before routes()
        // runs.
        let auth = self
            .auth
            .clone()
            .or_else(umbral::auth::default_authentication);

        // A gated model with no way to authenticate is a permanent 403 the operator will
        // debug for an hour. Say it at boot instead.
        if auth.is_none() && exposed.iter().any(|e| e.access.is_some()) {
            tracing::warn!(
                "umbral-graphql: a model is exposed with `expose_if(...)` but no \
                 `.authenticate(...)` backend is configured — every request is anonymous, so \
                 those models will ALWAYS be denied. Pass the same Authentication you give \
                 RestPlugin (e.g. SessionAuthentication)."
            );
        }

        let post_auth = auth.clone();
        let mut router = Router::new().route(
            &path,
            axum::routing::post(
                move |headers: umbral::web::HeaderMap, req: GraphQLRequest| {
                    let schema = post_schema.clone();
                    let auth = post_auth.clone();
                    let exposed = post_exposed.clone();
                    async move {
                        let (identity, unlocks, loaders) =
                            resolve_request_ctx(&headers, &auth, &exposed).await;
                        let inner = req.into_inner().data(loaders).data(unlocks).data::<Option<
                            umbral::auth::Identity,
                        >>(
                            identity
                        );
                        GraphQLResponse::from(schema.execute(inner).await).into_response()
                    }
                },
            ),
        );

        // ---- subscriptions -------------------------------------------------
        // (csrf_content_type_guard is applied AFTER the WS/SSE routes below so
        // it covers SSE POSTs too — gaps7 #14 / GRAPHQL-1.)
        //
        // Two transports, because they are good at different things.
        //
        // WebSocket (`<path>/ws`) is what Apollo and Relay reach for by default, and it is
        // bidirectional — the client can start and stop individual subscriptions over one
        // connection.
        //
        // SSE (`<path>/sse`) is server→client only, which is all a subscription actually
        // needs. It is plain HTTP: it survives proxies that mangle upgrades, it reconnects on
        // its own, and it needs no protocol negotiation. For "push me updates" it is the
        // cheaper half, and most apps never need more.
        let ws_endpoint: Option<String> = exposed
            .iter()
            .any(|e| e.subscribable)
            .then(|| format!("{path}/ws"));

        if exposed.iter().any(|e| e.subscribable) {
            // gaps4 #12: both subscription transports carry the SAME per-request
            // context (identity + private unlocks + per-caller loaders) the POST
            // query path does, resolved from the connection/request headers.
            let ws_schema = schema.clone();
            let ws_auth = auth.clone();
            let ws_exposed = Arc::new(exposed.clone());
            router = router.route(
                &format!("{path}/ws"),
                axum::routing::get(
                    move |headers: umbral::web::HeaderMap,
                          protocol: GraphQLProtocol,
                          upgrade: axum::extract::ws::WebSocketUpgrade| {
                        let schema = ws_schema.clone();
                        let auth = ws_auth.clone();
                        let exposed = ws_exposed.clone();
                        async move {
                            // gaps7 #14 / GRAPHQL-1, gaps9 #42: validate WS
                            // `Origin` (scheme + host + effective port) and
                            // reject missing `Origin` under cookie auth.
                            if !ws_origin_allowed(&headers) {
                                return (
                                    axum::http::StatusCode::FORBIDDEN,
                                    "cross-origin WebSocket rejected",
                                )
                                    .into_response();
                            }
                            // Resolve identity from the UPGRADE request's headers
                            // (a WS upgrade is a GET — a session cookie / bearer
                            // rides along), then hand the context to the socket.
                            let (identity, unlocks, loaders) =
                                resolve_request_ctx(&headers, &auth, &exposed).await;
                            let mut data = async_graphql::Data::default();
                            data.insert(loaders);
                            data.insert(unlocks);
                            data.insert::<Option<umbral::auth::Identity>>(identity);
                            upgrade
                                .protocols(async_graphql::http::ALL_WEBSOCKET_PROTOCOLS)
                                .on_upgrade(move |stream| {
                                    GraphQLWebSocket::new(stream, schema, protocol)
                                        .with_data(data)
                                        .serve()
                                })
                                .into_response()
                        }
                    },
                ),
            );

            let sse_schema = schema.clone();
            let sse_auth = auth.clone();
            let sse_exposed = Arc::new(exposed.clone());
            router = router.route(
                &format!("{path}/sse"),
                axum::routing::post(
                    move |headers: umbral::web::HeaderMap, req: GraphQLRequest| {
                        let schema = sse_schema.clone();
                        let auth = sse_auth.clone();
                        let exposed = sse_exposed.clone();
                        async move {
                            let (identity, unlocks, loaders) =
                                resolve_request_ctx(&headers, &auth, &exposed).await;
                            let inner = req.into_inner().data(loaders).data(unlocks).data::<Option<
                                umbral::auth::Identity,
                            >>(
                                identity
                            );
                            let stream = schema.execute_stream(inner);
                            axum::response::Sse::new(stream.map(|res| {
                                axum::response::sse::Event::default()
                                    .json_data(res)
                                    .map_err(|e| e.to_string())
                            }))
                            .keep_alive(axum::response::sse::KeepAlive::default())
                        }
                    },
                ),
            );
        }

        // As a LAYER applied AFTER all GraphQL routes (POST query, WS, and SSE)
        // so extraction never runs before the content-type CSRF guard and SSE
        // POSTs are protected too (gaps7 #14 / GRAPHQL-1).
        router = router
            .route_layer(axum::middleware::from_fn(csrf_content_type_guard))
            .route_layer(axum::extract::DefaultBodyLimit::max(DEFAULT_MAX_BODY_BYTES));

        if show_ide {
            router = router.route(
                &ide_path,
                axum::routing::get(move || {
                    let p = post_path.clone();
                    let ws = ws_endpoint.clone();
                    async move {
                        let mut ide = GraphiQLSource::build().endpoint(&p);
                        // Without this, GraphiQL knows the query endpoint but not the
                        // socket, so a `subscription { ... }` typed into the IDE silently
                        // does nothing — the one place a developer will first try to use
                        // the feature is the one place it would not work.
                        if let Some(ws) = ws.as_deref() {
                            ide = ide.subscription_endpoint(ws);
                        }
                        Html(ide.finish()).into_response()
                    }
                }),
            );
        }

        router
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use axum::http::header::{COOKIE, HOST, ORIGIN};

    fn headers_with(pairs: &[(&axum::http::HeaderName, &str)]) -> umbral::web::HeaderMap {
        let mut h = umbral::web::HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn ws_origin_accepts_same_origin_and_effective_ports() {
        assert!(ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "https://example.com"),
            (&HOST, "example.com"),
        ])));
        assert!(ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "https://example.com:443"),
            (&HOST, "example.com"),
        ])));
        assert!(ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "http://localhost:3000"),
            (&HOST, "localhost:3000"),
        ])));
        assert!(ws_origin_allowed(&headers_with(&[(&HOST, "example.com")])));
    }

    #[test]
    fn ws_origin_rejects_mismatch_bad_scheme_and_cookied_missing_origin() {
        assert!(!ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "https://evil.example"),
            (&HOST, "example.com"),
        ])));
        assert!(!ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "http://example.com:8080"),
            (&HOST, "example.com"),
        ])));
        assert!(!ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "javascript://example.com"),
            (&HOST, "example.com"),
        ])));
        assert!(!ws_origin_allowed(&headers_with(&[
            (&ORIGIN, "https://example.com"),
            (&HOST, "example.com:8443"),
        ])));
        assert!(!ws_origin_allowed(&headers_with(&[
            (&COOKIE, "umbral_session=abc"),
            (&HOST, "example.com"),
        ])));
    }
}
