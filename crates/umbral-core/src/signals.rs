//! In-process signal registry.
//!
//! Provides the bare name-keyed pub/sub that the ORM write paths call
//! directly and that `umbral-signals` builds its typed per-model API on
//! top of. Moving the registry here — inside `umbral-core` — breaks the
//! dependency cycle: the signals plugin depends on the `umbral` facade
//! which depends on `umbral-core`, so `umbral-core` can call
//! `crate::signals::emit(...)` without pulling in the plugin crate.
//!
//! ## Surface
//!
//! - [`subscribe`] — register a sync handler by signal name.
//! - [`subscribe_async`] — register an async handler by signal name.
//! - [`emit`] — fire all handlers for a name; returns the handler count.
//! - [`clear_for_tests`] — reset the registry; only for use in tests.
//!
//! ## Signal name conventions
//!
//! ORM signals use `<event>:<table>` names so the set of built-in
//! signals is namespaced away from application-defined ones.
//!
//! Per-row (fired by `Manager::save` / `Manager::delete_instance`):
//!
//! - `pre_save:<table>` — fired before INSERT or UPDATE.
//! - `post_save:<table>` — fired after INSERT or UPDATE.
//! - `pre_delete:<table>` — fired before a single-row DELETE.
//! - `post_delete:<table>` — fired after a single-row DELETE.
//!
//! Bulk (fired once per statement by `bulk_create`, `update_values`,
//! `QuerySet::delete`):
//!
//! - `bulk_post_save:<table>` — payload `{ ids, created, actor }`.
//! - `bulk_post_delete:<table>` — payload `{ ids, actor }`.
//!
//! Many-to-many (fired by `M2M::add` / `remove` / `set` / `clear`):
//!
//! - `m2m_changed:<junction_table>` — payload
//!   `{ action, parent_id, added, removed, actor }`.
//!
//! Application-level signals keep their own name space (`post_user_signup`,
//! `before_email_send`, etc.). The ORM prefix ensures no collision.
//!
//! ## Actor envelope
//!
//! Every signal payload is enriched with an `"actor"` key whose value
//! comes from the nearest enclosing [`with_actor`] scope (or `Null` if
//! none). The merge happens in [`emit`] itself, so user-defined signals
//! pick up the actor too without per-call ceremony.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::{Map, Value};

/// Upper bound on how long a single async signal subscriber may run inline on
/// the ORM write path before [`emit`] cancels it and moves on (audit_2
/// observability #10). This is a safety ceiling against a hung subscriber
/// wedging every write for a model — NOT a per-subscriber SLA; well-behaved
/// subscribers finish in milliseconds. Deliberately generous so a legitimately
/// slow one (external search-index sync, a remote webhook) still completes.
const ASYNC_SUBSCRIBER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

// =============================================================================
// Actor task-local
//
// Every ORM signal payload carries an `"actor"` key whose value is the
// JSON the nearest enclosing `with_actor(...)` scope set. When no scope
// is active the value is `Null`. Storing the actor as `serde_json::Value`
// keeps `umbral-core` decoupled from any specific identity shape — auth
// plugins, API-key middleware, system-task wrappers all populate it with
// whatever JSON suits the consumer.
//
// The same task-local is the natural carrier for tracing context
// (`trace_id`, `span_id`) once gap #48 lands; both pieces of cross-cutting
// state share the same scoping rules.
// =============================================================================

tokio::task_local! {
    /// The actor (user / identity / system task) responsible for the
    /// async work currently executing. Set via [`with_actor`]; read via
    /// [`current_actor`]. Outside any scope, [`current_actor`] returns
    /// `Value::Null`.
    static ACTOR: Value;
}

