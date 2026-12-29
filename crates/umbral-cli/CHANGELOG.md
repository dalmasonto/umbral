# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.13...umbral-cli-v0.0.14) - 2026-12-29

### Added

- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(storage)* prune-media removes the media_file rows of files that are gone
- *(cli)* startproject lists the default dashboard widgets
- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)
- *(umbral-cli)* scaffold auth email template starters

### Fixed

- *(security)* gaps9 #13 (core half), #19, #36
- *(security)* gaps9 #7,#8,#18,#20-#23,#37-#39 + #6 core half
- *(cli)* reserve prune-tokens and resetforeignpasswords for startcommand
- *(migrate)* a drop of a table the same run creates is not destructive
- *(gaps7)* close batch 19 (#117-#129: macros, facade, cli, casing, testing)
- *(gaps7)* close batch 18 (#92, #95, #102, #103, #104, #107, #109, #111, #116) + fix CLI AlreadyExists test
- *(gaps7)* close batch 15 (#35, #38, #55, #62, #82, #96)
- *(cli,core,tasks,testing,livereload,analytics)* close Batch 9 (gaps8 #3, gaps7 #46/#83/#86-#89)

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- Merge main (3907e799) into chore/sqlx-0.9
- rustfmt the default-widgets files
- *(deps)* scaffold sqlx 0.9 and raise the MSRV to Rust 1.94
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(orm,rest,graphql,middleware)* zero-DOM JSON streaming, sync middleware, GraphQL cache/projection, and PG ANY() (improvments #4, #5, #6, #7)

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.12...umbral-cli-v0.0.13) - 2026-09-24

### Added

- *(cli)* unified help + --version, and `umbral plugin add`
- *(cli)* startproject generates a Cargo workspace with [workspace.dependencies] (gaps4 #90)
- *(core,cli)* umbral::sqlx re-export + umbral doctor (gaps4 #65)

### Fixed

- *(cli)* a bare `help` after a scaffold command shows help, not a plugin
- *(cli)* dispatch scaffolders from the app-embedded CLI too
- *(macros,auth)* single-source choices serde, guard m2m skip, add app_url
- *(cli)* list the out-of-band scaffold commands in help

### Other

- *(cli)* remove the deprecated startapp command and scaffold_app
- *(cli)* lock the help⟺dispatch command invariant

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.11...umbral-cli-v0.0.12) - 2026-08-16

### Added

- *(transfer)* accept a custom JSON map file for `--map`
- *(cli)* grouped help, richer inspectdb help, and a clear framework-repo guard
- *(inspectdb)* --framework parity for rails, laravel, prisma
- *(transfer)* richer --map targets (Rails, Laravel, Prisma)
- *(transfer)* --map django source mapping + parallel workers (phase 2)
- *(transfer)* resumable PK-preserving data-transfer engine (phase 1)
- *(inspectdb)* gate struct-name stripping behind --with-table-names
- *(inspectdb)* --framework django prettifies FK column names
- *(inspectdb)* accept a source database argument

### Other

- *(cli)* trim the inspectdb note
- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(brand)* wire the umbral favicon into docs, website, playground, scaffold

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.10...umbral-cli-v0.0.11) - 2026-08-02

### Added

- *(core)* seed_on_serve + Dev autodetect on serve; adopt the seams (gaps4 #47)
- *(security)* SecurityPlugin::csrf_exempt chainable shorthand (gaps4 #41)

### Fixed

- *(cli)* reserve all built-in plugin names + docs for the startplugin merge
- *(cli)* scaffold — working login page + currency sweep

### Other

- *(cli)* merge startapp into startplugin + fix the broken plugin template
- *(cli)* startplugin README wires build_deferred + dispatch

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.9...umbral-cli-v0.0.10) - 2026-07-15

### Added

- *(rest)* scaffold permission/auth/pagination/throttle classes
- *(cli)* add `umbral startcommand` and app-owned commands

### Fixed

- *(codegen)* close 10 defects found by the pre-0.0.10 review sweep

### Other

- *(cli)* compile what the generators emit, in CI
- *(cli)* finish the codegen migration; collect commands once

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.8...umbral-cli-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.7...umbral-cli-v0.0.8) - 2026-07-13

### Fixed

- *(docs)* four dead links, one of them in every scaffolded project

### Other

- clippy --fix across the plugins
- *(cli)* compile the scaffold's output; warn on a source-checkout scaffold

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.6...umbral-cli-v0.0.7) - 2026-07-12

### Added

- *(scaffold)* a real design — compiled Tailwind, the umbral palette, docs links
- *(orm)* database views, regular and materialized (features #73)
- *(rest)* generate a typed TypeScript query client (umbral gen-client)
- *(migrate)* emit help text as a Postgres column comment
- *(orm)* generate TypeScript types from the model registry

### Fixed

- *(settings)* `umbral startproject` emitted a project that would not compile (gaps3 #64)
- *(migrate)* a bad env prefix made `migrate` succeed against nothing (gaps3 #59/#60/#61)
- *(examples)* the scaffold generated an information leak into every new app (gaps3 #57)
- *(app)* fire on_ready when the app is up, not when it is built

### Other

- *(scaffold)* a new project talks about itself, not about the generator

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.5...umbral-cli-v0.0.6) - 2026-07-07

### Added

- *(migrate)* squashmigrations — non-destructive history collapse (gaps2 #100)
- *(app)* AppBuilder::auto_migrate_on_serve() — serve-only migrate lifecycle (gaps3 #23)

### Fixed

- *(cli)* run project-free commands (maskkeygen) directly instead of forwarding
- *(cli)* scaffold a random per-project dev secret_key (audit_2 macros-cli#7, gaps3 #27)

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.4...umbral-cli-v0.0.5) - 2026-07-05

### Added

- *(cli)* refuse destructive migrations at apply without --allow-destructive (audit_2 core-migrate #6)
- *(migrate)* autodetect unique_together / composite-index changes (audit_2 core-migrate #10 follow-up)
- *(cli)* forward 'umbral <cmd>' to 'cargo run -- <cmd>'

### Fixed

- *(cli)* warn on maskkeygen private-key stdout (audit #4)
- *(scaffold)* harden generated project defaults (audit #1/#3/#5)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-cli-v0.0.1...umbral-cli-v0.0.2) - 2026-06-26

### Added

- *(cli)* scaffold projects with crates.io version deps, not git

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
