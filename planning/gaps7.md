# gaps7 — review_4 findings (filed 2026-10-10)

Source: the review_4 whole-project sweep (pinned to commit `e0d5e18b`; full files under `planning/review_4/`). One entry per numbered review finding; each carries its source file + original ID. The ranked fix order and the verification log for every CRITICAL/HIGH live in `planning/review_4/00-synthesis.md`.

Conventions: `[ ]` = open. Numbers are stable identifiers — never renumber or reuse; append new entries at the END (max + 1). When closing, archive the full write-up to `planning/archive/gaps7-done.md` under the same number and leave a one-line `[x] … — archived` stub in place.

Contents: **1 CRITICAL · 28 HIGH · 61 MEDIUM · 85 LOW** tracked below (entries 1–175), plus an INFO observations appendix (28 entries, untracked, at the end).

---

## CRITICAL

1. [x] **[CRITICAL] umbral-storage — media proxy passes unvalidated decoded keys to the backend** — archived (`planning/archive/gaps7-done.md`)

## HIGH

2. [x] **[HIGH] umbral-core — Postgres SUM/AVG decoding assumes the declared column type** — archived (`planning/archive/gaps7-done.md`)
3. [x] **[HIGH] umbral-core — `save()`/`upsert()` return rows with unseeded M2M handles** — archived (`planning/archive/gaps7-done.md`)
4. [x] **[HIGH] umbral-core — soft-delete cascade silently skips self-referential trees** — archived (`planning/archive/gaps7-done.md`)
5. [x] **[HIGH] umbral-core — FileField storage-key guard never runs on the dynamic write path** — archived (`planning/archive/gaps7-done.md`)
6. [x] **[HIGH] umbral-core — `transferdata` resume is dead on a Postgres target** — archived (`planning/archive/gaps7-done.md`)
7. [x] **[HIGH] umbral-core — flipping `db_constraint` is invisible to the migration diff** — archived (`planning/archive/gaps7-done.md`)
8. [x] **[HIGH] umbral-admin — inline formset writes apply no mass-assignment skip-set** — archived (`planning/archive/gaps7-done.md`)
9. [x] **[HIGH] umbral-admin — changelist search is a blind oracle over hidden columns** — archived (`planning/archive/gaps7-done.md`)
10. [x] **[HIGH] umbral-admin — change-password endpoint always fails** — archived (`planning/archive/gaps7-done.md`)
11. [x] **[HIGH] umbral-admin — create-with-password computes the hash and drops it from the INSERT** — archived (`planning/archive/gaps7-done.md`)
12. [x] **[HIGH] umbral-auth — change/reset password hash synchronously on async workers** — archived (`planning/archive/gaps7-done.md`)
13. [x] **[HIGH] umbral-auth — throttle keys bypass username normalization** — archived (`planning/archive/gaps7-done.md`)
14. [x] **[HIGH] umbral-graphql — CSRF guard misses the WS/SSE transports** — archived (`planning/archive/gaps7-done.md`)
15. [x] **[HIGH] umbral-graphql — `RowLoader` keeps the flat batch limit (`fetch_where_in`)** — archived (`planning/archive/gaps7-done.md`)
16. [x] **[HIGH] umbral-macros — `#[derive(Dto)]` silently ignores `#[serde(flatten)]`** — archived (`planning/archive/gaps7-done.md`)
17. [x] **[HIGH] umbral-realtime — aborted WS upgrades leak registrations until the cap is exhausted** — archived (`planning/archive/gaps7-done.md`)
18. [x] **[HIGH] umbral-rest — `.action_by` GET bypasses object-scope** — archived (`planning/archive/gaps7-done.md`)
19. [x] **[HIGH] umbral-rest — nested child UPDATE never enforces the child's Update permission** — archived (`planning/archive/gaps7-done.md`)
20. [x] **[HIGH] umbral-rest — `.action_by`'s `resolved_row` is the raw fetch (output strips bypassed)** — archived (`planning/archive/gaps7-done.md`)
21. [x] **[HIGH] umbral-rls — every INSERT policy renders invalid DDL** — archived (`planning/archive/gaps7-done.md`)
22. [x] **[HIGH] umbral-sessions — `max_session_age` is not enforced on the request path** — archived (`planning/archive/gaps7-done.md`)
23. [x] **[HIGH] umbral-sessions — failed session save returns success plus a cookie** — archived (`planning/archive/gaps7-done.md`)
24. [x] **[HIGH] umbral-storage — `.accept(...)` + `store_stream` buffers the whole body before any check** — archived (`planning/archive/gaps7-done.md`)
25. [x] **[HIGH] umbral-storage — `.accept(...)` + `save_deferred()` fails every deferred upload** — archived (`planning/archive/gaps7-done.md`)
26. [x] **[HIGH] umbral-tasks — `task_timeout` never cancels the handler** — archived (`planning/archive/gaps7-done.md`)
27. [x] **[HIGH] umbral-tasks — `periodic_admin_model()` lost its feature gate** — archived (`planning/archive/gaps7-done.md`)
28. [x] **[HIGH] umbral-testing — `boot()` silently discards later callers' configure closures** — archived (`planning/archive/gaps7-done.md`)
29. [x] **[HIGH] repo — no CI job runs the workspace tests (or fmt/clippy/feature matrix)** — archived (`planning/archive/gaps7-done.md`)

## MEDIUM

