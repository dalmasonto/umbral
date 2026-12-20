# `harness/ablation` — Security-Critical Stack Ablation Server (`improvments.md #8`)

Standalone benchmark server mounting the full production security stack:
- `SecurityPlugin` (security headers + CSRF + rate limit; `/api/ping` and `/graphql` CSRF-exempt)
- `SessionsPlugin` (`DbStore` vs `CachedDbStore`)
- `AuthPlugin::<AuthUser>::default().with_db_session_var("app.user_id")` (optional `UserIdentityCache`)
- `RlsPlugin` (`owner_id = NULLIF(current_setting('app.user_id', true), '')::bigint`)
- `RestPlugin` (`SessionAuthentication`, `IsAuthenticated`, `owned_by("owner_id")`, `rls_backed()`, `PageNumberPagination` vs `CursorPagination`)
- `GraphqlPlugin` (`SessionAuthentication`, `ablation_category` + `ablation_item` FK relation, `QueryParseCache`, selection-set column projection)

## Routes

1. `GET /api/ping` — security/middleware floor
2. `GET /api/ablation_item/?page=1&page_size=25` — auth + RLS + single-query `COUNT(*) OVER()` + zero-DOM direct JSON
3. `GET /api/ablation_item/?limit=25` / `?cursor=<id>&limit=25` — keyset cursor pagination (`LIMIT + 1`)
4. `POST /graphql` — auth + RLS + paginated GraphQL query with batched FK relation + AST parse cache

## Running

```bash
# Quick in-process ablation (SQLite in-memory by default, or pass Postgres DATABASE_URL)
cd harness/ablation
chmod +x run_ablation.sh
DATABASE_URL=postgres://postgres:postgres@127.0.0.1:5432/umbral_ablation ./run_ablation.sh

# Or run as an HTTP server for external load generators (k6 / wrk / oha)
DATABASE_URL=postgres://... cargo run --release -- serve
```

## Recorded Smoke Baseline (2026-12-20, SQLite in-memory, 8 workers, 2s/route, `--release`)

| Route | R0 (`glibc`, `DbStore`, no user cache, `PageNumber`) | R6 (`mimalloc`, `CachedDbStore`, `UserIdentityCache`, `CursorPagination`) | Delta |
|---|---:|---:|---:|
| `GET /api/ping` | 48,078 RPS (p50 169 µs, p99 253 µs) | 61,515 RPS (p50 128 µs, p99 238 µs) | **+28%** |
| `GET /api/ablation_item/` (25 items) | 2,335 RPS (p50 3,261 µs, p99 7,352 µs) | 9,842 RPS (p50 822 µs, p99 1,171 µs) | **4.21× RPS / −84% p99** |
| `GET /api/ablation_item/?include=category` | 2,874 RPS (p50 2,516 µs, p99 6,504 µs) | 7,990 RPS (p50 999 µs, p99 1,600 µs) | **2.78× RPS / −75% p99** |
| `POST /graphql` (25 items + category) | 2,244 RPS (4,505 AST cache hits) | 3,543 RPS (7,107 AST cache hits) | **1.58× RPS / −29% p99** |

*(R0 here already includes framework-level `#1` `request_memo`, `#3` `CompiledResource` + `COUNT(*) OVER()`, `#4` zero-DOM JSON streaming, `#5` single-pass cookie parsing, and `#6` `QueryParseCache` + selection projection. Point `DATABASE_URL` at a live Postgres instance to additionally measure `#2` batched `set_config` / RLS and `#7` `= ANY($1)`.)*
