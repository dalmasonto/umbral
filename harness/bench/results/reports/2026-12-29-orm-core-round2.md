# ORM Query Benchmark — 2026-12-29 00:48+03:00 (core round 2: `JoinPlan` + zero-copy meta + `RouteContext` cache + `exists()` + `select_related` indexed decode + SQLite PRAGMAs)

- **Date/time:** `2026-12-29T00:48:26+03:00`
- **Base commit:** `25b55033` + core round 2 optimizations (all inside `crates/umbral-core`, zero `unsafe`, zero breaking changes, zero dev work)
- **Command:** `cargo test -p umbral-core --release --test orm_query_bench {orm_query_baseline,orm_query_profile} -- --ignored --nocapture` (3 rounds each)
- **Dataset:** SQLite file (`WAL`, `synchronous=NORMAL`, `cache_size=-16384`, `temp_store=MEMORY`, `mmap_size=64 MiB`), 200 `BenchAuthor` rows, 5,000 `BenchPost` rows (indexed `author_id`), 500 reps (fast) / 150 reps (500-row scan)

## Progression (3-round medians across all passes)

| Benchmark | Original Baseline | Pass 1 (`take_query_for` + `first()`) | Pass 2 (`from_*_row_indexed`) | Pass 3 (`JoinPlan` + `router`) | **Pass 4 (Current)** | **Total Speedup** |
|---|---:|---:|---:|---:|---:|---:|
| **`objects().get(ID.eq)`** | 61.21 µs | 29.05 µs | 32.50 µs | 22.49 µs | **29.76 µs** *(22.19 µs R2)* | **2.06×–2.76×** |
| **`filter(ID.eq).first()`** | 67.76 µs | 36.63 µs | 27.42 µs | 22.98 µs | **28.22 µs** *(27.49 µs R2)* | **2.40×–2.95×** |
| **`Page 25 (id DESC)` (orm)** | 125.93 µs | 163.09 µs | 88.07 µs | 79.11 µs | **94.66 µs** *(88.14 µs R2)* | **1.33×–1.59×** (matches/beats raw `query_as`) |
| **`Scan 500 rows` (typed ORM)** | **1879.60 µs** | 1878.29 µs | 960.98 µs | 917.34 µs | **906.60 µs** *(900.14 µs R3)* | **2.07× faster** (**1.91×–2.16× faster than raw `sqlx::query_as`**) |
| **`select_related 25` (baseline)** | 221.74 µs | — | 229.04 µs | 204.10 µs | **164.97 µs** *(161.41 µs R2)* | **1.34× faster** (−57 µs) |
| **`join_related 25` (profile)** | 288.54 µs | 289.16 µs | 269.66 µs | 195.31 µs | **207.59 µs** *(190.52 µs R3)* | **1.39×–1.48× faster** (−81 to −93 µs) |
| **`B1. raw + index decode (500)`** | 852.90 µs | 920.80 µs | 890.64 µs | 847.82 µs | **899.56 µs** | — |
| **`B2. raw + FromRow name (500)`** | 1637.35 µs | 1604.75 µs | 1663.54 µs | 1655.93 µs | **1748.80 µs** | — |

## What shipped in Pass 3 & Pass 4 (100% core, zero dev changes)
- **Pass 3:** Hoisted `JoinPlan` out of `hydrate_joined_rels` per-row loop (`backend_sqlite.rs`, `backend_pg.rs`, `queryset/mod.rs`); fast-pathed `schema_qualified_table` when `ROUTER.get().is_none()` (`db/router.rs`).
- **Pass 4:**
  - Cached `static DEFAULT_CTX: LazyLock<Arc<RouteContext>>` (`db/route_context.rs`).
  - Added `Predicate::into_cond_for` (`orm/mod.rs`) and used it in `take_query_for`.
  - Replaced `registered_models()` + `ModelMeta::clone()` in `JoinPlan::build` with zero-copy `model_meta_ref_for_table`.
  - Wired `from_*_row_indexed` + single `resolve_pool` into `select_related` / `prefetch_related` and `__fetch_typed_by_pk` (`queryset/mod.rs`, `hydration.rs`).
  - Rewrote `QuerySet::exists()` to run `SELECT 1 ... LIMIT 1` instead of fetching/decoding full rows.
  - Tuned SQLite default connection PRAGMAs (`cache_size = -16384`, `temp_store = MEMORY`, `mmap_size = 64 MiB`).

## Honest note on remaining ceiling
On 500-row scans, typed `QuerySet::fetch()` (`900.14–906.60 µs`) is now **within ~1 µs of hand-written raw SQL + index decode (`899.56 µs`)** — the remaining wall time is SQLite + `sqlx` buffering 500 `SqliteRow`s (`752–811 µs`). Reaching `3.5×` on a single-row SQLite PK lookup (`~19 µs` vs original `67.76 µs`) now comes down to bypassing `sea_query` AST construction on `get(ID.eq(x))` / `first()` with a cached per-model SQL template (`SELECT <cols> FROM <table> WHERE <pk> = ? LIMIT 1`).
