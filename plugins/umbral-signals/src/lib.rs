//! umbral-signals: per-model lifecycle signals + generic
//! name-keyed pub/sub.
//!
//! ## Quick start — model signals
//!
//! Subscribe to lifecycle hooks for a specific model type using the
//! typed `on_model::<M>()` API:
//!
//! ```rust,ignore
//! use umbral_signals::on_model;
//! use my_app::models::Post;
//!
//! on_model::<Post>().post_save(|post, created| async move {
//!     if created {
//!         tracing::info!(id = post.id, "new post created");
//!     }
//! });
//! ```
//!
//! The ORM fires the signals automatically when you call
//! `Post::objects().save(instance).await` or
//! `Post::objects().delete_instance(&instance).await`.
//!
//! ## Signal lifecycle
//!
//! | Method | Fires | Triggered by |
//! |--------|-------|--------------|
//! | `pre_save`    | before INSERT or UPDATE   | `Manager::save` |
//! | `post_save`   | after INSERT or UPDATE    | `Manager::save` |
//! | `pre_update`  | before UPDATE only        | `Manager::save` |
//! | `post_update` | after UPDATE only         | `Manager::save` |
//! | `pre_delete`  | before per-row DELETE     | `Manager::delete_instance` only |
//! | `post_delete` | after per-row DELETE      | `Manager::delete_instance`, `QuerySet::delete()`, `DynQuerySet::delete()` |
//!
//! `pre_update` / `post_update` carry BOTH the old (`previous`) and new
//! (`instance`) row, and fire only on UPDATE. The ORM reads the old-row
//! snapshot only when an `*_update` subscriber exists, so they cost
//! nothing when nobody listens.
//!
//! **Bulk methods ALSO fire a bulk signal alongside the per-row ones.**
//! `Manager::bulk_create` and `QuerySet::update_values` fire ONLY
//! `bulk_post_save:<table>` (payload carries the affected `ids`), never
//! per-row `post_save`. `QuerySet::delete()` / `DynQuerySet::delete()`
//! fire BOTH: `bulk_post_delete:<table>` (`ids`) AND a per-row
//! `post_delete:<table>` for each deleted row — PK-only unless a
//! `post_delete:<table>` subscriber exists, in which case the payload
//! carries the full row (gaps6 #14) — with `#[umbral(signal_skip)]`
//! fields stripped, same as every other signal payload, on BOTH the
//! typed and dynamic (REST/admin) delete paths. M2M relation changes
//! emit `m2m_changed:<junction_table>`. See the doc callout in
//! `documentation/docs/v0.0.1/plugins/signals.mdx`.
//!
//! ## Signal name format
//!
//! Internally the typed API subscribes under `<event>:<table>` names:
//! `pre_save:post`, `post_save:auth_user`, etc. The generic
//! `subscribe` / `emit` functions operate on the same namespace, so
//! app-defined signals should NOT use the `<event>:<table>` format to
//! avoid accidental collisions with ORM signals.
//!
//! ## Generic pub/sub
//!
//! The lower-level `subscribe` / `subscribe_async` / `emit` functions
//! are still available for application-defined signals that aren't
//! tied to a model lifecycle:
//!
//! ```rust,ignore
//! use umbral_signals::{emit, subscribe_async};
//!
//! subscribe_async("order_placed", |payload| async move {
//!     // payload is serde_json::Value
//!     let order_id = payload["id"].as_i64().unwrap_or(0);
//!     // ...
//! });
//!
//! emit("order_placed", serde_json::json!({ "id": 42 })).await;
//! ```
//!
//! ## In-process only at v1
//!
//! Signals are strictly in-process. For work that must survive a
//! process crash, pair signals with `umbral-tasks`: the signal handler
//! enqueues a task; the worker runs it durably.
//!
//! ## Deferred past v1
//!
//! - Typed event enums with compile-time emitter/subscriber agreement.
//! - Cross-process broadcast (Redis / NATS adapter).
//! - Signal `disconnect` / per-call `disable` for testing.

