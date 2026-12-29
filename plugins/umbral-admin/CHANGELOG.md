# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.0.14](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.13...umbral-admin-v0.0.14) - 2026-12-29

### Added

- *(gaps8)* close #34,#36,#40,#48,#85,#120,#121,#131-#133,#135,#136; archive #31-#33,#35; add query fast path & bench report
- *(admin)* the widget payload types are #[non_exhaustive] and built with new + setters ([#18052](https://github.com/dalmasonto/umbral/pull/18052))
- *(admin-ui)* the Owner of a media file reads "User 1", or "No owner" when nobody owns it (MF3)
- *(admin)* Media files is named by its filename and shown read-only (MF2, MF3)
- *(admin-ui)* New from a list filtered by one value of a link column opens with it chosen (IN1)
- *(admin)* AuditEntry::description gives the History sentence to a plugin outside the admin
- *(admin)* a record's History reads as what happened to this record (HS1)
- *(admin-ui)* a table with no screen says its own sentence, the server's target_note
- *(admin-ui)* "the list" is a link, and an unsaved record gets its own sentence (file-links v8)
- *(admin-ui)* an inline that needs a picture offers no Add; an error on a cell with no input is said on the row
- *(admin-ui)* an audit entry says where it came through in words; changes keep the model's order (AU9, AU11)
- *(admin)* an audit event lists its fields in the model's order and names its source in words (AU9, AU11)
- *(admin-ui)* preferences belong to the account (PATCH /prefs)
- *(admin-ui)* relative date cells; audit sheet time to the second
- *(admin-ui)* keep focus after a delete, a refused save, a sheet close
- *(admin-ui)* a link in a file or image field: read it everywhere, paste it, change it, remove it ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(admin)* "Recent signups" says what each column holds (TableColumn.kind)
- *(admin-ui)* the Plugins screen names a plugin by the title the server sends (P2)
- *(admin-ui)* a table widget lays its columns out by what each holds (TableColumn.kind, D8)
- *(admin-ui)* read Schema v2 as the engine writes it
- *(admin)* GET /api/schema/models/{table} draws one model as Rust, SQL and TypeScript
- *(admin)* a model's singular and plural label come from one source (F2)
- *(admin-ui)* Schema v2, each model as Rust, SQL and TypeScript
- *(admin-ui)* audit toolbar with search and a filter popover
- *(admin)* search the audit log by actor, model or record
- *(admin-ui)* the tab names the page, and an address that holds nothing is one Not found screen (T1, N1)
- *(admin)* the model schema says whether the model is audited (H2)
- *(admin-ui)* the Audit log entry opens in the wide right sheet the records use
- *(admin)* a table widget column says what it holds (ColumnKind), and TableColumn is non_exhaustive
- *(orm)* a file field reads a value written before the rule and reports it invalid ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(admin)* a file or image field takes an https link in the Data API ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(orm)* #[umbral(nolink)] marks a file or image field that takes an upload only
- *(admin-ui)* a stored picture that cannot be loaded is the image mark, not a broken-image icon
- *(admin)* audit events carry field_labels beside fields
- *(admin)* every audit change row carries a label
- *(admin-ui)* choose, replace or remove a file or image on the record form
- *(orm)* refuse an update that changes a noedit column ([#104](https://github.com/dalmasonto/umbral/pull/104))
- *(admin)* [**breaking**] serve the single-page admin at its base path
- *(admin-ui)* widgets draw what the "At a glance" section needs
- *(admin)* default dashboard widgets, an "At a glance" section that is never empty
- *(admin)* deprecate the six template-dashboard builders
- *(admin)* link helpers and an unmounted legacy-URL redirect
- *(admin)* noedit is write-once; admin_create = false refuses creates
- *(admin-ui)* the Dashboard keeps the sections its developer wrote (D5)
- *(admin-ui)* npm run check:csp measures the admin under the production policy
- *(admin-ui)* an app's own pages (AdminPlugin::view) have a screen
- *(admin)* upload files through the record write, and POST /api/uploads for editors
- *(admin)* PATCH /api/prefs, so a person's preferences follow them across devices
- *(admin)* the dashboard catalog lists the dashboard's widgets, not a view's
- *(admin-ui)* a filter chip can be changed where it sits (T1d)
- *(admin-ui)* the list toolbar has two lines with one job each (T1a, b, e, f, g)
- *(admin-ui)* Columns and row density become one View menu (T1c)
- *(admin-ui)* a wide list keeps its checkbox, first column and actions in view
- *(admin)* report a decimal kind, honour widget = "text", and word an unlabelled choice
- *(admin)* offer the built-in Delete for a selection as well as a row
- *(admin)* name plugins and unlabelled models in words, and default the icon to a table
- *(admin)* the dashboard catalog carries each widget's section
- *(admin-ui)* a model's list header offers Schema, then History, then New
- *(admin-ui)* a model's trail starts with its plugin, and the plugin is a link
- *(admin-ui)* the search dialog finds records
- *(admin)* serve a custom view as JSON for the single-page admin
- *(admin-ui)* scrollbars follow the theme
- *(admin-ui)* the sidebar is a plugin tree, not a list of labels
- *(admin-ui)* the search dialog opens on what you use, and matches the start of a word
- *(admin)* search records across models for the palette and the Search page
- *(admin)* set a password through the record endpoints, and end what the old one opened
- *(admin-ui)* an audit entry says when its new values were not recorded
- *(admin-ui)* arrange the Overview's tiles and draw them from the span in force
- *(admin)* read an audit event whose after-image could not be recorded
- *(admin)* apply a viewer's saved layout in the catalog, and check what is saved
- *(admin)* read a widget's whole days by the same rules, strictly
- *(admin-ui)* the Overview draws the dashboard widgets from the server
- *(admin)* read one date window, strictly, for the audit trail and widgets
- *(admin)* say in the actions catalog whether an action must be confirmed
- *(admin-ui)* name chosen relation records through options/resolve
- *(admin)* serve the dashboard to a JSON client, with filters and a date-and-time range
- *(admin)* add the relation options endpoints
- *(admin-ui)* a record's history, in its preview and in full
- *(admin)* mark the admin's own trail as target "none", authorize audit through can_read_audit_log
- *(admin)* add the record history endpoint
- *(admin-ui)* a session that ends mid-edit asks to sign in without leaving the page
- *(admin)* filter the audit log to events with no user
- *(admin-ui)* draw an audit entry with no user as 'No user', not 'System'
- *(admin-ui)* align the record form's states with the design's states sheet
- *(admin-ui)* show a refused filter, sort or search as refused, with no rows
- *(admin-ui)* several related records per filter, sent as filter_<field>[]
- *(admin-ui)* filter a list by a related record
- *(admin-ui)* read the target of each end of a relation and of an audit entry
- *(admin)* say which screen a table reference opens with `target`
- *(admin-ui)* follow what the server says about who may open what
- *(admin)* add the JSON action runner
- *(admin-ui)* the write-only password field on record forms
- *(admin)* add the system, audit and schema read endpoints
- *(admin-ui)* show a refused audit date range as refused
- *(admin-ui)* a date-and-time range on the audit log
- *(admin-ui)* the Schema and Database views system screens
- *(admin-ui)* the Databases system screen
- *(admin-ui)* the Plugins system screen
- *(admin-ui)* the audit log screen and the System sidebar group
- *(admin)* add the JSON record and inline-row endpoints
- *(admin-ui)* the syntax-string token for JSON strings
- *(admin-ui)* a CSP probe page for the browser check
- *(admin-ui)* the widget renderer
- *(admin-ui)* a code-surface seam and better JSON/markdown editing
- *(admin-ui)* card rows under md and an edit pencil on list rows
- *(admin-ui)* inline child rows in the record Sheet
- *(admin-ui)* sidebar per design revision 9
- *(admin-ui)* the record Sheet, preview, edit and create
- *(admin-ui)* field renderer registry for record forms
- *(admin-ui)* record data hooks and form value codecs
- *(admin-ui)* row and bulk actions on the model list
- *(admin-ui)* file responses and the action-result wire types
- *(admin-ui)* the model list page
- *(admin-ui)* data table with selection, sorting and keyboard access
- *(admin)* add JSON sign-in and sign-out with a CSRF grant on the 401
- *(admin-ui)* type-aware table cells and display formatting
- *(admin-ui)* model list state in the URL, and the schema/list wire types
- *(admin-ui)* app shell with nav sidebar, breadcrumbs and a ⌘K palette
- *(admin-ui)* session gate and sign-in screen
- *(admin-ui)* retry a 403 with no envelope once, as a CSRF safety net
- *(admin)* add model schema and changelist JSON endpoints
- *(admin-ui)* API client reports Retry-After and retries a rejected CSRF token once
- *(admin-ui)* shared building blocks for entity links, icons and states
- *(admin-ui)* typed client for the admin JSON API
- *(admin)* add JSON Admin Data API with bootstrap and nav
- *(admin)* embed the React admin SPA, served at <base>/app/
- *(admin,logs)* bundle local vendor assets, semantic badges, user avatars, and logs widgets (gaps8 #15, #27-#29)
- *(rls,admin)* close gaps7 #178 read-only RLS admin surface and fix CI test flakes

### Fixed

- *(security)* gaps9 #26,#40-#42 + #19 admin allow_server_columns
- *(security)* gaps9 #6,#9-#12,#24,#25,#27-#31 + #13 API halves
- *(gaps8)* close #45, #46, #49, #70, #97, #109, #134; archive #52, #53, #81, #82, #83, #119
- *(admin-ui)* a list has tick boxes only when something can be done to several rows (MF4)
- *(admin-ui)* on a phone the pager is Previous, "Page 3 of 8" and Next (PG1)
- *(admin-ui)* closing a confirmation gives the focus back to the button that asked (FC1)
- *(admin)* the bulk delete route gives a read-only table's own refusal (MF3)
- *(storage)* a file deleted with its record leaves no media_file row, as a removed one does (MF1, gaps8 #128)
- *(admin-ui)* History times are one column, and the record header follows the sheet's own width (HS2, SH1)
- *(admin-ui)* one ticked row is named in the question about deleting it (DL1)
- *(admin-ui)* an inline's inputs keep their width on a phone, and Remove/Undo keep the focus (IN4, IN5)
- *(admin-ui)* Preview's inline table draws a file column as its cell, not "[object Object]" (IN3)
- *(admin)* the file route's key check asks the file rule by name, not through Deserialize (gaps8 #116)
- *(admin)* a record named by a file column is called by the file, not by its key (IN2)
- *(admin)* a unique-value refusal says "Another record already has this value." and names no column (UQ1)
- *(admin-ui)* the sheet header, History times, the empty picture tile and focus after Remove (SH1, HS2, FF1, FF2)
- *(admin)* the audit unit test builds the Context round 2 gave a field
- *(admin)* the preferences table is not a model the admin serves
- *(admin)* take the `if false &&` guard off the new-row required-file check
- *(admin)* a new inline row without its required file is refused on that field, and a child write's error is keyed, never raw (gaps8 #127)
- *(admin)* default widgets name things the way the rest of the admin does
- *(admin-ui)* Schema columns break between name parts, and the column name stays
- *(admin-ui)* Schema v2 as Designer's pass found it on the real shop
- *(admin)* an inline no-link column takes its stored link echoed as text, and records.rs says why it checks (nit a)
- *(admin-ui)* "Open in audit log" is offered only for a model that is audited (H2)
- *(test)* the delete-toast test seeds its own table, not the one another test reads back whole
- *(test)* the legacy-value file test boots the app before it reads the storage backend
- *(test)* the label unit tests import the helpers they call (F2)
- *(admin)* an avatar is served from this origin or not shown
- *(admin-ui)* the table pager always shows Previous, the pages and Next
- *(admin-ui)* on the Dashboard the breadcrumb is the word alone (B1)
- *(test)* use the derive's column-module names (the snake_case of the struct, not the table)
- *(admin)* the delete toast names the thing it deleted (W1)
- *(admin)* redirect the template admin's /<table>/new add link to the create sheet
- *(admin)* redirect the single-page admin's old /app/ URLs instead of serving a blank shell
- *(admin-ui)* a table widget has no width of its own, so it never outgrows its card (D7)
- *(admin)* an inline row's file column is checked like the record's, and a set-once file column accepts its own echo ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(admin)* a stored file's url loads from the admin's own origin (gaps8 #112)
- *(admin-ui)* a table widget keeps every value on one line, cut, with its full text in a title
- *(admin-ui)* closing a record sheet puts focus back on the row that opened it
- *(admin)* drop the Default of a deprecated enum nothing can use
- *(admin)* a person with no saved prefs gets the system theme and compact rows
- *(admin)* a field label is sentence case, with acronyms kept
- *(admin)* a text column is one line unless it is long text
- *(rls,admin)* name a custom view where the single-page admin serves it
- *(admin)* remove the dead code the template admin left behind
- *(admin)* an inline heading takes the plural label
- *(admin-ui)* draw a file of unknown size without inventing one
- *(admin-ui)* a write-once column is an input on the create form and read-only on an existing record
- *(admin-ui)* the audit entry panel fits its width, the list says what changed, and dates read as dates
- *(admin-ui)* the Schema card names its plugin as a link, as the model's list does
- *(admin-ui)* a catalog with no section key is one group with no heading
- *(admin-ui)* in the search dialog the selection follows the first row until the person moves it
- *(admin-ui)* the search dialog offers to search the models a person opens most
- *(admin)* a file or image column is in the default list, not "long"
- *(admin-ui)* the search box is as tall as Filter and View, and the View menu's headings read as headings
- *(admin-ui)* the pinned actions column fits both of its buttons
- *(admin-ui)* the admin no longer appends inline styles, so it runs under a strict CSP
- *(admin-ui)* a card's sparkline no longer spills past its card
- *(admin-ui)* the page has one main landmark, and the top bar is its banner
- *(admin)* pluralize model labels with a maintained crate, not a word table
- *(admin-ui)* the Schema screen opens on the most related model (S1)
- *(admin-ui)* the Plugins screen opens on a plugin, and a bare one is a dash (P1, P3)
- *(admin-ui)* a tile with no filters has its Export and Options on the title line (D3)
- *(admin-ui)* a chart's date axis follows the series' own grain (D2)
- *(admin-ui)* a card reads its figure first and its unit after (D1)
- *(admin-ui)* the search dialog's phone layout, empty state and focus
- *(admin-ui)* the first plugin is a starting point, not a fixture
- *(admin-ui)* the Dashboard row keeps its height when the sidebar list scrolls
- *(admin-ui)* a model's label reads naturally in a sentence
- *(admin-ui)* a boolean column reads as checks with gaps
- *(admin-ui)* lists open compact, and keep what someone chose
- *(admin-ui)* weights go by role, so the rows are what the eye lands on
- *(admin-ui)* every control a person can press shows the pointer
- *(admin-ui)* the top bar's search button says what the dialog does
- *(admin-ui)* inputs, dialogs and menus are rounder, as the design now draws them
- *(admin-ui)* the sidebar's header and the top bar are the same height
- *(admin-ui)* the home screen is called Dashboard, as the design calls it
- *(admin-ui)* the audit log names every parameter the server refuses, and the fixtures have readers
- *(admin-ui)* a refused window says its reason once, and the screens run on real fixtures
- *(admin-ui)* the dist staleness hash ignores the contract fixtures
- *(admin)* hand out only spans the PUT accepts; include both days of a day range
- *(admin-ui)* word the danger confirmation so it is true for any action
- *(admin)* run every admin write as the signed-in user, from the admin
- *(admin-ui)* an action the server marks danger always asks first
- *(admin-ui)* read a facet's values and the search flag as the server sends them
- *(admin)* treat the audit trails as not a model
- *(admin)* refuse a list query the API cannot honour, and accept bracketed filters
- *(admin-ui)* reading a record again no longer throws away what is being typed
- *(admin-ui)* one save, one toast when a password changes
- *(admin-ui)* bundle sonner's stylesheet instead of relying on injection
- *(admin-ui)* primary is a fill everywhere, with no allow-list
- *(admin)* enforce child permissions and can_delete on inline rows
- *(admin-ui)* a refused delete is explained in its dialog
- *(admin-ui)* keep the list's state when a link opens a record
- *(admin-ui)* --primary is never a text colour; one text-link style
- *(admin)* pin inline row updates and deletes to their parent
- *(rest)* close framework tables by default via #[umbral(internal)]
- *(admin)* group and gate nav models by their owning plugin
- *(plugins)* close gaps7 #130-#148 plugin LOWs and fix nested REST test boot race
- *(admin,cache,oauth,rls,security,core)* close Batch 6 MEDIUM gaps
- *(admin)* render str_template in global palette search and block secret cols
- *(core,admin,testing,ci)* close final gaps7 HIGHs (#3, #9, #10, #28, #29)
- *(core,admin,storage)* close gaps7 #4-#8, #11, and #24
- *(security,orm,rls)* close gaps7 #1/#13/#21/#45 and gaps8 #4/#6/#7/#8/#10/#11/#14

### Other

- *(sqlx)* enable tls-rustls-aws-lc-rs, drop default any/macros/migrate; perf(orm): positional ordinal decode in DynQuerySet::fetch_as_json_bytes
- *(workspace)* collapse nested ifs into let chains and use is_multiple_of (clippy at MSRV 1.94)
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the tests main added
- Merge main (3907e799) into chore/sqlx-0.9
- Merge feat/widget-payload-nonexhaustive (the 11 widget payload structs are #[non_exhaustive] with new + setters, #18052, Codex 0bc44675)
- Merge feat/prune-media (prune-media clears media_file rows of files earlier versions deleted, gaps8 #130; reserved command names, Codex 1808d286)
- *(admin-ui)* rebuild the embedded dist (FC1 PG1 MF4, the Owner cell)
- *(admin)* the media-table test reads row_actions as the plain keys they are (MF3)
- Merge feat/file-field-write-boundary (gaps8 #116: FileField reads any stored value, the rules run where a value is written; the file route checks keys with value_problem, Codex 07ecf081)
- *(admin-ui)* rebuild the embedded dist (inline pass: IN1 IN3 IN4 IN5 HS2 DL1)
- Merge main (4910030a) into feat/file-field-write-boundary
- *(admin)* a run reads in History by the action's label, a failed one by that it failed (HS1)
- *(admin)* record the History fixture with the new sentences (HS1)
- *(admin-ui)* rebuild the embedded dist (round 3)
- Merge fix(admin-ui): the sheet header, History times, the empty pi (622a4ad6, round 3)
- Merge feat(admin-ui): "the list" is a link, and an unsaved record  (86108145, round 3)
- Merge feat(admin-ui): a table with no screen says its own sentence (858eb7ad, round 3)
- Merge fix(admin): take the `if false &&` guard off the new-row req (13485384, round 3)
- Merge branch 'main' into feat/admin-round3-nova
- *(admin-ui)* contract fixtures for a table with no screen and its note
- *(admin-ui)* rebuild the embedded dist (file links, AU9/AU11)
- Merge feat/admin-ui-audit-source (AU9/AU11 consumer, Antigravity)
- Merge wip/antigravity-file-links (the file-links UI, Antigravity)
- Merge main 50f7bbfe into wip/antigravity-file-links (resolve the 3 known hunks)
- Merge main (50f7bbfe) into feat/admin-api
- Merge feat/admin-ui-date-fixture (the table date cell read from the fixture, Antigravity)
- Merge fix/default-widgets-g2-g5 (G2-G5, Nova)
- *(admin)* record the audit contract fixtures with source_label and the model's field order (AU9, AU11)
- *(admin-ui)* the table widget's date column is read from the server's real wire shape
- *(admin-ui)* the date-column contract example is an RFC 3339 instant
- rustfmt the review-fix tests and drop a needless Option::as_deref_mut
- *(admin-ui)* rebuild the embedded dist (E4, preferences belong to the account)
- *(admin-ui)* rebuild the embedded dist (Schema fixes, focus W2/W3/K1, date cells, AU10)
- Merge feat/admin-ui-focus (W2, W3, K1 focus; G2 date cells; AU10, Antigravity)
- Merge main (b2f2d899) into feat/admin-api
- *(admin)* fix a test comment that contradicted its assertion, and delete the dead FormField.value_url (nits b, c)
- Merge feat/admin-ui-widget-fixtures (consumers for the widget fixtures, Antigravity)
- Merge feat/admin-default-widgets (#1716 default dashboard widgets, Nova)
- *(admin-ui)* read Nova's ten widget fixtures (card states, gauge statuses, sideways bar, area, feed, table kinds)
- *(admin-ui)* the browser check reads a saved link, a value that is neither, and Escape in the link box
- *(admin-ui)* read the 16 fixtures of Codex's file-link batch (links, takes_link, audited, F2)
- Merge main (adc654f1) into feat/admin-api
- *(admin)* a target the viewer may not open is still named, only its link is withheld
- *(admin-ui)* rebuild the embedded dist (plugin titles)
- *(admin)* contract fixtures for the default dashboard widgets
- Merge main (9e6a9dce) into feat/admin-api
- Merge feat/admin-ui-plugin-title (the Plugins screen names plugins by title)
- Merge feat/plugin-title (a plugin states its own title, P2)
- Merge main (9e6a9dce, TableColumn.kind) into feat/admin-default-widgets
- Merge commit '22ebfb72e8166abb8f31cdd4720c485cf3eb452c' into feat/plugin-title
- *(admin-ui)* rebuild the embedded dist (TableColumn.kind)
- Merge feat/admin-ui (TableColumn.kind, UI half)
- Merge wip/codex-table-kind (TableColumn.kind, API half)
- *(admin)* the system plugins contract carries each plugin's title
- *(admin)* record the four contract fixtures the generator produced (#1719 inline rows, H2)
- *(admin-ui)* rebuild the embedded dist (Schema v2)
- Merge commit '4e0d10f983befd188d6fb187798036a1135e261b' into feat/plugin-title
- Merge commit '1fd27527' into feat/schema-v2-ui
- *(admin)* match on the foreign key instead of bool::then (clippy)
- Merge main (4e0d10f9) into feat/admin-api
- Merge branch 'feat/schema-v2' into feat/schema-v2-ui
- Merge branch 'main' into feat/schema-v2-ui
- Merge main (de9ab8cb) into feat/admin-api
- Merge main (de9ab8cb) into wip/codex-table-kind
- Merge main (de9ab8cb) into feat/admin-default-widgets
- *(admin-ui)* rebuild the embedded dist (audit search and filters)
- *(admin-ui)* the browser check's audit mock carries field labels, as the API does
- *(admin-ui)* rebuild the embedded dist (audit sheet, pager, T1/N1/B1, D8)
- Merge wip/antigravity-d8 (D8: the dashboard grid answers to its own width)
- *(admin-ui)* the audit tests read field labels, as the screen now shows them
- Merge wip/antigravity-audit-sheet@8c59e424 (audit entry in the wide sheet, AU5-AU8, labels)
- Merge feat/admin-ui@98c77987 (T1, N1, B1)
- rustfmt the default-widgets files
- Merge commit '0bb4c97b' into feat/plugin-title
- Merge feat/legacy-app-redirect@253382fa (old /app/ and /<table>/new admin URLs redirect)
- Merge main (1e897f37) into wip/codex-table-kind
- *(admin)* /admin/post/newer is a record id, not a non-redirect
- Merge main (1e897f37) into feat/admin-default-widgets
- Merge main (d1c37191) into wip/codex-file-links-main2
- Merge feat/admin-api@8f2cc05b and feat/admin-ui@0bd5e1ca (API polish + #112, with its SPA consumers, one round)
- *(admin)* an untyped number in a table column still looks like a number
- *(admin-ui)* the audit log names fields by label (source done, 8 tests still read the column names)
- *(admin-ui)* the audit change table follows the kind of entry (AU5 to AU8), without the labels
- *(admin-ui)* one focus-return hook for the sheets
- *(admin)* deprecate the two builtin dashboard widget helpers
- *(admin-ui)* rebuild the embedded dist for the audit label types
- Merge main (f9c60715, the admin flip) into feat/admin-default-widgets
- *(admin-ui)* read the 18 fixtures of Codex's cea65c4d (audit labels, signed file URLs, ID, sentence case)
- Merge main (f9c60715) into feat/admin-api
- Merge commit 'f9c60715' into feat/plugin-title
- Merge feat/admin-flip@60e21d2e (the flip: the new admin is served at <admin_base>/, the template admin is removed)
- Merge branch 'feat/admin-flip' into feat/plugin-title
- Merge feat/admin-ui@77aadae3 (D7: a table widget fits its card at every width)
- *(admin-ui)* D8, the dashboard grid answers to its own width (before measured, after not yet)
- *(admin)* a link that differs only in form is a change, and a blank inline input clears ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(admin-ui)* rebuild the embedded dist for the table widget that fits its card
- *(admin)* the files contract records a file column inside an inline row ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(admin)* say what the inline file-column guard actually closes ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- *(admin)* five tests of the flip assert what the API does, not what the template did
- Merge main (f30083a3) into wip/codex-file-links-merged
- Merge main (f30083a3) into feat/admin-default-widgets
- *(admin)* fix the five first-compile errors in the default-widgets tests
- *(admin)* the schema fixtures carry takes_link on every field ([#1719](https://github.com/dalmasonto/umbral/pull/1719))
- Merge branch 'main' into wip/atlas-flip-main3
- Merge main (f494707d) into fix/rc-0.0.14-security
- Merge feat/admin-ui@fffd55ba (K1 focus return, D6 one-line widget cells, broken-picture state)
- Merge main (b5a062da) into fix/rc-0.0.14-security
- *(admin-ui)* rebuild the embedded dist for focus return, one-line table cells and the picture mark
- *(admin)* seed the backend with the keys the file route must refuse
- *(admin)* the editor-kind unit test states the unbounded-text rule as it now is
- *(admin)* regenerate the schema fixtures for the "ID" label
- Merge branch 'main' into feat/admin-flip
- Merge feat/admin-ui@5951984a (E2: file and image input on the record form; gaps8 #111)
- *(admin)* take a plugin's title from the plugin, not a table
- *(admin-ui)* rebuild the embedded dist for the file and image input
- *(admin-ui)* the password form on the server's real answers
- *(admin)* the password, prefs and audit-scan tests use the API's routes
- *(workspace)* satisfy sqlx 0.9's SqlSafeStr in the test suites
- Merge main (b5a062da) into feat/admin-flip
- *(admin)* api_dashboard_sections opts out of the default widgets
- Merge main (b5a062da) into feat/admin-default-widgets
- Merge feat/admin-api@c01a2cb8 and feat/admin-ui@59ab28d6 (API batch + its SPA consumers, one round)
- *(admin-ui)* rebuild the embedded dist for the null file size and the contract types
- *(admin-ui)* read Codex's 70 contract fixtures, one consumer for each new one
- *(admin)* regenerate the file and password schema fixtures after the merge
- Merge branch 'main' into feat/admin-flip-step2
- *(admin-ui)* rebuild the embedded dist for the At-a-glance widgets and the write-once create form
- *(admin)* [**breaking**] delete the server-rendered admin, mount the legacy redirects
- *(admin)* one definition of the tables a viewer may see into
- Merge feat/admin-ui@671ee526 (CSP zero, toolbar, records search UI, custom views, audit fixes, A1)
- *(deps)* upgrade to sqlx 0.9.1 and sea-query 1.0.2 (library crates)
- *(admin-ui)* rebuild the embedded dist for the row-actions, toolbar, search and audit fixes
- *(admin)* delete the template admin's tests, keep every API behaviour
- *(admin)* a file part for a noedit column is refused on update, taken on create
- Merge main (e856bccf) into feat/admin-api
- *(admin)* pin through the Data API what only template tests proved
- *(admin)* pin soft delete, trash and restore through the Data API
- *(admin)* the prefs, file and password fixtures, and the labels the pluralizer moved
- *(admin)* move what the JSON API shares out of the template modules
- *(gaps)* file gaps8 #91, #92, #93 and #103; archive the closed ones
- *(admin-ui)* rebuild the embedded dist for the CSP fixes, dashboard sections and the sparkline
- *(admin)* contract generators for the prefs, file and password wire
- *(admin-ui)* rebuild the embedded dist for list 2, the toolbar and the custom view page
- Merge branch 'main' into feat/admin-ui
- Merge main (e534cd7f) into feat/admin-api
- *(admin)* pin dashboard sections, plain labels and the table icon in the fixtures
- *(admin)* commit the custom-view contract fixtures as generated
- *(admin)* one test per refused password, so a mutation names the rule it broke
- *(admin-ui)* pin the records-search contract
- *(admin-ui)* wait for the markdown chunk as long as a cold import takes
- *(admin)* print the catalog body, not the Reply, in the view widget test
- Merge main (bed69f59) into feat/admin-api
- *(admin)* create the password record through a model the admin can create
- *(admin-ui)* rebuild the embedded dist for the shell batch
- *(admin)* add the custom-view endpoint to the contract-fixture generator
- Merge branch 'main' into feat/admin-ui
- Merge main (bed69f59) into feat/admin-api-system
- *(admin)* the search endpoint's contract fixtures, as generated
- *(admin)* a String primary key is searched like any text column
- *(admin-ui)* rustfmt breaks the method chain in spa_dist's is_test_file
- Merge feat/admin-ui@85e8bd15 (admin SPA, embedded dist)
- *(admin)* give the password create tests the date_joined auth_user requires
- *(admin)* add the search endpoint to the contract-fixture generator
- *(admin-ui)* rustfmt breaks the method chain in spa_dist's is_test_file
- *(admin-ui)* rebuild dist
- *(admin-ui)* the Data API's audit and System contract fixtures, as generated
- *(admin)* the audit, system and schema contract fixtures, as generated
- *(admin-ui)* rebuild dist
- *(admin-ui)* the SPA's types are checked against the server's real responses
- *(admin-ui)* the Data API's contract fixtures, as generated
- *(admin)* a contract-fixture generator for the audit, system and schema endpoints
- Merge feat/admin-api (05ac071c) into feat/admin-api-system
- *(admin)* the Data API's contract fixtures, as generated
- Merge main (0d717625) into feat/admin-api-system
- Merge main into feat/admin-ui
- Merge branch 'main' into feat/admin-api
- *(admin)* contract fixtures, the Data API's real answers as a shared witness
- *(admin-ui)* rebuild dist
- *(admin-ui)* a one-day date range is valid and goes out as start=D&end=D
- *(admin)* make the refused-save audit case fail until audit works
- *(admin)* read the audit window through the shared parser
- Merge feat/admin-api (0e432150) into feat/admin-api-system
- *(admin)* prove an admin write reaches the Audit log, with who and from where
- *(admin-ui)* rebuild dist
- *(admin)* name the parser test's row type and pin the filtered total
- *(admin-ui)* rebuild dist
- Merge feat/admin-api (1ca53ccb) into feat/admin-api-system
- *(admin-ui)* rebuild dist
- *(admin)* run the action runner on String and Uuid primary keys, and record the guard mutations
- *(admin)* format the locked-inline test
- *(admin)* read the audit table's metadata from the full registry
- *(admin)* name models through AdminRegistry::label_for
- Merge branch 'feat/admin-api' into feat/admin-api-system
- *(admin-ui)* rebuild dist
- *(admin-ui)* rebuild dist
- *(admin-ui)* drop dependencies the admin does not use
- *(admin-ui)* sync design tokens to revision 9
- *(admin-ui)* rebuild dist
- *(admin-ui)* fixed-height shell; icon placeholder without a style attribute
- *(admin-ui)* ship light, dark and system themes only
- *(admin-ui)* rebuild dist
- *(ci)* clear remaining Rust 1.100 clippy warnings across workspace
- apply cargo fmt across touched crates

## [0.0.13](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.12...umbral-admin-v0.0.13) - 2026-09-24

### Added

- *(orm)* cache-aware to-one accessor — serves select_related with zero queries
- *(admin)* drag-resizable changelist columns + palette label polish (gaps4 #61, pass 7)
- *(admin)* dashboard labels match the rest of the admin (gaps4 #61, pass 6)
- *(admin)* tokenize legacy form/detail, de-duplicate form widgets (gaps4 #61, pass 5)
- *(admin)* cleaner record form + detail read-view (gaps4 #61, pass 4)
- *(admin)* changelist reads as a table editor (gaps4 #61, pass 3)
- *(orm)* model-level presentation/query metadata shared across plugins (gaps4 #95)
- *(orm)* #[umbral(str = "{a} {b}")] per-instance display template (model __str__)
- *(admin)* shell refinement — visible active nav + aligned topbar (gaps4 #61, pass 2)
- *(admin)* 'umbra dusk' cool-slate token refinement (gaps4 #61, pass 1)

### Fixed

- *(admin)* deterministic reflected nav URL in datatable rows fragment
- *(admin)* search-as-you-type replaces history instead of pushing (gaps4 #96)
- *(admin)* align theme palette tests with the cool-slate 'umbra dusk' values
- *(macros)* unify reverse-O2O + Task-5 parent-side accessor

### Other

- *(clippy)* clear remaining pre-existing warnings across the workspace
- *(clippy)* auto-fix needless_borrow and misc across plugins
- Merge feat/orm-relation-traversal into main: consolidate all gaps4 work

## [0.0.12](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.11...umbral-admin-v0.0.12) - 2026-08-16

### Added

- *(orm)* add NaiveDateTime field type (TIMESTAMP without time zone)
- *(orm)* #[umbral(precision, scale)] for numeric(N, M) decimals
- *(orm)* PostGIS geometry/geography spatial columns (feature-gated)
- *(orm)* arbitrary-precision BigDecimal + sub-second Time fix + round-trip sweep
- *(orm)* #[umbral(auto_uuid)] — generate a public v4 UUID on create

### Other

- *(readmes)* add the umbralrs.dev website link to every crate + plugin
- *(admin)* drop dead where_pk=None branch in fetch_rows_filtered
- *(admin)* dedup action perm-check into permcheck::require_codename

## [0.0.11](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.10...umbral-admin-v0.0.11) - 2026-08-02

### Fixed

- *(admin)* version-label guard matched v0.0.10 as v0.0.1

## [0.0.10](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.9...umbral-admin-v0.0.10) - 2026-07-15

### Fixed

- *(orm)* return the new PK in true shape from insert_form (gaps4 #26)
- *(admin)* write M2M selections inside the parent save transaction (gaps4 #14)
- *(security)* close the confirmed review_3 critical/high findings

## [0.0.9](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.8...umbral-admin-v0.0.9) - 2026-07-14

### Added

- *(admin)* the saved dashboard layout is now read, and draggable
- *(admin)* CSV export for any widget with rows behind it
- *(admin)* declarative widget filters for every widget kind

### Other

- *(plugins)* verify the install path for all 22 plugins, end to end
- *(admin,core)* derive the test schema in 25 more suites, and fix what it exposed
- derive the test schema from the models in 166 suites (gaps3 #78)
- install snippets say `cargo add`, so they cannot go stale

## [0.0.8](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.7...umbral-admin-v0.0.8) - 2026-07-13

### Added

- *(orm)* private/secret field tiers, enforced in the ORM

### Other

- clippy --fix across the plugins
- *(cli)* compile the scaffold's output; warn on a source-checkout scaffold

## [0.0.7](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.6...umbral-admin-v0.0.7) - 2026-07-12

### Added

- *(orm)* database views, regular and materialized (features #73)
- *(tasks)* type-safe enqueue — #[task] generates a typed handle (gaps3 #48)
- *(orm)* auto_user_add / auto_user — stamp who wrote the row (gaps3 #55)
- *(security)* mark personalised responses no-store, private

### Fixed

- *(admin)* the version label was a hardcoded lie; make it real and make it yours (gaps3 #67)
- *(templates)* static() emitted &#x2f; instead of / — and it worked anyway (gaps3 #66)
- *(migrate)* a bad env prefix made `migrate` succeed against nothing (gaps3 #59/#60/#61)

## [0.0.6](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.5...umbral-admin-v0.0.6) - 2026-07-07

### Added

- *(orm)* #[umbral(case_insensitive)] — DB-level case-insensitive columns (gaps3 #35)
- *(orm)* #[umbral(trim)] / #[umbral(lowercase)] field normalization (gaps3 #34)
- *(admin)* warn on CSRF-exposing SameSite=None config (gaps3 #28 admin #5)
- *(orm)* BEGIN IMMEDIATE for SQLite write transactions — the root-cause flake fix

### Fixed

- *(admin)* injection-safe delete button + de-flake preview-sheet test
- *(admin)* sniff upload magic bytes vs declared image type (audit_2 admin#6, gaps3 #27)
- *(admin)* don't fold a current_user lookup error into a login redirect

### Other

- *(workspace)* cargo fmt + save in-flight edits before gaps3 #28
- pin file-based SQLite test pools to max_connections(1) (the real flake fix)
- give raw SQLite test pools a busy_timeout to end SQLITE_BUSY flakes

## [0.0.5](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.4...umbral-admin-v0.0.5) - 2026-07-05

### Added

- *(orm)* #[umbral(privileged)] — default-deny mass assignment on write paths (audit_2 H3)
- *(admin)* enforce per-widget permission on render + data endpoint
- *(admin)* custom views in the sidebar nav
- *(admin)* register, route, and render custom admin views
- *(admin)* has_codename / require_codename permission check
- *(admin)* AdminView builder for custom admin views
- *(admin)* unified card recipe with shadow-card elevation
- *(admin)* neutral pure-white / near-black palette

### Fixed

- *(admin)* gate sidebar Dashboard link's ?dashboard=1 on restore_last_path
- *(admin)* delete actually deletes — CSRF on bulk/JS deletes + fix single-delete URL
- *(admin)* escapejs for inline-handler XSS + per-model View gates (audit_2 H5,H6)
- *(admin)* mount custom views under /custom-views/ namespace
- *(admin)* validate custom-view paths, don't panic (gaps3 #7)
- *(admin)* filter dashboard widget catalog by permission (gaps3 #6)
- *(admin)* gate custom-view widget data by the view's permission
- *(admin)* responsive changelist header (no button overflow on mobile)
- *(admin)* refresh changelist on save-and-continue
- *(admin)* make create/edit sheet responsive on small screens
- *(admin)* keep long numbered pagination after HTMX swaps
- *(admin)* single Tailwind theme source (theme.json)

### Other

- *(admin)* rebuild admin.css asset bundle
- cargo fmt across the workspace
- *(admin)* batch per-widget permission checks (gaps3 #8)
- *(admin)* custom-view behavioral tests + docs
- *(admin)* extract widget grid into a shared macro
- *(admin)* relocate divider-token rationale; fix test doc typo
- *(admin)* rebuild compiled admin.css for the visual refresh

## [0.0.3](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.2...umbral-admin-v0.0.3) - 2026-06-29

### Added

- *(auth)* add email_verified_at + AuthChallenge model

### Other

- Merge remote-tracking branch 'origin/main'
- *(auth)* add email_verified_at to stale auth_user DDLs in sessions/admin/rest tests

## [0.0.2](https://github.com/dalmasonto/umbral/compare/umbral-admin-v0.0.1...umbral-admin-v0.0.2) - 2026-06-26

### Other

- link READMEs to the documentation site
- remove Django framing across the codebase
- drop Django framing from crate metadata and code
- add per-crate READMEs for crates.io
