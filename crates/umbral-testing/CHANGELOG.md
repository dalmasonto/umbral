# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-testing-v0.0.13...umbral-testing-v0.0.14) - 2026-12-29

### Fixed

- *(gaps7)* close batch 19 (#117-#129: macros, facade, cli, casing, testing)
- *(core,tenants,testing,repo)* close Batch 10 (gaps7 #44/#84/#85/#90/#93/#97/#98)
- *(cli,core,tasks,testing,livereload,analytics)* close Batch 9 (gaps8 #3, gaps7 #46/#83/#86-#89)
- *(core,admin,testing,ci)* close final gaps7 HIGHs (#3, #9, #10, #28, #29)

### Other

- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(ci)* clear remaining Rust 1.100 clippy warnings across workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-testing-v0.0.11...umbral-testing-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-testing-v0.0.8...umbral-testing-v0.0.9) - 2026-07-14

### Added

- *(testing)* derive the test schema from the models, and boot in one line

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-testing-v0.0.5...umbral-testing-v0.0.6) - 2026-07-07

### Other

- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-testing-v0.0.1...umbral-testing-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