use std::future::Future;
use std::marker::PhantomData;

use serde::Serialize;
use serde::de::DeserializeOwned;
use umbral::prelude::*;

// Re-export the bare registry from umbral-core so user code that
// imports from umbral-signals gets everything in one place.
pub use umbral::signals::{clear_for_tests, emit, subscribe, subscribe_async};

/// Entry point for typed per-model signals.
///
/// Returns a [`ModelSignals<M>`] builder on which you attach handlers
/// for `pre_save`, `post_save`, `pre_delete`, and `post_delete`.
///
/// ```rust,ignore
/// use umbral_signals::on_model;
/// use my_app::models::AuthUser;
///
/// on_model::<AuthUser>().post_save(|user, created| async move {
///     if created {
///         // Enqueue a welcome-email task.
///         umbral_tasks::enqueue(
///             "send_welcome_email",
///             &WelcomeEmailPayload { user_id: user.id },
///             umbral_tasks::EnqueueOptions::default(),
///         ).await.ok();
///     }
/// });
/// ```
pub fn on_model<M: Model>() -> ModelSignals<M> {
    ModelSignals { _m: PhantomData }
}

/// Typed handler builder for a single model type `M`.
///
/// Obtained via [`on_model::<M>()`]. Each method registers one handler
/// under the corresponding ORM signal name (`pre_save:<table>`, etc.).
/// The handler receives a deserialised `&M` (not a raw `serde_json::Value`),
/// so the caller never writes manual JSON field access.
///
/// All four methods take an async closure that returns a `Future<Output = ()>`
/// and is `Send + Sync + 'static`. Handlers are awaited in series by the
/// emitter (fire-and-collect semantics). Spawn a
/// `tokio::task::spawn` inside the handler for fire-and-forget work.
pub struct ModelSignals<M: Model> {
    _m: PhantomData<M>,
}

/// Decode the `"instance"` key of a signal payload into the model `M`.
///
/// Returns `None` (and logs a warning) when the JSON is present but
/// doesn't deserialize into `M` — previously this swallowed the error
/// with `.ok()` (gaps: BROKEN-5), so a payload/schema drift made typed
/// handlers silently stop firing with nothing in the logs to explain it.
/// A genuinely-absent instance (non-object) stays a quiet `None`.
fn decode_instance<M: DeserializeOwned>(payload: &serde_json::Value) -> Option<M> {
    decode_key::<M>(payload, "instance")
}

/// Decode the named key (`"instance"` or `"previous"`) of a signal
/// payload into the model `M`. Shared by [`decode_instance`] and the
/// `pre_update` / `post_update` helpers (gaps2 #92), which need to decode
/// BOTH the old (`"previous"`) and new (`"instance"`) rows.
fn decode_key<M: DeserializeOwned>(payload: &serde_json::Value, key: &str) -> Option<M> {
    let raw = &payload[key];
    if !raw.is_object() {
        return None;
    }
    match serde_json::from_value::<M>(raw.clone()) {
        Ok(inst) => Some(inst),
        Err(e) => {
            tracing::warn!(
                model = std::any::type_name::<M>(),
                key = %key,
                error = %e,
                "signal payload could not be decoded into model; typed handler skipped"
            );
            None
        }
    }
}

