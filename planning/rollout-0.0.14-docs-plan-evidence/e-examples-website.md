# E. Examples + website + root files: 0.0.14 impact report

Scope: `examples/*`, `umbral_website/`, root docs. Worktree `/home/dalmas/E/projects/umbra-wt/docs`, range `umbral-v0.0.13..HEAD`. Read-only static analysis: nothing compiled or run, no DB opened. "Unconfirmed" = needs a build or a runtime check by whoever owns builds. Raw API diff kept at `/tmp/scribe/e_api_diff.txt` (419 lines).

## Headline findings

1. **No example or website source construct hits a removed or renamed public API.** I grepped all example/website sources, templates and migrations against the diff. Most of the 419 pub-diff lines are additive. The lead's list resolves as follows:
   - `transaction<F,T,E>` is an internal refactor (new private `run_in_tx`); its signature is identical.
   - `umbral_testing::boot` is unchanged. `boot_app()`/`booted()`/`booted_router()` are added. No example depends on `umbral-testing`.
   - The `token` and `store` re-exports are only widened. The old names are all still exported.
   - `run_worker`/`run_beat` only drop `mut` on the param. Examples don't call them.
   - `fetch_list` became `fetch_list_projected` in `umbral-graphql/src/loader.rs`. Not used by examples.
   - `ReverseError::NonI64Pk` is now `PkBindFailed`. This is the only real rename and no example matches on it.
   - `graphql::schema::{AccessFn, Exposed}` are still exported, plus `NestedConfig`.
   - No example or website file hand-builds a struct that gained a pub field (`ModelMeta`, `TaskRow`, `AuthToken`, `EnqueueOptions`, `WorkerOptions`). The one `SecurityConfig { .. }` literal (website `src/main.rs:213`) uses `..Default::default()`, so the new `csrf_exempt_bearer` field is fine.
   - The `csrf_exempt` prefix validation is satisfied by every use (`["/api","/graphql"]`, `["/api"]`).
   - The `Plugin` trait has no new required method.
   - Table-name collision check (`DuplicateTableName`): a heuristic scan of example and website model tables vs built-in plugin tables found no collisions. Unconfirmed until built.
2. **Built-in plugin schema changes (the only thing that needs real follow-up).** Detected by diffing every `#[derive(Model)]` struct in `plugins/` between the two refs:
   - `auth_token.expires_at` (nullable, added in `plugins/umbral-auth/src/token.rs`).
   - `task_row.timeout_ms`, `task_row.backoff_base_ms`, `task_row.backoff_max_ms` (nullable).
   - `periodic_task.priority` (nullable).
   - `umbral_audit.scope` and `.source` plus indexes are hand-built `ModelMeta`. They are injected only when some model is `#[umbral(audited)]`, and no example or website model is.
   - No other built-in model (admin, sessions, storage, oauth, permissions, tenants, logs) changed. The same four deltas are the whole delta from 0.0.11 too (relevant to the website).
   - All are nullable adds, so they apply cleanly over existing rows. Needs `makemigrations` then `migrate` per project, never a wipe.
3. **The website pins crates.io 0.0.11** (not path deps), so it jumps three releases (0.0.12, 0.0.13, 0.0.14) and can only be bumped AFTER 0.0.14 is published. Its `Cargo.lock` must be refreshed (CI builds `--locked`). A const plus a test tie `UMBRAL_VERSION` to the pin. See B.
4. **Stale prose is the bigger problem than code.**
   - The website content in seed files was written at 0.0.9 or earlier.
   - `startapp` (removed in 0.0.13) is advertised in about 12 places.
   - `cargo run -- worker` should be `tasks-worker`.
   - Several `examples/*/README.md` still describe M0/M3-era behaviour.
5. **Admin re-check surface (after the React admin lands):** derive-demo, shop, tracker and the website use `AdminPlugin`. The shop and the website use dashboard widgets heavily (kinds below). Details per project.
6. **Docs/changelog accuracy finds beyond my slice** (see D.2). `Cargo.lock` resolves apalis at **1.5.0** while every note says "Apalis 1.3". The root `CHANGELOG.md` `[0.0.13]` date is wrong.

## A. Examples

All eight are standalone Cargo projects (`edition = "2024"`, no `rust-version`, no `[patch]`, no git deps, no `version =` pins on umbral crates). All umbral deps are `path = "../../crates/..."` or `"../../plugins/..."`. The root `Cargo.toml` excludes `examples`. CI (`.github/workflows/*.yml`) never builds `examples/` or `umbral_website/` except the website deploy build, so nothing guards them.

Committed DB files: none. `git ls-files examples | grep -E '\.(db|sqlite)'` is empty, and no `*.db` exists on disk. The root `.gitignore` ignores `*.db*`; `shop/.gitignore` has `/shop.db*` and `tracker/.gitignore` has `/tracker.db*`. `examples/shop/.env.sqlite` is committed (dev config pointing at `shop.db`; it has a throwaway `UMBRAL_SECRET_KEY`). Local dev DBs the owner may have (`shop.db`, `tracker.db`, `hello_bench.db`, `read_replica.db`, `demo`/PG) were not touched. **Do not delete them.** Per CLAUDE.md the only path is makemigrations then migrate.

Committed `Cargo.lock` in 5 examples (derive-demo 0.0.6 pins, hello 0.0.11, read-replica/starknet/umbra-tenants 0.0.1) are long stale. Cargo rewrites path-dep entries on the next non-`--locked` build. Decide at upgrade time whether to regenerate or delete them. Not release-blocking. shop, tracker and sentinmail don't commit a lock.