/// Run `fut` with `actor` published as the current task-local actor.
///
/// Inside `fut` (and anything `fut` awaits), [`current_actor`] returns
/// `actor`. After `fut` completes — Ok or Err — the previous actor (or
/// `Null`) is restored. Nested calls shadow then restore the outer
/// scope's value.
///
/// Typical use lives in an auth middleware: it resolves the request's
/// session into a JSON identity, wraps the downstream handler in
/// `with_actor(identity, ...).await`, and every ORM write the handler
/// triggers carries that identity in its signal payload.
pub async fn with_actor<F, T>(actor: Value, fut: F) -> T
where
    F: std::future::Future<Output = T>,
{
    ACTOR.scope(actor, fut).await
}

/// Return the current actor, or `Value::Null` if no [`with_actor`] scope
/// is active on the calling task. Cheap (one task-local read + a clone).
pub fn current_actor() -> Value {
    ACTOR.try_with(|a| a.clone()).unwrap_or(Value::Null)
}

/// Merge the current actor into `payload` under the `"actor"` key. If
/// `payload` already carries an explicit `"actor"`, the caller's value
/// wins — useful for system tasks that want to identify themselves
/// independently of whatever scope they're running under. If `payload`
/// is not an object, it's wrapped as `{ "data": payload, "actor": ... }`.
fn with_payload_actor(mut payload: Value) -> Value {
    match payload.as_object_mut() {
        Some(map) => {
            map.entry("actor").or_insert_with(current_actor);
            payload
        }
        None => {
            let mut map = Map::new();
            map.insert("data".to_string(), payload);
            map.insert("actor".to_string(), current_actor());
            Value::Object(map)
        }
    }
}

// `Arc`, not `Box` (audit_2 core-app-config #8): so `emit` can CLONE the handler
// list under the registry lock, drop the guard, and invoke handlers WITHOUT the
// lock held — otherwise every signal-emitting ORM write serializes on the mutex
// for the duration of user handler code, and a handler that re-enters the signals
// API (subscribe / emit / has_subscribers) deadlocks on the non-reentrant Mutex.
pub(crate) type SyncHandler = std::sync::Arc<dyn Fn(&Value) + Send + Sync + 'static>;
pub(crate) type AsyncHandler = std::sync::Arc<
    dyn Fn(&Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
        + Send
        + Sync
        + 'static,
>;

/// A TRANSACTIONAL handler (gaps4 #92): runs INSIDE the emitting write's
/// transaction, borrowing `&mut Transaction` so it can write dependent rows on
/// the SAME tx, and returns a `Result` — an `Err` aborts the write (the caller
/// rolls the tx back), making "create A ⇒ B exists" atomic. The `for<'a>` HRTB
/// is what lets the returned future borrow the transaction for the call's
/// duration; register via [`subscribe_txn`], fire via [`emit_txn`].
pub(crate) type TxnHandler = std::sync::Arc<
    dyn for<'a> Fn(
            &'a Value,
            &'a mut crate::db::Transaction,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), crate::orm::write::WriteError>>
                    + Send
                    + 'a,
            >,
        > + Send
        + Sync,
>;

struct Registry {
    sync: HashMap<String, Vec<SyncHandler>>,
    r#async: HashMap<String, Vec<AsyncHandler>>,
    txn: HashMap<String, Vec<TxnHandler>>,
}

impl Registry {
    fn new() -> Self {
        Self {
            sync: HashMap::new(),
            r#async: HashMap::new(),
            txn: HashMap::new(),
        }
    }
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::new()))
}

/// Lock the registry, recovering from a poisoned mutex.
///
/// A sync signal handler that panics while we hold this lock would
/// otherwise poison it, and every later `.expect(...)` would then panic
/// — bricking *every* ORM write that emits a signal, permanently, for
/// the life of the process. The registry is just a handler map: a
/// panicking handler can't leave it half-mutated (it only ever reads the
/// map while dispatching), so recovering the guard via `into_inner` is
/// safe. Pairs with the `catch_unwind` around each sync handler in
/// [`emit`], which stops a bad handler from poisoning the lock at all.
fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Register a sync handler for `name`. Multiple handlers per name
/// stack in registration order.
pub fn subscribe<F>(name: &str, handler: F)
where
    F: Fn(&Value) + Send + Sync + 'static,
{
    let mut reg = lock_registry();
    reg.sync
        .entry(name.to_string())
        .or_default()
        .push(std::sync::Arc::new(handler));
}

