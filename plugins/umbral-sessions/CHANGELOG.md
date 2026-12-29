# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.13...umbral-sessions-v0.0.14) - 2026-12-29

### Added

- *(sessions)* SessionStore::active_count, how many sessions are live
- *(core,auth)* per-route timeouts and auth registration/token/password hardening (gaps6 #24, #25, #26, #30)
- *(sessions)* CachedDbStore -- signal-driven session cache

### Fixed

- *(security)* gaps9 #14,#15,#17,#32,#33,#35
- *(security)* gaps9 #1-#5,#16,#34 + #15 80-bit recovery codes
- *(sessions,cache,realtime)* bound the Redis connect so an unreachable server errors fast
- *(sessions)* revoke a user's other sessions on password change with Redis
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close batch 16 (#41, #43, #78, #81, #176, #177)
- *(core,email,rest,sessions,storage)* close Batch 8 MEDIUM gaps and add gaps7 #178
- *(auth,sessions,tasks,oauth,security,orm)* close gaps7 #2/#12/#22/#23/#26/#27 and gaps8 #9/#12/#13

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- rustfmt the default-widgets files
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(orm,rest,graphql,middleware)* zero-DOM JSON streaming, sync middleware, GraphQL cache/projection, and PG ANY() (improvments #4, #5, #6, #7)
- *(ci)* clear workspace clippy warnings under -D warnings
- apply cargo fmt across touched crates

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.12...umbral-sessions-v0.0.13) - 2026-09-24

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.11...umbral-sessions-v0.0.12) - 2026-08-16

### Fixed

- *(orm)* honor a caller .offset() in try_for_each; audit doc corrections
- *(sessions)* route DbStore::save through the ORM upsert

### Other

- *(cli)* add an example usage to every plugin command's help
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.8...umbral-sessions-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.7...umbral-sessions-v0.0.8) - 2026-07-13

### Other

- clippy --fix across the plugins

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.6...umbral-sessions-v0.0.7) - 2026-07-12

### Fixed

- *(permissions)* a UUID-keyed user was silently forbidden from everything (gaps3 #59)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.5...umbral-sessions-v0.0.6) - 2026-07-07

### Added

- *(admin)* warn on CSRF-exposing SameSite=None config (gaps3 #28 admin #5)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Fixed

- *(sessions)* emit session cookie beside an unrelated (CSRF) cookie

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.4...umbral-sessions-v0.0.5) - 2026-07-05

### Added

- *(sessions)* configurable cookie SameSite policy (audit_2 plugin-sessions #7)
- *(sessions)* absolute session-age cap alongside sliding expiry (audit_2 plugin-sessions #5)

### Fixed

- *(sessions)* route out-of-request set_data through the installed store (audit_2 plugin-sessions #6)
- *(migrate,sessions)* single-column index flips emit AddIndex, not a PG-broken AlterColumn (audit_2 plugin-sessions #4)
- *(sessions)* revocation works on every store via SessionStore::destroy_user (audit_2 H7)
- *(sessions)* hard-fail Prod boot on empty CookieStore secret (audit_2 H8)

### Other

- cargo fmt across the workspace

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.2...umbral-sessions-v0.0.3) - 2026-06-29

### Added

- *(sessions)* add revoke_user_sessions (log-out-everywhere primitive)

### Other

- Merge remote-tracking branch 'origin/main'
- *(auth)* add email_verified_at to stale auth_user DDLs in sessions/admin/rest tests

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-sessions-v0.0.1...umbral-sessions-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