impl<M> ModelSignals<M>
where
    M: Model + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    /// Register a handler called **before** INSERT or UPDATE for this model.
    ///
    /// `handler(instance, created)` receives a reference to the
    /// instance that is about to be written and `created = true` if
    /// this is an INSERT or `false` if it is an UPDATE.
    ///
    /// Signal name: `pre_save:<M::TABLE>`.
    pub fn pre_save<F, Fut>(&self, handler: F)
    where
        F: Fn(&M, bool) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("pre_save:{}", M::TABLE);
        subscribe_async(&name, move |payload| {
            let instance: Option<M> = decode_instance::<M>(payload);
            let created = payload["created"].as_bool().unwrap_or(false);
            let fut = instance.map(|inst| handler(&inst, created));
            async move {
                if let Some(f) = fut {
                    f.await;
                }
            }
        });
    }

    /// Register a handler called **after** INSERT or UPDATE for this model.
    ///
    /// `handler(instance, created)` receives a reference to the
    /// row as it now exists in the database and `created = true` if the
    /// write was an INSERT or `false` if it was an UPDATE.
    ///
    /// Signal name: `post_save:<M::TABLE>`.
    pub fn post_save<F, Fut>(&self, handler: F)
    where
        F: Fn(&M, bool) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("post_save:{}", M::TABLE);
        subscribe_async(&name, move |payload| {
            let instance: Option<M> = decode_instance::<M>(payload);
            let created = payload["created"].as_bool().unwrap_or(false);
            let fut = instance.map(|inst| handler(&inst, created));
            async move {
                if let Some(f) = fut {
                    f.await;
                }
            }
        });
    }

    /// Register a **transactional** after-create hook for this model (gaps4
    /// #92) — the typed form of [`umbral::signals::subscribe_txn`]. Unlike
    /// [`post_save`](Self::post_save) (async, post-commit, can't fail the
    /// write), this runs INSIDE the creating transaction: it receives the
    /// created instance (owned) plus `&mut Transaction`, so it can write a
    /// dependent row on the same tx, and returning `Err` ROLLS THE CREATE BACK.
    /// This makes "when an `M` is created, a related row exists" an atomic
    /// invariant instead of a racy async fire-and-forget.
    ///
    /// Write the handler returning a boxed future (the borrow of the
    /// transaction can't be an ordinary async closure):
    ///
    /// ```ignore
    /// on_model::<AuthUser>().post_create_txn(|user, tx| Box::pin(async move {
    ///     Profile::objects().on_tx(tx).create(Profile { user_id: user.id, ..Default::default() }).await?;
    ///     Ok(())
    /// }));
    /// ```
    ///
    /// Signal name: `post_save:<M::TABLE>` (the transactional handler set).
    pub fn post_create_txn<F>(&self, handler: F)
    where
        F: for<'a> Fn(
                M,
                &'a mut umbral::db::Transaction,
            ) -> std::pin::Pin<
                Box<
                    dyn std::future::Future<Output = Result<(), umbral::orm::WriteError>>
                        + Send
                        + 'a,
                >,
            > + Send
            + Sync
            + 'static,
    {
        let name = format!("post_save:{}", M::TABLE);
        let handler = std::sync::Arc::new(handler);
        umbral::signals::subscribe_txn(&name, move |payload, tx| {
            let handler = handler.clone();
            let decoded = decode_instance::<M>(payload);
            Box::pin(async move {
                match decoded {
                    Some(instance) => handler(instance, tx).await,
                    None => Err(umbral::orm::WriteError::Sqlx(
                        umbral::sqlx::Error::Protocol(format!(
                            "post_create_txn:{}: could not decode instance from the signal payload",
                            M::TABLE
                        )),
                    )),
                }
            })
        });
    }

    /// Register a handler called **before** an UPDATE for this model
    /// (gaps2 #92). Fires ONLY on UPDATE — never INSERT.
    ///
    /// `handler(previous, instance)` receives the row as it existed in
    /// the DB immediately before the UPDATE (`previous`) and the value
    /// about to be written (`instance`). Use it for audit diffs / change
    /// tracking that need the old value.
    ///
    /// **Note:** the old-row snapshot the ORM reads to feed `previous` is
    /// only taken when a `pre_update` / `post_update` subscriber exists,
    /// so registering this handler turns that read on. Fires only for
    /// `Manager::save` (the typed per-row UPDATE path).
    ///
    /// Signal name: `pre_update:<M::TABLE>`.
    pub fn pre_update<F, Fut>(&self, handler: F)
    where
        F: Fn(M, M) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("pre_update:{}", M::TABLE);
        subscribe_async(&name, move |payload| {
            let previous: Option<M> = decode_key::<M>(payload, "previous");
            let instance: Option<M> = decode_key::<M>(payload, "instance");
            let fut = match (previous, instance) {
                (Some(p), Some(i)) => Some(handler(p, i)),
                _ => None,
            };
            async move {
                if let Some(f) = fut {
                    f.await;
                }
            }
        });
    }

    /// Register a handler called **after** an UPDATE for this model
    /// (gaps2 #92). Fires ONLY on UPDATE — never INSERT.
    ///
    /// `handler(previous, instance)` receives the pre-UPDATE row
    /// (`previous`) and the row as it now exists after the UPDATE
    /// (`instance`). umbral-storage's replace-cleanup subscribes here to
    /// delete the OLD blob when a file field is changed to a new key.
    ///
    /// Signal name: `post_update:<M::TABLE>`.
    pub fn post_update<F, Fut>(&self, handler: F)
    where
        F: Fn(M, M) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("post_update:{}", M::TABLE);
        subscribe_async(&name, move |payload| {
            let previous: Option<M> = decode_key::<M>(payload, "previous");
            let instance: Option<M> = decode_key::<M>(payload, "instance");
            let fut = match (previous, instance) {
                (Some(p), Some(i)) => Some(handler(p, i)),
                _ => None,
            };
            async move {
                if let Some(f) = fut {
                    f.await;
                }
            }
        });
    }

    /// Register a handler called **before** a per-row DELETE for this model.
    ///
    /// `handler(instance)` receives a reference to the instance that is
    /// about to be deleted.
    ///
    /// **Note:** only fires for `Manager::delete_instance`. Bulk
    /// `QuerySet::delete()` calls do NOT fire this signal.
    ///
    /// Signal name: `pre_delete:<M::TABLE>`.
    pub fn pre_delete<F, Fut>(&self, handler: F)
    where
        F: Fn(&M) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("pre_delete:{}", M::TABLE);
        subscribe_async(&name, move |payload| {
            let instance: Option<M> = decode_instance::<M>(payload);
            let fut = instance.map(|inst| handler(&inst));
            async move {
                if let Some(f) = fut {
                    f.await;
                }
            }
        });
    }

    /// Register a handler called **after** a per-row DELETE for this model.
    ///
    /// `handler(instance)` receives a reference to the deleted row.
    ///
    /// Fires for BOTH `Manager::delete_instance` (the instance supplied by
    /// the caller) and `QuerySet::delete()` / `DynQuerySet::delete()`
    /// (each row is fired per-row, deserialized from the DB's `RETURNING`
    /// data — gaps6 #14). All three carry the FULL row minus any
    /// `#[umbral(signal_skip)]` field, so `M` must deserialize from every
    /// non-skipped column, not just the primary key — a required (non-
    /// `Option`, no `#[serde(default)]`) field marked `signal_skip` will
    /// never decode here, same as it already doesn't on `post_save`.
    ///
    /// Signal name: `post_delete:<M::TABLE>`.
    pub fn post_delete<F, Fut>(&self, handler: F)
    where
        F: Fn(&M) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("post_delete:{}", M::TABLE);
        subscribe_async(&name, move |payload| {
            let instance: Option<M> = decode_instance::<M>(payload);
            let fut = instance.map(|inst| handler(&inst));
            async move {
                if let Some(f) = fut {
                    f.await;
                }
            }
        });
    }
}

/// The plugin marker. Carries no models, no routes, no system checks.
///
/// Register it so other plugins can declare `"signals"` as a dependency
/// and be confident the registry is initialised before their `on_ready`
/// fires.
///
/// ```rust,ignore
/// App::builder()
///     .plugin(SignalsPlugin)
///     .plugin(AuthPlugin::default())
///     .build()?;
/// ```
#[derive(Debug, Default)]
pub struct SignalsPlugin;

impl Plugin for SignalsPlugin {
    fn name(&self) -> &'static str {
        "signals"
    }
}
