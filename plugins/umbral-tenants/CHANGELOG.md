# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.13...umbral-tenants-v0.0.14) - 2026-12-29

### Added

- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)

### Fixed

- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(core,tenants,testing,repo)* close Batch 10 (gaps7 #44/#84/#85/#90/#93/#97/#98)

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(ci)* clear remaining Rust 1.100 clippy warnings across workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.11...umbral-tenants-v0.0.12) - 2026-08-16

### Other

- *(cli)* add an example usage to every plugin command's help
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.9...umbral-tenants-v0.0.10) - 2026-07-15

### Fixed

- *(tenants)* audit-log the shared/tenant split at boot (gaps4 #11)

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.8...umbral-tenants-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.6...umbral-tenants-v0.0.7) - 2026-07-12

### Added

- *(orm)* database views, regular and materialized (features #73)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.5...umbral-tenants-v0.0.6) - 2026-07-07

### Added

- *(migrate)* squashmigrations — non-destructive history collapse (gaps2 #100)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.4...umbral-tenants-v0.0.5) - 2026-07-05

### Added

- *(tenants)* bind the resolved tenant to the caller via TenantMembership (audit_2 C3)

### Fixed

- *(oauth,tenants)* fail-closed tenant routing, error leak, email-verified allowlist (audit_2)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-tenants-v0.0.1...umbral-tenants-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
