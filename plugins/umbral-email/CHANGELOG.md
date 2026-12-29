# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.13...umbral-email-v0.0.14) - 2026-12-29

### Added

- *(auth)* opt-in magic-link login (gaps5 #14); close gaps5 #15,#53,#76,#101
- *(umbral-auth)* boot warning when no mailer wired outside Dev/Test

### Fixed

- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(core,email,rest,sessions,storage)* close Batch 8 MEDIUM gaps and add gaps7 #178
- *(core,email,graphql,rest,tasks)* close Batch 7 MEDIUM gaps (#42/#48/#49/#56/#60/#64/#73/#80)

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.12...umbral-email-v0.0.13) - 2026-09-24

### Added

- *(email)* pluggable EmailBackend trait — bring your own sender (features #91)
- *(auth,tasks,email)* task-backed and umbral-email-delegating auth mailers

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.11...umbral-email-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.8...umbral-email-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.7...umbral-email-v0.0.8) - 2026-07-13

### Other

- clippy --fix across the plugins

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.4...umbral-email-v0.0.5) - 2026-07-05

### Fixed

- *(realtime,email)* redact Redis URL, default WS message cap, redacting Debug (audit_2)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-email-v0.0.1...umbral-email-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
