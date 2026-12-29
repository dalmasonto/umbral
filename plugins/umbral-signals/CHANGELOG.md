# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.13...umbral-signals-v0.0.14) - 2026-12-29

### Added

- *(orm,realtime,docs)* grouped conditional counts, to_identity fan-out, and doc/DTO cleanup (gaps6 #20, #21, #28, #29)

### Fixed

- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.12...umbral-signals-v0.0.13) - 2026-09-24

### Added

- *(orm)* synchronous in-transaction after-create hooks (gaps4 #92)

### Fixed

- *(orm)* redact signal_skip fields from full-row post_delete payloads

### Other

- *(signals)* reconcile post_delete docs + tests with full-row payload

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.11...umbral-signals-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.8...umbral-signals-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.5...umbral-signals-v0.0.6) - 2026-07-07

### Added

- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- *(signals)* drop the stale m2m_changed "Deferred past v1" bullet (audit_2 obs#12, gaps3 #27)
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.4...umbral-signals-v0.0.5) - 2026-07-05

### Other

- *(signals)* correct rustdoc — bulk methods fire bulk signals (audit_2 #12)

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-signals-v0.0.1...umbral-signals-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
