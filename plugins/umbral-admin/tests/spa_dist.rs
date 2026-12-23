//! The committed `ui/dist` must be a build of the committed `ui/` sources.
//!
//! `dist/` is committed (the crate embeds it, `cargo package` ships it, every example path-depends
//! on it), so it can silently fall behind `ui/src`. `npm run build` records a hash of the inputs in
//! `ui/dist/.source-hash`; this test recomputes it and fails with the rebuild command on a mismatch.
//! It is a test, not a `build.rs` check, on purpose: a stale UI must never break `cargo build`, but
//! the release gate (the test suite) must catch it.
//!
//! The algorithm is the one in `ui/scripts/source-hash.mjs`. Keep the two in lockstep:
//!
//! - inputs: `ROOT_FILES` (all required) plus every file under `src/` and `public/`, skipping
//!   dotfiles, `__tests__/` and `__contracts__/` directories and `*.test.ts(x)` (tests and the
//!   Data API's contract fixtures are not inputs to the bundle);
//! - order: ascending by `/`-joined relative path;
//! - digest: sha256 over, per file, `rel \0 byte-length-in-decimal \0 bytes \0`;
//! - recorded form: lowercase hex plus a newline.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

const ROOT_FILES: &[&str] = &[
    "package.json",
    "package-lock.json",
    "index.html",
    "vite.config.ts",
    "tsconfig.json",
    "components.json",
];
const TREES: &[&str] = &["src", "public"];
const REBUILD: &str = "cd plugins/umbral-admin/ui && npm ci && npm run build";

fn ui_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("ui")
}

fn is_test_file(rel: &str) -> bool {
    rel.split('/')
        .any(|segment| segment == "__tests__" || segment == "__contracts__")
        || rel.ends_with(".test.ts")
        || rel.ends_with(".test.tsx")
}

fn walk(ui: &Path, rel: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(ui.join(rel)).expect("read ui tree") {
        let entry = entry.expect("ui entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let child = format!("{rel}/{name}");
        let kind = entry.file_type().expect("file type");
        if kind.is_dir() {
            walk(ui, &child, out);
        } else if kind.is_file() && !is_test_file(&child) {
            out.push(child);
        }
    }
}

fn source_hash(ui: &Path) -> String {
    let mut files: Vec<String> = Vec::new();
    for name in ROOT_FILES {
        assert!(
            ui.join(name).is_file(),
            "required UI input ui/{name} is missing"
        );
        files.push((*name).to_string());
    }
    for tree in TREES {
        if ui.join(tree).is_dir() {
            walk(ui, tree, &mut files);
        }
    }
    files.sort();

    let mut hasher = Sha256::new();
    for rel in &files {
        let bytes = std::fs::read(ui.join(rel)).expect("read ui input");
        hasher.update(rel.as_bytes());
        hasher.update([0u8]);
        hasher.update(bytes.len().to_string().as_bytes());
        hasher.update([0u8]);
        hasher.update(&bytes);
        hasher.update([0u8]);
    }
    format!("{:x}", hasher.finalize())
}

#[test]
fn committed_dist_is_a_build_of_the_committed_ui_sources() {
    let ui = ui_dir();
    let recorded =
        std::fs::read_to_string(ui.join("dist").join(".source-hash")).unwrap_or_else(|e| {
            panic!(
                "ui/dist/.source-hash is missing ({e}). Rebuild the embedded admin UI:\n  {REBUILD}"
            )
        });
    let actual = source_hash(&ui);
    assert_eq!(
        recorded.trim(),
        actual,
        "the embedded admin UI (ui/dist) is stale: ui/ changed since it was built.\n\
         Rebuild it and commit the result in its own commit:\n  {REBUILD}"
    );
}
