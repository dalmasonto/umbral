# ORM Query Benchmark — 2026-12-29 00:30+03:00 (after `take_query_for` + `first()` + index-based `from_*_row_indexed` decode)

- **Date/time:** `2026-12-29T00:30:25+03:00`
- **Base commit:** `63ce7500` + index-based positional row decoding (`HydrateRelated::from_{sqlite,pg}_row_indexed` emitted by `#[derive(Model)]` for flat models)
- **Command:** `cargo test -p umbral-core --release --test orm_query_bench {orm_query_baseline,orm_query_profile} -- --ignored --nocapture` (3 rounds each)
- **Dataset:** SQLite file (`WAL`, `synchronous=NORMAL`), 200 `BenchAuthor` rows, 5,000 `BenchPost` rows (indexed `author_id`), 500 reps (fast) / 150 reps (500-row scan)

## 3-round comparison (`orm_query_baseline`)

| Benchmark | Original Baseline | Round 1 | Round 2 | Round 3 | **After Median** | vs Original |
|---|---:|---:|---:|---:|---:|---:|
| `1. Single PK lookup` (raw `query_as`) | 21.11 µs | 19.71 µs | 17.93 µs | 16.39 µs | **17.93 µs** | — |
| `1. Single PK lookup` (typed ORM) | 44.99 µs | 46.60 µs | 66.39 µs | 31.48 µs | **46.60 µs** | ~1.0× (noisy) |
| `2. Page 25 (id DESC)` (raw `query_as`) | 114.91 µs | 99.29 µs | 145.83 µs | 90.14 µs | **99.29 µs** | — |
| `2. Page 25 (id DESC)` (typed ORM) | 125.93 µs | 88.07 µs | 82.88 µs | 88.56 µs | **88.07 µs** | **1.43× faster** (beats raw `query_as`) |
| `3. Dynamic 25 rows` (`json` / `bytes`) | 118.22 / 86.13 µs | 140.35 / 117.16 µs | 139.70 / 122.80 µs | 99.11 / 97.39 µs | **139.70 / 117.16 µs** | — |
| `4. Scan 500 rows` (raw `query_as`) | 1844.64 µs | 1659.60 µs | 1722.82 µs | 1652.91 µs | **1659.60 µs** | — |
| `4. Scan 500 rows` (**typed ORM**) | **1879.60 µs** | **942.50 µs** | **1090.27 µs** | **960.98 µs** | **960.98 µs** | **1.96× faster** (1.73× faster than raw `query_as`, beats `dyn_bytes` 1009.64 µs) |
| `5. Filtered COUNT(*)` (raw / orm) | 22.20 / 17.95 µs | 15.09 / 16.23 µs | 17.21 / 16.92 µs | 19.60 / 21.94 µs | **17.21 / 16.92 µs** | ~1.06× |
| `6. select_related 25` (orm) | 221.74 µs | 229.04 µs | 279.03 µs | 200.49 µs | **229.04 µs** | — |
| `7. ORM to_sql() only` | 1.76 µs | 1.82 µs | 2.10 µs | 1.82 µs | **1.82 µs** | — |

## 3-round comparison (`orm_query_profile`)

| Benchmark | Original Baseline | After fast path (prev) | Round 1 | Round 2 | Round 3 | **After Median** |
|---|---:|---:|---:|---:|---:|---:|
| `B1. raw + index decode (500)` | 852.90 µs | 920.80 µs | 890.64 µs | 876.43 µs | 960.33 µs | **890.64 µs** |
| `B2. raw + FromRow name (500)` | 1637.35 µs | 1604.75 µs | 1562.50 µs | 1663.54 µs | 1678.48 µs | **1663.54 µs** |
| `B3. raw rows no decode (500)` | 709.33 µs | 785.69 µs | 738.68 µs | 754.09 µs | 798.22 µs | **754.09 µs** |
| `C2. BenchPost::objects().get` | 61.21 µs | 29.05 µs | 39.57 µs | 32.50 µs | 24.76 µs | **32.50 µs** (**1.88× faster**) |
| `C3. filter(ID.eq).first()` | 67.76 µs | 36.63 µs | 37.23 µs | 27.42 µs | 25.07 µs | **27.42 µs** (**2.47× faster**) |
| `D2. orm join_related (25)` | 288.54 µs | 289.16 µs | 240.58 µs | 271.18 µs | 269.66 µs | **269.66 µs** (**1.07× faster**) |
| `D3. orm select_related (25)` | 226.32 µs | 225.36 µs | 218.71 µs | 206.79 µs | 272.30 µs | **218.71 µs** |

## Honest engineering notes
- **Where we already beat raw `sqlx::query_as`:** 25-row page (`88.07 µs` vs `99.29 µs`) and 500-row scan (`960.98 µs` vs `1,659.60 µs` — **1.73× faster than raw `sqlx::query_as`** and **1.96× faster than before**).
- **Decode overhead alone on 500 rows:** dropped from `~909 µs` (`FromRow` name lookup) to `~137 µs` (positional `row.try_get(idx)`) — a **~6.6× faster decode step**.
- **Next step for reaching ~3.5× across single-row lookups & scans:**
  1. Cache the pre-rendered `SELECT <cols> FROM <table> WHERE <pk> = ? LIMIT 1` SQL string per model (`LazyLock`) to eliminate `sea_query` AST build/format on `get(ID.eq(x))` / `first()`.
  2. Flatten single-hop forward-FK `join_related` queries to avoid the derived subquery wrap and hydrate joined child columns positionally.
