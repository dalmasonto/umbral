# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.13...umbral-auth-v0.0.14) - 2026-12-29

### Added

- *(auth)* opt-in magic-link login (gaps5 #14); close gaps5 #15,#53,#76,#101
- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(admin)* a model's singular and plural label come from one source (F2)
- *(admin)* noedit is write-once; admin_create = false refuses creates
- *(auth)* share the post-password-change revocation as one function
- *(core,auth)* per-route timeouts and auth registration/token/password hardening (gaps6 #24, #25, #26, #30)
- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)
- *(umbral-auth)* boot warning when no mailer wired outside Dev/Test

### Fixed

- *(security)* gaps9 #14,#15,#17,#32,#33,#35
- *(security)* gaps9 #1-#5,#16,#34 + #15 80-bit recovery codes
- *(gaps8)* close #45, #46, #49, #70, #97, #109, #134; archive #52, #53, #81, #82, #83, #119
- *(auth)* help text for a blank field says "Empty", not "NULL"
- *(auth)* run the password policy in createsuperuser
- *(sessions)* revoke a user's other sessions on password change with Redis
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(auth)* mark token and challenge digests #[umbral(secret)]
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close final 4 MEDIUMs in batch 17 (#32, #39, #40, #47)
- *(auth,sessions,tasks,oauth,security,orm)* close gaps7 #2/#12/#22/#23/#26/#27 and gaps8 #9/#12/#13
- *(security,orm,rls)* close gaps7 #1/#13/#21/#45 and gaps8 #4/#6/#7/#8/#10/#11/#14

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(auth,db,rest)* request auth memo + user cache, batched RLS GUCs, and single-query/cursor REST pagination (improvments #1, #2, #3)
- apply cargo fmt across touched crates
- *(umbral-auth)* prove app template override wins over shipped email copy

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.12...umbral-auth-v0.0.13) - 2026-09-24

### Added

- *(auth,tasks,email)* task-backed and umbral-email-delegating auth mailers
- *(auth)* make the password-reset link path operator-configurable

### Fixed

- *(macros,auth)* single-source choices serde, guard m2m skip, add app_url

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.11...umbral-auth-v0.0.12) - 2026-08-16

### Added

- *(auth)* resetforeignpasswords targets the plugin's user model
- *(auth)* resetforeignpasswords — neutralize unverifiable password hashes
- *(auth)* built-in auth endpoints accept form bodies too (JsonOrForm)
- *(auth)* opt-in reverse-FK list traversal in the user template context

### Fixed

- *(auth)* route session resolution through the store-aware helper

### Other

- *(cli)* add an example usage to every plugin command's help
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(review_3)* fix doc-drift/placement items + re-mark closed candidates
- *(permissions,auth)* dedup the unauthenticated-rejection shape
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.10...umbral-auth-v0.0.11) - 2026-08-02

### Added

- *(auth)* AuthPlugin::new() — no more turbofish (gaps4 #45)
- *(auth)* validate email format at every entry point (gaps4 #35)
- *(auth)* 202 endpoints return a {"detail": ...} body (gaps4 #33)

### Fixed

- *(playground)* schema tab shows real per-field metadata (gaps4 #34)
- *(auth)* logout revokes the presented bearer token (gaps4 #32)

### Other

- fmt rewrap in json_surface test + GitNexus index-count stamps

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.9...umbral-auth-v0.0.10) - 2026-07-15

### Fixed

- *(auth,cache,realtime)* coalesce writes, cap page cache, bound broker

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.8...umbral-auth-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.7...umbral-auth-v0.0.8) - 2026-07-13

### Other

- clippy --fix across the plugins

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.6...umbral-auth-v0.0.7) - 2026-07-12

### Added

- *(rest)* generated session client — login/logout/me, discovered from the spec
- *(auth)* publish the session user id to the DB connection for RLS

### Other

- *(auth)* reject gaps3 #63 — the framework must not design your login page
- *(auth)* rescue an orphaned TDD spec for server-rendered auth pages (gaps3 #63)
- *(auth)* idioms page, and the RequireAuth extractor it needed (gaps3 #37)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.5...umbral-auth-v0.0.6) - 2026-07-07

### Added

- *(auth)* log in with username OR email; real password hash for social accounts
- *(orm)* #[umbral(trim)] / #[umbral(lowercase)] field normalization (gaps3 #34)
- *(auth)* change_password + POST {prefix}/change-password default route (gaps3 #20)
- *(auth)* RequireStaff extractor — staff-gate any handler, typed uid (gaps3 #18)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Fixed

- *(auth)* store + match usernames and emails case-insensitively (gaps3 #33)

### Other

- *(auth)* lock built-in privileged fields vs mass-assignment (#28 orm #3)
- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- *(auth)* canonical rustfmt for extractors.rs (RequireStaff)
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.4...umbral-auth-v0.0.5) - 2026-07-05

### Added

- *(signals)* #[umbral(signal_skip)] strips fields from signal payloads (audit_2 core-app-config #10)
- *(auth)* bound argon2 concurrency to prevent hashing-flood OOM (audit_2 plugin-auth #4)
- *(config)* trusted-proxy client-IP resolution (audit_2 H9)
- *(orm)* #[umbral(privileged)] — default-deny mass assignment on write paths (audit_2 H3)

### Fixed

- *(auth)* register JSON auth routes at both slash forms (gaps3 #11)
- *(auth)* close enumeration timing oracle, error leaks, mailer secret print (audit_2)

### Other

- cargo fmt across the workspace

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.2...umbral-auth-v0.0.3) - 2026-06-29

### Added

- *(auth)* give AuthMailer the email kind + params for per-type customization
- *(auth)* form-action auth endpoints (form in, 303 redirect out) via with_form_routes
- *(auth)* ship overridable Jinja templates for the auth pages
- *(auth)* opt-in require_verified_email (auto-send on register, block login)
- *(auth)* OpenAPI path items for verify/resend/forgot/reset
- *(auth)* JSON verify/resend/forgot/reset endpoints under the REST base path
- *(auth)* password forgot/reset core (token issue + reset with revoke)
- *(auth)* email-verification core flow (code issue + verify)
- *(auth)* expose reusable umbral_auth::logout used by both surfaces
- *(auth)* challenge generation, hashing, and lifecycle helpers
- *(auth)* pluggable AuthMailer seam with ConsoleMailer default
- *(auth)* add email_verified_at + AuthChallenge model

### Fixed

- *(auth)* throttle email actions + log reset revocation failures
- *(auth)* atomic email verification + brute-force/variant test hardening
- *(auth)* atomic server-side increment for AuthChallenge::bump_attempts
- *(auth)* silence dead_code on active_mailer; smoke-test ConsoleMailer

### Other

- Merge remote-tracking branch 'origin/main'
- *(auth)* correct status codes, revocation/timing claims, flash-session framing
- Revert "feat(auth): ship overridable Jinja templates for the auth pages"
- *(auth)* cover JSON password-reset + verified-resend; doc reset_url_base host trust

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-auth-v0.0.1...umbral-auth-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
