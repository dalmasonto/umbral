#!/usr/bin/env bash
set -euo pipefail

# One-variable-at-a-time ablation runner for `planning/improvments.md #8` (R0–R6).
# Usage:
#   ./run_ablation.sh                       # SQLite in-memory quick smoke
#   DATABASE_URL=postgres://... ./run_ablation.sh  # Full Postgres + RLS ablation

cd "$(dirname "$0")"

export ABLATION_CONCURRENCY="${ABLATION_CONCURRENCY:-16}"
export ABLATION_DURATION_SECS="${ABLATION_DURATION_SECS:-5}"

echo "--- R0: baseline (glibc, DbStore, no user cache, PageNumberPagination) ---"
ABLATION_CACHED_SESSIONS=0 ABLATION_USER_CACHE=0 ABLATION_PAGINATION=page \
  cargo run --release --no-default-features -- bench

echo "--- R1: +mimalloc ---"
ABLATION_CACHED_SESSIONS=0 ABLATION_USER_CACHE=0 ABLATION_PAGINATION=page \
  cargo run --release -- bench

echo "--- R2: +CachedDbStore + UserIdentityCache (0 DB auth queries on hit) ---"
ABLATION_CACHED_SESSIONS=1 ABLATION_USER_CACHE=1 ABLATION_PAGINATION=page \
  cargo run --release -- bench

echo "--- R4/R5/R6: +CursorPagination (keyset LIMIT+1, direct JSON bytes, GraphQL parse cache + projection) ---"
ABLATION_CACHED_SESSIONS=1 ABLATION_USER_CACHE=1 ABLATION_PAGINATION=cursor \
  cargo run --release -- bench