/// Register an async handler for `name`. The emitter awaits each
/// handler's future in series before returning.
pub fn subscribe_async<F, Fut>(name: &str, handler: F)
where
    F: Fn(&Value) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let mut reg = lock_registry();
    let wrapped: AsyncHandler = std::sync::Arc::new(move |payload| {
        let fut = handler(payload);
        Box::pin(fut) as std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>
    });
    reg.r#async
        .entry(name.to_string())
        .or_default()
        .push(wrapped);
}

/// Register a TRANSACTIONAL handler for `name` (gaps4 #92) — the ORM's
/// synchronous, in-transaction post-write hook. Unlike [`subscribe`] /
/// [`subscribe_async`] (which run AFTER the write commits and cannot fail it),
/// a txn handler runs INSIDE the write's transaction, receives `&mut
/// Transaction` so it can write dependent rows on the same tx, and returns a
/// `Result` whose `Err` ROLLS THE WHOLE WRITE BACK. This is how a plugin makes
/// "when an `AuthUser` is created, a `Profile` exists" an atomic invariant
/// instead of a racy async fire-and-forget with swallowed errors.
///
/// Handlers stack per name in registration order and run in series; the first
/// `Err` short-circuits and aborts the write. Write the handler returning a
/// boxed future (the `for<'a>` borrow of the transaction can't be an ordinary
/// async closure):
///
/// ```ignore
/// subscribe_txn("post_save:auth_user", |payload, tx| Box::pin(async move {
///     let uid = payload["instance"]["id"].clone();
///     Profile::objects().on_tx(tx).create(Profile { user: uid, ..Default::default() }).await?;
///     Ok(())
/// }));
/// ```
pub fn subscribe_txn<F>(name: &str, handler: F)
where
    F: for<'a> Fn(
            &'a Value,
            &'a mut crate::db::Transaction,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<(), crate::orm::write::WriteError>>
                    + Send
                    + 'a,
            >,
        > + Send
        + Sync
        + 'static,
{
    let mut reg = lock_registry();
    reg.txn
        .entry(name.to_string())
        .or_default()
        .push(std::sync::Arc::new(handler));
}

