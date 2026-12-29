# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.13...umbral-oauth-v0.0.14) - 2026-12-29

### Added

- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(plugin-contract)* a plugin states its own title

### Fixed

- *(security)* gaps9 #14,#15,#17,#32,#33,#35
- *(security)* gaps9 #1-#5,#16,#34 + #15 80-bit recovery codes
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(admin,cache,oauth,rls,security,core)* close Batch 6 MEDIUM gaps
- *(auth,sessions,tasks,oauth,security,orm)* close gaps7 #2/#12/#22/#23/#26/#27 and gaps8 #9/#12/#13

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- apply cargo fmt across touched crates

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.12...umbral-oauth-v0.0.13) - 2026-09-24

### Added

- *(oauth)* SPA-login ergonomics + boot-time safety checks (gaps4 #93)

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.11...umbral-oauth-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.10...umbral-oauth-v0.0.11) - 2026-08-02

### Added

- *(oauth)* from_settings + provider_opt construction (gaps4 #46)

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.9...umbral-oauth-v0.0.10) - 2026-07-15

### Fixed

- *(orm,oauth)* fail-closed IN filters; declare OAuth's sessions dep

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.8...umbral-oauth-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.5...umbral-oauth-v0.0.6) - 2026-07-07

### Added

- *(auth)* log in with username OR email; real password hash for social accounts
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Fixed

- *(auth)* store + match usernames and emails case-insensitively (gaps3 #33)
- *(oauth)* atomic create-user + create-social (gaps3 #28 OAU-4)

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.4...umbral-oauth-v0.0.5) - 2026-07-05

### Fixed

- *(oauth)* unknown provider key returns 404, not 500 (gaps3 #12)
- *(oauth,tenants)* fail-closed tenant routing, error leak, email-verified allowlist (audit_2)

### Other

- cargo fmt across the workspace

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.2...umbral-oauth-v0.0.3) - 2026-06-29

### Added

- *(auth)* add email_verified_at + AuthChallenge model

### Other

- Merge remote-tracking branch 'origin/main'

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-oauth-v0.0.1...umbral-oauth-v0.0.2) - 2026-06-26

### Other

- add health + oauth plugin pages, repoint their READMEs
- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
