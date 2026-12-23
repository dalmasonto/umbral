//! gaps8 #31 meta-guard: no built-in plugin can register a model without having
//! made, and tested, the decision about REST exposure.
//!
//! The decision itself lives with each plugin: a framework table carries
//! `#[umbral(internal)]` (or is named in that plugin's `PUBLIC_BY_DESIGN`), and
//! the plugin's own `tests/` boots it next to a default `RestPlugin` and checks,
//! over real HTTP, that every table `Plugin::models()` reports is closed. That is
//! deliberately NOT one central test: it would make `umbral-rest` depend on every
//! other plugin, which is the inversion this fix removes, and it would force every
//! `umbral-rest` test build to compile all of them.
//!
//! What a distributed guard cannot catch is the plugin nobody wrote a guard for.
//! `auth_token` and `auth_challenge` leaked for exactly that reason: nothing made
//! the omission visible. This test closes that gap with a source scan (no plugin
//! dependency, no compilation of other crates): every `plugins/*` crate whose
//! `src/` registers a model through `ModelMeta::for_::<..>()` must have a test
//! file that mentions both `umbral_rest` and `PUBLIC_BY_DESIGN`.
//!
//! A third-party plugin outside this workspace is not scanned; its authors are
//! pointed at the same pattern by the "Internal models" docs page.

use std::fs;
use std::path::{Path, PathBuf};

/// Plugin crates that match the scan but own no models, each with the reason.
/// `umbral-rest` is the host of this test: `RestPlugin::models()` returns an empty
/// vec ("it serves app-registered ones"), and its `ModelMeta::for_` calls are in
/// its own unit tests.
const OWNS_NO_MODELS: &[&str] = &["umbral-rest"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// True when the file registers a model with the framework: it implements
/// `fn models(&self)` and builds at least one `ModelMeta::for_::<..>()` outside a
/// comment (doc examples that show the call do not count).
fn registers_models(source: &str) -> bool {
    let code: Vec<&str> = source
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect();
    let has_models_fn = code.iter().any(|l| l.contains("fn models(&self)"));
    let builds_meta = code.iter().any(|l| l.contains("ModelMeta::for_::<"));
    has_models_fn && builds_meta
}

#[test]
fn every_plugin_that_registers_models_has_an_exposure_guard() {
    let plugins_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("plugins/ directory")
        .to_path_buf();

    let mut checked = 0;
    let mut missing: Vec<String> = Vec::new();

    let mut crates: Vec<PathBuf> = fs::read_dir(&plugins_dir)
        .expect("read plugins/")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("Cargo.toml").is_file() && p.join("src").is_dir())
        .collect();
    crates.sort();

    for krate in crates {
        let name = krate.file_name().unwrap().to_string_lossy().into_owned();
        if OWNS_NO_MODELS.contains(&name.as_str()) {
            continue;
        }

        let mut sources = Vec::new();
        rust_files(&krate.join("src"), &mut sources);
        let registers = sources
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .any(|s| registers_models(&s));
        if !registers {
            continue;
        }
        checked += 1;

        let mut tests = Vec::new();
        rust_files(&krate.join("tests"), &mut tests);
        let guarded = tests
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .any(|s| s.contains("PUBLIC_BY_DESIGN") && s.contains("umbral_rest"));
        if !guarded {
            missing.push(name);
        }
    }

    assert!(
        checked >= 8,
        "the scan found only {checked} plugin crates that register models; the walk is \
         broken (expected auth, sessions, permissions, tasks, logs, tenants, oauth, storage, \
         admin), so this guard would pass vacuously"
    );
    assert!(
        missing.is_empty(),
        "these plugins register models but have no REST exposure guard: {missing:?}. Add \
         `tests/rest_internal_default.rs` (copy one from another plugin): boot the plugin \
         next to `RestPlugin::default()`, walk `Plugin::models()`, and require each table to \
         be `#[umbral(internal)]` or named in `PUBLIC_BY_DESIGN` with a reason."
    );
}