/// Emit a named signal. Runs every sync handler then awaits every
/// async handler in series. Returns the total subscriber count that
/// received the event.
///
/// ## Locking discipline
///
/// The lock is held only to collect the async futures, then dropped
/// before any `.await`. Holding the lock across `.await` would block
/// other emitters/subscribes for the duration of every future.
pub async fn emit(name: &str, payload: Value) -> usize {
    // Merge the current actor task-local into the payload before
    // dispatch. Object payloads get `"actor"` slotted in (unless the
    // caller already supplied one); non-object payloads are wrapped as
    // `{ "data": <payload>, "actor": ... }`. With no enclosing
    // `with_actor(...)` scope the actor is `Value::Null` — the key is
    // always present, which keeps subscriber payload-shape stable.
    let payload = with_payload_actor(payload);
    // audit_2 core-app-config #8: CLONE the handler lists under the lock, then
    // drop the guard BEFORE running any handler. The handlers are `Arc`s, so the
    // clone is a few refcount bumps. This keeps the registry mutex unheld while
    // user handler code runs, so (a) signal-emitting ORM writes across the
    // process don't serialize on one mutex for the duration of every handler,
    // and (b) a handler that re-enters the signals API (subscribe / emit /
    // has_subscribers) can't deadlock on the non-reentrant Mutex.
    let (sync_handlers, async_handlers): (Vec<SyncHandler>, Vec<AsyncHandler>) = {
        let reg = lock_registry();
        (
            reg.sync.get(name).cloned().unwrap_or_default(),
            reg.r#async.get(name).cloned().unwrap_or_default(),
        )
    };
    let total = sync_handlers.len() + async_handlers.len();

    for h in &sync_handlers {
        // Isolate each handler: a panic here must not unwind through emit() into
        // the ORM write that fired the signal. Catch it, log it, carry on.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h(&payload)));
        if result.is_err() {
            tracing::error!(signal = %name, "sync signal handler panicked; skipping it");
        }
    }

    let futures: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>> =
        async_handlers.iter().map(|h| h(&payload)).collect();
    for fut in futures {
        // Mirror the sync path's catch_unwind isolation: a panicking async
        // subscriber must not unwind through emit() into the ORM write that
        // fired the signal. Wrap each future with AssertUnwindSafe (the
        // handler already opted in to `Send + Sync + 'static`) and use
        // FutureExt::catch_unwind; on Err log and continue to the next
        // subscriber, exactly as the sync branch does above.
        //
        // audit_2 observability #10: subscribers run inline on the ORM write
        // path (so an audit-log / cache-invalidation subscriber completes
        // before the write returns). A slow or HUNG subscriber would otherwise
        // stall every `Manager::save`/`delete` for that model indefinitely — a
        // latency amplifier / soft-DoS. Bound each subscriber with a timeout:
        // on expiry the future is dropped (cancelled), logged, and the emit
        // moves on, so one misbehaving subscriber can't wedge the write path.
        use futures_util::future::FutureExt as _;
        let guarded = std::panic::AssertUnwindSafe(fut).catch_unwind();
        match tokio::time::timeout(ASYNC_SUBSCRIBER_TIMEOUT, guarded).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => {
                tracing::error!(signal = %name, "async signal handler panicked; skipping it");
            }
            Err(_) => {
                tracing::error!(
                    signal = %name,
                    timeout_secs = ASYNC_SUBSCRIBER_TIMEOUT.as_secs(),
                    "async signal handler exceeded the timeout; cancelling it so it can't \
                     stall the ORM write path"
                );
            }
        }
    }
    total
}

/// Serialize a model instance into a signal-payload `Value` with its
/// [`Model::SIGNAL_SKIP_FIELDS`] removed (audit_2 core-app-config #10).
///
/// The `"instance"` payload fans out to every subscriber; a subscriber that
/// logs or persists it (the natural audit-log shape) would otherwise copy
/// password hashes, tokens, and PII into logs / secondary stores. Fields the
/// model marked `#[umbral(signal_skip)]` are stripped here, at the single choke
/// point every typed emitter routes through. Returns `None` (after logging) on
/// a serialization failure so the caller drops the signal.
///
/// `pub(crate)` — the `on_tx()` write terminals (`orm::queryset::tx`) buffer
/// their post-commit signal payloads through this same choke point so a
/// buffered `create()`/`delete()` gets the identical redaction the non-tx
/// path gets, rather than re-deriving it.
pub(crate) fn serialize_for_signal<M>(instance: &M, context: &'static str) -> Option<Value>
where
    M: crate::orm::Model + serde::Serialize,
{
    let mut v = match serde_json::to_value(instance) {
        Ok(v) => v,
        Err(e) => {
            tracing::error!(
                table = M::TABLE,
                error = %e,
                context,
                "umbral::signals: failed to serialize instance for a signal; dropped",
            );
            return None;
        }
    };
    if !M::SIGNAL_SKIP_FIELDS.is_empty() {
        if let Value::Object(map) = &mut v {
            for field in M::SIGNAL_SKIP_FIELDS {
                map.remove(*field);
            }
        }
    }
    Some(v)
}

/// Fire the ORM `pre_save` signal for model `M`.
///
/// Payload: `{ "instance": <M as JSON>, "created": bool, "actor": ... }`.
/// Signal name: `pre_save:<M::TABLE>`.
///
/// Called by `Manager::save` before INSERT (created=true) or UPDATE
/// (created=false). Per-row bulk paths fire [`emit_bulk_post_save`] instead.
/// Fire the TRANSACTIONAL handlers for `name`, in series, on the open
/// transaction `tx` (gaps4 #92). Runs BEFORE the write commits; the first
/// handler `Err` short-circuits and returns it, so the caller rolls the tx back
/// and the whole write is aborted atomically. The sync/async handlers
/// ([`subscribe`] / [`subscribe_async`]) are NOT run here — they still fire
/// post-commit via [`emit`]. Returns the count of handlers that ran.
///
/// A panicking txn handler is deliberately NOT caught: it unwinds through the
/// caller, dropping (and rolling back) the transaction — a loud abort rather
/// than a swallowed one.
pub async fn emit_txn(
    name: &str,
    payload: Value,
    tx: &mut crate::db::Transaction,
) -> Result<usize, crate::orm::write::WriteError> {
    let payload = with_payload_actor(payload);
    // Clone the handler list under the lock, then drop the guard before any
    // `.await` (same discipline as `emit`): a txn handler that re-enters the
    // signals API must not deadlock on the non-reentrant mutex.
    let handlers: Vec<TxnHandler> = {
        let reg = lock_registry();
        reg.txn.get(name).cloned().unwrap_or_default()
    };
    let count = handlers.len();
    for h in &handlers {
        h(&payload, tx).await?;
    }
    Ok(count)
}

pub async fn emit_pre_save<M>(instance: &M, created: bool)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(instance_json) = serialize_for_signal(instance, "pre_save") else {
        return;
    };
    emit_pre_save_by_table(M::TABLE, instance_json, created).await;
}