Docs pages that embed or reference example code: `documentation/docs/v0.0.1/` has no page that pastes example source verbatim. These pages only link to them: `plugins/email.mdx:150-182` and `auth/mailer.mdx:161-163` (sentinmail), `plugins/tenancy.mdx:215,341-342` (starknet-explorer, "examples/umbral-tenants/"), `orm/database-router.mdx:87` and `orm/database-routing.mdx:147,163` (read-replica), `rest/permissions.mdx:197` and `templates/rendering-html.mdx:210` (derive-demo), `web/forms.mdx:232-233` (shop; uses GitHub URLs under `dalmas-ogembo/umbral`, while every other link and the README use `dalmasonto/umbral`), `orm/relationships.mdx:467`, `migrations/inspectdb.mdx:147` and `cli/startproject.mdx:80` (shop). `examples/*.mdx` (basic, batteries-included, rest-api-service) are self-contained, not repo examples. Hand these file:line refs to the docs auditor.

### A.1 derive-demo (`examples/derive-demo`)
- **Deps:** umbral, umbral-cli, rest, openapi, playground, admin, auth, sessions, permissions (all path); sqlx sqlite, chrono, serde, tokio. Runtime default DB is Postgres `umbral_dev` (`main.rs`), sqlite via env.
- **Plugins:** OpenApi, Rest (`expose(["auth_user","session"])`, chain Session+Bearer auth, `ResourceConfig::new("article").permission(StaffWritesOnly)`), Playground, Auth (`with_default_routes`), Sessions, Admin, Permissions.
- **Must change:** no code change found.
- **Migration:** `makemigrations` needed for `auth_token.expires_at`: `migrations/auth/0001_auto.json` creates `auth_token` without it. The app also self-migrates on `serve` (`main.rs:268`, fn at `349-375`: `umbral::migrate::make()` + `fake_initial()` + `run()`), which would write `migrations/auth/0002_*.json` itself. Run it deliberately, review, commit; don't wipe.
- **Admin re-check:** `main.rs:205-228`: `AdminModel::new("article")` with `.label/.icon/.list_display/.search_fields/.ordering/.inline_edit_fields`, `AdminModel::new("auth_user").password_field("password_hash")`.
- **Review item:** `main.rs:171` `.expose(["auth_user","session"])` has no `ResourceConfig::permission` for those two tables. The REST fallback is `ReadOnly` (anonymous GET), and the `expose` rustdoc (`umbral-rest/src/lib.rs:1517-1528`) says to pair with `IsStaff`. Unconfirmed whether `session` token ids are secret-column-stripped. Worth fixing the demo before showcasing.
- **Optional showcases:** `RestPlugin::paginate(CursorPagination::new(20))`; `AuthPlugin::with_user_identity_cache()` plus `SessionsPlugin::store(CachedDbStore::new(SessionCacheConfig{..}))`; `AuthPlugin::token_ttl`.
- **README stale** (`derive-demo/README.md`): says `/articles` returns JSON (now HTML at `main.rs`; JSON is `/api/articles`); curls port 3001; "M3 surface"; "Compare with hello: two routes, no models" (hello is now a bench app); `scripts/create_db.sh` lives at the repo root, not here.
- **Docs refs:** `rest/permissions.mdx:197`, `templates/rendering-html.mdx:210`.

### A.2 hello (`examples/hello`)
- **Deps:** umbral, umbral-cli (path), tokio, serde, sqlx sqlite. No plugins. One model `Note` (`hello_note`), routes `/bench/{text,json,notes/read,notes/write}`.
- **Must change:** nothing. `connect_sqlite`, `JsonResponse`, `.limit(25).fetch()` are unchanged. No migrations dir (no `migrations/`), so no built-in schema delta applies.
- **README is badly stale** (`hello/README.md`): describes an M0 app with `/` and `/settings`, `umbral::db::connect(url)`, `app.serve(addr)`. The actual `main.rs` is the 4-endpoint benchmark app using `connect_sqlite` and `umbral_cli::dispatch`. Rewrite or retitle.
- **Optional:** the mimalloc global allocator (the new `startproject` default) is a one-line benchmark-fairness item. Unconfirmed whether hello's bench should mirror the scaffold.

### A.3 read-replica (`examples/read-replica`)
- **Deps:** umbral, tokio, sqlx sqlite, serde, chrono, tracing(-subscriber). No plugins; custom `DatabaseRouter` (`ReplicaRouter`), `.database("default"|"replica")`, `.router()`.
- **Must change:** nothing. `DatabaseRouter`, `Alias`, `RouteContext` and `ModelMeta` are untouched in the API diff. `main.rs` `ensure_schema` raw DDL is a documented example shortcut.
- **Optional showcases:** 0.0.14 routes `M2M`, `Relation::resolve_pool` and `Search::across` through the router, and adds `transaction_on(alias)` docs. Add a related-model read to prove FK/M2M reads hit the replica. The unbounded `Note::objects().fetch()` (`main.rs`) is fine (Dev warn only above 1000 rows).
- **Migrations/DB:** none committed; creates `read_replica.db` at run time.
- **README current.** Cites `docs/superpowers/specs/2026-06-16-database-router-foundation-design.md`, which exists. **Docs refs:** `database-router.mdx:87`, `database-routing.mdx:147,163`.

