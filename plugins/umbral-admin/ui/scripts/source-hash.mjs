// Staleness guard for the committed `dist/` (the umbral-admin crate embeds it).
//
//   node scripts/source-hash.mjs --write   # after `vite build`: record the hash in dist/.source-hash
//   node scripts/source-hash.mjs --check   # exit 1 (with the rebuild command) if dist/ is stale
//
// The Rust test `tests/spa_dist.rs` recomputes the SAME hash and fails the cargo suite when it
// differs, so a stale dist is caught where the release gate runs. Keep the two in lockstep:
//
//   inputs : ROOT_FILES (all required) + every file under src/ and public/,
//            skipping dotfiles, `__tests__/` and `__contracts__/` dirs and `*.test.ts(x)` (tests and the
//            Data API's contract fixtures don't change the bundle)
//   order  : ascending by "/"-joined relative path (ASCII paths only)
//   digest : sha256 over, per file:  rel \0 byte-length(decimal) \0 bytes \0
//   output : lowercase hex + "\n"
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT_FILES = [
  "package.json",
  "package-lock.json",
  "index.html",
  "vite.config.ts",
  "tsconfig.json",
  "components.json",
];
export const TREES = ["src", "public"];

const isTestFile = (rel) =>
  rel.split("/").some((segment) => segment === "__tests__" || segment === "__contracts__") || /\.test\.tsx?$/.test(rel);

function walk(uiDir, rel, out) {
  for (const entry of readdirSync(join(uiDir, rel), { withFileTypes: true })) {
    if (entry.name.startsWith(".")) continue;
    const childRel = `${rel}/${entry.name}`;
    if (entry.isDirectory()) walk(uiDir, childRel, out);
    else if (entry.isFile() && !isTestFile(childRel)) out.push(childRel);
  }
}

export function computeSourceHash(uiDir) {
  const files = [];
  for (const f of ROOT_FILES) {
    if (!existsSync(join(uiDir, f))) {
      throw new Error(`source-hash: required input ui/${f} is missing`);
    }
    files.push(f);
  }
  for (const tree of TREES) {
    if (existsSync(join(uiDir, tree))) walk(uiDir, tree, files);
  }
  files.sort();
  const h = createHash("sha256");
  for (const rel of files) {
    const bytes = readFileSync(join(uiDir, rel));
    h.update(rel);
    h.update("\0");
    h.update(String(bytes.length));
    h.update("\0");
    h.update(bytes);
    h.update("\0");
  }
  return h.digest("hex");
}

const REBUILD = "cd plugins/umbral-admin/ui && npm ci && npm run build";

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const uiDir = join(dirname(fileURLToPath(import.meta.url)), "..");
  const hashFile = join(uiDir, "dist", ".source-hash");
  const mode = process.argv[2];
  const hash = computeSourceHash(uiDir);
  if (mode === "--write") {
    if (!existsSync(join(uiDir, "dist", "index.html"))) {
      console.error("source-hash: dist/index.html is missing; run `vite build` first");
      process.exit(1);
    }
    writeFileSync(hashFile, `${hash}\n`);
    console.log(`source-hash: wrote dist/.source-hash (${hash.slice(0, 12)}…)`);
  } else if (mode === "--check") {
    const recorded = existsSync(hashFile) ? readFileSync(hashFile, "utf8").trim() : "";
    if (recorded !== hash) {
      console.error(`The embedded admin UI (ui/dist) is stale. Rebuild it:\n  ${REBUILD}`);
      process.exit(1);
    }
    console.log("source-hash: dist is up to date");
  } else {
    console.error("usage: node scripts/source-hash.mjs --write | --check");
    process.exit(2);
  }
}