/// Fire the ORM `post_save` signal for model `M`.
///
/// Payload: `{ "instance": <M as JSON>, "created": bool, "actor": ... }`.
/// Signal name: `post_save:<M::TABLE>`.
///
/// Called by `Manager::save` after INSERT (created=true) or UPDATE
/// (created=false). Per-row bulk paths fire [`emit_bulk_post_save`] instead.
pub async fn emit_post_save<M>(instance: &M, created: bool)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(instance_json) = serialize_for_signal(instance, "post_save") else {
        return;
    };
    emit_post_save_by_table(M::TABLE, instance_json, created).await;
}

/// Fire the ORM `pre_delete` signal for model `M`.
///
/// Payload: `{ "instance": <M as JSON>, "actor": ... }`.
/// Signal name: `pre_delete:<M::TABLE>`.
///
/// Called by `Manager::delete_instance` before the single-row DELETE.
/// Bulk paths fire [`emit_bulk_post_delete`] instead.
pub async fn emit_pre_delete<M>(instance: &M)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(instance_json) = serialize_for_signal(instance, "pre_delete") else {
        return;
    };
    emit_pre_delete_by_table(M::TABLE, instance_json).await;
}

/// Fire the ORM `post_delete` signal for model `M`.
///
/// Payload: `{ "instance": <M as JSON>, "actor": ... }`.
/// Signal name: `post_delete:<M::TABLE>`.
///
/// Called by `Manager::delete_instance` after the single-row DELETE.
/// Bulk paths fire [`emit_bulk_post_delete`] instead.
pub async fn emit_post_delete<M>(instance: &M)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(instance_json) = serialize_for_signal(instance, "post_delete") else {
        return;
    };
    emit_post_delete_by_table(M::TABLE, instance_json).await;
}

/// Fire the ORM `post_delete` signal for a **soft-deleted** model `M`
/// (gaps8 #26). Emits the same `post_delete:<M::TABLE>` event with
/// `"soft_delete": true` in the payload so file-cleanup listeners keep
/// blobs intact until a real hard-delete / purge runs.
pub async fn emit_post_delete_soft<M>(instance: &M)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(instance_json) = serialize_for_signal(instance, "post_delete") else {
        return;
    };
    emit_post_delete_soft_by_table(M::TABLE, instance_json).await;
}

