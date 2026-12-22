# umbral-admin

Auto-generated CRUD admin for umbral models. Drop in `AdminPlugin` and every
registered model gets a list view, detail view, create form, edit form, and
delete action under `/admin/`.

## Install

```bash
cargo add umbral-admin
```

## Development

In `dev` mode (the default) the admin loads Tailwind CSS from the CDN:

```html
<script src="https://cdn.tailwindcss.com?plugins=forms,container-queries"></script>
```

No Node.js installation is required for development.

## Building the production CSS

For production deployments the admin embeds a pre-compiled stylesheet at
`/admin/static/admin.css`. Build it once and commit the output:

```sh
cd plugins/umbral-admin/css
npm install
npm run build
```

The output lands at `plugins/umbral-admin/src/assets/admin.css` and is
embedded into the binary via the static assets route.

The Cargo build script (`build.rs`) will attempt to run this automatically if
`node_modules/` is present in the `css/` directory. If Node is not installed,
the build script emits a `cargo:warning` and skips the CSS build - the
framework still compiles and serves via the CDN in dev mode.

## Working on the admin UI

The new admin is a React + shadcn/ui single-page app in `ui/` (Vite, TypeScript, Tailwind, TanStack Query, ApexCharts, Lucide). It is served at `<admin_base>/app/` next to the classic admin until it reaches parity; every screen reads JSON from `<admin_base>/api/`. Using the admin never needs Node: the production build, `ui/dist/`, is **committed** and embedded into the crate at compile time. Only changing the UI needs Node.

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
