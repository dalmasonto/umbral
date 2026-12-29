# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.13...umbral-v0.0.14) - 2026-12-29

### Added

- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(typegen)* expose the type each interface line writes, field by field
- *(admin)* search the audit log by actor, model or record
- *(plugin-contract)* a plugin states its own title
- *(orm)* refuse an update that changes a noedit column ([#104](https://github.com/dalmasonto/umbral/pull/104))
- *(admin)* deprecate the six template-dashboard builders
- *(core)* publish plugin_info() so a built app can describe its plugins
- *(orm)* add typed_timestamp_window for half-open timestamptz ranges
- *(core)* add DbPool stats, server_version and installed_extensions
- *(core)* add typescript_resolving to emit one model against the registry
- *(realtime,rest)* close gaps8 Batch 3 (#1, #2)
- *(orm)* close gaps8 Batch 2 (#16, #18, #19, #20)
- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)

### Fixed

- *(storage)* every backend refuses a key that leaves its root or prefix
- *(core)* explain a current-thread Postgres stall, never refuse work
- *(core)* fail fast when block_on_ready meets current-thread Postgres
- *(rls)* make the admin integration opt-in, and guard every plugin's defaults
- *(sessions,cache,realtime)* bound the Redis connect so an unreachable server errors fast
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(orm,migrate,rest)* typed temporal/uuid filters, FK migration order, max_length, cleaners on update_values, update_values_and_emit (gaps6 #22,#23,#27,#31,#32)
- *(gaps7)* close batch 19 (#117-#129: macros, facade, cli, casing, testing)
- *(gaps7)* close batch 14 (#53, #69, #70, #75, #108, #110, #115)
- *(orm)* decode prefetch hydration through column metadata

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- Merge main (3907e799) into chore/sqlx-0.9
- Merge commit '22ebfb72e8166abb8f31cdd4720c485cf3eb452c' into feat/plugin-title
- Merge commit '4e0d10f983befd188d6fb187798036a1135e261b' into feat/plugin-title
- Merge branch 'feat/admin-flip' into feat/plugin-title
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- Merge main (0d717625) into feat/admin-api-system
- Merge fix/rollout-0.0.14-tests (F2 narrowing and rustfmt) into fix/rc-0.0.14-security
- Merge fix/rollout-0.0.14-tests into fix/rc-0.0.14-security
- *(orm,rest,graphql,middleware)* zero-DOM JSON streaming, sync middleware, GraphQL cache/projection, and PG ANY() (improvments #4, #5, #6, #7)
- *(auth,db,rest)* request auth memo + user cache, batched RLS GUCs, and single-query/cursor REST pagination (improvments #1, #2, #3)
- *(orm)* bring typed-prefetch diagnostic benchmark helpers onto main
- *(orm)* re-land the typed prefetch
- typed prefetch (measured slower in the ORM wall)
- *(orm)* typed prefetch decodes related rows via FromRow

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.12...umbral-v0.0.13) - 2026-09-24

### Added

- *(orm)* AppBuilder::materialize wires after-commit computed-field refresh
- *(core,cache)* TaggedCache ambient contract for cross-plugin tagged caching
- *(core)* middleware registry — introspect active middleware by plugin and order
- *(oauth)* SPA-login ergonomics + boot-time safety checks (gaps4 #93)
- *(orm)* synchronous in-transaction after-create hooks (gaps4 #92)
- *(orm)* #[derive(New)] partial insert shape + impl Into<T> on create (gaps4 #88)
- *(orm-rest)* declarative relation-path owner scope. Closes gaps4 #78
- *(orm)* prefetch_map — batched reverse-FK with no declared field. Closes gaps4 #75
- *(orm)* re-export Relation and document the relation-trait scoping rule
- *(orm)* Relation<T> handle with single forward-FK resolution

### Other

- Merge feat/orm-relation-traversal into main: consolidate all gaps4 work

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.11...umbral-v0.0.12) - 2026-08-16

### Added

- *(transfer)* accept a custom JSON map file for `--map`
- *(transfer)* circular-FK deferral (phase 2)
- *(transfer)* --map django source mapping + parallel workers (phase 2)
- *(transfer)* resumable PK-preserving data-transfer engine (phase 1)
- *(inspectdb)* recover column defaults + auto_now/auto_now_add timestamps
- *(inspectdb)* --framework django prettifies FK column names
- *(orm)* #[umbral(precision, scale)] for numeric(N, M) decimals
- *(orm)* PostGIS geometry/geography spatial columns (feature-gated)
- *(orm)* typed base-column consts via mixin_cols! (gaps5 #105)
- *(orm)* reusable model bases via #[derive(ModelBase)] + #[umbral(flatten)]

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.10...umbral-v0.0.11) - 2026-08-02

### Added

- *(oauth)* from_settings + provider_opt construction (gaps4 #46)
- *(plugin-contract)* app-wide default authentication seam (gaps4 #42)
- *(plugin-contract)* autodiscovery for task handlers + plugin models (gaps4 #40)

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.9...umbral-v0.0.10) - 2026-07-15

### Added

- *(orm)* add raw_with bound-parameter escape hatch (gaps4 #25)
- *(cli)* add `umbral startcommand` and app-owned commands

### Fixed

- *(orm)* return the new PK in true shape from insert_form (gaps4 #26)
- *(admin)* write M2M selections inside the parent save transaction (gaps4 #14)
- *(codegen)* close 10 defects found by the pre-0.0.10 review sweep

### Other

- *(cli)* finish the codegen migration; collect commands once

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.8...umbral-v0.0.9) - 2026-07-14

### Other

- finish the schema conversion — 205 suites derive from the models (gaps3 #78)
- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.7...umbral-v0.0.8) - 2026-07-13

### Added

- *(graphql)* cursor pagination (Relay connections)
- *(orm)* private/secret field tiers, enforced in the ORM

### Fixed

- *(graphql)* add hide(), and move the hard denylist into core

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.6...umbral-v0.0.7) - 2026-07-12

### Added

- *(typegen)* #[derive(Dto)] — custom response types in the client (gaps3 #29.5)
- *(rest)* ResourceConfig::under — parent-scoped sub-resources (gaps3 #29.2)
- *(web)* Valid<T> + #[derive(Validate)] for request bodies (gaps3 #29.4)
- *(orm)* database views, regular and materialized (features #73)
- *(orm)* register_cleaner — custom per-field clean/validate hooks (features #83)
- *(orm)* AppBuilder::auto_models() — models register themselves (gaps3 #46)
- *(rest)* generate a typed TypeScript query client (umbral gen-client)
- *(app)* drain readiness on shutdown for zero-downtime rollouts
- *(health)* gate readiness on pending migrations
- *(orm)* generate TypeScript types from the model registry

### Fixed

- *(templates)* static() emitted &#x2f; instead of / — and it worked anyway (gaps3 #66)
- *(settings)* `umbral startproject` emitted a project that would not compile (gaps3 #64)
- *(permissions)* a UUID-keyed user was silently forbidden from everything (gaps3 #59)
- *(examples)* the scaffold generated an information leak into every new app (gaps3 #57)
- *(orm)* reject DST-ambiguous local times instead of shifting them
- *(app)* order plugins by the foreign keys their models declare

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.5...umbral-v0.0.6) - 2026-07-07

### Added

- *(migrate)* squashmigrations — non-destructive history collapse (gaps2 #100)
- *(core)* ApiError — a handler-facing error with From<ORM error> + IntoResponse (gaps3 #15)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.4...umbral-v0.0.5) - 2026-07-05

### Added

- *(db)* alias-aware begin_for / transaction_on (audit_2 core-app-config #5)
- *(config)* trusted-proxy client-IP resolution (audit_2 H9)
- *(admin)* has_codename / require_codename permission check

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-v0.0.1...umbral-v0.0.2) - 2026-06-26

### Other

- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- *(docs)* deploy the Specra docs site to GitHub Pages
- add per-crate READMEs for crates.io
