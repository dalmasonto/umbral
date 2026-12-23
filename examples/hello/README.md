# umbral-hello

A minimal umbral app for framework benchmarks: one model and four endpoints (plain text, JSON, a database read, a database write). It has no session, auth or other plugins, only the core and the ORM, so the numbers reflect the framework and the ORM and not a large app's middleware stack.

## Run it

```bash
cd examples/hello
cargo run
```

A bare `cargo run` starts the server (the CLI defaults to `serve`) on the address in your settings, `127.0.0.1:8000` by default (override with `--addr` or `UMBRAL_BIND_ADDR`). The database defaults to a WAL-mode SQLite file, `hello_bench.db`, opened with umbral's `connect_sqlite` (WAL, `synchronous=NORMAL`, a 5 second busy timeout). Point `UMBRAL_DATABASE_URL` at another database to override it.

The read and write endpoints use a `hello_note` table. The example ships no `migrations/` directory, so create the table once with the usual loop:

```bash
cargo run -- makemigrations
cargo run -- migrate
```

## Endpoints

| Path | What it does |
|---|---|
| `/bench/text` | Returns a fixed plain-text string. |
| `/bench/json` | Returns a small fixed JSON document. |
| `/bench/notes/read` | Reads the newest 25 notes and counts all notes. |
| `/bench/notes/write` | Inserts one note and returns `ok`. |

```bash
curl http://127.0.0.1:8000/bench/text
curl http://127.0.0.1:8000/bench/notes/read
```

## What it demonstrates

Every umbral symbol in `src/main.rs` comes through the facade; there is no `umbral_core::` or `umbral_macros::` anywhere in the file. It shows `#[derive(Model)]` on a small struct, the ambient `Note::objects()` queries, `JsonResponse`, a `Routes::new().get(..)` builder, and `umbral_cli::dispatch(app)` for the command line.

## Workspace note

`examples/hello/` is its own Cargo project with its own `Cargo.lock`, and it is intentionally not a member of the umbral workspace. That is what makes it a real downstream-consumer smoke test: a missing facade re-export breaks here, not silently inside the workspace.
