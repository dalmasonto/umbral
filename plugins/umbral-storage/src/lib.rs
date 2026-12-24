//! umbral-storage — the unified storage plugin.
//!
//! Stage 2 of unifying umbral's storage: this crate MERGES the former
//! `umbral-static` (static-file serving) and `umbral-media` (user uploads)
//! plugins into ONE [`StoragePlugin`] built on the unified
//! [`umbral::storage::Storage`] trait. A single S3 backend ([`S3Storage`],
//! feature-gated) serves both the media (`"default"`) and static
//! (`"staticfiles"`) storage instances.
//!
//! ## Two sides, one plugin
//!
//! ```ignore
//! App::builder()
//!     .plugin(
//!         StoragePlugin::new()
//!             .static_files("/static", "./assets")   // the umbral-static side
//!             .media("/media", "./media")            // the umbral-media side
//!             .max_size(10 * 1024 * 1024)            // media upload cap
//!             .cleanup_on_delete::<Post>(),          // FileField cleanup
//!     )
//!     .build()?;
//! ```
//!
//! - **Static side.** [`StoragePlugin::static_files`] /
//!   [`StoragePlugin::embedded`] / [`StoragePlugin::max_age`] serve a
//!   filesystem or `include_dir!`-embedded tree with ETag / cache headers
//!   and a symlink-escape guard. The `collectstatic` command (with
//!   `--hashed` / `--clear` / `--storage s3`) collects assets through the
//!   `"staticfiles"` storage instance.
//! - **Media side.** [`StoragePlugin::media`] /
//!   [`StoragePlugin::media_with_storage`] serve user uploads, track them
//!   in the [`MediaFile`] model, enforce a streaming size cap, and run
//!   file-lifecycle cleanup on delete / replace. The media backend is
//!   registered as the ambient `"default"` storage.
//!
//! Either side is optional: a static-only or media-only `StoragePlugin`
//! works. `on_ready` registers `set_storage_named("default", media)` and
//! `set_storage_named("staticfiles", static)` for whichever sides are
//! configured.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http::header::{HeaderName, HeaderValue};
use include_dir::Dir;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;
use umbral::prelude::*;

