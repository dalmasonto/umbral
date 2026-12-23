# gaps8 — findings from building on umbral (filed 2026-12-05)

Source: real-app usage. SISI × Soko FOMO (Rust + umbral plugins backend, Next.js frontend), built by a multi-agent team. Entries are things the app had to hand-roll or work around, where umbral could carry the weight.

Conventions (same as gaps7): `[ ]` = open. Numbers are stable identifiers; never renumber or reuse them. Append new entries at the END (max + 1). When closing, archive the full write-up to `planning/archive/gaps8-done.md` under the same number, and leave a one-line `[x] … — archived` stub in place.

---

1. [x] **[MEDIUM] umbral-rest — admin-style list endpoints can't be built on `RestPlugin` (no batched per-page hydration / aggregate annotations), and the docs read as "exposes everything"** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

2. [x] **[MEDIUM] umbral-realtime — identity resolution only sees handshake headers, so bearer-token apps can't authenticate browser WebSocket/SSE clients** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

3. [x] **[HIGH] umbral-cli (serve, Dev) — auto-migrate writes AND applies destructive migrations from whatever is on disk** — archived in `planning/archive/gaps8-done.md` (2026-12-20).
    - (4) Docs: never point a Dev-mode server at a shared DB or tree; run deployed and demo binaries from a clean checkout with `Environment::Prod` semantics.

    *(src: SISI soko_fomo, :8000 incident 2026-12-04, recovered from `.backups`)*

4. [x] **[MEDIUM] umbral-core (orm) — SQLite PK clash `1555` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

5. [x] **[LOW] umbral-core (orm) — unbounded `Model::objects().fetch()` is the path of least resistance and nothing flags it** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

6. [x] **[HIGH] umbral-core (db) — session variables not set on new PG connections' first query** — archived (`planning/archive/gaps8-done.md`)

7. [x] **[MEDIUM] umbral-rls — insert-only RLS policies emit invalid `USING`** — archived (`planning/archive/gaps8-done.md`)

8. [x] **[HIGH] umbral-core (orm) — `update_values` writes `Masked<T>` fields as plain text** — archived (`planning/archive/gaps8-done.md`)

9. [x] **[MEDIUM] umbral-core (orm) — `Aggregate::sum`/`avg` on integer columns fail to decode on Postgres** — archived (`planning/archive/gaps8-done.md`)

10. [x] **[LOW] umbral-core (orm) — unique violation in `update_values` not mapped to `UniqueViolation`** — archived (`planning/archive/gaps8-done.md`)

11. [x] **[MEDIUM] umbral-core (orm) — `count()` keeps `ORDER BY`, which Postgres refuses** — archived (`planning/archive/gaps8-done.md`)

12. [x] **[HIGH] umbral-oauth — OAuth auto-create toggle (`allow_auto_create`)** — archived (`planning/archive/gaps8-done.md`)

13. [x] **[MEDIUM] umbral-security — bearer-aware CSRF exemption (`csrf_exempt_bearer`)** — archived (`planning/archive/gaps8-done.md`)

14. [x] **[HIGH] umbral-admin — admin login unthrottled + missing `Retry-After`** — archived (`planning/archive/gaps8-done.md`)

15. [x] **[MEDIUM] umbral-admin — admin loads scripts from public CDNs with floating versions and no integrity checks** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

16. [x] **[MEDIUM] umbral-core (orm) — no ordering by a related model's column** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

17. [x] **[MEDIUM] umbral-core (orm) — audit table indexes on `(table_name, row_pk)` and `at`** — archived (`planning/archive/gaps8-done.md`)

18. [x] **[MEDIUM] umbral-core (orm) — audit table has no tenant or scope column (Medium for multi-tenant)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

19. [x] **[MEDIUM] umbral-core (orm) — audit log can't omit, redact, or erase sensitive fields (privacy law)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

20. [x] **[LOW] umbral-core (orm) — audit log can't record where a change came from** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

21. [x] **[LOW] umbral-core (orm) — `Choices` fields can't be optional** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

22. [x] **[LOW] umbral-auth — claims the table name `auth_token`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

23. [x] **[LOW] umbral-cli (migrate) — blocked destructive migration stops app startup** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

24. [x] **[FEATURE] umbral-core (orm/nested) / umbral-rest — idempotent nested & M2M object writes ("get-or-create by natural key") including inside `bulk_create`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

