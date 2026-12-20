//! The `has_perm` / `user_perms` query layer.
//!
//! ## Design: free functions, not a trait method
//!
//! `has_perm` takes `user_id: &str` rather than a `&impl UserModel` receiver
//! so this crate does not depend on `umbral-auth`. If `has_perm` lived on the
//! `UserModel` trait in `umbral-auth`, we'd need `umbral-auth` → `umbral-permissions`
//! (to call the perm query) AND `umbral-permissions` → `umbral-auth` (to read
//! `UserModel`). That is a circular crate dependency Cargo refuses to compile.
//!
//! The free-function shape is also simpler at the call site:
//!
//! ```ignore
//! use umbral_permissions::has_perm;
//!
//! // In a handler, after extracting the logged-in user:
//! if !has_perm(&user.id().to_string(), "blog.publish_post").await? {
//!     return Err(StatusCode::FORBIDDEN);
//! }
//! ```
//!
//! ## Superuser bypass
//!
//! `has_perm` does NOT read `is_superuser` from the DB — this module knows
//! nothing about the user table schema. The caller is responsible for the
//! superuser bypass. The typical shape:
//!
//! ```ignore
//! if user.is_superuser() || has_perm(&user.id().to_string(), "blog.publish_post").await? {
//!     // allowed
//! }
//! ```
//!
//! `has_perm_for_superuser` is provided as a convenience that accepts an
//! `is_superuser: bool` flag and short-circuits immediately.

use std::collections::HashSet;

use crate::models::{
    Group, ObjectPermission, UserGroup, UserPermission, object_permission, user_group,
    user_permission,
};

/// Safety ceiling on the number of direct permission / group rows `user_perms`
/// loads for a single user (audit_2 P6). Far above any real RBAC assignment;
/// exists only so a pathological/misconfigured row count can't load unbounded
/// memory on every listing.
const PERM_FETCH_LIMIT: u64 = 10_000;
// Post-gap-#60 simplification: `has_perm` and `user_perms` no longer
// look up `ContentType` or `Permission` rows directly — the codename
// IS the FK value carried in `UserPermission` (direct grant) and the
// child PK in the `Group.permissions` M2M junction (group-mediated
// grant). The membership check is one equality predicate against the
// FK column, or one macro-emitted `Group::permissions_contains_any`
// call against the auto-generated junction.

/// Errors the perm helpers can produce.
#[derive(Debug)]
pub enum PermError {
    /// A sqlx-level error (connection failure, bad SQL, etc.).
    Sqlx(sqlx::Error),
    /// A structured umbral ORM write-validator error (UNIQUE violation
    /// on the junction, FK target missing, etc.). Surfaced when the
    /// membership helpers (`add_user_to_group`, `grant_user_permission`,
    /// `set_user_groups`, ...) call `.create()` / `.bulk_create()` —
    /// the typed terminals return `WriteError` directly so the caller
    /// gets the structured field map without a Display round-trip.
    Write(umbral::orm::write::WriteError),
}

impl std::fmt::Display for PermError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PermError::Sqlx(e) => write!(f, "umbral-permissions: sqlx: {e}"),
            PermError::Write(e) => write!(f, "umbral-permissions: write: {e}"),
        }
    }
}

impl std::error::Error for PermError {}

impl From<sqlx::Error> for PermError {
    fn from(e: sqlx::Error) -> Self {
        Self::Sqlx(e)
    }
}

impl From<umbral::orm::write::WriteError> for PermError {
    fn from(e: umbral::orm::write::WriteError) -> Self {
        Self::Write(e)
    }
}

/// Return `true` if the user with `user_id` holds the permission identified
/// by `"app_label.codename"` (e.g. `"blog.publish_post"`).
///
/// Checks both direct user permissions and group-mediated permissions in a
/// single query. Does NOT short-circuit on superuser — callers that want the
/// superuser bypass should call `has_perm_for_superuser` or check
/// `user.is_superuser()` themselves.
///
/// `user_id` is a string so the plugin works with any user-model PK
/// type. Callers convert at the boundary: `&user.id().to_string()` for
/// an `i64` PK, `&user.id().to_string()` for a `uuid::Uuid` PK
/// (Display gives the canonical hyphenated form), or pass through
/// directly for `String` PKs.
///
/// Returns `Ok(false)` when the perm string is malformed (no dot) or the
/// permission does not exist, rather than returning an error.
pub async fn has_perm(user_id: &str, perm: &str) -> Result<bool, PermError> {
    let Some((app_label, codename)) = perm.split_once('.') else {
        return Ok(false);
    };
    has_perm_scoped(user_id, app_label, codename).await
}

