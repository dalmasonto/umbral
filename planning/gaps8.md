# gaps8 — findings from building on umbral (filed 2026-12-05)

Source: real-app usage. SISI × Soko FOMO (Rust + umbral plugins backend, Next.js frontend), built by a multi-agent team. Entries are things the app had to hand-roll or work around, where umbral could carry the weight.

Conventions (same as gaps7): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the END (max + 1). When closing, archive the full write-up to `planning/archive/gaps8-done.md` under the same number, and leave a one-line `[x] … — archived` stub in place.

---

1. [x] **[MEDIUM] umbral-rest — admin-style list endpoints can't be built on `RestPlugin` (no batched per-page hydration / aggregate annotations), and the docs read as "exposes everything"** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

2. [x] **[MEDIUM] umbral-realtime — identity resolution only sees handshake headers, so bearer-token apps can't authenticate browser WebSocket/SSE clients** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

3. [x] **[HIGH] umbral-cli (serve, Dev) — auto-migrate writes AND applies destructive migrations from whatever is on disk** — archived in `planning/archive/gaps8-done.md` (2026-12-20).
    - (4) Docs: never point a Dev-mode server at a shared DB or tree; run deployed and demo binaries from a clean checkout with `Environment::Prod` semantics.

    *(src: SISI soko_fomo, :8000 incident 2026-12-04, recovered from `.backups`)*

4. [x] **[MEDIUM] umbral-core (orm) — SQLite PK clash `1555` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

5. [x] **[LOW] umbral-core (orm) — unbounded `Model::objects().fetch()` is the path of least resistance and nothing flags it** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

6. [x] **[HIGH] umbral-core (db) — session variables not set on new PG connections' first query** — archived (`planning/archive/gaps8-done.md`)

7. [x] **[MEDIUM] umbral-rls — insert-only RLS policies emit invalid `USING`** — archived (`planning/archive/gaps8-done.md`)

8. [x] **[HIGH] umbral-core (orm) — `update_values` writes `Masked<T>` fields as plain text** — archived (`planning/archive/gaps8-done.md`)

9. [x] **[MEDIUM] umbral-core (orm) — `Aggregate::sum`/`avg` on integer columns fail to decode on Postgres** — archived (`planning/archive/gaps8-done.md`)

10. [x] **[LOW] umbral-core (orm) — unique violation in `update_values` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

11. [x] **[MEDIUM] umbral-core (orm) — `count()` keeps `ORDER BY`, which Postgres refuses** — archived (`planning/archive/gaps8-done.md`)

12. [x] **[HIGH] umbral-oauth — OAuth auto-create toggle (`allow_auto_create`)** — archived (`planning/archive/gaps8-done.md`)

13. [x] **[MEDIUM] umbral-security — bearer-aware CSRF exemption (`csrf_exempt_bearer`)** — archived (`planning/archive/gaps8-done.md`)

14. [x] **[HIGH] umbral-admin — admin login unthrottled + missing `Retry-After`** — archived (`planning/archive/gaps8-done.md`)

15. [x] **[MEDIUM] umbral-admin — admin loads scripts from public CDNs with floating versions and no integrity checks** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

16. [x] **[MEDIUM] umbral-core (orm) — no ordering by a related model's column** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

17. [x] **[MEDIUM] umbral-core (orm) — audit table indexes on `(table_name, row_pk)` and `at`** — archived (`planning/archive/gaps8-done.md`)

18. [x] **[MEDIUM] umbral-core (orm) — audit table has no tenant or scope column (Medium for multi-tenant)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

19. [x] **[MEDIUM] umbral-core (orm) — audit log can't omit, redact, or erase sensitive fields (privacy law)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

20. [x] **[LOW] umbral-core (orm) — audit log can't record where a change came from** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

21. [x] **[LOW] umbral-core (orm) — `Choices` fields can't be optional** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

22. [x] **[LOW] umbral-auth — claims the table name `auth_token`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

23. [x] **[LOW] umbral-cli (migrate) — blocked destructive migration stops app startup** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

24. [x] **[FEATURE] umbral-core (orm/nested) / umbral-rest — idempotent nested & M2M object writes ("get-or-create by natural key") including inside `bulk_create`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

25. [x] **[FEATURE] umbral-graphql — nested mutation inputs (1:1 object, 1:N array, M2M ID/object array, forward-FK object with `lookup_by`)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

26. [x] **[FEATURE] umbral-storage — cascade-delete attached files when a row is hard-deleted** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

27. [x] **[FEATURE] umbral-admin / umbral-macros — declarative semantic colors & Lucide icons for `Choices` enums and boolean/status fields** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

28. [x] **[FEATURE] umbral-logs / umbral-admin — pre-designed operational widgets bundled behind `umbral-logs`'s `admin` feature** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

29. [x] **[FEATURE] umbral-admin — declarative user avatar field binding on `AdminBranding`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