25. [x] **[FEATURE] umbral-graphql — nested mutation inputs (1:1 object, 1:N array, M2M ID/object array, forward-FK object with `lookup_by`)** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

26. [x] **[FEATURE] umbral-storage — cascade-delete attached files when a row is hard-deleted** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

27. [x] **[FEATURE] umbral-admin / umbral-macros — declarative semantic colors & Lucide icons for `Choices` enums and boolean/status fields** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

28. [x] **[FEATURE] umbral-logs / umbral-admin — pre-designed operational widgets bundled behind `umbral-logs`'s `admin` feature** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

29. [x] **[FEATURE] umbral-admin — declarative user avatar field binding on `AdminBranding`** — archived in `planning/archive/gaps8-done.md` (2026-12-20).

41. [ ] **[HIGH] umbral-core / umbral-macros — `inventory` ≥ 0.3.26 leaks `unexpected_cfgs` (`cfg(target_os = "qnx")`) into every crate that uses `#[derive(Model)]`, `#[derive(Dto)]` or `#[task]` (0.0.14 release-candidate fix; mitigated by a version cap, entry stays open until the cap can be lifted)** — rustc 1.96's check-cfg does not know `qnx` (the OS is spelled `nto`), so every consumer got one warning per model and `-D warnings` builds failed. Found by the 0.0.14 test sweep on `main@37fffbe9`: 727 clippy warnings, 2 `umbral-macros` trybuild failures, and both `umbral-cli` `scaffold_compiles` tests (`umbral startproject` followed by `cargo check` with warnings denied; the second one fails inside the generated plugin's own `models.rs`, i.e. user code).
    - Root cause: `inventory` 0.3.26 (2026-12-16) added `target_os = "qnx"` beside `nto` in a `cfg_attr` inside `__do_submit` (`inventory-0.3.27/src/lib.rs` ~L546). That cfg is evaluated in the expanding crate, and rustc raises `unexpected_cfgs` for macro-expanded cfgs against the **crate root**, so no attribute emitted by a derive or attribute macro can silence it. Probed with a two-crate repro (a tiny derive emitting `inventory::submit!`, `#![deny(unexpected_cfgs)]`): `#[allow(unexpected_cfgs)]` on a wrapping `const _`, `fn`, `mod`, on the macro call, nested, and on the user's own struct all still report 1 `qnx` diagnostic; only a crate-level `#![allow]` (or the consumer's `[lints.rust]`) gives 0, and so does `inventory =0.3.25`.
    - Repro: `cargo clippy --workspace --all-targets 2>&1 | grep -c 'qnx'`; or `cargo test -p umbral-cli --test scaffold_compiles -- --ignored`. 0.3.27, the newest at the time of writing (2026-12-17), still has the line, so `cargo update -p inventory` cannot help.
    - Fix shipped: `crates/umbral-core/Cargo.toml` declares `inventory = ">=0.3, <0.3.26"` (the only manifest that does), and `Cargo.lock` is at 0.3.25. Consumers who resolve their own lockfile get the same bound through `umbral-core`. Trade-off: a consumer whose own tree needs `inventory` ≥ 0.3.26 gets a resolver conflict; we sit on a macro-only crate that is a few releases old.
    - Remove when: `inventory` drops or fixes the `qnx` cfg, or rustc adds `qnx` to the known `target_os` values. Then lift the cap (the comment on the dependency line marks it) and re-run `tests/inventory_cfg_leak.rs` and `scaffold_compiles`. The right long-term fix is upstream (`inventory`'s `__do_submit`); filing the issue is outward-facing, so it is the human's call.
    - Release note: the `examples/*` lockfiles that pin `inventory` 0.3.27 are re-resolved on their next build; a `--locked` build against an old lock will fail until they are refreshed.
    - Test: `crates/umbral-macros/tests/inventory_cfg_leak.rs`: a pass fixture under `#![deny(unexpected_cfgs)]` that uses all three registering macros (Model, Dto, task), plus a compile-fail fixture proving a user's own `#[cfg(feature = "nope")]` is still the only diagnostic. The two `gap73_*` trybuild tests go green with their `.stderr` files unchanged.

    *(src: 0.0.14 test sweep, Alpha, 2026-12-23; design decision in room 194 #16366/#16370: the originally approved `#[allow]` wrapper was implemented and disproved by the probe)*

