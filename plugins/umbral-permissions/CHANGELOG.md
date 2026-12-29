# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.13...umbral-permissions-v0.0.14) - 2026-12-29

### Added

- *(admin)* noedit is write-once; admin_create = false refuses creates

### Fixed

- *(core)* explain a current-thread Postgres stall, never refuse work
- *(core)* fail fast when block_on_ready meets current-thread Postgres
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- Merge main (3907e799) into chore/sqlx-0.9
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- Merge fix/rollout-0.0.14-tests (F2 narrowing and rustfmt) into fix/rc-0.0.14-security
- Merge fix/rollout-0.0.14-tests into fix/rc-0.0.14-security
- *(ci)* clear remaining Rust 1.100 clippy warnings across workspace

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.12...umbral-permissions-v0.0.13) - 2026-09-24

### Added

- *(orm)* [**breaking**] remove ergonomic .resolved(); the awaited accessor is the single access path

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.11...umbral-permissions-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(permissions,auth)* dedup the unauthenticated-rejection shape
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.8...umbral-permissions-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.6...umbral-permissions-v0.0.7) - 2026-07-12

### Added

- *(orm)* database views, regular and materialized (features #73)

### Fixed

- *(permissions)* a UUID-keyed user was silently forbidden from everything (gaps3 #59)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.5...umbral-permissions-v0.0.6) - 2026-07-07

### Added

- *(permissions)* object (row-level) permission primitive (gaps3 #28 P2)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Fixed

- *(permissions)* log the discarded has_perm DB error before denying (audit_2 P5, gaps3 #27)

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.4...umbral-permissions-v0.0.5) - 2026-07-05

### Added

- *(authz)* boot audit of ungated routes + permission-recording gated builders (audit_2 H19)

### Fixed

- *(permissions)* PK-agnostic perm layer + bounded perm fetch (audit_2 P4, P6)
- *(permissions)* deny deactivated accounts in the perm layer (audit_2 P3)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-permissions-v0.0.1...umbral-permissions-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
