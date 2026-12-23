---
name: changelog-claims-audit
description: Use when writing or reviewing release notes (changelog/<version>.md, the root CHANGELOG.md, the website changelog) or when asked "what changed since vX", "is this claim true", "which releases are affected by this bug". Verifies every claim against tags, commits and code at HEAD, flags unsourced numbers, traces affected-version ranges with git, and link-checks the docs you touched.
---

# Auditing release-note claims against the code

## Context

Release notes written from commit subjects, agent summaries or memory drift from the code in predictable ways: a feature that already existed is listed as new, an opt-in is described as a default, a private type is named as public API, a number appears that no committed report contains, one fix is listed under Added, Fixed and Security. The 0.0.14-rc notes had all of these (the audit is in `planning/rollout-0.0.14-docs-plan.md` section 1.3 with its evidence files under `planning/rollout-0.0.14-docs-plan-evidence/`). Use this procedure before any release notes ship and when a human says the notes are "off".

## Approach

1. **Fix the range from tags, not dates.** Releases are workspace tags `umbral-v0.0.N` (per-crate tags are `umbral-<crate>-vX`). `git tag --list 'umbral-v*' --sort=version:refname`. The hotfix `v0.0.4` has only a workspace tag, so you cannot tell from git which crates it published. Use `<prev-tag>..HEAD` for everything below. Commits cherry-picked while branches were reconciled appear twice under different hashes in the same linear history (`--cherry-mark` does not catch that); list them with `git log --no-merges --format='%h %s' <prev-tag>..HEAD | sort -k2 | uniq -f1 -D` and count each change once.
2. **Inventory first, then claims.** `git log --no-merges --format='%h %s' <prev-tag>..HEAD -- plugins/umbral-<x>` per crate, plus `git diff --stat <prev-tag>..HEAD`. Build the list of user-visible changes from the diff; then lay the existing notes next to it. Anything in the notes with no commit is a candidate WRONG; anything in the diff with no note is a candidate MISSING.
3. **Verify each claim at HEAD, not at the commit.** A later commit may have reverted or reshaped it. For every bullet record the verdict (OK, WRONG, OVERSTATED, MISPLACED, INTERNAL, MISSING) and `file:line`. Check, in this order:
   - It exists at HEAD, and it is **public**: `pub` versus `pub(crate)` or a private module, and whether the `umbral` facade re-exports it. Never name a private type (`CompiledResource`, `PgAnyBind` were private); describe the effect instead.
   - **Default**: opt-in or on by default? A flipped default is a behaviour change and belongs in Upgrading.
   - **New or already there**: `git show <prev-tag>:<path> | grep -n <symbol>`. If it was at the previous tag, the change is a behaviour change or a fix, not an addition.
   - **Scope**: which backend, transport, crate or store. "Revokes other sessions" was true for the database store only; "bearer WebSocket auth" was WebSocket only.
   - **A test exercises it** through the public path. If the only test discards values or asserts SQL text, say "unverified" rather than "fixed".
   - **Absolutes** ("lock-free", "zero", "all", "arbitrarily deep", "every"): look for the counter-example (`RwLock`, a depth cap, one `unsafe` block elsewhere) before keeping the word.
4. **Every number needs a committed source.** `git grep -n -- '<figure>'` and `git log --all -S'<figure>' --oneline`. Result JSONs are gitignored, so a figure that only exists in a result file or a chat message is unsourced. Quote a figure only with its date, rig and comparison arm, and only against a baseline measured on the same rig. Derived ratios ("26.3x") must be recomputed from two sourced numbers. A claim like "zero `unsafe`" is checked with `git grep -n unsafe -- '*.rs'`; what you can usually say is "no `unsafe` was added by this work".
5. **Trace an affected range for a vulnerability by reading each tag.** Loop the tags and print the relevant definition: `for t in $(git tag --list 'umbral-v0.0.*' --sort=version:refname); do echo "== $t"; git show "$t:plugins/umbral-rest/src/lib.rs" | awk '/const DEFAULT_BLOCKED_TABLES/,/\];/'; done`. Find the introducing commit with `git log -S'<symbol>' --oneline -- <path>`. Confirm a workaround's signature at several tags before telling users to apply it. State plainly what was executed and what was derived from reading; an unexecuted exploit path is "derived from the code".
6. **Find the breaking and behaviour changes the notes omit.** `git diff <prev-tag>..HEAD -- 'crates/*/src' 'plugins/*/src' | grep -E '^[-+][[:space:]]*pub '` for renamed or removed items, then check by hand: new variants on enums that are not `#[non_exhaustive]`, new `pub` fields on types users build with struct literals, new trait bounds, flipped defaults, new validation that rejects previously accepted input, changed status codes. Schema changes: no built-in plugin ships migrations, so any new column on a plugin table means "run `makemigrations` then `migrate`" in Upgrading, with the table and column named.
7. **Shape the notes.** Highlights lead with outcomes (one clause of symbols each). Upgrading comes before Added when anything needs action. List each change once: a bug that existed at the previous tag goes under Fixed (or Security when it is a vulnerability), a feature under Added, a flipped default under Changed and Upgrading. Fixed means "was broken at the previous tag". Security is distinct vulnerabilities, not a recap of Fixed. No tracker IDs, no commit hashes, no private types. Prose stays on one line per paragraph. A fix that has not merged yet goes in as an HTML-commented `PENDING` bullet so it can never render as shipped.
8. **Keep the sibling files derived, not independent.** `changelog/<version>.md` is the source; the root `CHANGELOG.md`, `changelog/README.md`, `STABILITY.md`, `llms.txt` (both copies) and the website changelog rows are derived from it in the same release PR. Check their dates against the tag (`git log -1 --format=%ad --date=short <tag>`).
9. **Link-check every doc page you touched.** Save the script below as `linkcheck.py` outside the docs tree and run `python3 -I linkcheck.py <changed .mdx files>` from the repo root (no arguments checks every page). It resolves each `/docs/v0.0.1/...` link to a page file and reports folder-only links separately.

