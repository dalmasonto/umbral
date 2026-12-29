# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.13...umbral-logs-v0.0.14) - 2026-12-29

### Added

- *(admin)* the widget payload types are #[non_exhaustive] and built with new + setters ([#18052](https://github.com/dalmasonto/umbral/pull/18052))
- *(admin)* default dashboard widgets, an "At a glance" section that is never empty
- *(admin,logs)* bundle local vendor assets, semantic badges, user avatars, and logs widgets (gaps8 #15, #27-#29)

### Fixed

- *(logs,analytics)* skip the admin bundle's prefix, not the old static mount
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- Merge main (f9c60715, the admin flip) into feat/admin-default-widgets
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.11...umbral-logs-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(review_3)* fix doc-drift/placement items + re-mark closed candidates
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.8...umbral-logs-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.6...umbral-logs-v0.0.7) - 2026-07-12

### Fixed

- *(migrate)* a bad env prefix made `migrate` succeed against nothing (gaps3 #59/#60/#61)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.5...umbral-logs-v0.0.6) - 2026-07-07

### Added

- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.4...umbral-logs-v0.0.5) - 2026-07-05

### Added

- *(config)* trusted-proxy client-IP resolution (audit_2 H9)

### Fixed

- *(logs)* unforgeable user attribution + document min_status security gap
- *(logs)* bound the request-capture handle list to avoid OOM (audit_2 H13)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-logs-v0.0.1...umbral-logs-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
