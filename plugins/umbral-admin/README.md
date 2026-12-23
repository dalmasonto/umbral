# umbral-admin

Auto-generated admin for umbral models. Drop in `AdminPlugin` and every
registered model gets a list, a detail view, create and edit forms, and delete
and bulk actions under `/admin/`: a single-page app over a JSON Data API
(`/admin/api/`), both embedded in the binary.

## Install

```bash
cargo add umbral-admin
```

## Working on the admin UI

The admin is a React + shadcn/ui single-page app in `ui/` (Vite, TypeScript, Tailwind, TanStack Query, ApexCharts, Lucide). It is served at `<admin_base>/`; every screen reads JSON from `<admin_base>/api/`. The server-rendered admin it replaced is gone, and its URLs (`<admin_base>/<table>/`, `<admin_base>/custom-views/<path>/`) answer with a permanent redirect to the page that replaced them. Using the admin never needs Node: the production build, `ui/dist/`, is **committed** and embedded into the crate at compile time. Only changing the UI needs Node.

```sh
cd plugins/umbral-admin/ui
npm ci                 # once
npm run dev            # http://localhost:5173, HMR, proxies /admin/api, /admin/login and /static to the Rust app
npm test               # Vitest
npm run build          # type-check + vite build + record ui/dist/.source-hash
```

- **Dev proxy.** `npm run dev` proxies to the running Rust app at `http://127.0.0.1:8000`. Point it elsewhere with `UMBRAL_ADMIN_TARGET=http://127.0.0.1:3000`, and match a non-default `AdminPlugin::at(..)` with `UMBRAL_ADMIN_BASE=/staff`. Start the Rust app yourself; the dev server only proxies to it.
- **Rebuilding `dist/`.** After changing anything under `ui/` run `npm run build`. The build is deterministic, so unchanged sources produce no diff.
- **Commit `dist/` at milestones, in its own commit** (`chore(admin-ui): rebuild dist`), never mixed with source changes, so the git history stays readable.
- **A stale `dist/` fails the test suite, not the build.** `tests/spa_dist.rs` recomputes the hash of `ui/src`, the lockfile and the configs, and fails with the rebuild command when it differs from `ui/dist/.source-hash`.
- **A missing or malformed `dist/` fails `cargo build`**, with the same command in the error. There is no placeholder fallback.

Design: `docs/superpowers/specs/2026-12-23-admin-spa-design.md`.

## Password management

Models with a `password_hash`-style column should use `AdminModel::password_field`:

```rust
AdminPlugin::default()
    .register(
        AdminModel::new("auth_user")
            .password_field("password_hash")
    )
```

This tells the admin to:
- Never render the raw hash as a form input.
- Show a "Password" + "Confirm password" pair on create forms.
- Show a "Change password" button on edit forms.

Custom user models follow the same pattern - supply the column name that
stores the argon2 hash.

## Documentation

- Website: https://umbralrs.dev
- Guide: https://dalmasonto.github.io/umbral/docs/v0.0.1/plugins/admin
- Repository: https://github.com/dalmasonto/umbral
- API reference: https://docs.rs/umbral-admin