/// An access-control callback for media serving (audit_2 plugin-storage-tasks
/// #3). Given the request headers and the requested media key (the path under
/// the mount), it returns `true` to allow the response or `false` to deny it
/// (403). It runs on EVERY `GET <mount>/<key>` before any bytes are served —
/// check a session cookie / bearer token and, if the file is private, its
/// per-user ownership. `None` (the default) serves every file to anyone, the
/// original backward-compatible behaviour.
///
/// The local filesystem backend ([`StoragePlugin::media`]) enforces this
/// on its `ServeDir`. A gated S3 / custom backend enforces it too, via a
/// proxy route that streams the bytes through the backend (gaps4 #58) —
/// though for a high-traffic public mount a private bucket + presigned
/// URLs avoids the proxy round-trip.
pub type MediaAccessFn = Arc<
    dyn Fn(
            &http::HeaderMap,
            &str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>
        + Send
        + Sync,
>;

/// One [`StoragePlugin::media_invalidate_on`] registration's type-erased map
/// function: a signal payload's `"instance"` JSON in, the tags it should
/// bust out.
type MediaInvalidatorFn = Arc<dyn Fn(&serde_json::Value) -> Vec<String> + Send + Sync>;

use umbral::storage::{ByteStream, DEFAULT, STATICFILES};

mod collect;
mod media;
mod media_gate;
mod prune;
#[cfg(feature = "s3")]
mod s3;
mod static_serve;

pub use media_gate::signed_media_url;
pub use prune::{PruneReport, prune_media};

/// The 403 a denied media request gets — one shape for the FS guard layer
/// and the non-FS proxy (gaps4 #58).
fn forbidden_media() -> axum::response::Response {
    use axum::response::IntoResponse;
    (
        axum::http::StatusCode::FORBIDDEN,
        "forbidden: you are not allowed to access this file",
    )
        .into_response()
}

/// Build the media-access cache key. Length-prefixes each component so the
/// `:` separators can't collide two distinct (file_key, caller) pairs onto
/// one string (gaps6 #13).
fn media_cache_key(file_key: &str, caller_id: &str) -> String {
    format!(
        "mediaacc:{}:{file_key}:{}:{caller_id}",
        file_key.len(),
        caller_id.len()
    )
}

pub use media::clear_processors_for_test;
pub use media::set_media_owner;
pub use media::{
    BoxError, FsStorage, MediaError, MediaFile, MediaSaveOutcome, MediaTracking, Processor,
    STATUS_FAILED, STATUS_PROCESSING, STATUS_READY,
};
#[doc(hidden)]
pub use media::{IMAGE_TYPES, sniff_content_type};

#[cfg(feature = "images")]
pub mod images;
#[cfg(feature = "images")]
pub use images::{Thumbnail, thumbnails, variant_key};
#[cfg(feature = "s3")]
pub use s3::{S3Storage, S3StorageBuilder};
// Re-export the core Storage trait through this crate for ergonomic
// `umbral_storage::Storage` use, matching the old crates' surface.
pub use umbral::storage::{Storage, StorageError, StoredFile};

// The derived `media_file` column-const module (`media_file::KEY`, …) is
// emitted by `#[derive(Model)]` at the crate root where the model is
// defined. Re-export it so consumers reach `umbral_storage::media_file::KEY`.
pub use media::media_file;

use collect::CollectStaticCommand;
use media::{
    CleanupSpec, SizeLimitedStorage, file_columns_of, save_deferred_through, save_stream_through,
    save_through,
};
use static_serve::StaticServe;

/// The default media upload-size cap (25 MiB), applied whenever a media
/// side is configured without an explicit [`StoragePlugin::max_size`].
///
/// A media side with NO cap lets any client stream an arbitrarily large
/// body to storage — an unauthenticated disk-exhaustion DoS (audit
/// `plugin-storage-tasks` #2) — so uncapped is opt-in via
/// [`StoragePlugin::max_size_unlimited`], never the default.
pub const DEFAULT_MAX_UPLOAD_SIZE: u64 = 25 * 1024 * 1024;

/// The unified storage plugin: a static-serving side, a media-upload side,
/// or both. Replaces the former `StaticPlugin` + `MediaPlugin`.
#[derive(Clone)]
pub struct StoragePlugin {
    /// The static-serving side, if configured.
    static_side: Option<StaticServe>,
    /// The media-upload side, if configured.
    media: Option<MediaSide>,
    /// Background upload processors, run in registration order after a file's
    /// bytes land in storage. Installed ambiently at `on_ready` (see
    /// [`media::set_processors`]) so EVERY save path can trigger them.
    processors: Vec<Processor>,
    /// Optional access-control gate for the media GET route (audit_2
    /// plugin-storage-tasks #3). `None` serves every file to anyone.
    media_access: Option<MediaAccessFn>,
    /// Set by [`StoragePlugin::media_access_identity`]: the gate resolves
    /// the caller through the ambient auth backend, so the boot check can
    /// warn when that backend was never installed (every caller would
    /// resolve to `None`).
    media_access_wants_identity: bool,
    /// gaps4 #56: when true, a valid HMAC-signed, time-bounded query
    /// (`?exp=…&sig=…`) grants access to a media file — the way to hand out
    /// a private FS-backed file for a bounded window without a session. Set
    /// via [`StoragePlugin::media_signed_urls`]; mint links with
    /// [`signed_media_url`].
    media_signed_urls: bool,
    /// gaps5 #101 (IDOR design spec): explicit acknowledgement that this media
    /// mount is intentionally PUBLIC — every uploaded file is world-readable to
    /// anyone with its URL (avatars, public assets). Set via
    /// [`StoragePlugin::media_public`]. Silences the `security.object_scope`
    /// boot check that otherwise flags a media route mounted with no access
    /// gate. Distinct from having a gate (`media_access*` / `media_signed_urls`)
    /// — this declares "no gate, on purpose."
    media_public: bool,
    /// [`StoragePlugin::media_invalidate_on`] registrations: source table →
    /// closure mapping a changed row's JSON to the tags a
    /// [`Self::media_access_cached`] decision depended on. Wired to
    /// `post_save`/`post_delete` signals in `on_ready` so cached access
    /// decisions bust when the source row changes.
    media_invalidators: Vec<(&'static str, MediaInvalidatorFn)>,
}

/// The media side's configuration: mount, on-disk dir, the backend, an
/// optional size cap, and the file-lifecycle cleanup registrations.
#[derive(Clone)]
struct MediaSide {
    mount: String,
    /// gaps4 #18: `Some` only for the LOCAL filesystem backend (`media()`),
    /// where a `ServeDir` serves `<dir>/<key>`. `None` for a custom / S3
    /// backend, which serves its own URLs — mounting a `ServeDir` over
    /// `PathBuf::from(mount)` there would expose whatever unrelated local
    /// directory happens to sit at that path.
    dir: Option<PathBuf>,
    storage: Arc<dyn Storage>,
    max_size: Option<u64>,
    /// gaps3 #51 — the accepted upload types. `None` = accept anything (the
    /// pre-existing behaviour); `Some(list)` enforces an allow-list on every
    /// save path, sniffing the bytes rather than trusting the declared type.
    accept: Option<Vec<String>>,
    cleanup: Vec<CleanupSpec>,
    /// gaps8 #26: when true (the default), `on_ready` automatically discovers
    /// every registered model with `FileField` / `ImageField` columns and
    /// subscribes post-delete / post-update blob cleanup for them. Opt out
    /// via [`StoragePlugin::without_auto_cleanup`].
    auto_cleanup: bool,
    /// Extra image/file variant suffixes (e.g. `"thumb"`, `"medium"`) to
    /// remove alongside each primary blob on delete / replace.
    cleanup_variants: Vec<String>,
}

/// The media backend with the upload type allow-list applied when one is
/// configured. The ambient decorator (installed in `on_ready`) covers the
/// admin/REST/form upload routes, but the plugin's own `save`/`save_stream`/
/// `save_deferred` methods hold `media.storage` directly — without this they
/// bypassed `accept`/`accept_images`, storing a disallowed type despite the
/// allow-list (only the size cap was enforced). Wrapping per call is a cheap
/// `Arc` clone and keeps the two paths' policy identical.
fn media_policy_storage(media: &MediaSide) -> Arc<dyn Storage> {
    match &media.accept {
        Some(accept) => Arc::new(media::TypeLimitedStorage::new(
            media.storage.clone(),
            accept.clone(),
        )),
        None => media.storage.clone(),
    }
}

impl Default for StoragePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl StoragePlugin {
    /// An empty plugin — add a static side ([`Self::static_files`] /
    /// [`Self::embedded`]) and/or a media side ([`Self::media`] /
    /// [`Self::media_with_storage`]).
    pub fn new() -> Self {
        Self {
            static_side: None,
            media: None,
            processors: Vec::new(),
            media_access: None,
            media_access_wants_identity: false,
            media_signed_urls: false,
            media_public: false,
            media_invalidators: Vec::new(),
        }
    }

    /// Gate the media GET route behind an access-control callback (audit_2
    /// plugin-storage-tasks #3). By default `ServeDir` serves **every** uploaded
    /// file to anyone who knows (or guesses / is handed) its URL — fine for
    /// public assets, an IDOR for private uploads. Set this and the callback
    /// runs on every `GET <mount>/<key>`: return `true` to serve, `false` for a
    /// 403. The closure receives the request headers (read a session cookie /
    /// bearer token) and the requested key (look up per-file ownership).
    ///
    /// Only the local filesystem backend ([`Self::media`]) enforces this —
    /// see [`MediaAccessFn`]. For an auth check that hands you the resolved
    /// caller instead of raw headers, use [`Self::media_access_identity`].
    ///
    /// ```ignore
    /// StoragePlugin::new()
    ///     .media("/media", "./media")
    ///     .media_access(|headers: HeaderMap, key: String| async move {
    ///         // e.g. resolve the session user and check they own `key`
    ///         is_authenticated(&headers).await
    ///     })
    /// ```
    pub fn media_access<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(http::HeaderMap, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = bool> + Send + 'static,
    {
        self.media_access = Some(Arc::new(move |headers: &http::HeaderMap, key: &str| {
            Box::pin(f(headers.clone(), key.to_string()))
        }));
        self
    }

    /// Gate the media GET route on the AUTHENTICATED CALLER — the ergonomic
    /// auth-aware form of [`Self::media_access`]. The closure receives the
    /// resolved `Option<Identity>` (or `None` for an anonymous request) and
    /// the requested key, so "only signed-in users" / "only the owner" is a
    /// one-liner instead of re-parsing the session cookie by hand on every
    /// byte request.
    ///
    /// Identity is resolved through the app-wide authentication backend
    /// installed with [`AppBuilder::authentication`](umbral::AppBuilder) —
    /// the same seam REST and GraphQL inherit (gaps4 #42). **That backend
    /// must be set**, or every caller resolves to `None`; the boot check
    /// warns when a media identity gate is configured without one.
    ///
    /// Like [`Self::media_access`], only the filesystem backend enforces it.
    ///
    /// ```ignore
    /// App::builder()
    ///     .authentication(SessionAuthentication::<AuthUser>::default())
    ///     .plugin(
    ///         StoragePlugin::new()
    ///             .media("/media", "./media")
    ///             // Signed-in users only:
    ///             .media_access_identity(|caller, _key| async move { caller.is_some() })
    ///             // …or owner-only, via your own file→owner lookup:
    ///             // .media_access_identity(|caller, key| async move {
    ///             //     let Some(id) = caller else { return false };
    ///             //     owns_media(&id, &key).await
    ///             // })
    ///     )
    /// ```
    pub fn media_access_identity<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Option<umbral::auth::Identity>, String) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = bool> + Send + 'static,
    {
        let f = Arc::new(f);
        self.media_access = Some(Arc::new(move |headers: &http::HeaderMap, key: &str| {
            let f = f.clone();
            let headers = headers.clone();
            let key = key.to_string();
            Box::pin(async move {
                // Resolve the caller through the ambient auth backend (gaps4
                // #42). No backend installed → anonymous; the closure decides
                // what that means.
                let identity = match umbral::auth::default_authentication() {
                    Some(auth) => auth.authenticate(&headers).await,
                    None => None,
                };
                f(identity, key).await
            })
        }));
        self.media_access_wants_identity = true;
        self
    }

    /// Serve media only to requests carrying a valid HMAC-signed,
    /// time-bounded query — the session-free way to deliver a private file
    /// for a bounded window (gaps4 #56). Mint a link with [`signed_media_url`]
    /// and hand it out; it works until it expires, then 403s.
    ///
    /// ```ignore
    /// StoragePlugin::new()
    ///     .media("/media", "./media")
    ///     .media_signed_urls();
    ///
    /// // In a handler, hand the user a link good for 5 minutes:
    /// let url = umbral_storage::signed_media_url("/media", &key, Duration::from_secs(300));
    /// ```
    ///
    /// The signature binds the key AND the expiry to the app's
    /// `secret_key`, so a link is valid for exactly one file until exactly
    /// one instant and cannot be edited to point elsewhere or extended.
    /// Composes with [`Self::media_access`] / [`Self::media_access_identity`]:
    /// a valid signature grants access outright, otherwise the closure
    /// decides — so you can serve signed links to anonymous share targets
    /// AND session users through one mount. Unlike the closure gates, this
    /// one ALSO works through the non-FS proxy route (gaps4 #58).
    pub fn media_signed_urls(mut self) -> Self {
        self.media_signed_urls = true;
        self
    }

    /// Declare that this media mount is intentionally PUBLIC (gaps5 #101, IDOR
    /// design spec) — every uploaded file is world-readable to anyone with its
    /// URL. This is the legitimate opt-out for public assets (avatars, cover
    /// images, downloadable brochures): it silences the `security.object_scope`
    /// boot check that otherwise flags a media route mounted with no access
    /// gate.
    ///
    /// It changes NO serving behaviour — an ungated FS mount was already public;
    /// this only records the decision so the warning distinguishes "public on
    /// purpose" from "forgot to gate private uploads." For private files, do NOT
    /// call this — gate them with [`Self::media_access_owner`] /
    /// [`Self::media_access_identity`] / [`Self::media_signed_urls`] instead.
    ///
    /// ```ignore
    /// StoragePlugin::new().media("/media", "./media").media_public()
    /// ```
    pub fn media_public(mut self) -> Self {
        self.media_public = true;
        self
    }

    /// Gate media on OWNERSHIP — serve a file only to the user whose PK
    /// string matches the file's recorded `owner` (gaps4 #57). The turnkey
    /// "owner only" preset over [`Self::media_access_identity`]: it resolves
    /// the caller through the app-wide auth backend (gaps4 #42), looks the
    /// [`MediaFile`] row up by key, and allows iff `owner == caller`.
    ///
    /// Anonymous callers, and files with no recorded owner, are denied
    /// (fail closed — a `media_file` row backfilled to `NULL` owner, or a
    /// file with no row at all, is not owned by anyone). Stamp owners at
    /// upload time with [`set_media_owner`]:
    ///
    /// ```ignore
    /// App::builder()
    ///     .authentication(SessionAuthentication::<AuthUser>::default())
    ///     .plugin(StoragePlugin::new().media("/media", "./media").media_access_owner());
    ///
    /// // …at your upload site:
    /// set_media_owner(&outcome.file.key, &identity.user_id).await?;
    /// ```
    pub fn media_access_owner(self) -> Self {
        self.media_access_identity(|caller, key| async move {
            let Some(id) = caller else { return false };
            match MediaFile::objects()
                .filter(media::media_file::KEY.eq(&key))
                .first()
                .await
            {
                Ok(Some(row)) => row.owner.as_deref() == Some(id.user_id.as_str()),
                // No row for this key, or a DB error → deny.
                _ => false,
            }
        })
    }

    /// Cache-first form of a `Decision`-returning access gate. The closure
    /// receives the resolved [`MediaCaller`] and the requested key and
    /// returns a [`Decision`]; the wrapper checks the ambient
    /// [`umbral::cache::TaggedCache`] BEFORE running the closure, so a
    /// repeated request for the same (caller, key) is served from cache
    /// without re-running any DB lookups the closure does.
    ///
    /// No ambient tagged cache installed (no `umbral-cache` plugin, or
    /// installed too late) → every request recomputes; the failure mode is
    /// "recompute," never "silently allow."
    ///
    /// ```ignore
    /// App::builder()
    ///     .plugin(CachePlugin::new(cache)) // installs the ambient TaggedCache
    ///     .plugin(
    ///         StoragePlugin::new().media("/media", "./media").media_access_cached(
    ///             |caller: MediaCaller, key: &str| async move {
    ///                 Decision::of(owns(&caller, key).await).depends_on(["media".into()])
    ///             },
    ///         ),
    ///     );
    /// ```
    pub fn media_access_cached<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(MediaCaller, &str) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Decision> + Send + 'static,
    {
        let f = Arc::new(f);
        self.media_access = Some(Arc::new(move |headers: &http::HeaderMap, key: &str| {
            let f = f.clone();
            let headers = headers.clone();
            let key = key.to_string();
            Box::pin(async move {
                let caller = MediaCaller::resolve(&headers).await;
                let caller_id = caller
                    .user_id()
                    .map(str::to_owned)
                    .unwrap_or_else(|| "anon".to_string());
                let cache_key = media_cache_key(&key, &caller_id);
                match umbral::cache::ambient_tagged_cache() {
                    Some(cache) => {
                        if let Some(hit) = cache.get_bool(&cache_key).await {
                            return hit; // cache hit → no closure work
                        }
                        // gaps6 #12: capture the bust epoch BEFORE the closure
                        // runs its DB work, so a revocation that lands while the
                        // decision is being computed is detected at store time
                        // and the stale allow is never cached.
                        let epoch = cache.bust_epoch().await;
                        let decision = f(caller, &key).await; // miss → run the closure
                        if decision.is_cacheable() {
                            cache
                                .set_tagged_bool_guarded(
                                    &cache_key,
                                    decision.is_allow(),
                                    Some(decision.ttl_or_default()),
                                    decision.tags(),
                                    epoch,
                                )
                                .await;
                        }
                        decision.is_allow()
                    }
                    // No cache configured → always compute. Failure mode is
                    // "recompute," never "allow."
                    None => f(caller, &key).await.is_allow(),
                }
            })
        }));
        self.media_access_wants_identity = true;
        self
    }

    /// Sugar over [`Self::media_access_cached`]: allow staff and superusers,
    /// deny everyone else.
    pub fn media_access_staff(self) -> Self {
        self.media_access_cached(|caller: MediaCaller, _key: &str| async move {
            Decision::of(caller.is_staff || caller.is_superuser)
        })
    }

    /// Sugar over [`Self::media_access_cached`]: allow a superuser or a
    /// caller whose `extras["roles"]` (see [`MediaCaller`]) contains any of
    /// `roles`; deny everyone else.
    pub fn media_access_roles<I, S>(self, roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let allow: Vec<String> = roles.into_iter().map(Into::into).collect();
        self.media_access_cached(move |caller: MediaCaller, _key: &str| {
            let allow = allow.clone();
            async move {
                let ok = caller.is_superuser || allow.iter().any(|r| caller.has_role(r));
                Decision::of(ok)
            }
        })
    }

    /// Keep a [`Self::media_access_cached`] decision fresh below its TTL:
    /// whenever a row of model `M` is created, updated, or deleted, `map_fn`
    /// computes the tags that row's change should invalidate, and umbral
    /// busts each one on the ambient [`umbral::cache::TaggedCache`]. Wired
    /// in `on_ready` to the ORM's `post_save:<M::TABLE>` /
    /// `post_delete:<M::TABLE>` signals.
    ///
    /// ```ignore
    /// StoragePlugin::new()
    ///     .media("/media", "./media")
    ///     .media_access_cached(|caller: MediaCaller, _key: &str| async move {
    ///         Decision::of(is_member(&caller).await).depends_on([format!("chan:{}", chan_id)])
    ///     })
    ///     .media_invalidate_on::<Membership>(|m| vec![format!("chan:{}", m.chan)])
    /// ```
    pub fn media_invalidate_on<M, F>(mut self, map_fn: F) -> Self
    where
        M: Model + serde::de::DeserializeOwned + 'static,
        F: Fn(&M) -> Vec<String> + Send + Sync + 'static,
    {
        let erased = Arc::new(move |payload: &serde_json::Value| -> Vec<String> {
            let Some(instance) = payload.get("instance") else {
                return Vec::new();
            };
            match serde_json::from_value::<M>(instance.clone()) {
                Ok(row) => map_fn(&row),
                // gaps7 #79 / STORAGE-4: surface decode drift loudly instead
                // of silently disabling media-access cache invalidation.
                Err(e) => {
                    tracing::warn!(
                        table = M::TABLE,
                        error = %e,
                        "umbral-storage: media_invalidate_on failed to decode row; \
                         no cache tags invalidated"
                    );
                    Vec::new()
                }
            }
        });
        self.media_invalidators.push((M::TABLE, erased));
        self
    }

    /// Test-only accessor for the configured [`MediaAccessFn`] gate, used by
    /// behavioral tests that exercise a gate directly without booting the
    /// full media GET route.
    #[doc(hidden)]
    pub fn resolve_access(&self) -> Option<MediaAccessFn> {
        self.media_access.clone()
    }

    /// Register a **background upload processor** — an async fn run over each
    /// saved [`MediaFile`] after its bytes land in storage (thumbnailing,
    /// transcoding, virus scan, …). Multiple are allowed; they run in
    /// registration order. While they run the row's `status` is
    /// `"processing"`; on all-ok it becomes `"ready"`, on any error
    /// `"failed"`.
    ///
    /// ```ignore
    /// StoragePlugin::new()
    ///     .media("/media", "./media")
    ///     .on_upload(|media: MediaFile| async move {
    ///         make_thumbnail(&media).await?;
    ///         Ok(())
    ///     })
    /// ```
    ///
    /// Processing runs via an in-process [`tokio::spawn`] (no `umbral-tasks`
    /// dependency). For crash-durable processing, have the processor enqueue
    /// an `umbral-tasks` job instead of doing the work inline. To notify the
    /// frontend when a file finishes, expose the model over realtime —
    /// `RealtimePlugin::new().expose::<MediaFile>(...)` — and the
    /// `post_save:media_file` a status change fires is pushed automatically;
    /// umbral-storage never imports realtime.
    pub fn on_upload<F, Fut, E>(mut self, f: F) -> Self
    where
        F: Fn(MediaFile) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<(), E>> + Send + 'static,
        E: Into<media::BoxError>,
    {
        let processor: Processor = Arc::new(move |media: MediaFile| {
            let fut = f(media);
            Box::pin(async move { fut.await.map_err(Into::into) })
                as std::pin::Pin<
                    Box<dyn std::future::Future<Output = Result<(), media::BoxError>> + Send>,
                >
        });
        self.processors.push(processor);
        self
    }

    // ── Static side ────────────────────────────────────────────────────

    /// Serve a *filesystem* directory at `mount` (the old
    /// `StaticPlugin::new`). Requests to `/<mount>/<rest>` look for
    /// `<dir>/<rest>` on disk, guarded against symlink escape.
    pub fn static_files(mut self, mount: impl Into<String>, dir: impl AsRef<Path>) -> Self {
        self.static_side = Some(StaticServe::fs(mount, dir));
        self
    }

    /// Serve a compile-time-embedded asset tree at `mount` (the old
    /// `StaticPlugin::embedded`). `dir` is a `&'static Dir<'static>` from
    /// [`include_dir::include_dir!`]. Path traversal is structurally
    /// impossible.
    pub fn embedded(mut self, mount: impl Into<String>, dir: &'static Dir<'static>) -> Self {
        self.static_side = Some(StaticServe::embedded(mount, dir));
        self
    }

    /// Set a `Cache-Control: public, max-age=<duration>` header on every
    /// static response. Forced to `0` in `Environment::Dev`. Only
    /// meaningful when a static side is configured.
    pub fn max_age(mut self, duration: Duration) -> Self {
        if let Some(side) = self.static_side.take() {
            self.static_side = Some(side.with_max_age(duration));
        } else {
            tracing::warn!(
                "umbral-storage: max_age() called before a static side was configured; \
                 add .static_files(..) or .embedded(..) first"
            );
        }
        self
    }

    /// On-disk static directory, when the static side is a filesystem
    /// source. `None` for embedded (or no static side).
    pub fn static_dir(&self) -> Option<&Path> {
        self.static_side.as_ref().and_then(StaticServe::dir)
    }

    /// The static mount path, if a static side is configured.
    pub fn static_mount(&self) -> Option<&str> {
        self.static_side.as_ref().map(|s| s.mount.as_str())
    }

    // ── Media side ─────────────────────────────────────────────────────

    /// Serve user uploads from `dir` under URL prefix `mount`, backed by an
    /// [`FsStorage`] (the old `MediaPlugin::new`).
    ///
    /// Uploads are capped at [`DEFAULT_MAX_UPLOAD_SIZE`] (25 MiB) by
    /// default; raise or lower it with [`Self::max_size`], or remove it
    /// (deliberately) with [`Self::max_size_unlimited`].
    pub fn media(mut self, mount: impl Into<String>, dir: impl AsRef<Path>) -> Self {
        let mount = mount.into();
        let dir = dir.as_ref().to_path_buf();
        let storage: Arc<dyn Storage> = Arc::new(FsStorage::new(mount.clone(), dir.clone()));
        self.media = Some(MediaSide {
            mount,
            dir: Some(dir),
            storage,
            max_size: Some(DEFAULT_MAX_UPLOAD_SIZE),
            accept: None,
            cleanup: Vec::new(),
            auto_cleanup: true,
            cleanup_variants: Vec::new(),
        });
        self
    }

    /// Serve uploads backed by a custom [`Storage`] mounted at `mount` (the
    /// old `MediaPlugin::with_storage`). No local `ServeDir` is mounted —
    /// `GET {mount}/*key` serves exclusively through the storage proxy
    /// (with access control / signed-URL gating when configured).
    pub fn media_with_storage(
        mut self,
        mount: impl Into<String>,
        storage: Arc<dyn Storage>,
    ) -> Self {
        let mount = mount.into();
        self.media = Some(MediaSide {
            // gaps4 #18: custom/S3 backend serves its own URLs — no local ServeDir.
            dir: None,
            mount,
            storage,
            max_size: Some(DEFAULT_MAX_UPLOAD_SIZE),
            accept: None,
            cleanup: Vec::new(),
            auto_cleanup: true,
            cleanup_variants: Vec::new(),
        });
        self
    }

    /// Back the media side with the unified [`S3Storage`] (feature `s3`).
    /// The same backend can serve static via the `"staticfiles"` instance.
    #[cfg(feature = "s3")]
    pub fn media_s3(mut self, mount: impl Into<String>, s3: S3Storage) -> Self {
        let mount = mount.into();
        self.media = Some(MediaSide {
            // gaps4 #18: custom/S3 backend serves its own URLs — no local ServeDir.
            dir: None,
            mount,
            storage: Arc::new(s3),
            max_size: Some(DEFAULT_MAX_UPLOAD_SIZE),
            accept: None,
            cleanup: Vec::new(),
            auto_cleanup: true,
            cleanup_variants: Vec::new(),
        });
        self
    }

    /// Configure an absolute public base for the default [`FsStorage`]
    /// media backend so resolved URLs are fully-qualified. Only meaningful
    /// for an `FsStorage`-backed media side built by [`Self::media`].
    pub fn public_base(mut self, base: impl Into<String>) -> Self {
        let base = base.into();
        if let Some(media) = self.media.as_mut() {
            // gaps4 #18: only meaningful for the FS backend (dir: Some). A
            // custom/S3 backend builds its own URLs; rebuilding an FsStorage
            // over the mount would be wrong.
            if let Some(dir) = media.dir.clone() {
                media.storage =
                    Arc::new(FsStorage::new(media.mount.clone(), dir).with_public_base(base));
            } else {
                tracing::warn!(
                    "umbral-storage: public_base() applies only to the filesystem media \
                     backend; ignoring it for the custom/S3 backend (which builds its own URLs)."
                );
            }
        } else {
            tracing::warn!(
                "umbral-storage: public_base() called before a media side was configured; \
                 add .media(..) first"
            );
        }
        self
    }

    /// Restrict uploads to an allow-list of MIME types (gaps3 #51).
    ///
    /// Orthogonal to the size cap ([`Self::max_size`]): the size cap stops a
    /// 20 MB file, but does **not** stop a 2 MB `.exe` renamed to `avatar.png`
    /// from landing in an `ImageField` — nothing did, before this.
    ///
    /// Enforcement sniffs the **bytes**, not the declared `Content-Type`. A
    /// client-declared type is trivially spoofed, so a policy that only reads the
    /// declaration stops nobody: the declaration must be on the list, the bytes'
    /// real signature must be on the list, and the two must agree.
    ///
    /// ```ignore
    /// StoragePlugin::default().media("/media", fs).accept(&["image/png", "application/pdf"])
    /// ```
    pub fn accept(mut self, types: &[&str]) -> Self {
        let list: Vec<String> = types.iter().map(|t| t.to_string()).collect();
        if let Some(m) = self.media.as_mut() {
            m.accept = Some(list);
        }
        self
    }

    /// [`Self::accept`] with the image set — PNG / JPEG / GIF / WEBP.
    ///
    /// **SVG is deliberately not included.** An SVG is a script-execution vector,
    /// not a picture; an image allow-list should not invite one in.
    pub fn accept_images(self) -> Self {
        self.accept(media::IMAGE_TYPES)
    }

    /// Enforce a hard upload-size cap on the media side (replacing the
    /// [`DEFAULT_MAX_UPLOAD_SIZE`] default). [`Self::save`] rejects bytes
    /// longer than this; the streaming path enforces it mid-stream.
    pub fn max_size(mut self, bytes: u64) -> Self {
        if let Some(media) = self.media.as_mut() {
            media.max_size = Some(bytes);
        } else {
            tracing::warn!(
                "umbral-storage: max_size() called before a media side was configured; \
                 add .media(..) first"
            );
        }
        self
    }

    /// Remove the upload-size cap entirely (the default is
    /// [`DEFAULT_MAX_UPLOAD_SIZE`]). Only reach for this when uploads come
    /// from trusted/authenticated callers or an upstream proxy enforces its
    /// own body limit: an uncapped media side lets any client stream an
    /// arbitrarily large body to storage (disk-exhaustion DoS).
    pub fn max_size_unlimited(mut self) -> Self {
        if let Some(media) = self.media.as_mut() {
            media.max_size = None;
        } else {
            tracing::warn!(
                "umbral-storage: max_size_unlimited() called before a media side was \
                 configured; add .media(..) first"
            );
        }
        self
    }

    /// The effective media upload-size cap: `Some(bytes)` (the
    /// [`DEFAULT_MAX_UPLOAD_SIZE`] default or a [`Self::max_size`]
    /// override), or `None` after [`Self::max_size_unlimited`]. `None`
    /// also when no media side is configured.
    pub fn media_max_size(&self) -> Option<u64> {
        self.media.as_ref().and_then(|m| m.max_size)
    }

    /// Opt model `M` into **file-lifecycle cleanup**, auto-detecting its
    /// file columns (`FileField` / `ImageField`). On per-row delete the
    /// blob behind every non-empty key is removed; on replace (file key
    /// A→B via `save`) the OLD blob is removed (gaps2 #92). Best-effort.
    pub fn cleanup_on_delete<M: Model>(mut self) -> Self {
        let columns = file_columns_of::<M>();
        let Some(media) = self.media.as_mut() else {
            tracing::warn!(
                "umbral-storage: cleanup_on_delete() called before a media side was configured; \
                 add .media(..) first"
            );
            return self;
        };
        if columns.is_empty() {
            tracing::warn!(
                table = M::TABLE,
                "umbral-storage: cleanup_on_delete found no FileField/ImageField columns on \
                 `{}`; nothing will be cleaned up. Name the columns explicitly with \
                 `cleanup_files` if you overrode the file widget.",
                M::TABLE
            );
        } else {
            media.cleanup.push(CleanupSpec {
                table: M::TABLE.to_string(),
                columns,
                variants: Vec::new(),
            });
        }
        self
    }

    /// Opt model `M` into file-lifecycle cleanup for the named file
    /// columns explicitly (when widget-based auto-detection can't see a
    /// file column).
    pub fn cleanup_files<M: Model>(mut self, fields: &[&str]) -> Self {
        let Some(media) = self.media.as_mut() else {
            tracing::warn!(
                "umbral-storage: cleanup_files() called before a media side was configured; \
                 add .media(..) first"
            );
            return self;
        };
        media.cleanup.push(CleanupSpec {
            table: M::TABLE.to_string(),
            columns: fields.iter().map(|s| s.to_string()).collect(),
            variants: Vec::new(),
        });
        self
    }

    /// Disable automatic cascade-delete discovery for registered models with
    /// `FileField` / `ImageField` columns (gaps8 #26). Models explicitly
    /// registered via [`Self::cleanup_on_delete`] / [`Self::cleanup_files`]
    /// are still cleaned up.
    pub fn without_auto_cleanup(mut self) -> Self {
        if let Some(media) = self.media.as_mut() {
            media.auto_cleanup = false;
        }
        self
    }

    /// Declare additional derived variant suffixes (e.g. `&["thumb", "card"]`)
    /// to delete alongside the primary blob whenever a file-bearing row is
    /// hard-deleted or its file column is replaced (gaps8 #26). Variants
    /// produced by `images::thumbnails(...)` are registered automatically.
    pub fn cleanup_variants(mut self, variants: &[&str]) -> Self {
        if let Some(media) = self.media.as_mut() {
            for v in variants {
                if !v.is_empty() && !media.cleanup_variants.iter().any(|x| x == v) {
                    media.cleanup_variants.push((*v).to_string());
                }
            }
        }
        self
    }

    /// The media mount path, if a media side is configured.
    pub fn media_mount(&self) -> Option<&str> {
        self.media.as_ref().map(|m| m.mount.as_str())
    }

    /// The media on-disk directory, if a media side is configured.
    pub fn media_dir(&self) -> Option<&Path> {
        self.media.as_ref().and_then(|m| m.dir.as_deref())
    }

    /// The media storage backend (before the `MediaTracking` decorator is
    /// applied in `on_ready`). Exposed so callers / tests can resolve a
    /// key's public URL the same way the registered backend will.
    pub fn storage(&self) -> &Arc<dyn Storage> {
        &self
            .media
            .as_ref()
            .expect("storage() requires a media side; add .media(..) / .media_with_storage(..)")
            .storage
    }

    /// Test-only: wrap `inner` in the internal `SizeLimitedStorage`
    /// decorator so the mid-stream cap can be exercised in isolation,
    /// exactly as `on_ready` wires it. Not public API.
    #[doc(hidden)]
    pub fn size_limited_for_test(inner: Arc<dyn Storage>, max_size: u64) -> Arc<dyn Storage> {
        Arc::new(SizeLimitedStorage::new(inner, max_size))
    }

    /// Test-only: wrap `inner` in the internal type-policy decorator, exactly as
    /// `on_ready` wires it (gaps3 #51). Not public API.
    #[doc(hidden)]
    pub fn type_limited_for_test(inner: Arc<dyn Storage>, accept: &[&str]) -> Arc<dyn Storage> {
        Arc::new(media::TypeLimitedStorage::new(
            inner,
            accept.iter().map(|t| t.to_string()).collect(),
        ))
    }

    /// Persist one upload through the media backend and record it in
    /// `media_file` (the old `MediaPlugin::save`).
    pub async fn save(
        &self,
        filename: &str,
        content_type: &str,
        bytes: &[u8],
    ) -> Result<MediaSaveOutcome, MediaError> {
        let media = self
            .media
            .as_ref()
            .expect("save() requires a media side; add .media(..) / .media_with_storage(..)");
        save_through(
            &media_policy_storage(media),
            media.max_size,
            filename,
            content_type,
            bytes,
        )
        .await
    }

    /// Streaming counterpart of [`save`](StoragePlugin::save): persist an
    /// upload from a byte-stream WITHOUT buffering, enforcing `max_size`
    /// MID-STREAM (the old `MediaPlugin::save_stream`).
    pub async fn save_stream(
        &self,
        filename: &str,
        content_type: &str,
        body: ByteStream,
    ) -> Result<MediaSaveOutcome, MediaError> {
        let media = self.media.as_ref().expect(
            "save_stream() requires a media side; add .media(..) / .media_with_storage(..)",
        );
        save_stream_through(
            &media_policy_storage(media),
            media.max_size,
            filename,
            content_type,
            body,
        )
        .await
    }

    /// **Deferred-upload** counterpart of [`save`](StoragePlugin::save) (Mode
    /// B): insert the `media_file` row with `status="processing"` and return
    /// IMMEDIATELY with the final, deterministic URL — the bytes are written
    /// to the backend in a background [`tokio::spawn`], so the URL 404s until
    /// that write (and the registered processors) finish. On success the row
    /// flips to `status="ready"`; on any failure (write or processor) it
    /// becomes `status="failed"`.
    ///
    /// The frontend shows a placeholder until the `post_save:media_file` a
    /// status change fires reaches it (forward it over realtime by exposing
    /// the model — no umbral-storage→realtime coupling) or until a poll of the
    /// row's `status` reads `"ready"`. Use [`save`](StoragePlugin::save)
    /// instead when the URL must resolve the instant you return; use this
    /// when the caller mustn't block on a slow backend write.
    pub async fn save_deferred(
        &self,
        filename: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<MediaSaveOutcome, MediaError> {
        let media = self.media.as_ref().expect(
            "save_deferred() requires a media side; add .media(..) / .media_with_storage(..)",
        );
        save_deferred_through(
            &media_policy_storage(media),
            media.max_size,
            filename,
            content_type,
            bytes,
        )
        .await
    }
}

impl Plugin for StoragePlugin {
    fn name(&self) -> &'static str {
        "storage"
    }

    /// `security.object_scope` — flag a media route mounted with NO access gate
    /// and NO explicit public opt-in (the IDOR design spec, gaps5 #101). An
    /// ungated media mount serves every object key as a direct, unauthenticated
    /// fetch: anyone who knows or guesses a key gets the file — the storage form
    /// of IDOR (invoices, IDs, tenant documents). A gate is any of
    /// `media_access` (`media_access_identity` / `media_access_owner`) or
    /// `media_signed_urls`; the public opt-out is [`Self::media_public`].
    ///
    /// This subsumes and upgrades the older gaps4 #17 `on_ready` warning: it
    /// now also counts signed URLs as a gate, distinguishes "public on purpose"
    /// via the marker, and escalates to a boot-blocking Error under
    /// `strict_object_scope`.
    fn system_checks(&self) -> Vec<umbral::check::SystemCheck> {
        // Snapshot the decision into the closure (the reason `SystemCheck.run`
        // is an owned closure).
        let gated = self.media_access.is_some() || self.media_signed_urls;
        let flag = self
            .media
            .as_ref()
            .filter(|_| !gated && !self.media_public)
            .map(|m| m.mount.clone());

        vec![umbral::check::SystemCheck {
            id: "security.object_scope",
            run: Box::new(move |ctx: &umbral::check::CheckContext<'_>| {
                let Some(mount) = flag.clone() else {
                    return Vec::new();
                };
                let severity = if ctx.strict_object_scope {
                    umbral::check::Severity::Error
                } else {
                    umbral::check::Severity::Warning
                };
                vec![umbral::check::SystemCheckFinding {
                    check_id: "security.object_scope",
                    severity,
                    location: umbral::check::CheckLocation::Route { path: mount.clone() },
                    message: format!(
                        "media mount `{mount}` is served with NO access gate — every uploaded file \
                         is a direct, unauthenticated fetch, so anyone who knows or guesses a key \
                         gets the file (the storage form of IDOR: invoices, IDs, tenant documents)."
                    ),
                    hint: Some(
                        "gate it — `StoragePlugin::media_access_owner()` (serve a file only to its \
                         recorded owner), `.media_access_identity(..)`, or `.media_signed_urls()`. \
                         If the mount is intentionally public (avatars, public assets), declare it \
                         with `.media_public()`."
                            .to_string(),
                    ),
                }]
            }),
        }]
    }

    fn models(&self) -> Vec<umbral::migrate::ModelMeta> {
        // The MediaFile tracking model exists only when a media side is
        // configured.
        if self.media.is_some() {
            vec![umbral::migrate::ModelMeta::for_::<MediaFile>()]
        } else {
            Vec::new()
        }
    }

    fn routes(&self) -> Router {
        let mut router = Router::new();

        // Static side.
        if let Some(side) = &self.static_side {
            router = router.merge(side.routes());
        }

        // Media side — `ServeDir` over the media dir, with a nosniff
        // header, nested so `/media/<key>` maps to `<dir>/<key>`. The
        // same symlink-escape guard the static side uses wraps the
        // `ServeDir` (defence in depth: uploads get sanitised UUID keys,
        // but a media dir writable by another process could contain a
        // symlink pointing outside the root — audit `plugin-storage-tasks`
        // #8).
        // gaps4 #18: only the LOCAL filesystem backend mounts a `ServeDir`. A
        // custom / S3 backend (`dir: None`) serves its own URLs; mounting a
        // `ServeDir` over `PathBuf::from(mount)` there would serve whatever
        // unrelated directory happens to exist at that path on the local disk.
        // Any gate configured? (custom closure OR signed URLs.) Drives both
        // whether the FS serve path gets a guard layer and whether the
        // non-FS proxy route is mounted at all.
        let gated = self.media_access.is_some() || self.media_signed_urls;

        if let Some(media) = self.media.as_ref() {
            let mount = media.mount.trim_end_matches('/').to_string();
            match &media.dir {
                // ── Local filesystem backend: ServeDir + optional guard layer.
                Some(dir) => {
                    if !dir.exists() {
                        tracing::warn!(
                            "umbral-storage: media directory `{}` does not exist; requests \
                             under `{}` will return 404",
                            dir.display(),
                            media.mount
                        );
                    }
                    let serve = tower::ServiceBuilder::new()
                        .map_response(|resp: http::Response<_>| resp.map(axum::body::Body::new))
                        .service(ServeDir::new(dir));
                    let guarded = static_serve::SymlinkGuardService::new(dir.clone(), serve);
                    let svc = tower::ServiceBuilder::new()
                        .layer(SetResponseHeaderLayer::if_not_present(
                            HeaderName::from_static("x-content-type-options"),
                            HeaderValue::from_static("nosniff"),
                        ))
                        .service(guarded);
                    // Media routes in their OWN sub-router so a guard layer
                    // (audit_2 plugin-storage-tasks #3) wraps ONLY media GETs,
                    // not the static side. Ungated is byte-identical to before.
                    let mut media_router = Router::new().nest_service(&mount, svc);
                    if gated {
                        let access = self.media_access.clone();
                        let signed = self.media_signed_urls;
                        let mount_prefix = mount.clone();
                        media_router = media_router.layer(axum::middleware::from_fn(
                            move |req: axum::extract::Request, next: axum::middleware::Next| {
                                let access = access.clone();
                                let mount_prefix = mount_prefix.clone();
                                async move {
                                    let Some(key) =
                                        media_gate::key_for_path(req.uri().path(), &mount_prefix)
                                    else {
                                        return forbidden_media();
                                    };
                                    let ok = media_gate::allows(
                                        signed,
                                        &access,
                                        req.uri().query(),
                                        req.headers(),
                                        &key,
                                    )
                                    .await;
                                    if ok {
                                        next.run(req).await
                                    } else {
                                        forbidden_media()
                                    }
                                }
                            },
                        ));
                    }
                    router = router.merge(media_router);
                }
                // ── Non-FS backend (S3 / custom): the framework serves its
                // own URLs and normally mounts nothing here. But when a gate
                // is configured, mount a proxy route that runs the gate and
                // streams the bytes THROUGH the backend (gaps4 #58) — so a
                // private custom backend can serve gated files, and signed
                // URLs (gaps4 #56) work everywhere. Ungated: nothing mounted,
                // exactly as before (public backend URLs).
                None if gated => {
                    let storage = media.storage.clone();
                    let access = self.media_access.clone();
                    let signed = self.media_signed_urls;
                    let mount_prefix = mount.clone();
                    let proxy = move |req: axum::extract::Request| {
                        let storage = storage.clone();
                        let access = access.clone();
                        let mount_prefix = mount_prefix.clone();
                        async move {
                            let Some(key) =
                                media_gate::key_for_path(req.uri().path(), &mount_prefix)
                            else {
                                return forbidden_media();
                            };
                            let ok = media_gate::allows(
                                signed,
                                &access,
                                req.uri().query(),
                                req.headers(),
                                &key,
                            )
                            .await;
                            if !ok {
                                return forbidden_media();
                            }
                            match storage.retrieve_stream(&key).await {
                                Ok(stream) => {
                                    let ct = mime_guess::from_path(&key)
                                        .first_or_octet_stream()
                                        .to_string();
                                    axum::http::Response::builder()
                                        .status(axum::http::StatusCode::OK)
                                        .header(axum::http::header::CONTENT_TYPE, ct)
                                        .header("x-content-type-options", "nosniff")
                                        .body(axum::body::Body::from_stream(stream))
                                        .unwrap_or_else(|_| {
                                            axum::http::StatusCode::INTERNAL_SERVER_ERROR
                                                .into_response()
                                        })
                                }
                                Err(umbral::storage::StorageError::NotFound) => {
                                    axum::http::StatusCode::NOT_FOUND.into_response()
                                }
                                Err(e) => {
                                    tracing::error!(key = %key, error = %e, "media proxy: retrieve failed");
                                    axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
                                }
                            }
                        }
                    };
                    router = router.route(&format!("{mount}/{{*key}}"), axum::routing::get(proxy));
                }
                None => {}
            }
        }

        router
    }

    fn static_root_dirs(&self) -> Vec<PathBuf> {
        self.static_side
            .as_ref()
            .map(StaticServe::static_root_dirs)
            .unwrap_or_default()
    }

    fn commands(&self) -> Vec<Box<dyn umbral::cli::PluginCommand>> {
        let mut commands: Vec<Box<dyn umbral::cli::PluginCommand>> = Vec::new();
        // `collectstatic` is contributed only when a static side exists.
        if self.static_side.is_some() {
            commands.push(Box::new(CollectStaticCommand));
        }
        // `prune-media` only when a media side does: there is no `media_file` table without one.
        if let Some(media) = &self.media {
            commands.push(Box::new(prune::PruneMediaCommand::new(
                media.storage.clone(),
                media.dir.clone(),
            )));
        }
        commands
    }

    fn on_ready(&self, _ctx: &AppContext) -> Result<(), umbral::plugin::PluginError> {
        // Install the background upload processors ambiently (like the
        // storage seam) so EVERY save path — `save`, `save_deferred`, and the
        // admin/form multipart upload through `MediaTracking` — can trigger
        // them, not just `StoragePlugin::save`.
        if !self.processors.is_empty() {
            media::set_processors(Arc::new(self.processors.clone()));
        }

        // gaps4 #17 → gaps5 #101: the "media served with NO access gate is
        // public" warning now lives in `Plugin::system_checks` as the
        // `security.object_scope` check (phase 4, before on_ready) — it counts
        // signed URLs as a gate, honours the `media_public()` opt-out, and can
        // escalate to a boot-blocking Error under `strict_object_scope`. Not
        // duplicated here.

        // gaps4 #58: on a non-FS backend WITH a gate, the framework now
        // mounts a proxy route that streams gated bytes through the backend
        // (the gate is enforced), so the old "this is a silent no-op"
        // warning no longer applies. Note it at debug for visibility — the
        // proxy re-reads bytes through the app rather than handing out a
        // backend URL, so for a high-traffic public CDN case a private
        // bucket + presigned URLs is still the leaner path.
        if let Some(media) = &self.media
            && (self.media_access.is_some() || self.media_signed_urls)
            && media.dir.is_none()
        {
            tracing::debug!(
                target: "umbral::storage",
                "umbral-storage: media gate on a non-FS backend — serving gated bytes \
                 through a proxy route (gaps4 #58). For a public high-traffic mount, a \
                 private bucket + presigned URLs (`S3StorageBuilder::presign`) avoids the \
                 proxy round-trip."
            );
        }

        // An identity gate needs the app-wide auth backend (gaps4 #42) to
        // resolve a caller from — without it every request is anonymous and
        // an owner/authenticated check can only ever deny.
        if self.media_access_wants_identity && umbral::auth::default_authentication().is_none() {
            tracing::warn!(
                target: "umbral::storage",
                "umbral-storage: `media_access_identity(...)` resolves the caller through \
                 the app-wide authentication backend, but none is installed — every \
                 request resolves to an anonymous `None`. Set one with \
                 `App::builder().authentication(...)` (the same backend REST/GraphQL use)."
            );
        }

        // Register the media backend as the ambient "default" instance,
        // wrapped in MediaTracking (so the admin/form upload path records a
        // media_file row) and, when a cap is set, SizeLimitedStorage.
        if let Some(media) = &self.media {
            let mut storage: Arc<dyn Storage> = match media.max_size {
                Some(max_size) => {
                    Arc::new(SizeLimitedStorage::new(media.storage.clone(), max_size))
                }
                None => media.storage.clone(),
            };
            // gaps3 #51: the type policy wraps the size cap, so an oversized
            // upload is refused on size before anything is buffered to sniff it.
            // A decorator (not a handler check) means the admin, forms, REST and
            // any hand-written upload route all inherit the policy — including
            // routes written after this line.
            if let Some(accept) = &media.accept {
                storage = Arc::new(media::TypeLimitedStorage::new(storage, accept.clone()));
            }
            umbral::storage::set_storage_named(DEFAULT, Arc::new(MediaTracking::new(storage)));

            // gaps8 #26: merge explicit `.cleanup_on_delete::<M>()` /
            // `.cleanup_files::<M>(...)` registrations with auto-discovered
            // registered models that carry `FileField` / `ImageField` columns
            // (unless `.without_auto_cleanup()` was set). Deduplicate per table
            // so explicit calls never double-subscribe a handler.
            let mut merged: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
                std::collections::BTreeMap::new();
            for spec in &media.cleanup {
                let entry = merged.entry(spec.table.clone()).or_default();
                for col in &spec.columns {
                    entry.insert(col.clone());
                }
            }
            if media.auto_cleanup
                && let Some(models) = umbral::migrate::registered_models_opt()
            {
                for meta in models {
                    let cols = media::file_columns_of_meta(&meta);
                    if !cols.is_empty() {
                        let entry = merged.entry(meta.table).or_default();
                        for col in cols {
                            entry.insert(col);
                        }
                    }
                }
            }
            for (table, cols) in merged {
                let columns: Vec<String> = cols.into_iter().collect();
                tracing::debug!(
                    table = %table,
                    columns = ?columns,
                    "umbral-storage: registering post-commit file-lifecycle cleanup"
                );
                media::register_cleanup(&CleanupSpec {
                    table,
                    columns,
                    variants: media.cleanup_variants.clone(),
                });
            }
        }

        // Register the static collection backend as the ambient
        // "staticfiles" instance. For a filesystem static side, point an
        // FsStorage at the configured `static_root` so collectstatic's
        // put("css/app.css", …) writes <static_root>/css/app.css and the
        // unified static handler can read it back. Skip for an embedded
        // side (nothing to collect) or when there's no static side.
        if let Some(side) = &self.static_side {
            if side.dir().is_some() {
                let static_root = umbral::settings::get_opt()
                    .map(|s| s.static_root.clone())
                    .unwrap_or_else(|| "staticfiles".to_string());
                let backend: Arc<dyn Storage> =
                    Arc::new(FsStorage::new(String::new(), &static_root));
                umbral::storage::set_storage_named(STATICFILES, backend);
            }
        }

        // media_invalidate_on: bust the tags a source row's change maps to
        // whenever that row is saved or deleted, keeping media_access_cached
        // decisions fresh below their TTL.
        for (table, map) in &self.media_invalidators {
            for event in ["post_save", "post_delete"] {
                let map = map.clone();
                umbral::signals::subscribe_async(
                    &format!("{event}:{table}"),
                    move |payload: &serde_json::Value| {
                        let tags = map(payload);
                        async move {
                            if let Some(cache) = umbral::cache::ambient_tagged_cache() {
                                for t in tags {
                                    cache.bust_tag(&t).await;
                                }
                            }
                        }
                    },
                );
            }
        }

        Ok(())
    }

    fn provides_storage(&self) -> bool {
        // A media side registers the ambient "default" backend that the
        // boot `field.storage_backend` check looks for.
        self.media.is_some()
    }
}

/// The caller a media-access gate reasons about, resolved from the app-wide
/// authentication backend rather than raw headers.
///
/// `roles` follows the `extras["roles"]` convention: a JSON array of
/// strings on `Identity::extras`. `umbral-auth`/`umbral-permissions` don't
/// populate it (umbral-storage doesn't depend on umbral-permissions); a
/// custom `Authentication` impl that wants role-based media gates sets it.
pub struct MediaCaller {
    user_id: Option<String>,
    pub is_superuser: bool,
    pub is_staff: bool,
    pub roles: Vec<String>,
}

impl MediaCaller {
    /// Resolve the caller for `headers` via `umbral::auth::default_authentication()`.
    /// No authentication backend installed, or none identifies the request,
    /// both resolve to the anonymous caller (`user_id() == None`).
    pub async fn resolve(headers: &http::HeaderMap) -> Self {
        let identity = match umbral::auth::default_authentication() {
            Some(auth) => auth.authenticate(headers).await,
            None => None,
        };
        match identity {
            Some(id) => {
                let roles = id
                    .extras
                    .get("roles")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                Self {
                    user_id: Some(id.user_id),
                    is_superuser: id.is_superuser,
                    is_staff: id.is_staff,
                    roles,
                }
            }
            None => Self {
                user_id: None,
                is_superuser: false,
                is_staff: false,
                roles: Vec::new(),
            },
        }
    }

    pub fn user_id(&self) -> Option<&str> {
        self.user_id.as_deref()
    }

    pub fn is_authenticated(&self) -> bool {
        self.user_id.is_some()
    }

    pub fn has_role(&self, role: &str) -> bool {
        self.roles.iter().any(|r| r == role)
    }
}

/// The default TTL a cacheable [`Decision`] gets when it doesn't call
/// [`Decision::ttl`] explicitly.
const MEDIA_ACCESS_DEFAULT_TTL: Duration = Duration::from_secs(60);

/// The result of a media-access closure (used by the caching wrapper added
/// in a later task): allow or deny, plus how that decision should be cached
/// — cache-tag dependencies, a TTL override, or opted out of caching
/// entirely with [`Self::no_cache`]. Cacheable by default.
pub struct Decision {
    allow: bool,
    tags: Vec<String>,
    ttl: Option<Duration>,
    cache: bool,
}

impl Decision {
    /// Allow, cacheable, no tag dependencies, default TTL.
    pub fn allow() -> Self {
        Self {
            allow: true,
            tags: Vec::new(),
            ttl: None,
            cache: true,
        }
    }

    /// Deny, cacheable, no tag dependencies, default TTL.
    pub fn deny() -> Self {
        Self {
            allow: false,
            tags: Vec::new(),
            ttl: None,
            cache: true,
        }
    }

    /// Allow or deny per `allow`, cacheable, no tag dependencies, default TTL.
    pub fn of(allow: bool) -> Self {
        Self {
            allow,
            tags: Vec::new(),
            ttl: None,
            cache: true,
        }
    }

    /// Bust this cached decision when any of `tags` is invalidated (e.g. via
    /// `TaggedCache::bust_tag`).
    pub fn depends_on(mut self, tags: impl IntoIterator<Item = String>) -> Self {
        self.tags.extend(tags);
        self
    }

    /// Override the default cache TTL ([`MEDIA_ACCESS_DEFAULT_TTL`]).
    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.ttl = Some(ttl);
        self
    }

    /// Opt this decision out of caching — the gate re-runs on every request.
    pub fn no_cache(mut self) -> Self {
        self.cache = false;
        self
    }

    pub fn is_allow(&self) -> bool {
        self.allow
    }

    pub fn is_cacheable(&self) -> bool {
        self.cache
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    pub(crate) fn ttl_or_default(&self) -> Duration {
        self.ttl.unwrap_or(MEDIA_ACCESS_DEFAULT_TTL)
    }
}

#[cfg(test)]
mod tests {
    use super::media_cache_key;

    #[test]
    fn media_cache_key_is_injective_across_colon_boundaries() {
        assert_ne!(media_cache_key("a", "b:c"), media_cache_key("a:b", "c"));
        // stable + distinct for ordinary inputs
        assert_eq!(
            media_cache_key("invoices/1.pdf", "42"),
            media_cache_key("invoices/1.pdf", "42")
        );
        assert_ne!(media_cache_key("f", "u1"), media_cache_key("f", "u2"));
    }
}