46. [ ] **[LOW] umbral-auth / umbral-macros — `key_hash` and `secret_hash` are `#[umbral(secret)]` but not `signal_skip`, so the digests reach ORM signal payloads** — `AuthToken.key_hash` (`plugins/umbral-auth/src/token.rs`) and `AuthChallenge.secret_hash` (`challenge.rs`) are stripped from every client-facing serializer by `secret` (gaps8 #31), but `secret` does not imply `signal_skip`, so a `post_save:auth_token` / `post_save:auth_challenge` subscriber receives the digest in `payload.instance`. `AuthUser.password_hash` carries both attributes for exactly this reason. Payloads are in-process (audit-log subscribers, realtime fan-out), so this is not a wire exposure, and nothing in the workspace subscribes to those tables. Established by reading the derive and the model attributes; not exercised.
    - Fix: either add `signal_skip` next to `secret` on both columns, or (root cause) make the derive treat `secret` as implying `signal_skip`, since writing two annotations for one intent is how the second one gets forgotten (the same shape as the audit-trail leak in #31). Post-0.0.14 per Builder; document the in-process behaviour meanwhile.
    - Test: subscribe to `post_save:auth_token`, mint a token, assert `key_hash` is absent from the payload.

47. [ ] **[MEDIUM] umbral-auth / umbral-rest — custom user models are served over REST by default (`#[umbral(internal)]` marks only `AuthUser`)** — `AuthPlugin::<U>::models()` registers `ModelMeta::for_::<U>()`, and only the built-in `AuthUser` carries `#[umbral(internal)]` (gaps8 #31). An app that swaps in its own user model (a different table name) is therefore served by a default `RestPlugin` under the `ReadOnly` default permission: `password_hash` is stripped by the hard-denied name, but emails, staff flags and last-login times are readable anonymously. This is the pre-existing behaviour for any non-`auth_user` table name, so it is unchanged by #31. Established by reading `AuthPlugin::models` and `RestPlugin::allow`; not exercised.
    - Fix (post-0.0.14, because it changes what an existing app serves): `AuthPlugin::models()` marks whichever user model it registers as internal (set `internal` on the `ModelMeta` it returns), with an Upgrading note; until then the REST docs say "custom user models are served unless you `.exclude` them or mark them `#[umbral(internal)]`" (Scribe, per Builder).
    - Test: boot `AuthPlugin::<CustomUser>` next to `RestPlugin::default()` and assert `GET /api/<custom_user_table>/` is 404.

48. [ ] **[LOW] umbral-core (audit) / umbral-cli — no command to scrub secret values already recorded in `umbral_audit`** — before the #31 fix, an audited model's `#[umbral(secret)]` / `password_hash` columns were written to `umbral_audit.changes` as plaintext on the typed ORM path (and `Masked<T>` as ciphertext). Today the remediation is `erase_record_values(table, row_pk)` per record (it wipes ALL value history for that record) or one statement, `UPDATE umbral_audit SET changes = '{"_erased":true}' WHERE table_name = '<table>'`; there is no per-column scrub that keeps the non-secret history. Read from `orm/audit.rs`; the statement has not been run.
    - Fix (post-0.0.14): `umbral audit scrub --table <t> --column <c>` that rewrites only that key inside `changes` (a read-modify-write loop over the audit rows, backend-neutral, ORM-only), with a dry-run flag and a count. Not shipped in a release candidate because it is an untested data-rewriting command.
    - Test: seed audit rows with a secret and a normal column, scrub the secret, assert the normal column's history is intact and no secret value remains.

49. [ ] **[LOW] umbral-core (orm) — typed `bulk_create` of an audited model records no `"changed"` marker for its secret columns** — `QuerySet::audit_post(.., CREATE)` (`orm/queryset/mod.rs`, the `bulk_create` call near :5805) builds the after-image through `audit_snapshot`, which strips secret columns, so a bulk-created row's secret columns leave no marker, while the single-row typed `create` and (after #31) the dynamic create record `{"<col>": "changed"}`. This is the audit-trail-gap shape Builder asked to close for update and create; `bulk_create` was not in the named set. Read from the call sites; not exercised.
    - Fix: pass the secret columns each inserted instance sets (non-null) to the marked audit variants added in #31, the same write-set derivation the bulk update paths use.
    - Test: bulk-create two rows of an audited model with a `secret` column and assert each audit row carries `{"<col>":"changed"}` and neither value.

50. [ ] **[MEDIUM] umbral-logs / umbral-tasks — both still ship `default = ["admin"]`, so every consumer pulls `umbral-admin` into the dependency graph (the same shape gaps8 #33 fixed in `umbral-rls`)** — `plugins/umbral-logs/Cargo.toml` and `plugins/umbral-tasks/Cargo.toml` set `default = ["admin"]` with `admin = ["dep:umbral-admin"]` (for `admin_model()`), so `cargo add umbral-logs` or `cargo add umbral-tasks` compiles the whole admin plugin for an app that never mounts one. Found while writing the #33 guard (`crates/umbral/tests/plugin_default_features.rs`), which lists exactly these two in `KNOWN_VIOLATIONS` so it can land green and still reject every new offender. Read from the manifests and the guard's own run; the dependency-graph effect (`cargo tree -p umbral-logs`) was not measured here.
    - Fix: for each of the two, `default = []`, and add the path-only self dev-dependency (`umbral-logs = { path = ".", features = ["admin"] }`) so the plugin's own `admin`-gated tests still build under a plain `cargo test -p`, exactly as `umbral-rls` did. Then delete the two lines from `KNOWN_VIOLATIONS`; `known_violations_are_not_stale` fails until you do. Breaking for a consumer that calls `admin_model()` without naming the feature, so it needs an Upgrading line (`features = ["admin"]`) and a 0.0.15 slot, not a patch.
    - Test: the guard itself. After the fix `no_plugin_pulls_another_plugin_in_by_default` stays green with an empty allowlist, and `cargo tree -p umbral-logs -p umbral-tasks` contains no `umbral-admin`.
