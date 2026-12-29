# gaps10 - post-0.0.14 carry-over items (filed 2026-12-30)

Moved from `changelog/0.0.14.md` ("Known limitations" and "Known untested") so the public release notes stay focused on shipped changes while these items remain tracked for follow-up.

1. [ ] **`CursorPagination` ordering:** Built-in `CursorPagination` pages by primary key only; a different `?ordering=` is accepted and pages incorrectly.
2. [ ] **Per-process caches and tickets:** The session and user caches are per process. A revoked session or deactivated user can stay valid in other processes for up to 300 s and 60 s. Realtime tickets are per process too.
3. [ ] **Cookie / non-revocable session store revocation:** The cookie session store and custom session stores that do not implement revocation cannot end a user's other sessions on a password change (a warning is logged and bearer tokens are still revoked).
4. [ ] **RLS on tenant schemas:** RLS policies are not applied to tenant schemas; a boot warning says so.
5. [ ] **`umbral-logs` and `umbral-tasks` default `admin` feature:** Both crates enable `admin` by default and pull `umbral-admin` into the build. Make it opt-in in a later release (turning it off today with `default-features = false` drops their `admin_model()`).
6. [ ] **Postgres `xml`/`ltree`/`bit` with `join_related` + `.only(..)`:** Reading these columns through `join_related` combined with `.only(..)` can still fail on Postgres because the trimmed select does not cast the parent's columns, and no test covers that combination.
7. [ ] **REST/admin decoding of Postgres specialized columns:** Reading `inet`, `cidr`, `macaddr`, `tsvector`, and array columns through REST and the admin can come back null when the value cannot be decoded as text.
8. [ ] **Best-effort audit inserts:** If the audit insert or opening its savepoint fails, the write still succeeds and logs at error level. Decide whether an audited write should fail in that case.
9. [ ] **Custom user model REST exposure:** A custom user model (any table not named `auth_user`) is still served by REST by default unless excluded or marked `#[umbral(internal)]`. Plan to close it by default in a later release.
10. [ ] **Gated media proxy hardening:** A gated media proxy in front of a path-joining backend still relies on key validation alone.
11. [ ] **Live S3 integration testing:** The S3 storage backend integration test needs a live S3-compatible server and bucket and was skipped in the 0.0.14 release checks, so S3 behavior (including the `exists()` fix) has not been exercised end to end.
