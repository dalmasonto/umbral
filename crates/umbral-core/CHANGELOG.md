# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.13...umbral-core-v0.0.14) - 2026-12-29

### Added

- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(core)* PluginCommandInfo is non_exhaustive, built with new(name, about)
- *(core)* PluginInfo is non_exhaustive, built with new() and chainable setters
- *(typegen)* expose the type each interface line writes, field by field
- *(migrate)* render a CREATE TABLE in parts, one column definition at a time
- *(admin)* search the audit log by actor, model or record
- *(orm)* a file field reads a value written before the rule and reports it invalid ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(orm)* FileField::looks_like_link and link_problem for code that gets a bare string
- *(storage)* code that treats a file value as a key skips a link
- *(orm)* a no-link file column refuses a link, and every link is checked on write
- *(orm)* #[umbral(nolink)] marks a file or image field that takes an upload only
- *(orm)* a file or image field can hold an https link
- *(plugin-contract)* a plugin states its own title
- *(orm)* refuse an update that changes a noedit column ([#104](https://github.com/dalmasonto/umbral/pull/104))
- *(admin)* noedit is write-once; admin_create = false refuses creates
- *(admin)* name plugins and unlabelled models in words, and default the icon to a table
- *(orm)* add DynQuerySet::filter_is_null
- *(core)* publish plugin_info() so a built app can describe its plugins
- *(orm)* add typed_timestamp_window for half-open timestamptz ranges
- *(core)* add DbPool stats, server_version and installed_extensions
- *(core)* add typescript_resolving to emit one model against the registry
- *(orm,realtime,docs)* grouped conditional counts, to_identity fan-out, and doc/DTO cleanup (gaps6 #20, #21, #28, #29)
- *(core,auth)* per-route timeouts and auth registration/token/password hardening (gaps6 #24, #25, #26, #30)
- *(admin,logs)* bundle local vendor assets, semantic badges, user avatars, and logs widgets (gaps8 #15, #27-#29)
- *(realtime,rest)* close gaps8 Batch 3 (#1, #2)
- *(orm)* close gaps8 Batch 2 (#16, #18, #19, #20)
- *(orm,cli,storage)* close gaps8 Batch 1 (#5, #21, #22, #23, #26)
- *(orm,rest)* support 1:1 nested objects and verify 5-level graph creation
- *(orm,rest)* add natural-key get-or-create for nested and bulk writes (gaps8 #24)
- *(sessions)* CachedDbStore -- signal-driven session cache
- *(db)* make UMBRAL_DB_LOG_STATEMENTS a real knob on both backends

### Fixed

- *(security)* gaps9 #13 (core half), #19, #36
- *(security)* gaps9 #7,#8,#18,#20-#23,#37-#39 + #6 core half
- *(gaps8)* close #45, #46, #49, #70, #97, #109, #134; archive #52, #53, #81, #82, #83, #119
- *(migrate)* keep SQLite's bigint declaration under sea-query 1.0, pin the parenthesised default
- *(orm)* the file-value rules run where a value is written, and reads never judge it (gaps8 #116)
- *(orm)* media_url resolves a stored value through FileField::url, and url() judges a value the way a browser reads it (N1, N2)
- *(orm)* a URL-shaped value that is no valid link has no URL, and a key never starts or ends with whitespace (F2, F3)
- *(orm)* a form update judges a link for a no-link column like a JSON update (F1)
- *(orm)* a number sent as text meets the min and max check
- *(orm)* form writes run the same pre-write checks as JSON writes
- *(storage)* every backend refuses a key that leaves its root or prefix
- *(transfer)* quote the identifiers in reset_sequence ([#105](https://github.com/dalmasonto/umbral/pull/105))
- *(orm)* a refused link says why in the words the admin's form uses
- *(db)* let pool connection recycling be turned off
- *(core)* clamp the pool's idle count so a wrapped counter reads 0
- *(migrate)* a drop of a table the same run creates is not destructive
- *(orm)* cast xml, ltree and bit columns in typed relation reads
- *(orm)* refuse an audited write whose before-image cannot be read
- *(orm)* record an audit row on every dynamic and typed write path
- *(orm)* write xml, ltree and bit varying values through the ORM on Postgres
- *(orm)* read stored xml, ltree and bit varying values through every dynamic path
- *(core)* explain a current-thread Postgres stall, never refuse work
- *(orm)* read xml, ltree and bit varying columns through typed selects
- *(orm)* bind array operators as one native array parameter
- *(core)* fail fast when block_on_ready meets current-thread Postgres
- *(workspace)* cap inventory below 0.3.26 (qnx unexpected_cfgs leak)
- *(rls)* make the admin integration opt-in, and guard every plugin's defaults
- *(sessions,cache,realtime)* bound the Redis connect so an unreachable server errors fast
- *(orm)* keep secret column values out of umbral_audit, on every write path
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(orm,migrate,rest)* typed temporal/uuid filters, FK migration order, max_length, cleaners on update_values, update_values_and_emit (gaps6 #22,#23,#27,#31,#32)
- *(plugins)* close gaps7 #149-#166 remaining plugin LOWs
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(gaps7)* close batch 19 (#117-#129: macros, facade, cli, casing, testing)
- *(gaps7)* close batch 18 (#92, #95, #102, #103, #104, #107, #109, #111, #116) + fix CLI AlreadyExists test
- *(gaps7)* close final 4 MEDIUMs in batch 17 (#32, #39, #40, #47)
- *(gaps7)* close batch 16 (#41, #43, #78, #81, #176, #177)
- *(gaps7)* close batch 15 (#35, #38, #55, #62, #82, #96)
- *(gaps7)* close batch 14 (#53, #69, #70, #75, #108, #110, #115)
- *(core)* close Batch 13 (gaps7 #50/#101/#105/#106/#112-#114)
- *(macros,casing,core)* close Batch 12 (gaps7 #34/#51/#52/#66/#91/#99/#100)
- *(core,graphql,macros,realtime)* close Batch 11 (gaps7 #54/#58/#59/#63/#65/#71/#94) and add gaps8 #26
- *(core,tenants,testing,repo)* close Batch 10 (gaps7 #44/#84/#85/#90/#93/#97/#98)
- *(cli,core,tasks,testing,livereload,analytics)* close Batch 9 (gaps8 #3, gaps7 #46/#83/#86-#89)
- *(core,email,rest,sessions,storage)* close Batch 8 MEDIUM gaps and add gaps7 #178
- *(core,email,graphql,rest,tasks)* close Batch 7 MEDIUM gaps (#42/#48/#49/#56/#60/#64/#73/#80)
- *(admin,cache,oauth,rls,security,core)* close Batch 6 MEDIUM gaps
- *(core,admin,testing,ci)* close final gaps7 HIGHs (#3, #9, #10, #28, #29)
- *(core,admin,storage)* close gaps7 #4-#8, #11, and #24
- *(auth,sessions,tasks,oauth,security,orm)* close gaps7 #2/#12/#22/#23/#26/#27 and gaps8 #9/#12/#13
- *(security,orm,rls)* close gaps7 #1/#13/#21/#45 and gaps8 #4/#6/#7/#8/#10/#11/#14
- *(orm)* fetch typed prefetch rows without the slow QueryAs path
- *(orm)* fetch_annotated composes with select_related
- *(orm)* decode prefetch hydration through column metadata
- *(migrate)* carry only the index groups an alter can actually build
- *(migrate)* refuse an index group naming a column the table lacks

### Other

- *(graphql,orm)* DataLoader zero delay, O(1) model_meta_for_table, typed IN binds
- remove dead prefetch_row_to_json and apply_overrides_with_meta wrappers
- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(orm,db)* JoinPlan zero-copy meta, cached default RouteContext, exists SELECT 1, select_related indexed decode, SQLite PRAGMAs
- *(orm)* emit positional row decoding in #[derive(Model)] (1.96x faster 500-row scan, 1.73x faster than raw FromRow)
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- *(orm)* satisfy sqlx 0.9's SqlSafeStr in the postgis_field test
- *(orm)* write the PostGIS sqlx codec ourselves, drop geozero's sqlx feature
- *(orm)* pin the Postgres codec of the PostGIS Geometry type
- *(core)* point the serial-or-IDENTITY comment at gaps8 #117, not #104
- *(db)* drop the wrapped-counter branch of settled_idle now that sqlx 0.9.1 is in (gaps8 #94)
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the tests main added
- Merge main (3907e799) into chore/sqlx-0.9
- Merge main (4910030a) into feat/file-field-write-boundary
- *(orm)* skip the normalising copy for a value with no colon, and document media_url's link rule (Atlas's nits on N1/N2)
- rustfmt the review-fix tests and drop a needless Option::as_deref_mut
- Merge main (b2f2d899) into feat/admin-api
- *(#116)* FileField reads any stored string; the file-value rules run where a value is written
- Merge main (adc654f1) into feat/admin-api
- Merge main (9e6a9dce) into feat/admin-api
- Merge commit '22ebfb72e8166abb8f31cdd4720c485cf3eb452c' into feat/plugin-title
- Merge commit '4e0d10f983befd188d6fb187798036a1135e261b' into feat/plugin-title
- Merge main (4e0d10f9) into feat/admin-api
- Merge branch 'feat/schema-v2' into feat/schema-v2-ui
- Merge main (de9ab8cb) into feat/admin-api
- Merge commit '0bb4c97b' into feat/plugin-title
- *(deps)* scaffold sqlx 0.9 and raise the MSRV to Rust 1.94
- Merge main (d1c37191) into wip/codex-file-links-main2
- *(transfer)* pin reset_sequence for awkward table names ([#105](https://github.com/dalmasonto/umbral/pull/105)), RED
- *(core)* rewrap the plugin_info test's doc comment
- Merge branch 'feat/admin-flip' into feat/plugin-title
- Merge main (f30083a3) into wip/codex-file-links-merged
- *(orm)* an ignored test waits for gaps8 #116 (FileField's Deserialize runs the write rules)
- Merge main (b5a062da) into fix/rc-0.0.14-security
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- Merge main (e856bccf) into feat/admin-api
- Merge fix/rc-0.0.14-security@7720fc47 (E1/#91 write-once noedit + admin_create, E5 legacy redirects unmounted, E6 deprecations, #103 pool recycling off)
- Merge main (db60dff1) into feat/admin-api
- *(core)* pin the Model trait's default icon, which no test saw
- Merge main (e534cd7f) into feat/admin-api
- *(orm)* prove deep-chain leaf selects cast xml/ltree/bit ([#45](https://github.com/dalmasonto/umbral/pull/45))
- Merge branch 'main' into fix/rc-0.0.14-security
- *(migrate)* pin the widget-only and choice-label-only cases of diff
- Merge feat/admin-api-system@5506855f (admin Data API, system/audit/schema endpoints, contract fixtures)
- Merge main (0d717625) into feat/admin-api-system
- Merge fix/rollout-0.0.14-tests (F2 narrowing and rustfmt) into fix/rc-0.0.14-security
- *(orm,rls)* apply rustfmt to the array, text-type and RLS test code
- Merge fix/rollout-0.0.14-tests into fix/rc-0.0.14-security
- *(orm)* drop an unused import from the audit secret-column test
- *(orm,rest,graphql,middleware)* zero-DOM JSON streaming, sync middleware, GraphQL cache/projection, and PG ANY() (improvments #4, #5, #6, #7)
- *(auth,db,rest)* request auth memo + user cache, batched RLS GUCs, and single-query/cursor REST pagination (improvments #1, #2, #3)
- *(deps)* patch RustSec advisories and make cargo-audit green
- *(ci)* clear remaining Rust 1.100 clippy warnings across workspace
- *(ci)* fix clippy for_kv_map and question_mark lints (Rust 1.100)
- apply cargo fmt across touched crates
- *(orm)* bring typed-prefetch diagnostic benchmark helpers onto main
- *(orm)* cache typed-prefetch metadata, add escape switch
- *(orm)* re-land the typed prefetch
- typed prefetch (measured slower in the ORM wall)
- *(orm)* typed prefetch decodes related rows via FromRow
- *(orm)* borrow cached metadata in prefetch and FK hints
- *(db)* rustfmt connect_postgres

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.12...umbral-core-v0.0.13) - 2026-09-24

### Added

- *(orm)* refresh materialized fields on set-based bulk source updates (gaps6 #17)
- *(orm)* boot-time validation of materialized-field declarations
- *(orm)* AppBuilder::materialize wires after-commit computed-field refresh
- *(orm)* task-local re-entrancy guard for materialized recompute
- *(orm)* DynQuerySet::filter_pk_eq for generic-pk single-row filter
- *(orm)* materialized-field builder (Materialized<M>) with type erasure
- *(orm)* fire audit-log on the on_tx() write path (gaps6 #16)
- *(orm)* fire on_tx() write signals after transaction commit
- *(core,cache)* TaggedCache ambient contract for cross-plugin tagged caching
- *(orm)* expose typed column names via .name()/AsRef/Display
- *(orm)* model exposure contract — derived views on ModelMeta
- *(orm)* [**breaking**] remove ergonomic .resolved(); the awaited accessor is the single access path
- *(orm)* multi-hop aggregates over relation paths (heavy-relations epic, Plan B Task 3)
- *(orm)* cache-aware to-many accessors — serve prefetch_related with zero queries
- *(orm)* cache-aware to-one accessor — serves select_related with zero queries
- *(orm)* RelPath::from_path + unified walk_joins (heavy-relations epic, Plan A Tasks 1-3)
- *(orm)* model-level presentation/query metadata shared across plugins (gaps4 #95)
- *(oauth)* SPA-login ergonomics + boot-time safety checks (gaps4 #93)
- *(orm)* synchronous in-transaction after-create hooks (gaps4 #92)
- *(orm)* #[umbral(str = "{a} {b}")] per-instance display template (model __str__)
- *(macros)* multi-base composition for #[model(base = A, B, …)] (gaps4 #89)
- *(orm)* #[derive(New)] partial insert shape + impl Into<T> on create (gaps4 #88)
- *(orm)* lift nested-tree UPDATE reconciliation to umbral::orm::nested (gaps4 #91)
- *(orm-rest)* declarative relation-path owner scope. Closes gaps4 #78
- *(orm)* prefetch_map — batched reverse-FK with no declared field. Closes gaps4 #75
- *(orm)* forward FK/O2O `__` traversal on the filter side. Closes gaps4 #76
- *(orm)* re-export Relation and document the relation-trait scoping rule
- *(macros)* generate chainable relation accessors per model
- *(orm)* resolve to-many relation chains to the leaf, DISTINCT by PK
- *(orm)* chainable QuerySet from an M2M relation via junction subquery
- *(orm)* resolve all-to-one relation chains in one JOIN query
- *(orm)* Relation<T> handle with single forward-FK resolution

### Fixed

- *(orm)* savepoint the on_tx() audit insert to not poison a PG tx (gaps6 #18)
- *(orm)* honest materialized-field update contract + missing per-row test
- *(orm)* exercise the real null-key skip path, alias materialized field types
- *(orm)* keep MaterializedSpec/SourceReg fields pub(crate); test in-crate
- *(cache)* guard media-access store against a bust write-skew (gaps6 #12)
- *(orm)* redact signal_skip fields from full-row post_delete payloads
- *(orm)* DynQuerySet::delete() fires per-row post_delete with full row
- *(orm)* typed QuerySet::delete() emits full-row post_delete when subscribed
- *(orm)* LIMIT after filter_annotation, deep-hop soft-delete, dedup decode resolver
- *(orm)* re-apply ORDER BY to the outer filter_annotation wrap (PG-correctness)
- *(orm)* panic loudly on ambiguous back_fk_column reverse resolution
- *(orm)* junction join must never go RIGHT under an M2M walk_joins hop
- *(orm)* filter_annotation + limit/offset, retire Op for Cmp, soft-delete + secret-column gaps
- *(orm)* bind M2M junction ids by referenced PK type, not JSON shape (gaps4 #94)
- *(orm)* enforce poison/DISTINCT contract on _pg terminals; fix stale doc
- *(macros)* unify reverse-O2O + Task-5 parent-side accessor
- *(orm)* wire the QuerySet poison check into write/scan terminals too
- *(orm)* poison, don't panic, a deep to-many chain in to_many_hop
- *(orm)* deep relation resolve errors (not panics) without a booted App

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace
- *(clippy)* clear pre-existing umbral-core lint warnings
- *(macros)* generated column-token module inherits model visibility
- *(orm)* rustfmt materialized_validation.rs (Task 5 fmt miss)
- *(orm)* string-pk materialized target + docs(orm): materialized-fields page
- *(cli)* remove the deprecated startapp command and scaffold_app
- Merge branch 'main' into feat/orm-heavy-relations
- *(orm)* prove schema-qualification on M2M & reverse-FK JOIN arms
- *(orm)* rebuild apply_join_related on the unified walk_joins
- *(orm)* prove the prefetch-cache ORDERING gate re-queries for ordered targets
- *(orm)* round-trip walk_joins SQL tests + tone down schema-qualification doc claim
- Merge feat/orm-relation-traversal into main: consolidate all gaps4 work
- *(orm)* behavioral suite for relation traversal — per-kind + 5-hop mixed chain
- *(orm)* extract shared forward-JOIN walk in relation_resolve

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.11...umbral-core-v0.0.12) - 2026-08-16

### Added

- *(transfer)* accept a custom JSON map file for `--map`
- *(cli)* blank line between help entries for readability
- *(cli)* grouped help, richer inspectdb help, and a clear framework-repo guard
- *(orm)* decode a native Postgres enum column via the dynamic read path
- *(orm)* add NaiveDateTime field type (TIMESTAMP without time zone)
- *(orm)* let ForeignKey<T> be a primary key (identifying relations)
- *(inspect)* recover native Postgres enums as Choices types
- *(inspect,transfer)* fold Prisma implicit M2M through the port pipeline
- *(transfer,inspectdb)* per-framework M2M folding (rails/laravel)
- *(inspectdb)* --framework parity for rails, laravel, prisma
- *(transfer)* richer --map targets (Rails, Laravel, Prisma)
- *(migrate)* emit DEFERRABLE Postgres FK constraints
- *(transfer)* circular-FK deferral (phase 2)
- *(transfer)* --map django source mapping + parallel workers (phase 2)
- *(transfer)* cross-backend SQLite<->Postgres copy (phase 2)
- *(transfer)* copy M2M junction rows (phase 2 start)
- *(transfer)* resumable PK-preserving data-transfer engine (phase 1)
- *(inspectdb)* recover Django M2M join tables as M2M<T> fields
- *(inspectdb)* strip Django FK `_id` suffix, rewrite index refs
- *(inspectdb)* recover column defaults + auto_now/auto_now_add timestamps
- *(inspectdb)* gate struct-name stripping behind --with-table-names
- *(inspectdb)* FK fields keep real column name + recover composite indexes
- *(inspectdb)* recover PostGIS geometry columns (subtype + SRID)
- *(inspectdb)* django strips app-prefix from struct names + externalizes auth_user
- *(orm)* GeometryCol::dwithin_meters — metres via the typed filter
- *(inspectdb)* --framework django prettifies FK column names
- *(orm)* honor #[sqlx(rename)] as a field's column name
- *(inspectdb)* recover foreign keys, unique constraints, and indexes
- *(inspectdb)* accept a source database argument
- *(orm)* #[umbral(precision, scale)] for numeric(N, M) decimals
- *(orm)* PostGIS geometry/geography spatial columns (feature-gated)
- *(orm)* arbitrary-precision BigDecimal + sub-second Time fix + round-trip sweep
- *(orm,rest)* .revealed()/.reveal([..]) — authorized reveal of hidden columns
- *(orm)* typed base-column consts via mixin_cols! (gaps5 #105)
- *(orm)* auto-derive slug_from on the typed create path
- *(orm)* reusable model bases via #[derive(ModelBase)] + #[umbral(flatten)]
- *(orm)* #[umbral(auto_uuid)] — generate a public v4 UUID on create

### Fixed

- *(templates)* point the default 404/500 footer links at real URLs
- *(inspect)* FK-topologically order the initial migration's CreateTable ops
- *(inspectdb)* generate models that actually compile (serde, non-id PK, keywords)
- *(orm)* honor a caller .offset() in try_for_each; audit doc corrections
- *(web)* CORS segment boundary, JSON-500 passthrough, prod error blanking, safe_url scheme guard
- *(migrate,db)* squash-aware drift, unique ADD COLUMN on SQLite, RLS gate ordering
- *(orm)* review_3 ORM correctness batch
- *(orm)* don't re-seal a no-change Masked submission on JSON update
- *(inspect)* map unsigned ints and decimal/numeric column types

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(migrate)* correct stale 'deferred' doc-comment on Operation (gaps5 #28)
- *(postgis)* assert location filters return a proper subset on real data
- *(inspectdb)* fill new IntrospectedColumn fields in fixtures
- *(review_3)* fix doc-drift/placement items + re-mark closed candidates
- *(worktree-agent-aef72a6b5271737e3)* review_3 dedup batch

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.10...umbral-core-v0.0.11) - 2026-08-02

### Added

- *(core)* seed_on_serve + Dev autodetect on serve; adopt the seams (gaps4 #47)
- *(core)* serve installs a default tracing subscriber (gaps4 #48)
- *(oauth)* from_settings + provider_opt construction (gaps4 #46)
- *(plugin-contract)* app-wide default authentication seam (gaps4 #42)
- *(plugin-contract)* autodiscovery for task handlers + plugin models (gaps4 #40)
- *(orm)* choices columns filter by the enum variant (gaps4 #39)

### Fixed

- *(core)* slash-redirect probes 404s from MATCHED routes too (gaps4 #50)
- *(plugin-contract)* plugin-sort ties honor registration order (gaps4 #44)
- *(orm)* update_json_in_tx reports the real matched-row count
- *(migrate)* varchar max_length changes now emit Postgres alters

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.9...umbral-core-v0.0.10) - 2026-07-15

### Added

- *(plugin)* drift-free route metadata via routes_builder (gaps4 #31)
- *(orm)* add raw_with bound-parameter escape hatch (gaps4 #25)
- *(cli)* add `umbral startcommand` and app-owned commands

### Fixed

- *(orm)* return the new PK in true shape from insert_form (gaps4 #26)
- *(orm)* guard the low-level _pg terminals against silent hydration skips
- *(db)* reset only umbra's own GUCs on PG checkout, not RESET ALL (gaps4 #16)
- *(orm)* try_for_each honors a caller .limit() as a total cap (gaps4 #27)
- *(admin)* write M2M selections inside the parent save transaction (gaps4 #14)
- *(orm,oauth)* fail-closed IN filters; declare OAuth's sessions dep
- *(security)* close the confirmed review_3 critical/high findings
- *(codegen)* close 10 defects found by the pre-0.0.10 review sweep

### Other

- *(cli)* finish the codegen migration; collect commands once

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.8...umbral-core-v0.0.9) - 2026-07-14

### Fixed

- *(orm)* declare a SQLite uuid column as what it stores — BLOB (gaps3 #80)
- *(orm)* an M2M with a Uuid-PK child can be written (gaps3 #79)

### Other

- finish the schema conversion — 205 suites derive from the models (gaps3 #78)
- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.7...umbral-core-v0.0.8) - 2026-07-13

### Added

- *(graphql)* cursor pagination (Relay connections)
- *(orm)* private/secret field tiers, enforced in the ORM

### Fixed

- *(graphql)* add hide(), and move the hard denylist into core

### Other

- clippy --fix across the plugins
- clippy --fix the mechanical warnings in core + macros

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.6...umbral-core-v0.0.7) - 2026-07-12

### Added

- *(typegen)* #[derive(Dto)] — custom response types in the client (gaps3 #29.5)
- *(rest)* ResourceConfig::under — parent-scoped sub-resources (gaps3 #29.2)
- *(web)* Valid<T> + #[derive(Validate)] for request bodies (gaps3 #29.4)
- *(orm)* database views, regular and materialized (features #73)
- *(orm)* register_cleaner — custom per-field clean/validate hooks (features #83)
- *(orm)* order by an annotation, and get annotation rows typed (gaps3 #29)
- *(orm)* AppBuilder::auto_models() — models register themselves (gaps3 #46)
- *(storage)* built-in thumbnails behind the `images` feature (gaps3 #50)
- *(storage)* upload content-type allow-list (gaps3 #51)
- *(orm)* model-level audit trail — #[umbral(audited)] (gaps3 #54)
- *(orm)* auto_user_add / auto_user — stamp who wrote the row (gaps3 #55)
- *(rest)* generate a typed TypeScript query client (umbral gen-client)
- *(app)* drain readiness on shutdown for zero-downtime rollouts
- *(health)* gate readiness on pending migrations
- *(migrate)* emit help text as a Postgres column comment
- *(orm)* generate TypeScript types from the model registry

### Fixed

- *(website)* umbral is a WEB framework, and the version badge is now data (gaps3 #69)
- *(templates)* static() emitted &#x2f; instead of / — and it worked anyway (gaps3 #66)
- *(settings)* `umbral startproject` emitted a project that would not compile (gaps3 #64)
- *(website)* stop handing raw database errors to visitors (gaps3 #58, #62)
- *(migrate)* a bad env prefix made `migrate` succeed against nothing (gaps3 #59/#60/#61)
- *(permissions)* a UUID-keyed user was silently forbidden from everything (gaps3 #59)
- *(examples)* the scaffold generated an information leak into every new app (gaps3 #57)
- *(orm)* filter_eq_string fails CLOSED — a bad id no longer deletes the table (gaps3 #56)
- *(orm)* #[umbral(trim, lowercase)] applies on every write path
- *(orm)* create() and delete() now emit per-row signals (gaps3 #29)
- *(orm)* soft delete now cascades (gaps3 #53)
- *(orm)* reject DST-ambiguous local times instead of shifting them
- *(app)* fire on_ready when the app is up, not when it is built
- *(app)* order plugins by the foreign keys their models declare

### Other

- *(orm)* one implicit-filter seam per path, before tenant scoping

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.5...umbral-core-v0.0.6) - 2026-07-07

### Added

- *(orm)* #[umbral(case_insensitive)] — DB-level case-insensitive columns (gaps3 #35)
- *(orm)* #[umbral(trim)] / #[umbral(lowercase)] field normalization (gaps3 #34)
- *(authz)* deny_ungated_mutations() makes the H19 audit a build error (gaps3 #28 P1)
- *(migrate)* rename M2M junction tables on a parent-model rename (gaps.md #93)
- *(orm)* Model::table_name() accessor for the SQL table name
- *(migrate)* squashmigrations — non-destructive history collapse (gaps2 #100)
- *(migrate)* a choices-only column delta no longer rebuilds the table on SQLite (gaps3 #24)
- *(app)* AppBuilder::auto_migrate_on_serve() — serve-only migrate lifecycle (gaps3 #23)
- *(core)* ApiError — a handler-facing error with From<ORM error> + IntoResponse (gaps3 #15)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix
- *(auth)* Identity::user_pk::<T>() — typed access to the stringified PK (gaps3 #17)

### Fixed

- *(oauth)* atomic create-user + create-social (gaps3 #28 OAU-4)
- *(macros)* Choices decodes from VARCHAR columns on Postgres
- *(web)* guard open-redirect // paths + skip escaping symlinks in collectstatic (audit_2 core-web #6/#7, gaps3 #27)
- *(templates)* render_str HTML-autoescapes by default (audit_2 core-templates-forms #3)

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- *(migrate)* engine-driven regression for AlterColumn on inbound-FK hub + data (gaps3 #30)
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.4...umbral-core-v0.0.5) - 2026-07-05

### Added

- *(orm,tasks)* FOR UPDATE SKIP LOCKED claim primitive (audit_2 plugin-storage-tasks #6)
- *(migrate)* Postgres advisory lock serializes concurrent migrators (audit_2 core-migrate #7)
- *(signals)* #[umbral(signal_skip)] strips fields from signal payloads (audit_2 core-app-config #10)
- *(db)* alias-aware begin_for / transaction_on (audit_2 core-app-config #5)
- *(migrate)* autodetect unique_together / composite-index changes (audit_2 core-migrate #10 follow-up)
- *(db)* open settings.databases pools at build via lazy connect (audit_2 H17)
- *(config)* trusted-proxy client-IP resolution (audit_2 H9)
- *(settings)* warn on misspelled UMBRAL_ keys (audit_2 core-app-config #16)
- *(app)* graceful shutdown on SIGTERM/SIGINT + pool drain (audit_2 core-app-config #13)
- *(authz)* boot audit of ungated routes + permission-recording gated builders (audit_2 H19)
- *(config)* default Environment to Prod in release builds (audit_2 H14)
- *(orm)* #[umbral(privileged)] — default-deny mass assignment on write paths (audit_2 H3)
- *(web)* ship minimal hardening headers by default (audit_2 H10)
- *(db,rls)* per-request RLS GUC via pool hook, no cross-request leak (C2 pt.2)
- *(web)* default request body-size limit + timeout, enforce multipart cap
- *(check)* warn on SQLite-in-Prod and wildcard allowed_hosts

### Fixed

- *(migrate)* backfill NULLs when tightening a column to NOT NULL (audit_2 core-migrate #5)
- *(signals)* run handlers outside the registry lock (audit_2 core-app-config #8)
- *(migrate,sessions)* single-column index flips emit AddIndex, not a PG-broken AlterColumn (audit_2 plugin-sessions #4)
- *(migrate)* SQLite AlterColumn dance preserves indexes + unique_together (audit_2 core-migrate #10)
- *(signals)* bound async subscribers with a timeout on the write path (audit_2 observability #10)
- *(migrate)* fail closed on an ambiguous column-shape rename (audit_2 H23)
- *(migrate)* SQLite combined alter+add/drop applies (audit_2 H21)
- *(db)* honor UMBRAL_DB_* on the default pool + warn on dead settings.databases (audit_2 H16/H17)
- *(migrate)* SQLite AlterColumn on a table with inbound FKs (gaps3 #13)
- *(orm)* update_or_create fires per-row post_save on both branches (gaps3 #14)
- *(hosts)* fall back to :authority when the Host header is absent
- *(ratelimit)* bound the key map with a periodic global sweep
- *(orm)* atomic dynamic pool writes + real rows_affected
- *(backup)* FK-ordered transactional restore with PG sequence reset
- *(migrate)* correct FK target PK + escape raw DDL identifiers
- *(timezone)* dedupe the unknown-tz warning to one line per name
- *(db)* warn when a plugin's router install loses to an existing one
- *(settings)* redact secrets in Debug + case-insensitive Environment
- *(signals)* log serde errors instead of silently dropping signals
- *(templates)* close reflected-XSS + info-leak in core error pages/forms
- *(core)* hard-fail Prod boot on a too-short secret_key (audit_2 H15)
- *(orm)* seal Masked<T> on the dynamic write path (audit_2 C1)

### Other

- *(orm)* filter_sql injection contract + masked at-rest note
- *(plugin)* correct static_files conflict + Settings.databases claims
- *(db)* correct stale "Postgres arrives in Phase 2" panic/doc text
- cargo fmt across the workspace

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.2...umbral-core-v0.0.3) - 2026-06-29

### Added

- *(core)* add umbral::web::api_base ambient for cross-plugin base-path discovery

### Other

- Merge remote-tracking branch 'origin/main'

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-core-v0.0.1...umbral-core-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- add per-crate READMEs for crates.io