// =============================================================================
// gaps #77 — `DynQuerySet` write paths fire the same signals as the typed
// `Manager` / `QuerySet` paths. REST endpoints and admin form submits both
// go through `DynQuerySet::insert_json` / `update_json` / `delete`; without
// these emits, every write through those surfaces was invisible to audit
// log / cache-invalidation / search-index subscribers.
//
// The typed M-generic functions above now delegate to these
// `*_by_table` variants. Same signal name format (`pre_save:<table>`),
// same payload shape (`{ "instance": <row>, "created": bool }`), same
// subscribers — the typed and dynamic surfaces are observationally
// identical from a handler's perspective.
//
// PK shape: the `instance` JSON carries the row's PK in whatever shape
// the model declares (i64, String, UUID). Subscribers that index on PK
// should treat the value as `serde_json::Value` rather than assuming
// i64 — that keeps the contract forward-compatible with the planned
// `PrimaryKey` refactor that lifts the framework off i64 hardcoding.
// =============================================================================

/// Table-keyed `pre_save` emit. Called by [`emit_pre_save`] (typed
/// path) and by `DynQuerySet::insert_json` (dynamic path) directly
/// with the row's serialized JSON form.
pub async fn emit_pre_save_by_table(table: &str, instance: serde_json::Value, created: bool) {
    let payload = serde_json::json!({ "instance": instance, "created": created });
    emit(&format!("pre_save:{table}"), payload).await;
}

/// Table-keyed `post_save` emit. See [`emit_pre_save_by_table`].
pub async fn emit_post_save_by_table(table: &str, instance: serde_json::Value, created: bool) {
    let payload = serde_json::json!({ "instance": instance, "created": created });
    emit(&format!("post_save:{table}"), payload).await;
}

/// Table-keyed `pre_delete` emit. See [`emit_pre_save_by_table`].
pub async fn emit_pre_delete_by_table(table: &str, instance: serde_json::Value) {
    let payload = serde_json::json!({ "instance": instance });
    emit(&format!("pre_delete:{table}"), payload).await;
}

/// Table-keyed `post_delete` emit. See [`emit_pre_save_by_table`].
pub async fn emit_post_delete_by_table(table: &str, instance: serde_json::Value) {
    let payload = serde_json::json!({ "instance": instance });
    emit(&format!("post_delete:{table}"), payload).await;
}

/// Table-keyed `post_delete` emit for a soft-delete (`"soft_delete": true`).
pub async fn emit_post_delete_soft_by_table(table: &str, instance: serde_json::Value) {
    let payload = serde_json::json!({ "instance": instance, "soft_delete": true });
    emit(&format!("post_delete:{table}"), payload).await;
}

/// Table-keyed bulk-save emit for the dynamic-dispatch UPDATE path.
/// Signal name: `bulk_post_save:<table>`. Payload:
/// `{ "ids": [...], "created": bool }` — `created=false` for UPDATE
/// terminals (the only consumer today; `bulk_create_dyn` would pass
/// `created=true` if it ever lands).
pub async fn emit_bulk_post_save_by_table(table: &str, ids: Vec<Value>, created: bool) {
    let payload = serde_json::json!({ "ids": ids, "created": created });
    emit(&format!("bulk_post_save:{table}"), payload).await;
}

/// Table-keyed bulk-delete emit. Signal name:
/// `bulk_post_delete:<table>`. Payload: `{ "ids": [...] }`.
pub async fn emit_bulk_post_delete_by_table(table: &str, ids: Vec<Value>) {
    let payload = serde_json::json!({ "ids": ids });
    emit(&format!("bulk_post_delete:{table}"), payload).await;
}