30. [x] **[MEDIUM] umbral-admin — built-in bulk "Delete selected" gated only by Change permission** — archived (`planning/archive/gaps7-done.md`)
31. [x] **[MEDIUM] umbral-admin — form writes accept arbitrary FileField/ImageField keys** — archived (`planning/archive/gaps7-done.md`)
32. [ ] **[MEDIUM] umbral-auth — bearer tokens carry no expiry and accumulate per login** — every token ever issued stays valid until a password reset or deletion; login mints a fresh row each success. **Fix:** nullable `expires_at` + lookup predicate + a lifetime knob; reuse the caller's newest live token or prune expired rows. *(src: umbral-auth.md AUTH-3)*
33. [x] **[MEDIUM] umbral-cache — `get_or_compute_tagged` performs the unguarded store** — archived (`planning/archive/gaps7-done.md`)
34. [ ] **[MEDIUM] umbral-casing — `pascal_case_from_table` can emit non-identifiers; inspectdb emits them as struct names** — `"2fa_tokens"` → `2faTokens`, `"___"` → `""`, `"self"` → `Self`; generated models don't compile. **Fix:** give the ident-producing path a total contract (sanitize / `Option` entry point) and validate at the emit sites (`validate_ident` already exists in core codegen). *(src: umbral-casing.md CASING-1)*
35. [ ] **[MEDIUM] umbral-cli — scaffold's `members = ["plugins/*"]` glob poisons the workspace** — any `plugins/` subdir without a `Cargo.toml` makes cargo exit 101 for the whole project, and the tool's "move it aside" recovery leaves the poison in the glob. **Fix:** emit an explicit members list that `startplugin` appends to (or filter/guard the glob and reword recovery). *(src: umbral-cli.md CLI-1)*
36. [x] **[MEDIUM] umbral-core — typegen module doc misdescribed wire shape** — archived (`planning/archive/gaps7-done.md`)
37. [x] **[MEDIUM] umbral-core — heterogeneous `bulk_create` silently dropped values/PKs** — archived (`planning/archive/gaps7-done.md`)
38. [ ] **[MEDIUM] umbral-core — audited writes via `save`-UPDATE / `delete_instance` / `upsert` record no audit; zero-row `delete_instance` fires delete signals** — the audit trail is quietly incomplete exactly where the typed API is used. **Fix:** audit_pre/post in those terminals; gate signals on `affected > 0`. *(src: umbral-core.md CORE-9)*
39. [ ] **[MEDIUM] umbral-core — view-refusal + create validation cover 5 terminals, skipped by 6 siblings** — `save`, `upsert`, `bulk_update`, `delete_instance`, `create_in_tx`, `bulk_create_in_tx` skip the `T::VIEW` refusal and `validate_on_typed_create`. **Fix:** hoist into a shared pre-write step all writers call. *(src: umbral-core.md CORE-10)*
40. [ ] **[MEDIUM] umbral-core — the typed UPDATE path exists three times and the copies disagree** — `save` skips normalize/cleaners; `bulk_update` skips those plus auto-stamps. **Fix:** make `build_update_for` the only UPDATE-SET builder via a per-row variant. *(src: umbral-core.md CORE-11)*
41. [ ] **[MEDIUM] umbral-core — `QuerySetTx` reads silently ignore relation builders** — `select_related`/`prefetch_related`/`join_related`/`.only()` are no-ops inside a transaction while the identical chain outside hydrates and errors. **Fix:** implement hydration in the tx terminal or refuse loudly (reuse the pg-terminal guard pattern). *(src: umbral-core.md CORE-12)*
42. [x] **[MEDIUM] umbral-core — create/save-INSERT double-serialized row for audit** — archived (`planning/archive/gaps7-done.md`)
43. [ ] **[MEDIUM] umbral-core — `Search::across` reads through the default pool, bypassing `DatabaseRouter`** — multi-database apps search the wrong DB silently. **Fix:** resolve the pool per searched branch via the router. *(src: umbral-core.md CORE-14)*
44. [x] **[MEDIUM] umbral-core — the two FK-existence validators disagree on soft-delete scope** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
45. [x] **[MEDIUM] umbral-core — SQLite duplicate-PK code `1555` missing from `classify_sql_error`** — archived (`planning/archive/gaps7-done.md`)
46. [x] **[MEDIUM] umbral-core — PG constraint-name parsing splits at the first underscore** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
47. [ ] **[MEDIUM] umbral-core — `DatabaseRouter` bypassed by M2M instance methods and multi-hop `Relation` chains** — `add`/`remove`/`clear`/`set` and relation traversal use the ambient pool while `M2M::query()` routes. **Fix:** resolve through junction pools (the parent model name is available to thread through). *(src: umbral-core.md CORE-18)*
48. [x] **[MEDIUM] umbral-core — `M2M::fetch` returned soft-deleted children** — archived (`planning/archive/gaps7-done.md`)
49. [x] **[MEDIUM] umbral-core — materialized recompute swallowed DB errors** — archived (`planning/archive/gaps7-done.md`)
50. [ ] **[MEDIUM] umbral-core — FK→i64 keeps the FK constraint on Postgres** — the render emits a type rewrite only; PG preserves dependent constraints through `ALTER TYPE`, SQLite's rebuild drops it — backend divergence invisible to future diffs. **Fix:** when the old column was an FK and the new isn't, emit `DROP CONSTRAINT IF EXISTS` first. *(src: umbral-core.md CORE-21)*
51. [ ] **[MEDIUM] umbral-core — inspectdb's struct-name collision fallback is a no-op** — it "reverts" to the colliding name itself; two legal tables pascal-casing alike produce duplicate structs. **Fix:** real disambiguation (schema-qualified segment or numeric suffix) or refuse with both names. *(src: umbral-core.md CORE-22)*
52. [ ] **[MEDIUM] umbral-core — inspectdb emits struct names unvalidated and the table attribute unescaped** — keyword/digit-leading/empty table names yield non-compiling or mangled generated code (the `validate_ident` rule exists but is unwired here). **Fix:** validate at build + escape the attribute. *(src: umbral-core.md CORE-23)*
53. [ ] **[MEDIUM] umbral-core — a newly added pk-flagged column is routed to `AddColumn`** — contradicting the render doc's claim; the SQLite render can't add a PK column that way. **Fix:** refuse with `UnsafeAlter` (hand-written migration needed) or route the rebuild; fix the doc. *(src: umbral-core.md CORE-24)*
54. [x] **[MEDIUM] umbral-core — duplicate model `TABLE` names are accepted silently at boot** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
55. [ ] **[MEDIUM] umbral-core — commit→fire-signals transaction protocol hand-copied in four runners** — the gaps6 #15 rationale survives in only two of four. **Fix:** one generic `run_in_tx` helper owning take-commit-fire / rollback-drop. *(src: umbral-core.md CORE-26)*
56. [x] **[MEDIUM] umbral-core — `db::close()` skipped runtime tenant pools** — archived (`planning/archive/gaps7-done.md`)
57. [x] **[MEDIUM] umbral-core — timezone warn-once set was unbounded** — archived (`planning/archive/gaps7-done.md`)
58. [x] **[MEDIUM] umbral-core — `ensure_dependency` misses the dotted workspace spelling** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
59. [x] **[MEDIUM] umbral-core — a typo'd flag under a matched plugin command reports "unknown command"** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
60. [x] **[MEDIUM] umbral-email — API sends built fresh untimed `reqwest::Client` per send** — archived (`planning/archive/gaps7-done.md`)
61. [x] **[MEDIUM] umbral-email — backend selection ignored ambient settings** — archived (`planning/archive/gaps7-done.md`)
62. [ ] **[MEDIUM] umbral-graphql — NULL sort values become empty-string cursors** — text columns silently skip the rest of the NULL block; numeric/date cursors fail to match. **Fix:** NULL-aware cursor encoding + keyset predicate (or explicit `NULLS LAST` on both backends). *(src: umbral-graphql.md GRAPHQL-3)*
63. [x] **[MEDIUM] umbral-graphql — create mutations never apply the owner scope** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
64. [x] **[MEDIUM] umbral-graphql — raw ORM/sqlx error text reached clients** — archived (`planning/archive/gaps7-done.md`)
65. [x] **[MEDIUM] umbral-macros — Form derive's `fields()` skip list is a stale copy lacking `privileged`/`auto_uuid`** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
66. [ ] **[MEDIUM] umbral-macros — String→Ident construction lacks keyword/raw-ident handling** — a model named `Match` emits `pub mod match`; `r#type` panics inside `format_ident!`. **Fix:** one `umbral_ident` helper (strip `r#`, parse-or-raw) at the seven sites. *(src: umbral-macros.md MACROS-3)*
67. [x] **[MEDIUM] umbral-oauth — rule 3 auto-links verified email to unverified existing account** — archived (`planning/archive/gaps7-done.md`)
68. [x] **[MEDIUM] umbral-oauth — OAuth callback skips `is_active` check** — archived (`planning/archive/gaps7-done.md`)
69. [ ] **[MEDIUM] umbral-openapi — generated row interfaces make conditionally-visible private columns required** — contradicts REST's documented `cost?: string` contract and the spec's own optionality. **Fix:** add an emitter optionality rule for this column class (core typegen hook, or post-process). *(src: umbral-openapi.md OPENAPI-1)*
70. [ ] **[MEDIUM] umbral-openapi — `in_create`/`in_update` consult no write-denial policy** — for hard-denied/`secret` non-nullable columns the DTO demands a value the server strips, making create impossible through the generated types (hide-list half = gaps6 #20, open). **Fix:** exclude `is_field_write_denied` columns from both DTOs (needs a public predicate from umbral-rest). *(src: umbral-openapi.md OPENAPI-2)*
71. [x] **[MEDIUM] umbral-realtime — Redis backplane publishes on a fixed unprefixed channel and trusts every inbound envelope** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
72. [x] **[MEDIUM] umbral-rest — bulk create/update dropped undeclared nested arrays** — archived (`planning/archive/gaps7-done.md`)
73. [x] **[MEDIUM] umbral-rest — custom-action `ActionError::Internal` mapping** — archived (`planning/archive/gaps7-done.md`)
74. [x] **[MEDIUM] umbral-rls — policies applied DROP-then-CREATE in autocommit** — archived (`planning/archive/gaps7-done.md`)
75. [ ] **[MEDIUM] umbral-rls — policies only cover the boot pool's schema (tenants pairing undelivered)** — the features.md-advertised tenants+RLS combination leaves tenant data uncovered (silent in database mode, loud in schema mode). **Fix:** detect + warn/refuse the combination at boot; document the limitation; real fix is per-tenant application. *(src: umbral-rls.md RLS-3)*
76. [x] **[MEDIUM] umbral-security — unvalidated CSRF-exempt prefixes** — archived (`planning/archive/gaps7-done.md`)
77. [x] **[MEDIUM] umbral-sessions — in-request `Messages::add` dropped prior messages** — archived (`planning/archive/gaps7-done.md`)
78. [ ] **[MEDIUM] umbral-sessions — `create_session`/login fallback bypass the installed store** — under CookieStore/RedisStore they create sessions no store resolves (the two creation sites the store-routing sweep missed). **Fix:** give `SessionStore` a creation path; route both sites through `active_store()`. *(src: umbral-sessions.md SESS-4)*
79. [x] **[MEDIUM] umbral-storage — `media_invalidate_on` swallowed decode failures** — archived (`planning/archive/gaps7-done.md`)
80. [x] **[MEDIUM] umbral-tasks — closed shutdown channel spun worker/beat loops** — archived (`planning/archive/gaps7-done.md`)
81. [ ] **[MEDIUM] umbral-tasks — nothing renews a running task's lease while the docs describe lease-based reclaim** — a long handler gets reclaimed and re-run concurrently by a second worker. **Fix:** heartbeat-renew `started_at` (doc becomes true), or at least warn when `visibility_timeout` can't cover `task_timeout` and fix the docs. *(src: umbral-tasks.md TASKS-4)*
82. [ ] **[MEDIUM] umbral-tasks — a beat fire can be lost between claim and enqueue** — the optimistic claim commits separately; a crash between advances `next_run` with no task row. **Fix:** run claim + enqueue in one transaction (at-least-once). *(src: umbral-tasks.md TASKS-5)*
83. [x] **[MEDIUM] umbral-tasks — removing a `.periodic()` spec never disables its row** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
84. [x] **[MEDIUM] umbral-tenants — `register_tenant_database` cannot be re-run** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
85. [x] **[MEDIUM] umbral-testing — `boot()` drops the App and offers no accessor** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
86. [x] **[MEDIUM] umbral-testing — `TempPool` skips production SQLite PRAGMAs** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
87. [x] **[MEDIUM] umbral-livereload — `inject_client` ignores `Content-Encoding`** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
88. [x] **[MEDIUM] umbral-livereload — `bustCss()` strips existing query strings** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
89. [x] **[MEDIUM] umbral-analytics — `scrub_path` misses common secret shapes** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
90. [x] **[MEDIUM] repo — `deny.toml` is run by nothing and disagrees with `.cargo/audit.toml`** — archived in `planning/archive/gaps7-done.md` (2026-12-20).

## LOW

91. [ ] **[LOW] umbral-core — `save()`'s doc claims `create` does NOT fire per-row `post_save`** — the opposite of what `create()` does (and of the comment explaining the fix). **Fix:** correct the sentence to name only the genuinely bulk paths. *(src: umbral-core.md CORE-31)*
92. [ ] **[LOW] umbral-core — `try_for_each`'s caveat under-documents what it drops** — `join_related` silently ignored, `.only()` unguarded, returned rows' M2M handles unattached (so `add()` no-ops). **Fix:** extend the caveat and add the same guards the other terminals use. *(src: umbral-core.md CORE-32)*
93. [x] **[LOW] umbral-core — `forms_runtime::validate_fk_exists` reports DB failures as "no matching record"** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
94. [x] **[LOW] umbral-core — `public_fields`/`serializable_fields` ignore the `is_secret_column` deny** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
95. [ ] **[LOW] umbral-core — model/relation docstrings claim shipped features are out of scope; one error variant name is a lie** — four doc blocks stale; `NonI64Pk` no longer describes its condition. **Fix:** refresh docs; rename the variant (e.g. `PkBindFailed`). *(src: umbral-core.md CORE-35)*
96. [ ] **[LOW] umbral-core — `MultiChoice` CSV storage has no escaping** — a choice value containing `,` or differing by surrounding whitespace cannot round-trip. **Fix:** reject such values at registration (keeps the format dumb). *(src: umbral-core.md CORE-36)*
97. [x] **[LOW] umbral-core — `reset_sequence` swallows its own failure** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
98. [x] **[LOW] umbral-core — backup restore: SQLite binder truncates ints with `as` where PG uses checked conversions** — archived in `planning/archive/gaps7-done.md` (2026-12-20).
99. [ ] **[LOW] umbral-core — backup module doc says `SELECT *`; code selects an explicit column list** — doc describes a shape the module deliberately avoids. **Fix:** reword. *(src: umbral-core.md CORE-39)*
100. [ ] **[LOW] umbral-core — >64 KiB error bodies are silently swapped for an empty string** — the message never reaches the log, the `server_error` hook, or the dev page. **Fix:** truncating read + a warn when capture fails. *(src: umbral-core.md CORE-40)*
101. [ ] **[LOW] umbral-core — `StreamingResponse` panics on an invalid caller-supplied `content_type`** — the setter accepts any `String`; `into_response` uses `.expect(...)`. **Fix:** validate/fallback at the setter; return a 500 instead of panicking. *(src: umbral-core.md CORE-41)*
102. [ ] **[LOW] umbral-core — five `ignore`d doc examples call `.build().await?` on a synchronous builder** — copy-paste damage in rustdoc. **Fix:** drop `.await`; un-ignore one to pin the signature. *(src: umbral-core.md CORE-42)*
103. [ ] **[LOW] umbral-core — `cors()` doc claims "outermost wrapper"; the installed layering says otherwise** — describes the opposite of where it sits. **Fix:** reword to the actual order. *(src: umbral-core.md CORE-43)*
104. [ ] **[LOW] umbral-core — a middleware short-circuiting from `before_request` never gets its own `after_response`** — docs and the pinning test are silent on the onion semantics. **Fix:** decide, document in both sites, pin with a test. *(src: umbral-core.md CORE-44)*
105. [ ] **[LOW] umbral-core — a trailing-dot (FQDN) `Host` header fails the prod host guard** — `example.com.` vs `example.com`. **Fix:** strip one trailing dot in `hostname_of` + normalize allowlist entries. *(src: umbral-core.md CORE-45)*
106. [ ] **[LOW] umbral-core — `Field::select` with `nullable = false` marks required but installs zero validators** — an empty submission validates clean. **Fix:** push a `Required` validator when `!nullable`. *(src: umbral-core.md CORE-46)*
107. [ ] **[LOW] umbral-core — no test drives the slash-redirect layer through `App::builder()`** — the review_3-class snapshot property has no regression cover. **Fix:** integration test with a counting middleware. *(src: umbral-core.md CORE-47)*
108. [ ] **[LOW] umbral-core — `plugin.rs` module doc says "M7 subset"; `on_ready` doc routes via a method that doesn't exist** — `ctx.runtime()` is fictional. **Fix:** rewrite to the shipped contract (point at gaps6 #8 for the rest). *(src: umbral-core.md CORE-48)*
109. [ ] **[LOW] umbral-core — milestone-of-record docs stale in three places, two factually wrong** — `backend.rs` still says the pool is SQLite-only "at M4", `check.rs:9` undercounts the catalogue. **Fix:** replace milestone prose with current one-liners. *(src: umbral-core.md CORE-49)*
110. [ ] **[LOW] umbral-core — rustdoc block collision in `check.rs`** — the wildcard-doc attaches to `auto_user_columns_nullable`; the wildcard check is undocumented. **Fix:** move the doc lines to their function. *(src: umbral-core.md CORE-50)*
111. [ ] **[LOW] umbral-core — `ratelimit.rs` module doc denies a sweep that shipped (and is untested)** — "a periodic sweep is a future hardening" while `SWEEP_EVERY` runs. **Fix:** reword + add the shrink test. *(src: umbral-core.md CORE-51)*
112. [ ] **[LOW] umbral-core — `merge_dotenv` silently drops malformed `.env` lines** — a typo'd line quietly boots with defaults. **Fix:** warn with the line number. *(src: umbral-core.md CORE-52)*. An addition to this, we need support for env injected at runtime from other places ie I think AWS has credentials manager, so we need to make sure we provide a way for a developer to inject some env. This is a security feature
113. [ ] **[LOW] umbral-core — `Settings`' manual redacting `Debug` omits `trusted_proxy_hops`** — the field list already drifted once. **Fix:** add the field + a tripwire test. *(src: umbral-core.md CORE-53)*
114. [ ] **[LOW] umbral-core — `prompt::ask_target` panics (underflow) on input "0"** — `get(n - 2)` in debug builds. **Fix:** `checked_sub`. *(src: umbral-core.md CORE-54)*
115. [ ] **[LOW] umbral-core — dynamic-pool registry poison policy is asymmetric** — writes `.expect()`, reads `.ok()`, so the fail-open read panics later with a message blaming configuration. **Fix:** recover consistently (`PoisonError::into_inner`). *(src: umbral-core.md CORE-55)*
116. [ ] **[LOW] umbral-core — the Postgres-only SqlType set is duplicated and unpinned** — `check.rs::is_postgres_only` vs `SqliteBackend::map_type` panic arms. **Fix:** an exhaustive test pinning the two in agreement. *(src: umbral-core.md CORE-56)*
117. [ ] **[LOW] umbral-macros — `SCREAMING-KEBAB-CASE` is rejected by the allow-list although the transformer and a test implement it** — that arm is unreachable from the derive. **Fix:** add it to the allow-list + supported-styles message. *(src: umbral-macros.md MACROS-4)*
118. [ ] **[LOW] umbral-macros — `#[umbral(geometry|geography)]` silently reclassifies ANY field kind** — every sibling attribute errors on misuse. **Fix:** error (field-spanned) when the kind isn't a geometry kind. *(src: umbral-macros.md MACROS-5)*
119. [ ] **[LOW] umbral-macros — rustdoc + unknown-attribute messages advertise surfaces the derive doesn't have** — six one-line drifts; accepted-key lists rotted. **Fix:** refresh lists/messages. *(src: umbral-macros.md MACROS-6)*
120. [ ] **[LOW] umbral (facade) — the `codegen` re-export omits `pascal_case_from_table`** — `umbral-casing`'s README promises the facade surfaces what that crate provides. **Fix:** add the re-export (one line) or narrow the README. *(src: umbral.md UMBRAL-1)*
121. [ ] **[LOW] umbral (facade) — `arch.md §2.1` promises escape hatches that don't exist** — `umbral::axum::*` and `umbral::db::query!` are not in the tree. **Fix:** rewrite the rows to the shipped surfaces (`umbral::web::*`, `QuerySet::raw`, `umbral::sqlx`). *(src: umbral.md UMBRAL-2)*
122. [ ] **[LOW] umbral (facade) — crate doc header still says `Status: M0`** — twelve releases later. **Fix:** delete or update to the current version. *(src: umbral.md UMBRAL-3)*
123. [ ] **[LOW] umbral-cli — generated Cargo.toml's registration hint uses `<project>-posts`** — `startplugin` and the READMEs use the bare name; uncommenting the hint fails a cargo name mismatch. **Fix:** drop the prefix in the hint. *(src: umbral-cli.md CLI-2)*
124. [ ] **[LOW] umbral-cli — generated doc comments describe a layout the scaffolder no longer writes** — tree omits `templates/login.html`/`styles/`/`static/`; `views/mod.rs` calls dashboard a future `account` module. **Fix:** generate the tree from the writer's file list; reword. *(src: umbral-cli.md CLI-3)*
125. [ ] **[LOW] umbral-cli — generated `.gitignore` ignores `Cargo.lock` for a binary application** — dependency graph not reproducible across clones. **Fix:** drop the line. *(src: umbral-cli.md CLI-4)*
126. [ ] **[LOW] umbral-casing — `pascal_case_from_ident` rustdoc contradicts itself and overclaims non-ASCII uppercasing** — the example shows `Api2 → Api2`. **Fix:** real contrasting pair; say "ASCII-uppercased". *(src: umbral-casing.md CASING-2)*
127. [ ] **[LOW] umbral-casing — non-ASCII behaviors and the deliberate from_ident/from_table divergence are untested** — the documented pass-through has no pin. **Fix:** four asserts (incl. `aPI2`). *(src: umbral-casing.md CASING-3)*
128. [ ] **[LOW] umbral-testing — sqlx default features re-enable `macros`/`migrate` the facade excludes everywhere else** — dev-dependency bloat + potential drift. **Fix:** `default-features = false` + minimal explicit features. *(src: umbral-testing.md TESTING-4)*
129. [ ] **[LOW] umbral-testing — `Factory` docstring claims the derive provides `Serialize`/`FromRow`** — they're sibling derives. **Fix:** reword; make the ignored example compile-tested. *(src: umbral-testing.md TESTING-5)*
130. [ ] **[LOW] umbral-admin — logout discards the session-destroy result** — a storage error still shows a logged-out redirect. **Fix:** log the error, still redirect. *(src: umbral-admin.md ADMIN-7)*
131. [ ] **[LOW] umbral-admin — bulk selection `parseInt`s row PKs** — breaks bulk actions/delete for String/Uuid PKs; numeric-leading strings can target the wrong row. **Fix:** send the raw checkbox value. *(src: umbral-admin.md ADMIN-8)*
132. [ ] **[LOW] umbral-admin — `dashboard_catalog` skips the view-level widget gate its sibling enforces** — view-gated widgets are listed, then 403 on fetch. **Fix:** one shared `can_view_widget` predicate for both sites. *(src: umbral-admin.md ADMIN-9)*
133. [ ] **[LOW] umbral-rest — under `NoPagination`, `count` means rows-returned and the 1000-row truncation is invisible** — inconsistent with other paginators. **Fix:** add a `truncated`/`has_more` marker; document `count` per style. *(src: umbral-rest.md REST-6)*
134. [ ] **[LOW] umbral-rest — three comments still call `AllowAny` the default permission** — the code's default is `ReadOnly`. **Fix:** update the comments. *(src: umbral-rest.md REST-7)*
135. [ ] **[LOW] umbral-auth — login collapses every non-`Overloaded` error into 401 with no log** — a DB outage presents as a wave of 401s with no signal. **Fix:** variant match — log + 500 for the rest. *(src: umbral-auth.md AUTH-4)*
136. [ ] **[LOW] umbral-auth — `FnAuthentication` Basic-auth doc example can't compile** — `authenticate::<U>` leaves `U` uninferable. **Fix:** pin the type in the example (edit lands in core's `auth_contract.rs`). *(src: umbral-auth.md AUTH-5; also core out-of-scope note)*
137. [ ] **[LOW] umbral-storage — S3 `exists()` maps 401/403 to `Ok(false)`** — auth/misconfig errors read as "object missing". **Fix:** 404→false; 401/403→`Backend` error. *(src: umbral-storage.md STORAGE-5)*
138. [ ] **[LOW] umbral-storage — `media_with_storage` rustdoc describes pre-gaps4 #18 behavior** — claims a ServeDir mount for custom backends; the builder mounts none. **Fix:** state proxy-only serving. *(src: umbral-storage.md STORAGE-6)*
139. [ ] **[LOW] umbral-realtime — worker's reconnect path loses events despite the `Last-Event-ID` comment** — `reconcile()` builds a new `EventSource` (no header sent). **Fix:** remember the last id, append it to the new URL; accept it as a query fallback server-side. *(src: umbral-realtime.md RT-3)*
140. [ ] **[LOW] umbral-realtime — `viaEventSource` fallback builds the SSE URL without encoding** — group names with `&`/`#` mis-subscribe on fallback browsers only. **Fix:** `encodeURIComponent` + assertion. *(src: umbral-realtime.md RT-4)*
141. [ ] **[LOW] umbral-realtime — `Target::send` swallows serialization failures into a null payload** — valid-looking events with meaningless data, no log. **Fix:** warn + skip (or return `Result`). *(src: umbral-realtime.md RT-5)*
142. [ ] **[LOW] umbral-sessions — `Messages::add`/`peek` still `unwrap_or_default()` on store errors** — the pattern `drain` was fixed to stop using. **Fix:** log + skip the write / return empty without writing. *(src: umbral-sessions.md SESS-5)*
143. [ ] **[LOW] umbral-sessions — `clearsessions` is store-blind** — sweeps the SQL table regardless of the installed store. **Fix:** `SessionStore::purge_expired()` (default no-op) or document DbStore-only. *(src: umbral-sessions.md SESS-6)*
144. [ ] **[LOW] umbral-sessions — the `Session` docstring describes an `id` that doesn't exist** — it's the SHA-256 of the raw token. **Fix:** rewrite. *(src: umbral-sessions.md SESS-7)*
145. [ ] **[LOW] umbral-tasks — a doc-comment was split across `Task` and `EnqueueOptions`** — rustdoc reads wrong on both. **Fix:** restore the comment blocks. *(src: umbral-tasks.md TASKS-7)*
146. [ ] **[LOW] umbral-tasks — cron schedules are evaluated in UTC, undocumented** — neither rustdoc nor `tasks.mdx` says so. **Fix:** one sentence in both. *(src: umbral-tasks.md TASKS-8)*
147. [ ] **[LOW] umbral-openapi — the spec's `required` omits the `col.default` exemption the server honors** — defaulted columns declared required. **Fix:** add `&& col.default.is_empty()` + a unit test. *(src: umbral-openapi.md OPENAPI-3)*
148. [ ] **[LOW] umbral-graphql — a transient read error silently drops a subscription event** — `.ok()??` collapses "row gone" and "read failed" into "skip". **Fix:** distinguish + log. *(src: umbral-graphql.md GRAPHQL-6)*
149. [ ] **[LOW] umbral-cache — read paths still swallow backend errors silently while writes log** — BROKEN-12's fix covered writes only; the trait doc names `get_bytes` explicitly. **Fix:** warn in both read paths. *(src: umbral-cache.md CACHE-2)*
150. [ ] **[LOW] umbral-cache — Redis rounds sub-second TTLs up to ≥1s; memory/SQLite are exact** — entries live longer on Redis. **Fix:** `PSETEX`/`SET PX` or document the rounding. *(src: umbral-cache.md CACHE-3)*
151. [ ] **[LOW] umbral-cache — plain `set` never prunes old tag membership (all backends)** — a later `bust_tag` of an old tag wrongly deletes the newer value (fails safe, never serve-stale). **Fix:** `untag(key)` from plain `set`, or document the constraint. *(src: umbral-cache.md CACHE-4)*
152. [ ] **[LOW] umbral-permissions — three DB probes swallow errors while the sibling warns and denies** — transient failures deny silently, unobservable. **Fix:** warn on each error arm (one shared helper to avoid re-drift). *(src: umbral-permissions.md PERM-1)*
153. [ ] **[LOW] umbral-permissions — rustdoc drift from the i64→String PK migration** — `has_perm` documented as `i64`; the shipped layer listed under "Deferred". **Fix:** refresh the docs. *(src: umbral-permissions.md PERM-2)*
154. [ ] **[LOW] umbral-tenants — an invalid stored `schema_name` collapses to `None` (= shared) instead of failing closed** — the model doc claims create-time validation that doesn't cover every path. **Fix:** sentinel/500 like `db_for`; validate on the write path or fix the doc. *(src: umbral-tenants.md TENANTS-2)*
155. [ ] **[LOW] umbral-email — the documented console opt-in doesn't work** — `ConsoleBackendInProduction` tells operators to set `UMBRAL_EMAIL_BACKEND=console`, but the guard only honors Dev/Test — the remediation loops. **Fix:** honor the env var in the guard, or reword the variant. *(src: umbral-email.md EMAIL-1)*
156. [ ] **[LOW] umbral-email — the SMTP transport is rebuilt per send (no connection reuse)** — TCP + TLS handshake every mail. **Fix:** build once when config resolves and cache it. *(src: umbral-email.md EMAIL-3)*
157. [ ] **[LOW] umbral-security — 404 responses miss every security layer** — plugin layers apply in Phase 5.5, the 404 fallback installs in Phase 5.6; the module doc promises "every response". **Fix:** install the fallback earlier or re-apply the header layers; otherwise fix the doc (core `app.rs` owns the ordering). *(src: umbral-security.md SEC-2)*
158. [ ] **[LOW] umbral-signals — the `tokio` dependency is unused by the library** — only a doc comment mentions it. **Fix:** delete the `[dependencies]` entry (dev-deps cover tests). *(src: umbral-signals.md SIG-1)*
159. [ ] **[LOW] umbral-logs — `RequestLog.ip` doc repeats core's off-by-one hops description** — code and tests resolve the `hops`-th entry from the right, not `(hops+1)`-th. **Fix:** reword here (upstream copies in core `settings.rs:152/:437` routed the same). *(src: umbral-logs.md LOGS-1)*
160. [ ] **[LOW] umbral-logs — `capture_layer`'s "skips the bookkeeping entirely" comment is false** — four header reads/allocations run before the exclusion return; the predicate is defined twice. **Fix:** move the check up; let `should_capture` own the predicate. *(src: umbral-logs.md LOGS-2)*
161. [ ] **[LOW] umbral-playground — `json_escape` is bare `serde_json` (no `</script>` escaping) while the docs promise breakout-proof inline script** — a dev-set `app_name` containing `</script>` breaks out. **Fix:** script-context escaping (or narrow both doc comments). *(src: umbral-playground.md PLAY-1)*
162. [ ] **[LOW] umbral-rls — module docs, comments, and `rls.mdx` describe behavior the crate no longer has** — test comments too. **Fix:** refresh all four sites. *(src: umbral-rls.md RLS-4)*
163. [ ] **[LOW] umbral-health — duplicate `HealthCheck` names silently collide in the readiness body** — `insert` overwrites while `all_ok` is separate: `/ready` can 503 with every listed check reading "ok". **Fix:** reject/rename duplicates at build. *(src: umbral-health.md HEALTH-1)*
164. [ ] **[LOW] umbral-analytics — no default exclusion prefixes (unlike umbral-logs)** — health checks, favicons, dev endpoints become pageviews once capture is on. **Fix:** a small default list (additive with `.exclude_path_prefix`). *(src: umbral-analytics.md ANALYTICS-2)*
165. [ ] **[LOW] umbral-analytics — key/host resolvers re-read `from_env` and `on_ready` ignores `ctx`** — programmatically-supplied settings silently no-op. **Fix:** prefer ambient settings (as email's entry 61). *(src: umbral-analytics.md ANALYTICS-3)*
166. [ ] **[LOW] umbral-livereload — the body-read failure arm silently returns an empty body** — a dev page can go blank with zero trace. **Fix:** warn and/or pass the original response through. *(src: umbral-livereload.md LIVE-3)*
167. [ ] **[LOW] repo — root `CHANGELOG.md` has no `[0.0.13]` section** — `[Unreleased]` still holds shipped items and its compare link points at v0.0.12. **Fix:** promote, relink, or declare `changelog/` canonical. *(src: review_4/repo-hygiene.md HYGIENE-3)*
168. [ ] **[LOW] repo — `STABILITY.md` is stale by two releases and claims CI enforcement that doesn't exist** — lines 28/48. **Fix:** bump to 0.0.13; reword to the real mechanism (or land with entry 29). *(src: review_4/repo-hygiene.md HYGIENE-4)*
169. [ ] **[LOW] repo — `crates/README.md` documents the pre-`ec8dda33` workspace layout** — `crates/target/`, `crates/Cargo.lock`; table omits two crates. **Fix:** three-line edit. *(src: review_4/repo-hygiene.md HYGIENE-5)*
170. [ ] **[LOW] repo — `scripts/create_db.sh` is gitignored yet referenced by an example README** — a fresh clone can't run the documented helper; the ignore protects no secret. **Fix:** commit the script (or drop the reference). *(src: review_4/repo-hygiene.md HYGIENE-6)*
171. [ ] **[LOW] repo — `deploy-docs.yml`'s yarn rationale is false and `documentation/` commits two lockfile families** — nothing declares a package manager. **Fix:** delete the pnpm files (or migrate CI), correct the comment. *(src: review_4/repo-hygiene.md HYGIENE-7)*
172. [ ] **[LOW] repo — `planning/REAL-GAPS.md` carries two contradicted claims** — a per-test DB rollback that doesn't exist (:35) and the dead `umbral-media` name (:27). **Fix:** correct both rows. *(src: review_4/repo-hygiene.md HYGIENE-8)*
173. [ ] **[LOW] repo — `arch.md:101` promises `test_with_pool(...)`, never shipped** — 0 grep hits. **Fix:** strike it or implement it; record the decision in the spec it cites. *(src: review_4/repo-hygiene.md HYGIENE-9)*
174. [ ] **[LOW] repo — credential-bearing actions run on floating tags and there is no dependabot config** — deploy SSH key + crates.io token recipients unpinned. **Fix:** pin third-party actions to full SHAs; add `.github/dependabot.yml`. *(src: review_4/repo-hygiene.md HYGIENE-10)*
175. [ ] **[LOW] repo — the root README advertises `umbral startapp`, removed in 0.0.13** — Replace with the shipped surface (`umbral startplugin` / `umbral plugin add`). *(src: review_4/repo-hygiene.md HYGIENE-11)*

176. [ ] **[MEDIUM] umbral-core (migrate) — `unique_together`/index declarations naming nonexistent columns are accepted and mint a corrupt constant-key unique index** — found while building `harness/backend`: `#[umbral(unique_together = [["follower_id", "following_id"]])]` on a model whose FK COLUMNS are `follower`/`following` (umbral names FK columns after the field, not `<field>_id`) produced `CREATE UNIQUE INDEX … ON follow ("follower_id", "following_id")` with no error at `makemigrations` or `migrate`; SQLite stored it as a non-column expression index whose key is identical for every row, so the **second** INSERT into the table always fails with a misleading sqlx `UniqueViolation` (the seed’s first 500-row bulk insert died at row 2). **Fix:** validate every `unique_together` / `indexes` entry against the model’s real column names during `makemigrations` — error naming the bad entry and the closest real column (the trap is copying Django-style `_id` names; the permissions plugin only works because its fields are literally named `user_id`/`group_id`). Repro: harness/backend commit + `makemigrations` on a fresh DB, then insert two rows. *(src: harness/backend, 2026-10-10)*

177. [ ] **[MEDIUM] examples/shop — `umbra.toml` is dead config (pre-rename filename)** — `Settings::from_env` reads **`umbral.toml`** (the rename updated the code, tests, docs, check hints and the scaffold); `examples/shop/umbra.toml` kept the old name, so nothing in it is ever read and shop silently runs on struct defaults + `.env` (which masks the dead file in this checkout — a fresh clone without `.env` boots an in-memory DB). **Fix:** `git mv examples/shop/umbra.toml examples/shop/umbral.toml` (its values agree with the live `.env`), or delete it. `examples/tracker/umbral.toml` and `umbral_website/umbral.toml` are already correct. Same rename-artifact class as the DB-ledger leftovers in the umbra→umbral memory. *(src: harness build, 2026-10-10)*

178. [ ] **[FEATURE] umbral-rls / umbral-admin — expose read-only RLS status widget and full inspection page on the admin dashboard** — `umbral-rls` applies policies at boot and reconciles against `pg_policies`, but operators have zero visibility inside `umbral-admin` (whether RLS is active vs skipped on SQLite, which tables are `ENABLE`/`FORCE`'d, what policies are live, or whether DB state drifted from declared policies). **Design (mirrors `umbral-tasks`'s optional `admin` feature + `umbral-admin`'s existing `AdminView` / `WidgetSection` / `Widget` surface):**
    - Add an optional `admin` feature on `umbral-rls` (default off or matching `umbral-tasks`) so apps without `umbral-admin` keep a slim dep graph.
    - **Snapshot seam (`RlsPlugin`):** expose a read-only `rls_status()` / `pg_policies` inspector returning backend state (`Active` on Postgres / `Skipped` on SQLite), managed tables (`enabled`, `forced`), declared policies (`table`, `name`, `action`, `using`, `with_check`), live `pg_policies` drift (missing, extra/undeclared, mismatched), and active GUC names.
    - **Dashboard widget (`umbral_rls::admin_widget() -> Widget`):** compact status card for the main admin dashboard showing backend badge, `tables enabled/forced`, declared vs live policy count, and a warning pill when drift or SQLite-skipped is detected, linking to the full page.
    - **Full admin page (`umbral_rls::admin_view() -> AdminView`, e.g. `/admin/security/rls/`):** composed of `WidgetSection`s — (1) summary KPIs (managed tables, forced count, policy count, drift count, backend), (2) read-only policy matrix table (table, policy name, `Action`, `USING` / `WITH CHECK` clauses, sync status vs `pg_policies`), (3) health & drift checks (table enabled with zero policies, `FORCE` missing, undeclared live policies, SQLite no-op warning).
    - **Security boundary:** strictly **read-only** (never allow editing/creating policy SQL from the UI — `CREATE POLICY` interpolates verbatim DDL); gate the view and widget on `is_superuser` (or an explicit permission codename) since policy expressions reveal schema and tenant-isolation rules.
    **Acceptance:** an app wires `.plugin(AdminPlugin::default().view(umbral_rls::admin_view()).widget(umbral_rls::admin_widget()))` (or equivalent registration) to get both the dashboard card and `/admin/security/rls/`, showing live sync/drift on Postgres and a clear "skipped on SQLite" state on SQLite; non-`admin` builds still pass `cargo check -p umbral-rls --no-default-features`. *(src: owner feature request, 2026-12-20)*

---

## INFO — observations from review_4 (not tracked; listed for the record)

- `umbral-core` CORE-57 — `cleaners::any_registered` fails open on a poisoned registry while siblings `expect`: on poison, all cleaners silently stop running. *(umbral-core.md)*
- `umbral-core` CORE-58 — backup restore asymmetry: a **missing** column binds NULL silently (older dump vs newer schema) while an **extra** column is a hard error; document the forward-compat intent or warn/count. *(umbral-core.md)*
- `umbral-core` CORE-59 — `plugin_security_missing` gates behavior by string-matching plugin names; a `Plugin::provides()`-style role tag would delete the coupling (audit_2 core-web #1 owns the warn-vs-error question). *(umbral-core.md)*
- `umbral-core` CORE-60 — `schema_qualified_table` resolves route context (Arc clone) per table reference; a per-query cache would trim it. *(umbral-core.md)*
- `umbral-macros` MACROS-7 — five hand-mirrored `*_inner` wrapper parsers (~20 lines each, differing only in the type name); collapse into one `wrapper_inner(ty, name, max_type_args)` next time one changes. *(umbral-macros.md)*
- `umbral` UMBRAL-4 — the `Post` fixture doc says "M3 retires it"; M3 shipped and the fixture stayed. *(umbral.md)*
- `umbral-casing` CASING-4 — `to_snake_case` allocates a `Vec<char>` + `len + 4` String; if ever touched, peekable iterator / `len * 3 / 2`. *(umbral-casing.md)*
- `umbral-testing` TESTING-6 — `request()` appends headers, so `set_default_header(CONTENT_TYPE, …)` + `post_json` sends two Content-Type values. *(umbral-testing.md)*
- `umbral-admin` ADMIN-10 — palette search runs one sequential query per viewable model per keystroke. *(umbral-admin.md)*
- `umbral-auth` AUTH-6 — password-reset is the only auth POST with no throttle at all. *(umbral-auth.md)*
- `umbral-auth` AUTH-7 — the email-verification code comparison is not constant-time. *(umbral-auth.md)*
- `umbral-storage` STORAGE-7 — `SizeLimitedStorage::put`/`put_stream` bypass the cap (`save_deferred_through` pre-checks today; defense-in-depth). *(umbral-storage.md)*
- `umbral-storage` STORAGE-8 — S3 module doc says `s3 0.35`; Cargo pins `rust-s3 0.37`. Another gaps6 #21-batch instance. *(umbral-storage.md)*
- `umbral-realtime` RT-6 — the inbound rate cap counts only text frames; binary frames bypass it (parse cost only). *(umbral-realtime.md)*
- `umbral-sessions` SESS-8 — routed core lead assessed: `DbStore::save` → `upsert()` inherits core's missing lifecycle, but `Session` has no M2M/validators/audit — no live impact; filed so entry 3's fix gets a session-side test. *(umbral-sessions.md)*
- `umbral-cache` CACHE-5 — `cache_page`'s key is delimiter-ambiguous (same class as gaps6 #13); practically unreachable. *(umbral-cache.md)*
- `umbral-permissions` PERM-3 — unused `_pool` parameter left from the P-series refactor. *(umbral-permissions.md)*
- `umbral-oauth` OAUTH-3 — Google's token exchange never checks the HTTP status; provider error detail never reaches logs. *(umbral-oauth.md)*
- `umbral-tenants` TENANTS-3 — per-table tenant lookup issues a per-request SELECT; cacheable. *(umbral-tenants.md)*
- `umbral-signals` SIG-2 — the module doc advertises bulk signals (`bulk_post_save`, `m2m_changed`) with no typed builders. *(umbral-signals.md)*
- `umbral-signals` SIG-3 — typed handlers don't receive the actor; the recommended `spawn` pattern silently loses it (`Null`). *(umbral-signals.md)*
- `umbral-signals` SIG-4 — `post_create_txn` fails closed on decode failure (rolls the create back) while every other hook warns/skips. *(umbral-signals.md)*
- `umbral-playground` PLAY-2 — `json_escape`'s error fallback is dead code that would silently blank the storage scope if ever reached. *(umbral-playground.md)*
- `umbral-analytics` ANALYTICS-4 — unused `serde` + `async-trait` dependencies. *(umbral-analytics.md)*
- `umbral-analytics` ANALYTICS-5 — every auto pageview is unattributed (`anonymous` distinct_id) and unfiltered. *(umbral-analytics.md)*
- `umbral-livereload` LIVE-4 — two independent dev gates for one fact (`is_dev()` vs `ctx.settings`). *(umbral-livereload.md)*
- `umbral-livereload` LIVE-5 — unused dependency `http = "1"`. *(umbral-livereload.md)*
- `repo` HYGIENE-12 — dated docs drift silently: `FEATURES.md:26` lists a dead `umbral-static plugin`; `llms.txt` predates 0.0.7–0.0.13. *(review_4/repo-hygiene.md)*
