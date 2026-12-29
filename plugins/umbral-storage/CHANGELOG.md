# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.13...umbral-storage-v0.0.14) - 2026-12-29

### Added

- *(storage)* prune-media removes the media_file rows of files that are gone
- *(admin)* Media files is named by its filename and shown read-only (MF2, MF3)
- *(orm)* a file field reads a value written before the rule and reports it invalid ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(storage)* code that treats a file value as a key skips a link
- *(admin)* noedit is write-once; admin_create = false refuses creates
- *(orm,realtime,docs)* grouped conditional counts, to_identity fan-out, and doc/DTO cleanup (gaps6 #20, #21, #28, #29)
- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)
- *(rls,admin)* close gaps7 #178 read-only RLS admin surface and fix CI test flakes

### Fixed

- *(security)* gaps9 #7,#8,#18,#20-#23,#37-#39 + #6 core half
- *(storage)* a file deleted with its record leaves no media_file row, as a removed one does (MF1, gaps8 #128)
- *(orm)* a URL-shaped value that is no valid link has no URL, and a key never starts or ends with whitespace (F2, F3)
- *(storage)* every backend refuses a key that leaves its root or prefix
- *(storage)* FsStorage never reads, stats, deletes or writes outside its root
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(core,email,rest,sessions,storage)* close Batch 8 MEDIUM gaps and add gaps7 #178
- *(core,admin,storage)* close gaps7 #4-#8, #11, and #24
- *(rest,graphql,realtime,macros,storage)* close gaps7 #14-#20 and #25
- *(security,orm,rls)* close gaps7 #1/#13/#21/#45 and gaps8 #4/#6/#7/#8/#10/#11/#14

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- *(storage)* moving the name flag to filename writes no migration for an upgrading app (MF2)
- *(storage)* the ledger row follows the blob when a delete is refused or the file is gone (MF1)
- Merge main (de9ab8cb) into feat/admin-api
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.12...umbral-storage-v0.0.13) - 2026-09-24

### Added

- *(storage)* media_invalidate_on — signal-driven cache busting
- *(storage)* media_access_staff + media_access_roles presets
- *(storage)* media_access_cached — cache-first per-caller decision
- *(storage)* Decision type for cached media access
- *(storage)* MediaCaller resolved from ambient auth
- *(security)* boot check flags unscoped write surfaces (REST/GraphQL/storage) + ack markers

### Fixed

- *(cache)* guard media-access store against a bust write-skew (gaps6 #12)
- *(orm)* typed QuerySet::delete() emits full-row post_delete when subscribed
- *(storage)* injective media-access cache key (gaps6 #13)

### Other

- *(storage)* media-access review follow-ups (identity/roles/bulk notes, delete test, gaps #12/#13)
- *(storage)* e2e media-access caching through the real GET route

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.11...umbral-storage-v0.0.12) - 2026-08-16

### Fixed

- *(storage)* drive S3 presign on the reactor, not a reactor-less executor (gaps4 #59)

### Other

- *(cli)* add an example usage to every plugin command's help
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(worktree-agent-a9890f0defa728beb)* review_3 dedup batch
- *(storage)* route FsStorage key-gen through neutralised_upload
- *(storage)* fix swapped accept()/max_size() doc comments
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.10...umbral-storage-v0.0.11) - 2026-08-02

### Added

- *(storage)* file→owner media schema + owner-only gate (gaps4 #57)
- *(storage)* signed media URLs + a gated proxy for non-FS backends (gaps4 #56, #58)
- *(storage)* identity-aware media gate + honest non-FS behaviour

### Fixed

- *(storage)* media access gate sees the percent-decoded key

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.9...umbral-storage-v0.0.10) - 2026-07-15

### Fixed

- *(storage)* don't mount a local ServeDir for a custom backend (gaps4 #18)
- *(cache,storage,rest)* scoped Redis clear; media warning; doc drift

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.8...umbral-storage-v0.0.9) - 2026-07-14

### Other

- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.7...umbral-storage-v0.0.8) - 2026-07-13

### Other

- clippy --fix across the plugins

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.6...umbral-storage-v0.0.7) - 2026-07-12

### Added

- *(storage)* built-in thumbnails behind the `images` feature (gaps3 #50)
- *(storage)* upload content-type allow-list (gaps3 #51)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.5...umbral-storage-v0.0.6) - 2026-07-07

### Added

- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.4...umbral-storage-v0.0.5) - 2026-07-05

### Added

- *(storage)* access-control hook for media serving (audit_2 plugin-storage-tasks #3)
- *(storage)* bound media-processing concurrency (audit_2 plugin-storage-tasks #4)

### Fixed

- *(storage)* S3 active-content guard, upload cap, media symlink guard (audit_2 H25)

### Other

- *(deps)* drop EOL rustls/hyper via rust-s3 0.37, patch audit findings (audit_2 H24)
- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-storage-v0.0.1...umbral-storage-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