// =============================================================================
// Bulk-write signals — gap #38 follow-up
//
// `Manager::bulk_create`, `QuerySet::update_values`, and
// `QuerySet::delete` operate on N rows in a single SQL statement. Per-row
// `post_save` / `post_delete` would O(N) the handler fan-out on a tight
// loop — the deliberate trade-off we made (option C in the design pass)
// is one bulk event per call with the affected PKs in the payload.
//
// Names:
//   - `bulk_post_save:<table>`   for INSERT (bulk_create)   and UPDATE
//     (update_values). `created: true` on insert; `false` on update.
//   - `bulk_post_delete:<table>` for DELETE (QuerySet::delete).
//
// Payload shape:
//   bulk_post_save:   `{ "ids": [...], "created": bool, "actor": ... }`
//   bulk_post_delete: `{ "ids": [...], "actor": ... }`
//
// Empty-id arrays still fire the event — the audit consumer learns "an
// UPDATE matched zero rows", which is a distinct signal from "no
// UPDATE happened". Subscribers that want to skip empty events filter
// in their handler.
// =============================================================================

/// Fire the ORM `bulk_post_save` signal for model `M`.
///
/// `created = true` for INSERT terminals (`bulk_create`);
/// `created = false` for UPDATE terminals (`update_values`,
/// `update_expr`). `ids` is the list of primary keys that the statement
/// affected — for inserts that's the autoincrement-assigned PKs, for
/// updates it's the rows the WHERE clause matched.
pub async fn emit_bulk_post_save<M>(ids: Vec<Value>, created: bool)
where
    M: crate::orm::Model,
{
    emit_bulk_post_save_by_table(M::TABLE, ids, created).await;
}

/// Fire the ORM `bulk_post_delete` signal for model `M`. `ids` is the
/// list of primary keys the DELETE removed.
pub async fn emit_bulk_post_delete<M>(ids: Vec<Value>)
where
    M: crate::orm::Model,
{
    emit_bulk_post_delete_by_table(M::TABLE, ids).await;
}

/// Fire the ORM `m2m_changed` signal for a junction-table mutation.
///
/// Signal name: `m2m_changed:<junction_table>`. Payload:
/// `{ "action": "add"|"remove"|"set"|"clear", "parent_id": <PK as JSON>,
///    "added": [...], "removed": [...], "actor": ... }`.
///
/// Conventions per action:
///
/// - `"add"`   — fired by [`crate::orm::m2m::M2M::add`]; `added` has one
///   child PK, `removed` is empty. Fires even when the row already
///   existed (the `ON CONFLICT DO NOTHING` made it a no-op) so audit
///   consumers see the user intent.
/// - `"remove"` — fired by [`crate::orm::m2m::M2M::remove`]; `removed`
///   has one child PK, `added` is empty.
/// - `"set"`    — fired by [`crate::orm::m2m::M2M::set`]; `added` lists
///   the supplied children, `removed` lists the prior children that were
///   cleared (best-effort: empty when the prior set isn't materialised).
/// - `"clear"`  — fired by [`crate::orm::m2m::M2M::clear`]; `removed`
///   lists the prior children (best-effort), `added` is empty.
pub async fn emit_m2m_changed(
    junction_table: &str,
    action: &str,
    parent_id: Value,
    added: Vec<Value>,
    removed: Vec<Value>,
) {
    let payload = serde_json::json!({
        "action": action,
        "parent_id": parent_id,
        "added": added,
        "removed": removed,
    });
    emit(&format!("m2m_changed:{junction_table}"), payload).await;
}

// =============================================================================
// gaps2 #92 — `pre_update` / `post_update` signals.
//
// `pre_save` / `post_save` fire on BOTH insert and update and carry only
// the NEW instance. A whole class of subscribers (audit-log diffs, change
// tracking, and umbral-storage's replace-cleanup) need the OLD row too — what
// the row looked like *before* this UPDATE. These two additive signals carry
// `{ "previous": <old row>, "instance": <new row>, "actor": ... }` and fire
// ONLY on UPDATE (never INSERT). `pre_save`/`post_save` are untouched.
//
// ## Subscriber-gated old-row read
//
// Snapshotting the old row costs an extra SELECT-by-PK on every UPDATE. The
// save path only pays it when a `pre_update:<table>` / `post_update:<table>`
// subscriber actually exists — [`has_subscribers`] is the gate. With nobody
// listening (the common case) the read is skipped entirely; the signal still
// "fires" to zero handlers at no cost. A best-effort TOCTOU window between
// the snapshot read and the UPDATE is accepted (documented in gaps2 #92).
// =============================================================================

