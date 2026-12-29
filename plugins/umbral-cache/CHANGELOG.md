# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.13...umbral-cache-v0.0.14) - 2026-12-29

### Fixed

- *(sessions,cache,realtime)* bound the Redis connect so an unreachable server errors fast
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(admin,cache,oauth,rls,security,core)* close Batch 6 MEDIUM gaps

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(cache)* scope the Redis clear test to its own key prefix

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.12...umbral-cache-v0.0.13) - 2026-09-24

### Added

- *(core,cache)* TaggedCache ambient contract for cross-plugin tagged caching
- *(cache)* redis backend tag index + bust_tag
- *(cache)* sqlite backend tag index + bust_tag
- *(cache)* tagged get_or_compute + bust_tag primitive (memory backend)

### Fixed

- *(cache)* guard media-access store against a bust write-skew (gaps6 #12)
- *(cache)* redis tag-index reverse-prune on delete/clear/retag (gaps6 #11)
- *(cache)* sqlite tag-index pruning + swallow-with-warn parity
- *(cache)* dedupe TTL calc + prune stale tag-index entries

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace
- *(cache)* bound BustLog per-tag map to prevent unbounded growth (gaps6 #19)

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.11...umbral-cache-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.9...umbral-cache-v0.0.10) - 2026-07-15

### Fixed

- *(auth,cache,realtime)* coalesce writes, cap page cache, bound broker
- *(cache,storage,rest)* scoped Redis clear; media warning; doc drift

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.8...umbral-cache-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.5...umbral-cache-v0.0.6) - 2026-07-07

### Fixed

- *(cache)* bypass shared cache on Proxy-Authorization + Vary identity (audit_2 realtime#1, gaps3 #27)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.4...umbral-cache-v0.0.5) - 2026-07-05

### Fixed

- *(cache)* bypass shared page cache for Authorization + private/no-cache (audit_2 H26)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-cache-v0.0.1...umbral-cache-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
