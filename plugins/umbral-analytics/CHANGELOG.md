# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-analytics-v0.0.13...umbral-analytics-v0.0.14) - 2026-12-29

### Fixed

- *(logs,analytics)* skip the admin bundle's prefix, not the old static mount
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(cli,core,tasks,testing,livereload,analytics)* close Batch 9 (gaps8 #3, gaps7 #46/#83/#86-#89)

### Other

- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-analytics-v0.0.11...umbral-analytics-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-analytics-v0.0.9...umbral-analytics-v0.0.10) - 2026-07-15

### Fixed

- *(analytics)* scrub identifying segments from auto-pageview paths (gaps4 #22)

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-analytics-v0.0.8...umbral-analytics-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-analytics-v0.0.4...umbral-analytics-v0.0.5) - 2026-07-05

### Added

- *(analytics)* exclude sensitive path prefixes from pageview capture (audit_2 #4)

### Fixed

- *(analytics)* bound concurrent outbound sends (audit_2 plugin-observability #5)

### Other

- cargo fmt across the workspace

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-analytics-v0.0.1...umbral-analytics-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