/// Whether `name` has at least one registered handler (sync OR async).
///
/// Cheap (one lock + two `HashMap` lookups with a non-empty check). The
/// save path calls this to GATE the extra old-row read that
/// [`emit_pre_update`] / [`emit_post_update`] need: no `*_update`
/// subscriber → no read, zero overhead on the common UPDATE path.
pub fn has_subscribers(name: &str) -> bool {
    let reg = lock_registry();
    reg.sync.get(name).is_some_and(|h| !h.is_empty())
        || reg.r#async.get(name).is_some_and(|h| !h.is_empty())
}

/// Whether `name` has at least one TRANSACTIONAL handler ([`subscribe_txn`]).
/// The create path calls this to decide whether to wrap the INSERT in a
/// transaction — no txn subscriber → the fast, no-extra-tx path is unchanged
/// (gaps4 #92).
pub fn has_txn_subscribers(name: &str) -> bool {
    let reg = lock_registry();
    reg.txn.get(name).is_some_and(|h| !h.is_empty())
}

/// Fire the ORM `pre_update` signal for model `M`.
///
/// Payload: `{ "previous": <old row JSON>, "instance": <new row JSON>,
/// "actor": ... }`. Signal name: `pre_update:<M::TABLE>`. Fires ONLY on
/// UPDATE — never INSERT. `previous` is the row as it existed in the DB
/// immediately before this UPDATE; `instance` is the about-to-be-written
/// value.
pub async fn emit_pre_update<M>(previous: &M, instance: &M)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(prev_json) = serialize_for_signal(previous, "pre_update.previous") else {
        return;
    };
    let Some(inst_json) = serialize_for_signal(instance, "pre_update.instance") else {
        return;
    };
    emit_pre_update_by_table(M::TABLE, prev_json, inst_json).await;
}

/// Fire the ORM `post_update` signal for model `M`.
///
/// Payload: `{ "previous": <old row JSON>, "instance": <new row JSON>,
/// "actor": ... }`. Signal name: `post_update:<M::TABLE>`. Fires ONLY on
/// UPDATE — never INSERT. `previous` is the pre-UPDATE row; `instance` is
/// the row as it now exists after the UPDATE.
pub async fn emit_post_update<M>(previous: &M, instance: &M)
where
    M: crate::orm::Model + serde::Serialize,
{
    let Some(prev_json) = serialize_for_signal(previous, "post_update.previous") else {
        return;
    };
    let Some(inst_json) = serialize_for_signal(instance, "post_update.instance") else {
        return;
    };
    emit_post_update_by_table(M::TABLE, prev_json, inst_json).await;
}

/// Table-keyed `pre_update` emit. See [`emit_pre_update`].
pub async fn emit_pre_update_by_table(
    table: &str,
    previous: serde_json::Value,
    instance: serde_json::Value,
) {
    let payload = serde_json::json!({ "previous": previous, "instance": instance });
    emit(&format!("pre_update:{table}"), payload).await;
}

/// Table-keyed `post_update` emit. See [`emit_post_update`].
pub async fn emit_post_update_by_table(
    table: &str,
    previous: serde_json::Value,
    instance: serde_json::Value,
) {
    let payload = serde_json::json!({ "previous": previous, "instance": instance });
    emit(&format!("post_update:{table}"), payload).await;
}

/// Test-only helper: drop every registered handler.
///
/// The signals registry is process-wide; a `#[tokio::test]` that
/// registers handlers can interfere with sibling tests in the same
/// binary. Call `clear_for_tests()` at the top of each test to isolate
/// them.
#[doc(hidden)]
pub fn clear_for_tests() {
    let mut reg = lock_registry();
    reg.sync.clear();
    reg.r#async.clear();
    reg.txn.clear();
}
