# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.13...umbral-tasks-v0.0.14) - 2026-12-29

### Added

- *(orm,realtime,docs)* grouped conditional counts, to_identity fan-out, and doc/DTO cleanup (gaps6 #20, #21, #28, #29)
- *(umbral-tasks)* persist per-task timeout/backoff overrides (features #82)
- *(umbral-tasks)* run execution on Apalis behind TaskRow/PeriodicTask models

### Fixed

- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close batch 16 (#41, #43, #78, #81, #176, #177)
- *(gaps7)* close batch 15 (#35, #38, #55, #62, #82, #96)
- *(cli,core,tasks,testing,livereload,analytics)* close Batch 9 (gaps8 #3, gaps7 #46/#83/#86-#89)
- *(core,email,graphql,rest,tasks)* close Batch 7 MEDIUM gaps (#42/#48/#49/#56/#60/#64/#73/#80)
- *(auth,sessions,tasks,oauth,security,orm)* close gaps7 #2/#12/#22/#23/#26/#27 and gaps8 #9/#12/#13

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- *(deps)* move the standalone projects to sqlx 0.9
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(ci)* clear workspace clippy warnings under -D warnings
- *(umbral-tasks)* PG harness adds #82 override columns additively
- *(umbral-tasks)* per-task timeout/backoff + periodic priority coverage
- *(umbral-tasks)* record Apalis as the settled engine
- *(umbral-tasks)* soak drain (N tasks, exactly-once + FIFO)
- *(umbral-tasks)* two real tasks-worker processes claim exactly-once
- *(umbral-tasks)* make PG reclaim test deterministic (near-zero backoff)

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.12...umbral-tasks-v0.0.13) - 2026-09-24

### Added

- *(auth,tasks,email)* task-backed and umbral-email-delegating auth mailers

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.11...umbral-tasks-v0.0.12) - 2026-08-16

### Other

- *(cli)* add an example usage to every plugin command's help
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.10...umbral-tasks-v0.0.11) - 2026-08-02

### Added

- *(plugin-contract)* autodiscovery for task handlers + plugin models (gaps4 #40)

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.9...umbral-tasks-v0.0.10) - 2026-07-15

### Fixed

- *(tasks)* warn on unenforced enqueue timeout; disposition gaps4 tail

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.8...umbral-tasks-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.6...umbral-tasks-v0.0.7) - 2026-07-12

### Added

- *(tasks)* admin model for the schedules (gaps3 #49)
- *(tasks)* type-safe enqueue — #[task] generates a typed handle (gaps3 #48)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.5...umbral-tasks-v0.0.6) - 2026-07-07

### Added

- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.4...umbral-tasks-v0.0.5) - 2026-07-05

### Added

- *(orm,tasks)* FOR UPDATE SKIP LOCKED claim primitive (audit_2 plugin-storage-tasks #6)

### Fixed

- *(storage)* S3 active-content guard, upload cap, media symlink guard (audit_2 H25)

### Other

- *(tasks)* composite claim index on TaskRow (status, run_at) (audit_2 plugin-storage-tasks #5)
- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-tasks-v0.0.1...umbral-tasks-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
