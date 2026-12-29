# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-health-v0.0.13...umbral-health-v0.0.14) - 2026-12-29

### Fixed

- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-health-v0.0.11...umbral-health-v0.0.12) - 2026-08-16

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(branding)* retire batteries-included for declarative plus modularity motto

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-health-v0.0.8...umbral-health-v0.0.9) - 2026-07-14

### Other

- install snippets say `cargo add`, so they cannot go stale

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-health-v0.0.6...umbral-health-v0.0.7) - 2026-07-12

### Added

- *(app)* drain readiness on shutdown for zero-downtime rollouts
- *(health)* gate readiness on pending migrations

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-health-v0.0.4...umbral-health-v0.0.5) - 2026-07-05

### Fixed

- *(health)* don't leak raw DB error into unauthenticated /ready body (audit_2 #3)

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-health-v0.0.1...umbral-health-v0.0.2) - 2026-06-26

### Other

- add health + oauth plugin pages, repoint their READMEs
- link READMEs to the documentation site
- remove Django framing across the codebase