```python
#!/usr/bin/env python3
import pathlib, re, sys

ROOT = pathlib.Path("documentation/docs/v0.0.1")
LINK = re.compile(r"\]\((/docs/v0\.0\.1/[^)\s#]*)(#[^)\s]*)?\)")

def classify(path):
    rel = path.removeprefix("/docs/v0.0.1/").strip("/")
    candidates = [ROOT / f"{rel}.mdx", ROOT / rel / "index.mdx"] if rel else [ROOT / "index.mdx"]
    if any(c.exists() for c in candidates):
        return "ok"
    return "folder" if (ROOT / rel).is_dir() else "dead"

files = [pathlib.Path(a) for a in sys.argv[1:]] or sorted(ROOT.rglob("*.mdx"))
dead = folder = 0
for f in files:
    for n, line in enumerate(f.read_text().splitlines(), 1):
        for m in LINK.finditer(line):
            kind = classify(m.group(1))
            if kind == "dead":
                dead += 1
                print(f"{f}:{n}: dead link {m.group(1)}")
            elif kind == "folder":
                folder += 1
                print(f"{f}:{n}: folder link (no page file) {m.group(1)}")
print(f"{len(files)} file(s) checked, {dead} dead link(s), {folder} folder link(s)")
sys.exit(1 if dead else 0)
```

## Why

Commit subjects describe intent; the code at HEAD describes behaviour, and users act on behaviour. Tags rather than dates bound the range because the history contains reconciled and cherry-picked commits and a hotfix with no per-crate tags. Number-tracing exists because a performance figure that cannot be reproduced from the repo will be quoted back at the project, and a wrong affected-version range in a security advisory sends users either into needless panic or false safety. Auditing every bullet, rather than a sample, is what turns up the double-counted items and the flipped defaults.

## Pitfalls

- **Per-crate `CHANGELOG.md` files are generated** from commit subjects by release-plz and repeat the same overstatements; do not use them as evidence.
- **Folder-only links** (`/docs/v0.0.1/orm`) have no page file. The checker lists them as folder links, not dead links, because whether Specra serves a folder URL without an index page was not verified (Specra is not installed in the worktree). Four exist today (`cli/transferdata.mdx`, `rest/bulk.mdx`, `web/pagination.mdx` twice); confirm on the rendered site before deciding they are bugs.
- **Table cells and code spans**: a `|` inside a code span breaks a Markdown table row; escape it or reword.
- **Tag name**: `v0.0.13` does not exist, `umbral-v0.0.13` does.
- **`git show <tag>:path` paths are as of that tag.** A file moved or renamed since (for example the workspace root manifest moved from `crates/Cargo.toml`) needs the old path.
- **Do not run cargo for this audit.** Everything above is read-only git and file reads. Behaviour you cannot confirm by reading is reported as unverified, and the build agent runs it.

## See also

- `planning/rollout-0.0.14-docs-plan.md` section 1.3 (worked example of the verdict tables), section 5.8 (affected-range trace and advisory draft) and its evidence directory.
- `changelog/README.md` and `changelog/0.0.13.md` (the target style).
- The `umbral-review` skill for auditing code rather than notes.
- CLAUDE.md, "Writing conventions" and "Documentation".