/// Like `has_perm` but takes the `app_label` and `codename` as separate
/// parameters. Prefer `has_perm` for call sites that already have the
/// `"app_label.codename"` string form.
pub async fn has_perm_scoped(
    user_id: &str,
    app_label: &str,
    codename: &str,
) -> Result<bool, PermError> {
    // Post-gap-#60: `Permission` is keyed by the composite codename
    // (`"<app_label>.<codename>"`), so the membership check collapses
    // to a direct PK comparison — no content_type → permission ID
    // join needed. Two queries: direct grant, then group-mediated.
    let pk = format!("{app_label}.{codename}");
    let user_id_owned = user_id.to_string();

    // 1. Direct user → permission grant. `user_id` is the stringified
    //    PK; `permission_id` is the composite codename string. Both
    //    use Predicate::col_eq because the underlying columns are
    //    TEXT and the typed `ForeignKeyCol` API is still i64-shaped
    //    at v1.
    let direct = UserPermission::objects()
        .filter(
            user_permission::USER_ID.eq(user_id_owned.clone())
                & umbral::orm::Predicate::<UserPermission>::col_eq("permission_id", pk.clone()),
        )
        .exists()
        .await?;
    if direct {
        return Ok(true);
    }

    // 2. Group-mediated grant: find every group the user is in, then
    //    ask the macro-emitted `Group::permissions_contains_any`
    //    helper. That lowers to `SELECT 1 FROM <junction> WHERE
    //    parent_id IN (?,?,?) AND child_id = ? LIMIT 1` — one
    //    round-trip regardless of group count, and we never have to
    //    spell the junction-table name ourselves.
    let group_ids = crate::membership::group_ids_for_user(&user_id_owned).await?;
    if group_ids.is_empty() {
        return Ok(false);
    }

    Ok(Group::permissions_contains_any(&group_ids, pk).await?)
}

/// Convenience wrapper that short-circuits immediately when `is_superuser`
/// is `true`, otherwise delegates to `has_perm`.
///
/// This is the idiomatic form for handler code that has already loaded the
/// user struct:
///
/// ```ignore
/// let allowed = has_perm_for_superuser(
///     &user.id().to_string(),
///     user.is_superuser(),
///     "blog.publish_post",
/// ).await?;
/// ```
pub async fn has_perm_for_superuser(
    user_id: &str,
    is_superuser: bool,
    perm: &str,
) -> Result<bool, PermError> {
    if is_superuser {
        return Ok(true);
    }
    has_perm(user_id, perm).await
}

/// Return `true` if `user_id` holds `perm` on the **single object** identified
/// by `object_pk` — an explicit per-row grant (audit_2 P2).
///
/// This is the instance-aware check. Unlike [`has_perm`] it does **not** fall
/// back to a model-level grant: a user with the model-wide `"blog.change_post"`
/// does NOT automatically pass `has_object_perm(.., "blog.change_post", "42")`.
/// That is the whole point — it lets a handler scope authorization to the row
/// the request actually targets, closing the IDOR gap where a model-level
/// holder could act on any row. The caller composes the policy they want:
///
/// ```ignore
/// // Strict per-object (IDOR-safe): only rows explicitly granted.
/// if !has_object_perm(&uid, "blog.change_post", &post.id().to_string()).await? {
///     return Err(StatusCode::FORBIDDEN);
/// }
///
/// // Guardian-style additive: a model-wide grant OR a per-object grant.
/// let ok = has_perm(&uid, "blog.change_post").await?
///     || has_object_perm(&uid, "blog.change_post", &pk).await?;
/// ```
///
/// `object_pk` is the target row's PK stringified the same way `user_id` is
/// (`&row.id().to_string()`). Returns `Ok(false)` for a malformed `perm`
/// (no dot), matching [`has_perm`].
pub async fn has_object_perm(
    user_id: &str,
    perm: &str,
    object_pk: &str,
) -> Result<bool, PermError> {
    if perm.split_once('.').is_none() {
        return Ok(false);
    }
    Ok(ObjectPermission::objects()
        .filter(
            object_permission::USER_ID.eq(user_id.to_string())
                & umbral::orm::Predicate::<ObjectPermission>::col_eq(
                    "permission_id",
                    perm.to_string(),
                )
                & object_permission::OBJECT_PK.eq(object_pk.to_string()),
        )
        .exists()
        .await?)
}