### A.4 sentinmail (`examples/sentinmail`)
- **Deps:** umbral, umbral-auth, umbral-email (`features=["auth"]`); async-trait, reqwest 0.12 (rustls), serde(_json), tokio, tracing. It is a library (`src/lib.rs`, 1299 lines) with `tests/client.rs`. There is no `main` and no DB.
- **Gitignore:** its own `.gitignore` has `target/` and `Cargo.lock`. The root `.gitignore` also lists `examples/sentinmail/target/` and `Cargo.lock`. Build artefacts are covered.
- **Must change:** nothing found. `EmailBackend`, `AuthMailer`, `MailKind`, `OutgoingMail`, `EmailError`, `AuthMailError` are not in the API diff (`umbral-auth/src/mailer.rs` is unchanged; `umbral-email` pub surface unchanged).
- **Behaviour note (not breaking):** `umbral-email` now honours `UMBRAL_EMAIL_BACKEND=console` explicitly and caches the SMTP transport. Its `with_backend(...)` path is unaffected.
- **Optional:** use `AuthPlugin`'s new `auth.mailer_configured` boot warning as a talking point in its docs.
- **README:** the crate has none; `examples/README.md` carries a bullet (see A.8). **Docs refs:** `plugins/email.mdx:150-182`, `auth/mailer.mdx:161-163`.

### A.5 shop (`examples/shop`)
- **Deps:** umbral, umbral-cli, auth, sessions, admin, rest, graphql, openapi, playground, tasks, health, permissions, storage, security, logs (`features=["otel"]`) (all path); local crates `content`, `ecommerce` (`plugins/*`, path-deps back to the repo). dev-deps axum, sqlx (benchmark scaffolding under the gitignored `/examples/`). A comment at `Cargo.toml` says graphql is "not on crates.io yet" (it has been since 0.0.8; stale comment).
- **Plugins registered (`src/main.rs`):** Auth (`with_default_routes().with_user_in_templates()`, L97), Sessions, Health, Tasks (L112), Permissions, Content, Ecommerce, Admin (L122-201), Rest (L204), Graphql (L228), OpenApi (`/api/docs`), Playground, Storage, Security (`csrf_exempt(["/api","/graphql"])`, L263, valid), CORS for `/api`, `auto_migrate_on_serve().seed_on_serve(seed::all)` (L319-320), `build_deferred`.
- **Must change:** no compile-level change found.
- **Migrations needed:** `makemigrations` produces:
  - `auth` `AddColumn auth_token.expires_at` (`migrations/auth/0001_auto.json` lacks it)
  - `tasks` `AddColumn task_row.timeout_ms`, `.backoff_base_ms`, `.backoff_max_ms`, `periodic_task.priority` (`migrations/tasks/0001_auto.json` stops at `priority` on `task_row`)
  - Because `auto_migrate_on_serve()` is on, the first `serve` in Dev autodetects and applies them. Prefer explicit `makemigrations` then `migrate` and commit the new files.
- **Behaviour change to be aware of:** `src/seed/credentials.rs:21` `AuthToken::create_for(&user, "shop-demo")` now mints a token that **expires in 30 days** by default (`DEFAULT_TOKEN_TTL_DAYS`). The seeded demo curl commands printed at `credentials.rs:27-53` would silently go 401 after a month. Use `create_for_with_ttl(.., None)` or `AuthPlugin::token_ttl(None)` for the demo. Rows already in a DB keep `expires_at = NULL` (never expire). `src/auth.rs:67` `AuthToken::lookup` now also rejects expired rows and lazily deletes them. Intended, but check.
- **Admin re-check (the biggest consumer):** `main.rs:122-201`:
  - `site_title`, `register_for("ecommerce", AdminModel...)` x3 (search_fields, list_filter), `AdminModel::new("auth_user")...password_field`
  - `dashboard_models_title/subtitle/only(&models![...])`, 5 `dashboard_section(WidgetSection::new(..))`
  - `builtin_total_models_widget().with_span(8,2)`, `builtin_recent_users_widget()`, `with_default_period("7d")`
  - `src/widgets/{cards,charts,gauges,content,tables,aggregates}.rs`: ~28 widget builders over `umbral_admin::{CardPayload, Span, Widget, WidgetDataFn, WidgetKind, WidgetPayload}`, `humanize_number`, `format_thousands`. Widget kinds in use (shop + website combined): Card, Donut, Line, Table, Radial, Heatmap, Progress, Bar, Feed, Kpi. The SPA must render all ten.
  - `templates/500.html:12` links to `/admin/` (verify URL after the flip from `/admin/app/`).
  - No template overrides of admin templates exist (`templates/` has no `admin/` dir).
