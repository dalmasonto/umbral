# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.13...umbral-realtime-v0.0.14) - 2026-12-29

### Added

- *(orm,realtime,docs)* grouped conditional counts, to_identity fan-out, and doc/DTO cleanup (gaps6 #20, #21, #28, #29)
- *(realtime,rest)* close gaps8 Batch 3 (#1, #2)

### Fixed

- *(sessions,cache,realtime)* bound the Redis connect so an unreachable server errors fast
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(core,graphql,macros,realtime)* close Batch 11 (gaps7 #54/#58/#59/#63/#65/#71/#94) and add gaps8 #26
- *(rest,graphql,realtime,macros,storage)* close gaps7 #14-#20 and #25

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(ci)* clear remaining Rust 1.100 clippy warnings across workspace

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.11...umbral-realtime-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(worktree-agent-a9890f0defa728beb)* review_3 dedup batch
- *(realtime)* share SSE/WS handshake authorization
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.10...umbral-realtime-v0.0.11) - 2026-08-02

### Added

- *(plugin-contract)* app-wide default authentication seam (gaps4 #42)
- *(realtime)* GroupPolicy is async — gate rooms on DB state (gaps4 #36)

### Other

- *(realtime)* fan-out shares one Arc'd payload + one render (gaps4 #38)

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.9...umbral-realtime-v0.0.10) - 2026-07-15

### Fixed

- *(auth,cache,realtime)* coalesce writes, cap page cache, bound broker

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.8...umbral-realtime-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.5...umbral-realtime-v0.0.6) - 2026-07-07

### Added

- *(realtime)* safe-by-default publish authz seam (gaps3 #28 realtime #2)

### Other

- *(realtime)* send presence:sync only to the joining conn (gaps3 #28 realtime #5)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.4...umbral-realtime-v0.0.5) - 2026-07-05

### Added

- *(realtime)* can_send policy hook for inbound message authz (audit_2 realtime #2)

### Fixed

- *(realtime)* default connection cap + per-connection message-rate cap (audit_2 realtime #4)
- *(realtime,email)* redact Redis URL, default WS message cap, redacting Debug (audit_2)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-realtime-v0.0.1...umbral-realtime-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
