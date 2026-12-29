# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.13...umbral-graphql-v0.0.14) - 2026-12-29

### Added

- *(plugin-contract)* a plugin states its own title
- *(graphql)* add atomic nested mutations with 1:1, 1:N, M2M, and lookup_by support (gaps8 #25)

### Fixed

- *(security)* gaps9 #26,#40-#42 + #19 admin allow_server_columns
- *(security)* gaps9 #6,#9-#12,#24,#25,#27-#31 + #13 API halves
- *(gaps8)* close #45, #46, #49, #70, #97, #109, #134; archive #52, #53, #81, #82, #83, #119
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close batch 15 (#35, #38, #55, #62, #82, #96)
- *(core,graphql,macros,realtime)* close Batch 11 (gaps7 #54/#58/#59/#63/#65/#71/#94) and add gaps8 #26
- *(graphql)* return structured validation errors in extensions
- *(core,email,graphql,rest,tasks)* close Batch 7 MEDIUM gaps (#42/#48/#49/#56/#60/#64/#73/#80)
- *(rest,graphql,realtime,macros,storage)* close gaps7 #14-#20 and #25

### Other

- *(graphql,orm)* DataLoader zero delay, O(1) model_meta_for_table, typed IN binds
- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(orm,rest,graphql,middleware)* zero-DOM JSON streaming, sync middleware, GraphQL cache/projection, and PG ANY() (improvments #4, #5, #6, #7)
- apply cargo fmt across touched crates
- close two shared-state flakes the suite gate surfaced

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.12...umbral-graphql-v0.0.13) - 2026-09-24

### Added

- *(security)* boot check flags unscoped write surfaces (REST/GraphQL/storage) + ack markers

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.11...umbral-graphql-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.10...umbral-graphql-v0.0.11) - 2026-08-02

### Added

- *(plugin-contract)* app-wide default authentication seam (gaps4 #42)

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.9...umbral-graphql-v0.0.10) - 2026-07-15

### Added

- *(graphql)* row-level mutation scope via owned_by (gaps4 #9)

### Fixed

- *(graphql)* window reverse-FK child lists per parent (gaps4 #13)
- *(graphql)* carry per-request context across SSE and WebSocket (gaps4 #12)
- *(graphql)* apply a default query depth/complexity budget

### Other

- *(graphql)* rustfmt the gaps4 #12/#13 additions

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.8...umbral-graphql-v0.0.9) - 2026-07-14

### Fixed

- *(rest,graphql)* `private` is a read policy — it no longer blocks writes

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale
- *(graphql)* add the missing README and plugin docs page

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-graphql-v0.0.7...umbral-graphql-v0.0.8) - 2026-07-13

### Added

- *(graphql)* allow_private_if — the same unlock, one honest schema