- **Optional showcases:**
  - `AuthPlugin::with_user_identity_cache()` and `SessionsPlugin::store(CachedDbStore::new(..))` (shop has chain auth + sessions)
  - `CursorPagination` (shop uses `PageNumberPagination::new(20)`)
  - `ResourceConfig::lookup_by(["slug"])` for `Brand`/`Category`, so nested create of a `Product` get-or-creates its brand
  - `EnqueueOptions { timeout, backoff_base, .. }` on `NotifyContactTask::enqueue` (`src/tasks.rs`)
  - `TasksPlugin::periodic_with_priority`
  - `umbral_logs::admin_widgets()` on the dashboard
  - `AdminBranding::user_avatar_field` (note: shop's `content` plugin has a `Testimonial.avatar` field)
  - `BadgeMap`/`field_badge` for `OrderStatus`/`PaymentStatus` choices
  - `umbral-rls` admin widget is Postgres-only (shop is SQLite)
- **Generated TS client:** `web/src/api/{client.ts,models.ts}` plus four `web/src/api-*` demo dirs are `gen-client` outputs. They include an `AuthToken` row type and will change in 0.0.14 (`expires_at`; secret, hidden and hard-denied columns omitted from Create/Update DTOs). Refresh with `cd examples/shop && cargo run -- gen-client --out web/src/api/` (per `web/src/README-client-demos.md`). Do after the `makemigrations`.
- **README stale:** `README.md` says "Add a plugin: `umbral startapp inventory`" (removed in 0.0.13; use `startplugin`, line 55). Its route table omits GraphQL, tasks, health, security, logs, storage, realtime. The docs links use `https://umbral.dev/docs/v0.0.1/` (does not match the hosted site `https://dalmasonto.github.io/umbral/`; README root says docs are on GitHub Pages).
- **Docs refs:** `web/forms.mdx:232-233`, `orm/relationships.mdx:467`, `migrations/inspectdb.mdx:147`, `cli/startproject.mdx:80`.

### A.6 starknet-explorer (`examples/starknet-explorer`)
- **Deps:** umbral, umbral-tenants (path), sqlx **postgres**, tokio, serde, chrono, tracing(-subscriber). No other plugins. Postgres-only (exits on non-PG URL).
- **Plugins:** `TenantsPlugin::new().tenant_app(&ExplorerPlugin).tenant_header("X-Network").subdomain_base("localhost").on_missing_tenant(FallThroughToPublic)`, plus 3 local `Plugin` impls (`explorer`, `access`, `content`).
- **Must change:** none. All used tenants builder methods and `create_tenant`/`run_shared`/`run_for_schema` still exist. `umbral-tenants` gained `ensure_tenant_database` and "fail-closed on invalid schema name" behaviour (invalid `schema_name` no longer falls back to `public`).
- **Optional:**
  - audit log with tenant scope (`#[umbral(audited(scope = "..."))]`, `with_audit_scope`) would be a natural 0.0.14 showcase here (tenant-scoped GDPR audit)
  - `ensure_tenant_database` for DB-per-tenant
  - 0.0.14 note: `umbral-rls` warns at boot when paired with `umbral-tenants`
- **Migrations:** `migrations/{access,content,explorer,tenants}/000x` committed, no built-in plugin delta (the `tenant` table is unchanged). No new migration needed.
- **README current** (`starknet-explorer/README.md`). **Docs refs:** `plugins/tenancy.mdx:215,341`. Unconfirmed: live-PG run.

### A.7 tracker (`examples/tracker`)
- **Deps:** umbral, umbral-cli, auth, sessions, admin, rest, openapi, security, graphql, playground, logs, storage, tasks, health (path) + local `projects` plugin; sqlx sqlite+postgres. Comment at `Cargo.toml:` ("`umbral-logs = { version = "0.0.10", features = ["otel"] }`") shows a stale version string in prose. Comment at the end mentions `startapp`.
- **Plugins (`src/main.rs`):** Auth (L45, `.authentication(BearerAuthentication::default())`), Sessions, Health, Tasks (L53), Projects, Admin (L57-68), Rest (L69-75), OpenApi, Playground, Graphql (L88-130, `expose/hide/mutable_if/mutable/owned_by`), Security (L132 `csrf_exempt` valid), Storage; `#[umbral::task] celebrate_task` (L171-175).
- **Must change:** no compile-level change. `.owned_by("comment","author")` + `.mutable(...)` are subject to 0.0.14's "GraphQL create mutations enforce owner scope" fix; behaviour check only.
- **Migrations:** `makemigrations` for `auth_token.expires_at` (`migrations/auth/0001_auto.json`). **Gap:** `TasksPlugin` is registered and `celebrate_task` exists, but `migrations/` has no `tasks/` dir (only admin, auth, projects, sessions). The tasks tables (with the 4 new columns) will be created from scratch by the next `makemigrations`. Add that migration at upgrade time. Unconfirmed whether the owner relies on `cargo run -- dev` to autogenerate.
- **Admin re-check:** `main.rs:57-68` (`AdminModel::new(table_name).search_fields/.list_filter`); `templates/home.html:23,52,98` and `templates/base.html:33` link to `/admin/` (verify URL after the SPA flip).
- **Optional showcases:** `ResourceConfig::lookup_by(["name"])` on `Label` (unique, M2M with `Task`) is the textbook nested natural-key write; `CursorPagination` on `/api/task/`; session/user caches; `EnqueueOptions` overrides on `celebrate_task`.
- **README current but links** all go to `https://dalmasonto.github.io/umbral/docs/v0.0.1/...` (resolve; checked: your-first-app, orm/models, managed-migrations, plugins/admin, rest/index, plugins/graphql, plugins/the-plugin-trait all exist). **Docs refs:** none (docs `rest-api-service.mdx:288` just mentions a "task tracker").

### A.8 umbra-tenants (`examples/umbra-tenants`) and `examples/README.md`
- **Deps:** umbral, umbral-tenants (path); sqlx postgres; chrono; tracing(-subscriber). Cargo package name `umbral-tenants-example`, but the **directory is `umbra-tenants`** (rename leftover). Docs reference `examples/umbral-tenants/` (`plugins/tenancy.mdx:342`). Fix the directory name (git mv, owner's call) or the docs link.
- **Must change:** none. Same tenants API as A.6 (`shared_apps`, `tenant_header`, `create_tenant`, `migrate_schemas`).
- **Migrations:** none committed (3 files total: `Cargo.toml`, `Cargo.lock`, `src/main.rs`); no README; no `.gitignore` (root one covers `target/`, `*.db`).
- **`examples/README.md` is inaccurate:** "Examples in this directory" lists **only `sentinmail/`**. Seven of the eight example apps are unlisted (derive-demo, hello, read-replica, shop, starknet-explorer, tracker, umbra-tenants). The "What belongs here" section promises a canonical blog app and porting-validation apps that don't exist. It cites `documentation/docs/v0.0.1/` correctly.
- **`llms.txt:211` lists only hello, shop, derive-demo, read-replica.** Add tracker, starknet-explorer, umbra-tenants, sentinmail.

## B. Website (`umbral_website/`)

**Stack:** a single umbral app (own `[workspace] members = ["plugins/*"]`), deployed by `.github/workflows/deploy-website.yml` (manual `workflow_dispatch`). CI builds `cargo build --release --locked` inside `rust:1-bookworm` at `/app`. It scp's the binary plus a sops-decrypted `.prod.env` plus `templates/plugins/migrations/static/` to the Contabo box. On the server `docker compose build && up -d` runs postgres, then a one-shot `migrate` service (`umbral-website:latest migrate`), then `web`. Caddy proxies `umbralrs.dev` to `127.0.0.1:9100`. It does NOT embed the docs or `changelog/`: the `/docs` page links to GitHub tree URLs (`site_content/templates/site_content/docs.html:39-55`), nav Docs links go to `https://dalmasonto.github.io/umbral` (commit 1c23125e, `templates/base.html:205,224,320,395,398,399`), and `/changelog` is a DB table (`ChangelogEntry`).
**Plugins used (`src/main.rs`):** Auth (+`with_user_in_templates`), Sessions, Cache(memory), OAuth (Google/GitHub), Realtime (`on_model` callbacks at L139-190), Rest, OpenApi, Playground, Storage (static+media), Security (`SecurityConfig{csrf_exempt_paths:["/api"],..Default}` L213), Admin (L218-261: 5 `dashboard_section`s plus `.view(widgets::reports_view())` at L261), LiveReload, plus 10 local plugins (site_content, features, plugin_directory, reviews, showcase, security_reports, accounts, community, sponsor, public) and seed CLI commands (`seed_orm_data`, `seed_plugins`, `seed_channels`).
**Public routes:** `/`, `/roadmap`, `/features`, `/prebuilt`, `/plugins[/{slug}]`, `/plugins/submit`, `/reviews`, `/showcase`, `/blog[/{slug}]`, `/changelog`, `/docs`, `/community`, `/sponsor`, `/security`, `/login`, `/signup`, `/account[/plugins]`, `/dashboard`, `/admin`, `/api/*`.

**Release ordering:** crates must be on crates.io first (`README.md:25-33`: "the website can only use framework APIs that have been released").

| file:line | stale / needs | proposed update or open question |
|---|---|---|
| `Cargo.toml:38,39,44-54,57-62` (19 lines) | every umbral pin is `"0.0.11"` (5 are commented-out lines at 57-62) | bump to `0.0.14` after publish. Then `cargo update` and commit `Cargo.lock` (`Cargo.lock` has 19 `umbral*` entries at 0.0.11; CI uses `--locked`, cache keyed on that file) |
| `plugins/{accounts(4),community,features,plugin_directory(3),public,reviews(2),security_reports(2),showcase(2),site_content(2),sponsor(2)}/Cargo.toml` (20 lines) | same `"0.0.11"` pins | bump all 20 together |
| `plugins/public/src/lib.rs:33` | `UMBRAL_VERSION = "0.0.11"`, the hero badge `v{{ umbral_version }}` (`public/home.html`). The unit test at L325-352 fails the build if it differs from the `umbral =` pin in `Cargo.toml` | bump in the same commit as `Cargo.toml` |
| `migrations/auth/` (0001-0004) | no `expires_at` on `auth_token`. Prod `migrate` service applies only committed files. `main.rs` does NOT use `auto_migrate_on_serve` | **must** `makemigrations` (then `migrate`) on a copy, review, and commit `migrations/auth/0005_*.json` BEFORE deploy, or the new binary will hit a missing column. Never wipe. The same four-column delta is the whole 0.0.11-to-0.0.14 built-in model delta, but unconfirmed: autodetector could emit other diffs (indexes etc.) from 0.0.12/0.0.13 |
| `README.md:27` | says `umbral = "0.0.6"` | rewrite without a literal version |
| `README.md:7,13` | "each area with `umbral startapp --local`" (command removed in 0.0.13); app table lists `prebuilt_plugins`, which does not exist | `startplugin`; fix table (real apps: site_content, features, plugin_directory, reviews, showcase, security_reports, accounts, community, sponsor, public) |
| `Cargo.toml:75` (comment), `plugins/site_content/src/lib.rs:1`, `plugins/site_content/src/seed.rs:100,235`, `plugins/public/templates/public/home.html:217,243`, `plugins/plugin_directory/templates/plugin_directory/prebuilt.html:17,38`, `design/*.dc.html` (not deployed) | `startapp` advertised in ~12 places (removed in 0.0.13) | replace with `startplugin` (hero terminal at `home.html:217`) |
| `plugins/plugin_directory/src/seed.rs` (22 x `version: "0.0.9"`, e.g. L135,197,255,318...; comment L1467,1636) | every official plugin listed at `0.0.9` | set `0.0.14`. `backfill_plugin_content` (L1396+) re-asserts `version`/`full_content`/`setup_notes`, so after deploy run `docker compose run --rm web seed_plugins` (not automatic: compose runs `serve`; a bare `cargo run` seeds, `serve` does not) |
| `plugins/plugin_directory/src/seed.rs:464,481,494,2040`; `plugins/site_content/src/seed.rs:445` | tasks page says `cargo run -- worker` (actual command `tasks-worker`) and `register_send_welcome();` once at startup (handlers are auto-discovered since 0.0.11); status Experimental/Alpha with a "FOR UPDATE SKIP LOCKED"-era description | rewrite for the Apalis-backed engine (priorities, per-task timeout/backoff overrides, periodic priority) |
| `plugins/plugin_directory/src/seed.rs:73-140` (admin page), `1641-...` (admin feature tracker), L1478 | describes the old Tailwind admin and "custom page at `/admin/custom-views/reports/`" (also `src/widgets/reports.rs:3,27`, `src/main.rs:259`) | rewrite after the React SPA lands; verify the custom-view URL still resolves |
| `plugins/features/src/seed.rs:65-74` | Admin category: "Dashboard widgets" InProgress/Beta, "Bulk actions & inlines" Planned/Design (both shipped) | update statuses and wording for the SPA admin |
| `plugins/features/src/seed.rs:95,103,105,106` | "Nested writable serializers", "WebSockets / SSE", "Email sending" all Planned/Design; "Task queue" Experimental/Alpha (all shipped; 0.0.14 adds `lookup_by` nested writes and GraphQL nested mutations) | update. **Seed is insert-only per slug** (`seed()` skips existing), so prod rows need editing in the admin or a refresh path. Unconfirmed: no backfill exists for features |
| `plugins/features/src/seed.rs` (new rows) | none for 0.0.14 items | add (suggestions): CursorPagination, session/user identity caches, natural-key `lookup_by`, audit scope/GDPR erase, RLS admin view, per-task timeout/backoff |
| `plugins/site_content/src/seed.rs:553-610` (`seed_changelog`) | changelog table seeded with only `v0.0.1` (2026-06-10, "current") and a "toward v0.1" roadmap row; short-circuits if any row exists, so prod has whatever was admin-entered | add 0.0.2 to 0.0.14 rows via admin or a new idempotent get-or-create seeder (decision for owner). Question: does the changelog page need a per-release entry at release time? `plugins/site_content/src/models.rs:368` doc says versions look like "0.0.1" but the seed uses "v0.0.1" |
| `plugins/site_content/src/seed.rs:459-460` | blog post "Twenty-one plugins, one contract"; `features.mdx:12` also says "21 official plugins". Workspace has 22 plugin crates (28 crates total incl. 6 support) and the seed lists 22 | change to 22, or keep the title and fix the body (owner's call) |
| `plugins/site_content/src/seed.rs:239` | example Cargo snippet `umbral-admin = "0.1"` in a blog post | illustrative, but wrong version |
| `plugins/public/templates/public/roadmap.html:702-725,800-865` | roadmap says "v0.0.1 core loop released", "Current milestone v0.1: email, tasks, testing, import/export, logging, metrics, rate limits", "Next: realtime, SSE, nested writable serializers". All of that shipped | rewrite the roadmap around the real state (0.0.14 shipped; what's next). Needs product input |
| `plugins/reviews/src/seed.rs:40`, `reviews/src/models.rs:78`, `plugin_directory/src/models.rs:438` | seeded review pinned `umbral_version = "0.0.1"` | fine as historical data; no action |
| `plugins/site_content/src/models.rs:121-124` | TODO "umbral 0.0.12: add `#[umbral(auto_uuid)]` once framework supports it; on 0.0.11 the seed sets `public_id` explicitly" | `auto_uuid` exists (macros reference it). Can be resolved during the bump (check that it wouldn't need a migration) |
| `src/main.rs:146,157,167,178,189` | realtime admin-notification deep links `/admin/<table>/` (e.g. `/admin/plugin_directory/plugincomment/`); also `templates/base.html:287,334`, `home.html:225,300` | re-check URLs after the SPA flips from `<base>/app/` to `<base>/` |
| `src/main.rs:218-261`, `src/widgets/{cards,charts,gauges,tables,reports}.rs` (~31 widget builders + `AdminView::new("reports",..).with_icon/.with_group/.section`), `main.rs:261` | admin dashboard widgets and custom view: needs re-check (kinds: Card, Donut, Line, Table, Radial, Heatmap, Progress, Bar, Feed, Kpi) | verify against the new admin API and renderer |
| `src/main.rs:100-104` (OAuth) | 0.0.14 OAuth: auto-link by email only when the existing account's email is verified; inactive accounts rejected; `allow_auto_create` (default true) | verify the login/signup flow for existing unverified local accounts (`policy.rs`). Unconfirmed what happens after a rejected auto-link |
| `src/main.rs:139-190` (Realtime) | `RealtimePlugin` gained `tickets()` and `to_identity`; callbacks unchanged | optional: `tickets()` for browser WebSocket/SSE auth |
| `plugins/public/templates/public/home.html` stat strip | "Plugins listed / Community plugins / Models migrated / Lines of glue" are DB-derived (no literal counts) | no change |
| Perf/benchmark claims | none in the website source (grep for rps/req/s/p95/benchmark found only two plugin-description lines) | none required; decide whether to add the 0.0.14 headline numbers (they live in `changelog/README.md`) |
| `templates/base.html:399` and root `llms.txt` | footer links `https://dalmasonto.github.io/umbral/llms.txt`, served from `documentation/static/llms.txt` (byte-identical to root `llms.txt` today) | keep both in sync when `llms.txt` changes |
| `secret.env` (sops) | prod env, not readable here | unconfirmed: whether it sets `UMBRAL_TRUSTED_PROXY_HOPS`. (The `trusted_proxy_hops` change in `settings.rs` is doc-only: the code is the same `hops`-th-from-right in both refs.) |

## C. Root files

| file:line | stale / needs | proposed update or open question |
|---|---|---|
| `README.md` | no version literal (enforced by `crates/umbral-cli/tests/version_pins.rs`, `readmes_use_cargo_add_and_never_pin_a_version`). Mentions "the task `worker`" (command is `tasks-worker`/`tasks-beat`), `/admin/` described as "Auto CRUD admin UI" (quick-start table and the "What you get" bullets) | fix `worker`; re-word the admin row after the SPA lands; add a 0.0.14 headline if wanted. `/openapi/` row is correct (default mount) |
| `README.md` "Status: early/alpha" | still true | no change |
| `llms.txt:126` | "umbral-admin: auto CRUD UI (Tailwind)..." | re-word for the SPA admin |
| `llms.txt:128` | tasks "`worker`" | `tasks-worker` / `tasks-beat` (Apalis engine) |
| `llms.txt:17,139` | plugin list is partial ("and more"), CLI list omits `tasks-beat`, `typegen`, `gen-client`, `transferdata`, `startplugin/startcommand`, `plugin add/doctor` | optional completeness pass |
| `llms.txt:211` | lists only 4 of 8 examples | add tracker, starknet-explorer, umbra-tenants, sentinmail; then copy to `documentation/static/llms.txt` |
| `STABILITY.md:3,17` | "Current release: 0.0.13" and "umbral 0.0.13 is unambiguous" | update to 0.0.14 at release time (2 lines) |
| `SECURITY.md` | "Security fixes land against the latest published minor (currently the 0.0.x line)". "Supply chain ... roadmap" says `cargo-audit`/`cargo-deny` "planned" but CI now has `audit.yml`; 0.0.14 notes claim SHA-pinned workflows and green `cargo-audit` | update the roadmap bullets (those are now shipped). Verify with the CI owner |
| `CONTRIBUTING.md:114-122` | release flow text is accurate for release-plz (release-pr, merge, release) but doesn't mention the hand-maintained `changelog/*.md`, root `CHANGELOG.md`, and docs `.mdx` pins that the release must also touch | add a short "also touch" note (see D) |
| `CONTRIBUTING.md:45`, `crates/README.md:13` | "`worker`" in the command list | `tasks-worker` |
| `crates/README.md:85` | sibling-path example shows `version = "0.0.1"` | harmless (prose); inline-table, so `version_pins.rs` doesn't flag it |
| `FEATURES.md` | an old backlog (June 2026): claims `umbral-static` plugin (not a crate now; it is `umbral-storage`), admin "HTTP Basic Auth gate", `run_worker`/`run_worker_once`, etc. Not release-related | recommend archiving or banner "historical"; not blocking |
| `CHANGELOG.md:15-28` | `[Unreleased]` is empty. `[0.0.14-rc] - 2026-12-21` holds the possibly-wrong notes and says "Apalis 1.3". **No `[0.0.14-rc]` link reference at the bottom** (L172-173 only have `[Unreleased]` comparing from `0.0.13`, and `[0.0.13]`) | rename the section to `[0.0.14] - <release date>`; add `[0.0.14]: .../compare/umbral-v0.0.13...umbral-v0.0.14`; move `[Unreleased]` to compare from `0.0.14`. Release-plz does not touch this file (it is hand-maintained; root `Cargo.toml` is virtual) |
| `CHANGELOG.md:30` | `## [0.0.13] - 2026-10-10`, but the tag `umbral-v0.0.13` is dated 2026-09-24 and `changelog/0.0.13.md`/`changelog/README.md` say 2026-09-24 | fix the date (my read: 2026-09-24; confirm with the tag) |
| `changelog/README.md:10` | `0.0.14-rc` row (date `2026-12-21`, perf claims: 3.32x Postgres+RLS REST, ~2x safe capacity, "Apalis 1.3", `UserIdentityCache`...) | when releasing: rename link to `./0.0.14.md`, drop `-rc`, set the real date, re-verify the numbers against `harness/` results (I did not). Row text says "UserIdentityCache" (the public names are `UserIdentityCacheConfig`/`with_user_identity_cache`) |
| `changelog/README.md:24-26` ("Upcoming") | says "`0.0.14` is next. Add its notes as `changelog/0.0.14.md` when it ships." | rewrite to the next release (0.0.15) or remove. `changelog/0.0.14-rc.md` must be renamed (git mv) to `0.0.14.md` |
| `changelog/0.0.14-rc.md` (header, "Apalis 1.3" in Highlights/Added) | `Cargo.lock:` `apalis`, `apalis-core`, `apalis-cron` resolve to **1.5.0**; `plugins/umbral-tasks/Cargo.toml` requires `"1"` | correct to "Apalis 1.x" (or 1.5) |
| `changelog/0.0.14-rc.md` Added/Changed | not listed: `AuthToken` default 30-day TTL is a behaviour change for anyone minting tokens (listed as "Bearer token expiry", but not flagged as breaking for apps relying on non-expiring tokens); `ReverseError::NonI64Pk` rename is in Changed (OK); the schema deltas that need `makemigrations` (auth_token, task_row, periodic_task) are not called out as an upgrade note | add an "Upgrading" section: run `makemigrations && migrate`; 4 nullable columns |
| `AGENTS.md`, `CLAUDE.md` (root) | GitNexus stats lines get rewritten by `npx gitnexus analyze`. Not release facts | ignore (memory note: committing re-stales the hook) |
| `examples/README.md` | see A.8 | update the list |

## D. Version-bump checklist

### D.1 What release-plz does vs what a human must do
- **release-plz (`release-plz.toml`, workflow `release-plz.yml`):**
  - `command=release-pr` bumps `[workspace.package].version` (`Cargo.toml:59`) and the sibling `version = "0.0.13"` pins.
  - It regenerates per-crate `CHANGELOG.md` and the lockstep group (`version_group = "umbral"`, 28 `[[package]]` blocks = 28 workspace members, matching).
  - `command=release` publishes in dependency order and tags `umbral-vX.Y.Z` per crate.
  - It does NOT touch: root `CHANGELOG.md`, `changelog/<ver>.md`, `changelog/README.md`, `STABILITY.md`, docs `.mdx`, examples, the website, or `llms.txt`.
- **`"0.0.13"` occurrences repo-wide** (excluding `Cargo.lock`, `target/`, `planning/`, `harness/`): 3 groups.
  - **Workspace manifests: 52 lines in 28 files.** Root `Cargo.toml:59` (workspace version) plus sibling-dep pins in `crates/{umbral,umbral-cli,umbral-testing}/Cargo.toml` and `plugins/*/Cargo.toml`. Highest counts: `umbral-permissions` 5, `umbral-admin` 5, `umbral-tasks/openapi/oauth/logs` 3 each. **release-plz updates these.**
  - **Per-crate `CHANGELOG.md`: 19 files, 1 line each** (the previous-release header). release-plz prepends the new section.
  - **Hand-maintained (7 files, 20 lines; 15 need action):** `documentation/docs/v0.0.1/examples/batteries-included.mdx` (8: L35-42), `examples/rest-api-service.mdx` (4: L36-39), `examples/basic.mdx` (1: L31), `STABILITY.md` (2: L3, L17); changelog bookkeeping that is historical and stays: `CHANGELOG.md` (3: L30, L172, L173, only the `[0.0.13]` heading date needs fixing), `changelog/README.md` (1: L10), `changelog/0.0.13.md` (1).
  - `Cargo.lock` (root): 28 entries, `harness/backend/Cargo.lock`: 9 (harness is internal), `harness/design/components/bench-app-header.js:48` has a literal `v0.0.13+e0d5e18` (internal bench UI; stale display string).
- **Test that enforces the docs pins:** `crates/umbral-cli/tests/version_pins.rs::docs_manifests_pin_the_current_version` fails if any `.mdx` shows `umbral... = "X.Y.Z"` at a version other than the umbral-cli crate version. The 13 pinned lines above (basic.mdx:31; batteries-included.mdx:35-42; rest-api-service.mdx:36-39) MUST be bumped in the SAME release PR or `cargo test -p umbral-cli` goes red. Unconfirmed whether there is test CI for this.
- **Not enforced by that test (inline-table pins, stale prose pins):**
  - `documentation/docs/v0.0.1/orm/gis.mdx:19` (`0.0.11`)
  - `observability/index.mdx:64`, `plugins/cache.mdx:44`, `plugins/email.mdx:84`, `plugins/live-reload.mdx:39`, `plugins/storage.mdx:183,273`, `plugins/tasks.mdx:621`, `realtime/scaling.mdx:49` (all `0.0.1`)
  - `plugins/storage.mdx:755` (`0.0.6`)
  - `cli/management-commands.mdx:29` ("e.g. `umbral 0.0.12`")
  - Hand to the docs auditor. Decide: bump or drop the version.
- **Scaffold:** `crates/umbral-cli/src/scaffold.rs` pins `env!("CARGO_PKG_VERSION")`, so generated projects follow automatically.

### D.2 Ordered release-step checklist (my recommendation; items marked (O) are open questions)
1. **Before the release PR.** Land the React admin. Then re-check, per this report: derive-demo, shop, tracker, website (admin config, widgets, `/admin/` links).
2. **Release PR** (`release-plz release-pr`): confirm the bump touches the 28 manifests, 19 crate changelogs and root `Cargo.lock`. In the same PR bump the 13 `.mdx` manifest pins, `STABILITY.md:3,17`, rename `changelog/0.0.14-rc.md` to `0.0.14.md` and fix its header/date/"Apalis 1.3", update `changelog/README.md` (row link, date, "Upcoming"), root `CHANGELOG.md` (rename section, add link refs, fix the `[0.0.13]` date), `llms.txt` (+ the copy in `documentation/static/llms.txt`), plus the prose items in C.
3. **Publish** (`release-plz release`; consider `dry_run`, memory note says dry-run always false-fails).
4. **Examples (after the publish is irrelevant: path deps):** per project `cargo run -- makemigrations` then `migrate` (derive-demo, shop, tracker add `auth_token.expires_at`; shop adds the 3 `task_row` columns and `periodic_task.priority`; tracker also adds the missing tasks migration). Regenerate shop's `web/src/api*` with `gen-client`. Fix READMEs (hello, derive-demo, shop) and `examples/README.md`; resolve `umbra-tenants` vs `umbral-tenants`.
5. **Website (needs 0.0.14 on crates.io):**
   - bump 19+20 pins and `UMBRAL_VERSION`
   - `cargo update`; commit `Cargo.lock`
   - create and commit `migrations/auth/0005_*.json`
   - refresh seed content (versions, tasks text, features statuses, roadmap, changelog row, startapp copy)
   - run `deploy-website` (dispatch)
   - then `docker compose run --rm web seed_plugins` on the box so `backfill_plugin_content` re-asserts versions/content. (O) the feature-tracker and changelog rows need an admin edit or a new seeder.
6. **Verify (owner of builds):** each example builds; website `cargo test --workspace` (includes `public::version_tests`); `cargo test -p umbral-cli --test version_pins`.

### D.3 Open questions needing an answer at release time
- Release date and exact label (`0.0.14`, not `-rc`)?
- Does the website `/changelog` get 0.0.2-0.0.14 rows, or only 0.0.14?
- Should `examples/umbra-tenants` be renamed to `umbral-tenants` (docs already say so)?
- Should demo tokens (shop `credentials.rs:21`) be non-expiring?
- Are the committed example `Cargo.lock` files kept or dropped?
- Which admin URL (`/admin/` or `/admin/app/`) will the examples/website deep links target at release time?
