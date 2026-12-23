# `#[umbral(internal)]`: a model-level default-exposure marker, instead of a list of table names in `umbral-rest`

Status: implemented on `fix/rc-0.0.14-security` (gaps8 #31)
Scope: `umbral-core` (`Model::INTERNAL`, `ModelMeta::internal`, `migrate::table_is_internal`), `umbral-macros` (the `internal` struct attribute), `umbral-rest` (`RestPlugin::allow`), and every built-in plugin that owns a model

## Problem

`RestPlugin::default()` serves every registered model unless its table name is in a ten-entry `DEFAULT_BLOCKED_TABLES` list, and the default `ReadOnly` permission lets an anonymous caller `GET` it. `auth_token`, `auth_challenge`, `logs_requestlog`, `permissions_objectpermission`, `periodic_task`, `tenant`, `admin_user_pref`, `media_file`, `social_account` and `umbral_audit` were not in the list, so an anonymous `GET /api/auth_challenge/` returned the SHA-256 of a 6-digit verification code. The finding was confirmed by execution, and it affects every published release (`auth_token` since 0.0.1, `auth_challenge` since 0.0.3).

Adding the missing names would have fixed today's rows and nothing else. The list is the bug:

- It makes `umbral-rest` know the table names of every other plugin, which inverts the plugin contract (dependencies point inward; a plugin never needs the REST crate to learn about it).
- It fails open for the next table. A plugin added tomorrow is exposed until somebody remembers to edit another crate. That is exactly how nine tables were missed.

## Decision

A model declares, on itself, that it is framework or infrastructure state:

```rust
#[derive(Model)]
#[umbral(table = "auth_token", internal)]
pub struct AuthToken { /* ... */ }
```

- `#[umbral(internal)]` lowers to `Model::INTERNAL = true` (default `false`) and is mirrored onto `ModelMeta::internal`, the same pattern as `audited` and `soft_delete`.
- `RestPlugin::allow(table)` asks the model registry (`umbral::migrate::table_is_internal`, allocation-free) and closes the table by default. `RestPlugin::expose([...])` is the explicit opt-back-in, `exclude` still beats it, and the permission class and `#[umbral(secret)]` stripping apply to an exposed table as usual.
- `DEFAULT_BLOCKED_TABLES` is deleted. There is no back-compat shim: every `umbral-*` crate pins the facade at an exact `0.0.x`, so an app cannot combine a new `umbral-rest` with an old plugin that lacks the marker. `umbral_migrations` needs no entry because it is not a registered model, so REST has nothing to route.
- Each plugin marks its OWN tables. The framework core marks `umbral_audit` in `audit_meta()`.
- The admin deliberately ignores the flag: staff legitimately manage these tables. It is a default-exposure policy for generic data APIs, not a permission and not column privacy (`secret` / `private` do that).
- Application and custom user models are unchanged (`internal` defaults to `false`): a patch release does not change what an app's own models serve.

## `internal` is `#[serde(skip)]`, so there is no migration churn

A migration snapshot is serialized `ModelMeta`. If `internal: true` were serialized, every upgrade would diff `internal: false` (the 0.0.13 snapshot on disk) against `internal: true` (the registry), and every `snapshot_after` written from now on would differ from the old ones. The flag is runtime policy, not schema, so it is skipped on both serialize and deserialize:

- snapshot files and the `snapshot_hash` recorded when a migration was applied stay byte-identical to what 0.0.13 wrote;
- a snapshot read back from disk always says `internal: false`, and `diff()` already ignores it (it emits operations only for column and index changes), as it does for `audited`;
- nothing reads `umbral_migrations.snapshot_hash` back (drift detection compares applied names to files on disk), so no comparison can fire.

`plugins/umbral-permissions/tests/internal_marker_no_migration_churn.rs` drives the real engine over auth, sessions, permissions and tasks and asserts all of it.

## Keeping it from regressing

A forgotten table is the failure mode, so the decision is forced rather than remembered:

- every built-in plugin crate has a `rest_internal_default` guard (the auth one lives in `rest_default_exposure.rs`) that boots the plugin next to `RestPlugin::default()`, walks `Plugin::models()`, and requires each table to answer `404` unless it is named, with a reason, in an empty `PUBLIC_BY_DESIGN`;
- `plugins/umbral-rest/tests/framework_plugins_have_exposure_guards.rs` scans `plugins/*` and fails if any crate that registers a model has no such guard, so a new built-in plugin cannot skip it. It is a source scan on purpose: a central behavioural test would make `umbral-rest` depend on every plugin (the inversion this removes) and would compile `image`, `rust-s3`, `reqwest` and `apalis` into every REST test build.

## Rejected

- **Extend `DEFAULT_BLOCKED_TABLES`.** Fixes today's names, keeps the bug.
- **A boot check that fails when a built-in model is neither blocked nor exposed.** Core cannot tell a built-in plugin's model from a third-party plugin's, and a third-party blog plugin legitimately wants public models.
- **Serialize `internal` into snapshots.** Churns every upgrade for no benefit.
- **Default custom user models to internal.** The right call eventually, but it changes what an existing app serves, which a patch release should not do. Logged as a follow-up.

## Related

The same investigation found that `umbral_audit.changes` recorded old and new values of `#[umbral(secret)]` columns in plaintext (an audited model with an `api_key` column wrote the key into the audit trail). Secret columns, `Masked<T>` and the hard-denied `password_hash` name are now recorded as `"changed"` with no values, like `audit = "redact"`.
