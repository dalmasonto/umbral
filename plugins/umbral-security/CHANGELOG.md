# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.13...umbral-security-v0.0.14) - 2026-12-29

### Fixed

- *(security)* gaps9 #26,#40-#42 + #19 admin allow_server_columns
- *(security)* gaps9 #6,#9-#12,#24,#25,#27-#31 + #13 API halves
- *(security)* answer a rejected CSRF check in the client's format
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(admin,cache,oauth,rls,security,core)* close Batch 6 MEDIUM gaps
- *(auth,sessions,tasks,oauth,security,orm)* close gaps7 #2/#12/#22/#23/#26/#27 and gaps8 #9/#12/#13

### Other

- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- apply cargo fmt across touched crates
- *(security)* cut per-request allocations and header layers

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.12...umbral-security-v0.0.13) - 2026-09-24

### Other

- *(clippy)* auto-fix needless_borrow and misc across plugins

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.11...umbral-security-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.10...umbral-security-v0.0.11) - 2026-08-02

### Added

- *(security)* SecurityPlugin::csrf_exempt chainable shorthand (gaps4 #41)

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.8...umbral-security-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.7...umbral-security-v0.0.8) - 2026-07-13

### Other

- clippy --fix across the plugins

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.6...umbral-security-v0.0.7) - 2026-07-12

### Added

- *(security)* mark personalised responses no-store, private

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.5...umbral-security-v0.0.6) - 2026-07-07

### Added

- *(security)* SecurityConfig::production_hardened() one-call prod preset (audit_2 S1)

### Fixed

- *(security)* resolve the CSRF secret per request, not at wrap_router (audit_2 S3, gaps3 #27)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.4...umbral-security-v0.0.5) - 2026-07-05

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-security-v0.0.1...umbral-security-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