/// Convenience wrapper that short-circuits when `is_superuser` is `true`,
/// otherwise delegates to [`has_object_perm`]. Mirrors
/// [`has_perm_for_superuser`] for the object-level path.
pub async fn has_object_perm_for_superuser(
    user_id: &str,
    is_superuser: bool,
    perm: &str,
    object_pk: &str,
) -> Result<bool, PermError> {
    if is_superuser {
        return Ok(true);
    }
    has_object_perm(user_id, perm, object_pk).await
}

/// Return the set of `object_pk`s that `user_id` holds `perm` on — the
/// object-level grants for one permission.
///
/// The list-view companion to [`has_object_perm`]: fetch the ids once, then
/// filter a queryset to just the rows the user may act on
/// (`Post::objects().filter(post::ID.in_(&pks))`), instead of an N+1 of
/// per-row `has_object_perm` calls. Returns an empty set for a malformed
/// `perm`.
pub async fn objects_with_perm(user_id: &str, perm: &str) -> Result<HashSet<String>, PermError> {
    if perm.split_once('.').is_none() {
        return Ok(HashSet::new());
    }
    Ok(ObjectPermission::objects()
        .filter(
            object_permission::USER_ID.eq(user_id.to_string())
                & umbral::orm::Predicate::<ObjectPermission>::col_eq(
                    "permission_id",
                    perm.to_string(),
                ),
        )
        // Same pathological-input ceiling as the model-level fetches: a single
        // user holding more object grants than this for one permission is a
        // misconfiguration, not a real shape.
        .limit(PERM_FETCH_LIMIT)
        .fetch()
        .await?
        .into_iter()
        .map(|op| op.object_pk)
        .collect())
}

/// Return the full permission set for `user_id` as a `HashSet` of
/// `"app_label.codename"` strings. Covers both direct user permissions
/// and group-mediated permissions.
///
/// Superuser bypass is NOT applied — the set reflects only what is in the
/// database. Callers that want to short-circuit for superusers should check
/// `user.is_superuser()` before calling this.
pub async fn user_perms(user_id: &str) -> Result<HashSet<String>, PermError> {
    // Post-gap-#60: the codename IS the permission_id FK value, so
    // there's nothing left to join. Collect FK values directly and
    // return them.
    let user_id_owned = user_id.to_string();
    let mut codenames: Vec<String> = UserPermission::objects()
        .filter(user_permission::USER_ID.eq(user_id_owned.clone()))
        // audit_2 P6: bound the fetch. Direct grants and group memberships are
        // admin-assigned (not attacker-influenced) in a normal app, so this cap
        // is a pathological-input ceiling — a user with more than this many
        // direct perms/groups is a misconfiguration, not a real RBAC shape —
        // that stops an unbounded load into memory on every listing.
        .limit(PERM_FETCH_LIMIT)
        .fetch()
        .await?
        .into_iter()
        .map(|up| up.permission_id.id())
        .collect();

    // Group-mediated grants — one round-trip through the macro-
    // emitted `Group::permissions_union_for` helper. It SELECTs
    // `DISTINCT child_id` for the matching `parent_id IN (...)`, so
    // no per-group fan-out and no dedup pass needed here.
    let group_ids: Vec<i64> = UserGroup::objects()
        .filter(user_group::USER_ID.eq(user_id_owned))
        .limit(PERM_FETCH_LIMIT) // audit_2 P6 — same pathological-input ceiling.
        .fetch()
        .await?
        .into_iter()
        .map(|ug| ug.group_id.id())
        .collect();
    if !group_ids.is_empty() {
        let mediated: Vec<String> = Group::permissions_union_for(&group_ids).await?;
        codenames.extend(mediated);
    }

    Ok(codenames.into_iter().collect())
}
