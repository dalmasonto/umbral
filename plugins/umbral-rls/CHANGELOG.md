# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.13...umbral-rls-v0.0.14) - 2026-12-29

### Added

- *(admin)* a table widget column says what it holds (ColumnKind), and TableColumn is non_exhaustive
- *(plugin-contract)* a plugin states its own title
- *(rls,admin)* close gaps7 #178 read-only RLS admin surface and fix CI test flakes

### Fixed

- *(security)* gaps9 #26,#40-#42 + #19 admin allow_server_columns
- *(security)* gaps9 #6,#9-#12,#24,#25,#27-#31 + #13 API halves
- *(rls,admin)* name a custom view where the single-page admin serves it
- *(core)* explain a current-thread Postgres stall, never refuse work
- *(core)* fail fast when block_on_ready meets current-thread Postgres
- *(rls)* make the admin integration opt-in, and guard every plugin's defaults
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(gaps7)* close batch 14 (#53, #69, #70, #75, #108, #110, #115)
- *(admin,cache,oauth,rls,security,core)* close Batch 6 MEDIUM gaps
- *(security,orm,rls)* close gaps7 #1/#13/#21/#45 and gaps8 #4/#6/#7/#8/#10/#11/#14

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- Merge feat/plugin-title (a plugin states its own title, P2)
- Merge main (1e897f37) into wip/codex-table-kind
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(rls)* read the RLS page through the views API
- Merge fix/rollout-0.0.14-tests (F2 narrowing and rustfmt) into fix/rc-0.0.14-security
- *(orm,rls)* apply rustfmt to the array, text-type and RLS test code
- Merge fix/rollout-0.0.14-tests into fix/rc-0.0.14-security
- *(rls)* re-apply policies instead of a second App::build

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.11...umbral-rls-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.8...umbral-rls-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.6...umbral-rls-v0.0.7) - 2026-07-12

### Added

- *(auth)* publish the session user id to the DB connection for RLS

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.5...umbral-rls-v0.0.6) - 2026-07-07

### Fixed

- *(rls)* drop policies no longer declared on reapply (gaps3 #28 R5)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.4...umbral-rls-v0.0.5) - 2026-07-05

### Added

- *(db,rls)* per-request RLS GUC via pool hook, no cross-request leak (C2 pt.2)

### Fixed

- *(rls)* FORCE row-level security + fail closed on SQLite (audit_2 C2 pt.1)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-rls-v0.0.1...umbral-rls-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
