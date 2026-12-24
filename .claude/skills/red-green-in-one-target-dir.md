---
name: red-green-in-one-target-dir
description: Use when you want to run new tests against OLD source (red) and against NEW source (green) with one CARGO_TARGET_DIR, e.g. a scratch worktree for the red half. Triggers on "green run shows the old behaviour", "my fix does not seem to be compiled", or any two checkouts of this workspace sharing a target dir.
---

# Red and green from two checkouts must not share a target dir without touching the sources

## Context

`heavy.sh` is a machine-wide lock, and waiting for it can take hours. To get a red run (new tests, old source) and a green run (new source) in **one** lock hold, 2026-12-24 (#1716 G2-G5) I made a detached scratch worktree at the base commit, copied the new test files into it, and ran red there and green in the real worktree, both with `CARGO_TARGET_DIR=<real worktree>/target`.

The green run failed with the OLD behaviour (`"No migrations yet"` where the new code says `"Applied"`), even though the unit tests, built under a different profile, passed. The first hold's green phase was thrown away.

## Why it happens

- Cargo's `-C metadata` hash for a workspace member does not include the absolute checkout path, so both checkouts produce the **same unit filenames** (`libumbral_admin-<hash>.rlib`, `default_widgets-<hash>`) in the shared target dir.
- Freshness is decided by file mtimes against the fingerprint. The real worktree's sources had been edited **before** the red build wrote its outputs, so they looked older than the artifact and cargo reused the red tree's library.
- The `--lib` test unit is a different unit (test profile), compiled for the first time, so it did include the new source. That is why the unit tests passed while the integration tests ran the old library.
- A `UPDATE_CONTRACTS=1` run also lies the same way: the stale test binary writes fixtures to the path baked in at compile time (`CARGO_MANIFEST_DIR`), which is the **red tree**, so the real worktree shows no fixture change and nothing looks wrong.

- It also bites the other way round. `umbral-admin`'s `build.rs` writes `out/spa_assets.rs` with **absolute** `include_bytes!` paths. After the red tree was removed, the green run failed with `couldn't read .../scratch/nova/redtree/.../ui/dist/assets/...`, because cargo considered that build-script output fresh.

## Approach

1. Preferred: give the red tree its own `CARGO_TARGET_DIR` (a cold build, but nothing can mix).
2. If you must share one (disk, time), drop every workspace member's artifacts before the green run, inside the same script, so nothing built from the other checkout survives (registry crates stay cached):
   `cargo clean $(cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys; print(" ".join("-p "+p["name"] for p in json.load(sys.stdin)["packages"]))')`
   Touching the changed `.rs` files is not enough on its own: it does not regenerate build-script output.
3. Check the green log's `Compiling umbral-admin v... (<path>)` line names the **real** worktree path, and look at the fixture directory in the real worktree after an update run.
4. Remove the scratch worktree afterwards (`git worktree remove --force`, then `git worktree prune`).

## Pitfalls

- A green run that fails with exactly the red run's messages is not "the fix does not work"; check what was compiled first.
- A red run that passes some new tests (e.g. 17 of 21) is normal: only the tests whose behaviour changed go red. Read each failure message to see it fails for the reason you meant.
- Keep the scratch worktree under `umbra-wt/scratch/<you>/`, never `/tmp`.

## See also

- `disk-constrained-test-sweep.md`
- `admin-spa-contracts.md` (fixture regeneration with `UPDATE_CONTRACTS=1`)
