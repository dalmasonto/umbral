# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.13...umbral-rest-v0.0.14) - 2026-12-29

### Added

- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(orm)* #[umbral(nolink)] marks a file or image field that takes an upload only
- *(plugin-contract)* a plugin states its own title
- *(orm)* refuse an update that changes a noedit column ([#104](https://github.com/dalmasonto/umbral/pull/104))
- *(rest)* expose public nested_create/nested_update/nested_bulk_create helpers and ApiError for custom views
- *(realtime,rest)* close gaps8 Batch 3 (#1, #2)
- *(orm,rest)* support 1:1 nested objects and verify 5-level graph creation
- *(orm,rest)* add natural-key get-or-create for nested and bulk writes (gaps8 #24)

### Fixed

- *(security)* gaps9 #26,#40-#42 + #19 admin allow_server_columns
- *(security)* gaps9 #6,#9-#12,#24,#25,#27-#31 + #13 API halves
- *(rest)* a stored https link is served as the link, not as a media path (R1)
- *(rest)* refuse filters on hidden columns through a reverse relation
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(rest,ablation)* type-aware scope binding for numeric/UUID/string PKs and PG RLS bootstrap
- *(orm,migrate,rest)* typed temporal/uuid filters, FK migration order, max_length, cleaners on update_values, update_values_and_emit (gaps6 #22,#23,#27,#31,#32)
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close batch 14 (#53, #69, #70, #75, #108, #110, #115)
- *(core,email,rest,sessions,storage)* close Batch 8 MEDIUM gaps and add gaps7 #178
- *(core,email,graphql,rest,tasks)* close Batch 7 MEDIUM gaps (#42/#48/#49/#56/#60/#64/#73/#80)
- *(rest,graphql,realtime,macros,storage)* close gaps7 #14-#20 and #25

### Other

- *(rest)* skip unlocked_private/hidden allocs when no rules or private fields exist
- remove dead prefetch_row_to_json and apply_overrides_with_meta wrappers
- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- Merge main (adc654f1) into feat/admin-api
- Merge branch 'feat/admin-flip' into feat/plugin-title
- Merge main (f30083a3) into wip/codex-file-links-merged
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(orm,rest,graphql,middleware)* zero-DOM JSON streaming, sync middleware, GraphQL cache/projection, and PG ANY() (improvments #4, #5, #6, #7)
- *(auth,db,rest)* request auth memo + user cache, batched RLS GUCs, and single-query/cursor REST pagination (improvments #1, #2, #3)
- *(rest)* deflake superuser_sees_every_row on shared OnceCell DB
- *(ci)* allow result_large_err on public exists_or_404 (Rust 1.100)
- apply cargo fmt across touched crates
- *(rest)* isolate owner_or_read_only_scope's shared rows
- *(rest)* give private_unlock's mutating tests their own rows
- close two shared-state flakes the suite gate surfaced

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.12...umbral-rest-v0.0.13) - 2026-09-24

### Added

- *(orm)* model-level presentation/query metadata shared across plugins (gaps4 #95)
- *(orm)* lift nested-tree UPDATE reconciliation to umbral::orm::nested (gaps4 #91)
- *(rest)* read-side expand for reverse-FK + M2M relations. Closes gaps4 #72
- *(orm-rest)* declarative relation-path owner scope. Closes gaps4 #78

### Fixed

- *(rest)* object_scope check flags auto-exposed writable models
- *(merge)* derive Clone on nested_validation_errors FK-target models
- *(orm)* nested writes collect + drill down validation errors by path
- *(orm)* REST validation returns all field errors at once, not first-only

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace
- *(clippy)* auto-fix needless_borrow and misc across plugins
- Merge branch 'main' into feat/orm-heavy-relations
- Merge branch 'task/322-idor-object-scope'
- Merge feat/orm-relation-traversal into main: consolidate all gaps4 work

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.11...umbral-rest-v0.0.12) - 2026-08-16

### Added

- *(orm)* add NaiveDateTime field type (TIMESTAMP without time zone)
- *(rest)* spatial filter family for PostGIS columns (__dwithin, __bbox)
- *(orm)* #[umbral(precision, scale)] for numeric(N, M) decimals
- *(orm)* PostGIS geometry/geography spatial columns (feature-gated)
- *(orm)* arbitrary-precision BigDecimal + sub-second Time fix + round-trip sweep
- *(orm,rest)* .revealed()/.reveal([..]) — authorized reveal of hidden columns
- *(orm)* #[umbral(auto_uuid)] — generate a public v4 UUID on create

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(review_3)* fix doc-drift/placement items + re-mark closed candidates
- *(review_3)* mark addressed items; correct rest/realtime docs
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.10...umbral-rest-v0.0.11) - 2026-08-02

### Added

- *(plugin-contract)* app-wide default authentication seam (gaps4 #42)

### Fixed

- *(rest)* creates and bulk writes honor the object scope (gaps4 #37)
- *(rest)* bind RestrictIn scope values in the column's type

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.9...umbral-rest-v0.0.10) - 2026-07-15

### Added

- *(rest)* scaffold permission/auth/pagination/throttle classes

### Fixed

- *(cache,storage,rest)* scoped Redis clear; media warning; doc drift
- *(security)* close the confirmed review_3 critical/high findings
- *(codegen)* close 10 defects found by the pre-0.0.10 review sweep

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.8...umbral-rest-v0.0.9) - 2026-07-14

### Fixed

- *(rest,graphql)* `private` is a read policy — it no longer blocks writes

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.7...umbral-rest-v0.0.8) - 2026-07-13

### Added

- *(rest)* allow_private_if — the unlock #[umbral(private)] never had
- *(orm)* private/secret field tiers, enforced in the ORM

### Fixed

- *(graphql)* add hide(), and move the hard denylist into core

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.6...umbral-rest-v0.0.7) - 2026-07-12

### Added

- *(rest)* ResourceConfig::under — parent-scoped sub-resources (gaps3 #29.2)
- *(orm)* auto_user_add / auto_user — stamp who wrote the row (gaps3 #55)
- *(rest)* membership scoping — scope_async + ScopeDecision::RestrictIn
- *(rest)* configurable pagination + scheme-driven auth in the generated client

### Fixed

- *(permissions)* a UUID-keyed user was silently forbidden from everything (gaps3 #59)
- *(rest)* default JSON responses to Cache-Control: no-store (gaps3 #36)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.5...umbral-rest-v0.0.6) - 2026-07-07

### Added

- *(orm)* #[umbral(case_insensitive)] — DB-level case-insensitive columns (gaps3 #35)
- *(orm)* #[umbral(trim)] / #[umbral(lowercase)] field normalization (gaps3 #34)
- *(rest)* Permission .and()/.or() combinators + IsAuthenticatedOrReadOnly (gaps3 #22)
- *(rest)* ResourceConfig::owner_field — inject the owner from identity on create (gaps3 #16)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.4...umbral-rest-v0.0.5) - 2026-07-05

### Added

- *(config)* trusted-proxy client-IP resolution (audit_2 H9)
- *(rest)* object-level row scoping on built-in CRUD (audit_2 H1/P2)
- *(orm)* #[umbral(privileged)] — default-deny mass assignment on write paths (audit_2 H3)
- *(rest)* recursive N-level writable nested writes (gaps3 #9, #10)

### Fixed

- *(rest)* warn when an IP throttle runs without a trusted proxy (audit_2 H9 follow-up)
- *(rest)* boot warnings + block-list gates + no error-string leaks (audit_2)
- *(rest)* enforce hidden-strip, child perms, and a node cap on nested writes

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.2...umbral-rest-v0.0.3) - 2026-06-29

### Added

- *(rest)* publish base path into umbral::web::api_base at build
- *(rest)* make views([...]) read-only everywhere (405/OPTIONS/OpenAPI)

### Fixed

- *(rest)* list custom @actions in OpenAPI even without a declared schema

### Other

- Merge remote-tracking branch 'origin/main'

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-rest-v0.0.1...umbral-rest-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
