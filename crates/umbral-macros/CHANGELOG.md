# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.13...umbral-macros-v0.0.14) - 2026-12-29

### Added

- *(orm)* #[umbral(nolink)] marks a file or image field that takes an upload only
- *(admin)* noedit is write-once; admin_create = false refuses creates
- *(admin)* name plugins and unlabelled models in words, and default the icon to a table
- *(admin,logs)* bundle local vendor assets, semantic badges, user avatars, and logs widgets (gaps8 #15, #27-#29)
- *(orm)* close gaps8 Batch 2 (#16, #18, #19, #20)
- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)

### Fixed

- *(security)* gaps9 #7,#8,#18,#20-#23,#37-#39 + #6 core half
- *(macros)* the display_icon tests and the docs name the default icon "table"
- *(workspace)* cap inventory below 0.3.26 (qnx unexpected_cfgs leak)
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(gaps7)* close batch 19 (#117-#129: macros, facade, cli, casing, testing)
- *(macros,casing,core)* close Batch 12 (gaps7 #34/#51/#52/#66/#91/#99/#100)
- *(core,graphql,macros,realtime)* close Batch 11 (gaps7 #54/#58/#59/#63/#65/#71/#94) and add gaps8 #26
- *(rest,graphql,realtime,macros,storage)* close gaps7 #14-#20 and #25
- *(orm)* decode prefetch hydration through column metadata

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(orm)* emit positional row decoding in #[derive(Model)] (1.96x faster 500-row scan, 1.73x faster than raw FromRow)
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- Merge main (e856bccf) into feat/admin-api
- Merge fix/rollout-0.0.14-tests into fix/rc-0.0.14-security
- *(auth,db,rest)* request auth memo + user cache, batched RLS GUCs, and single-query/cursor REST pagination (improvments #1, #2, #3)
- *(orm)* re-land the typed prefetch
- typed prefetch (measured slower in the ORM wall)
- *(orm)* typed prefetch decodes related rows via FromRow

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.12...umbral-macros-v0.0.13) - 2026-09-24

### Added

- *(orm)* [**breaking**] remove ergonomic .resolved(); the awaited accessor is the single access path
- *(orm)* cache-aware to-many accessors — serve prefetch_related with zero queries
- *(orm)* cache-aware to-one accessor — serves select_related with zero queries
- *(orm)* model-level presentation/query metadata shared across plugins (gaps4 #95)
- *(orm)* #[umbral(str = "{a} {b}")] per-instance display template (model __str__)
- *(macros)* multi-base composition for #[model(base = A, B, …)] (gaps4 #89)
- *(orm)* #[derive(New)] partial insert shape + impl Into<T> on create (gaps4 #88)
- *(orm)* #[model(base = X)] attribute macro for flat base embedding
- *(orm)* auto-emit Default/new() on #[derive(ModelBase)] bases
- *(macros)* add #[umbral::main] + umbral::Result (gaps4 #60)

### Fixed

- *(macros,auth)* single-source choices serde, guard m2m skip, add app_url

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace
- *(macros)* generated column-token module inherits model visibility
- Merge feat/orm-relation-traversal into main: consolidate all gaps4 work
- *(gaps4)* close #83 (choices/serde changelog+doc) + #84 (sqlx-skip guard message)

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.11...umbral-macros-v0.0.12) - 2026-08-16

### Added

- *(orm)* add NaiveDateTime field type (TIMESTAMP without time zone)
- *(orm)* honor #[sqlx(rename)] as a field's column name
- *(orm)* #[umbral(precision, scale)] for numeric(N, M) decimals
- *(orm)* PostGIS geometry/geography spatial columns (feature-gated)
- *(orm)* arbitrary-precision BigDecimal + sub-second Time fix + round-trip sweep
- *(orm)* reusable model bases via #[derive(ModelBase)] + #[umbral(flatten)]
- *(orm)* #[umbral(auto_uuid)] — generate a public v4 UUID on create

### Fixed

- *(macros)* match serde's kebab rename for edge-case underscores

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(worktree-agent-af5489d741ac3423e)* review_3 dedup batch
- *(macros)* correct Validate/Model attribute-vocabulary claim
- *(macros)* route inline PascalCase through to_pascal_case
- *(macros)* lift OneToOne→unique-FK rewrite to one classifier

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.10...umbral-macros-v0.0.11) - 2026-08-02

### Added

- *(plugin-contract)* autodiscovery for task handlers + plugin models (gaps4 #40)
- *(auth)* validate email format at every entry point (gaps4 #35)
- *(orm)* choices columns filter by the enum variant (gaps4 #39)

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.8...umbral-macros-v0.0.9) - 2026-07-14

### Other

- finish the schema conversion — 205 suites derive from the models (gaps3 #78)

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.7...umbral-macros-v0.0.8) - 2026-07-13

### Added

- *(orm)* private/secret field tiers, enforced in the ORM

### Other

- clippy --fix the mechanical warnings in core + macros

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.6...umbral-macros-v0.0.7) - 2026-07-12

### Added

- *(typegen)* #[derive(Dto)] — custom response types in the client (gaps3 #29.5)
- *(web)* Valid<T> + #[derive(Validate)] for request bodies (gaps3 #29.4)
- *(orm)* database views, regular and materialized (features #73)
- *(orm)* AppBuilder::auto_models() — models register themselves (gaps3 #46)
- *(tasks)* type-safe enqueue — #[task] generates a typed handle (gaps3 #48)
- *(orm)* model-level audit trail — #[umbral(audited)] (gaps3 #54)
- *(orm)* auto_user_add / auto_user — stamp who wrote the row (gaps3 #55)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.5...umbral-macros-v0.0.6) - 2026-07-07

### Added

- *(orm)* #[umbral(case_insensitive)] — DB-level case-insensitive columns (gaps3 #35)
- *(orm)* #[umbral(trim)] / #[umbral(lowercase)] field normalization (gaps3 #34)

### Fixed

- *(macros)* Choices decodes from VARCHAR columns on Postgres

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.4...umbral-macros-v0.0.5) - 2026-07-05

### Added

- *(signals)* #[umbral(signal_skip)] strips fields from signal payloads (audit_2 core-app-config #10)
- *(orm)* #[umbral(privileged)] — default-deny mass assignment on write paths (audit_2 H3)

### Fixed

- *(macros)* parse Form FK into target PK type, not i64 (audit #8)
- *(orm)* seal Masked<T> on the dynamic write path (audit_2 C1)

### Other

- *(macros)* refresh task_macro trybuild stderr for current rustc
- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-macros-v0.0.1...umbral-macros-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
