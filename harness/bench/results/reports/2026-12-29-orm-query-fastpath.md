# ORM Query Benchmark — 2026-12-29 00:26+03:00 (after `take_query_for` + `first()` fast path)

- **Date/time:** `2026-12-29T00:26:35+03:00`
- **Commit base:** `f4b9e614` + gaps8 batch (#31–#36, #40, #48, #85, #120, #121, #131–#133, #135, #136) + `take_query_for` / `first()` fast path
- **Command:** `cargo test -p umbral-core --release --test orm_query_bench orm_query_profile -- --ignored --nocapture` (3 rounds)
- **Dataset:** SQLite file (`WAL`, `synchronous=NORMAL`), 200 `BenchAuthor` rows, 5,000 `BenchPost` rows (indexed `author_id`), 500 reps (fast) / 150 reps (500-row scan)

## Before vs After (`take_query_for` + `fetch_optional` fast path)

| Benchmark | Before (1 run) | Round 1 | Round 2 | Round 3 | **After Median** |
|---|---:|---:|---:|---:|---:|
| `A1. raw fetch_one` | 30.29 µs | 20.16 µs | 68.50 µs | 29.56 µs | **29.56 µs** |
| `A2. raw fetch_optional` | 18.54 µs | 12.73 µs | 38.36 µs | 20.62 µs | **20.62 µs** |
| `A3. raw fetch_all (1 row)` | 17.90 µs | 22.14 µs | 19.57 µs | 19.17 µs | **19.57 µs** |
| `B1. raw + index decode (500 rows)` | 852.90 µs | 1063.98 µs | 920.80 µs | 907.45 µs | **920.80 µs** |
| `B2. raw + FromRow name (500 rows)` | 1637.35 µs | 1604.75 µs | 1557.61 µs | 1681.41 µs | **1604.75 µs** |
| `B3. raw rows no decode (500 rows)` | 709.33 µs | 848.20 µs | 785.69 µs | 696.38 µs | **785.69 µs** |
| `C1. raw owned SQL fetch_all` | 22.05 µs | 24.17 µs | 27.52 µs | 11.38 µs | **24.17 µs** |
| `C2. BenchPost::objects().get` | 61.21 µs | 29.05 µs | 41.68 µs | 22.41 µs | **29.05 µs** |
| `C3. filter(ID.eq).first()` | 67.76 µs | 49.53 µs | 36.63 µs | 25.57 µs | **36.63 µs** |
| `D1. raw LEFT JOIN no dec (25 rows)` | 161.79 µs | 173.86 µs | 100.28 µs | 111.91 µs | **111.91 µs** |
| `D2. orm join_related (25 rows)` | 288.54 µs | 301.83 µs | 265.49 µs | 289.16 µs | **289.16 µs** |
| `D3. orm select_related (25 rows)` | 226.32 µs | 232.58 µs | 178.66 µs | 225.36 µs | **225.36 µs** |
| `E1. raw 500 + 64MB cache/mmap` | 728.70 µs | 750.64 µs | 723.70 µs | 660.09 µs | **723.70 µs** |
| `E2. raw PK + 64MB cache/mmap` | 19.55 µs | 15.24 µs | 15.97 µs | 11.73 µs | **15.24 µs** |

## Single-run `orm_query_baseline` (after fast path)
- `1. Single PK lookup`: raw=24.54 µs, orm=83.40 µs (high laptop variance in this run)
- `2. Page 25 (id DESC)`: raw=110.91 µs, orm=163.09 µs
- `3. Dynamic 25 rows`: json=118.67 µs, bytes=107.80 µs
- `4. Scan 500 rows`: raw=1784.88 µs, orm=1878.29 µs, dyn_json=1195.85 µs, dyn_bytes=923.29 µs
- `5. Filtered COUNT(*)`: raw=13.87 µs, orm=17.17 µs
- `6. select_related 25`: orm=197.88 µs
- `7. ORM to_sql() only`: 1.84 µs

## Key takeaway for next pass
Index-based row decoding (`B1: 920.80 µs` vs `B2: 1604.75 µs`) removes ~684 µs of pure HashMap column-name lookup overhead per 500-row scan (~6.5× faster decode step, ~1.75× faster total scan).
