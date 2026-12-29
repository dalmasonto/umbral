# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.13...umbral-openapi-v0.0.14) - 2026-12-29

### Added

- *(orm)* #[umbral(nolink)] marks a file or image field that takes an upload only
- *(plugin-contract)* a plugin states its own title
- *(orm,realtime,docs)* grouped conditional counts, to_identity fan-out, and doc/DTO cleanup (gaps6 #20, #21, #28, #29)

### Fixed

- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close batch 14 (#53, #69, #70, #75, #108, #110, #115)

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- Merge main (adc654f1) into feat/admin-api
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.12...umbral-openapi-v0.0.13) - 2026-09-24

### Added

- *(orm)* cache-aware to-one accessor — serves select_related with zero queries
- *(orm)* model-level presentation/query metadata shared across plugins (gaps4 #95)
- *(orm)* #[umbral(str = "{a} {b}")] per-instance display template (model __str__)
- *(rest,openapi)* action_by — natural-key detail actions (gaps4 #80)

### Fixed

- *(macros,auth)* single-source choices serde, guard m2m skip, add app_url

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.11...umbral-openapi-v0.0.12) - 2026-08-16

### Added

- *(orm)* add NaiveDateTime field type (TIMESTAMP without time zone)
- *(orm)* #[umbral(precision, scale)] for numeric(N, M) decimals
- *(orm)* PostGIS geometry/geography spatial columns (feature-gated)
- *(orm)* arbitrary-precision BigDecimal + sub-second Time fix + round-trip sweep
- *(orm)* #[umbral(auto_uuid)] — generate a public v4 UUID on create

### Fixed

- *(openapi)* exclude hidden columns from generated filter parameters

### Other

- *(cli)* add an example usage to every plugin command's help
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.9...umbral-openapi-v0.0.10) - 2026-07-15

### Other

- *(cli)* finish the codegen migration; collect commands once

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.8...umbral-openapi-v0.0.9) - 2026-07-14

### Fixed

- *(rest,graphql)* `private` is a read policy — it no longer blocks writes

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.7...umbral-openapi-v0.0.8) - 2026-07-13

### Added

- *(rest)* allow_private_if — the unlock #[umbral(private)] never had
- *(orm)* private/secret field tiers, enforced in the ORM

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.6...umbral-openapi-v0.0.7) - 2026-07-12

### Added

- *(typegen)* #[derive(Dto)] — custom response types in the client (gaps3 #29.5)
- *(orm)* database views, regular and materialized (features #73)
- *(tasks)* type-safe enqueue — #[task] generates a typed handle (gaps3 #48)
- *(orm)* auto_user_add / auto_user — stamp who wrote the row (gaps3 #55)
- *(rest)* generated session client — login/logout/me, discovered from the spec
- *(rest)* gen-client emits one JS runtime + d.ts, and delegates realtime
- *(rest)* configurable pagination + scheme-driven auth in the generated client
- *(rest)* typed realtime subscriptions in the generated client
- *(rest)* typed create/update DTOs for the generated client
- *(rest)* generate a typed TypeScript query client (umbral gen-client)

### Fixed

- *(rest)* generated client 404'd on every get/update/delete
- *(rest)* type get/update/delete id per model, not a global union
- *(rest)* exclude hidden fields from generated row types

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.5...umbral-openapi-v0.0.6) - 2026-07-07

### Added

- *(orm)* #[umbral(case_insensitive)] — DB-level case-insensitive columns (gaps3 #35)
- *(orm)* #[umbral(trim)] / #[umbral(lowercase)] field normalization (gaps3 #34)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Fixed

- *(openapi)* add SRI to the pinned Swagger UI assets (audit_2 obs#9, gaps3 #27)

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.4...umbral-openapi-v0.0.5) - 2026-07-05

### Added

- *(orm)* #[umbral(privileged)] — default-deny mass assignment on write paths (audit_2 H3)

### Fixed

- *(openapi)* pin + make Swagger UI asset source configurable (audit_2 plugin-observability #9)
- *(openapi)* don't mount spec + Swagger UI in Prod by default (audit_2 H12)

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.2...umbral-openapi-v0.0.3) - 2026-06-29

### Added

- *(rest)* make views([...]) read-only everywhere (405/OPTIONS/OpenAPI)

### Fixed

- *(rest)* list custom @actions in OpenAPI even without a declared schema

### Other

- Merge remote-tracking branch 'origin/main'

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-openapi-v0.0.1...umbral-openapi-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
