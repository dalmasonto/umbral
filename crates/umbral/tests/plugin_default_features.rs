//! Guard: a plugin's DEFAULT cargo features must not add another plugin's crate
//! to its dependency graph (gaps8 #33).
//!
//! The architecture rule (CLAUDE.md, "Dependency inversion") is that plugins are
//! opt-in: `cargo add umbral-rls` must not drag `umbral-admin` (and, once the
//! React admin is embedded, its whole SPA bundle) into an app that never mounts
//! an admin. A plugin that has an *integration* with a sibling plugin declares
//! that sibling as an `optional = true` dependency behind a feature, and leaves
//! the feature off by default so the caller opts in with `features = ["admin"]`.
//!
//! What this checks, for every `plugins/*/Cargo.toml`:
//!
//! 1. Collect the `[dependencies]` entries that are `optional = true` AND name
//!    another plugin crate in this repo.
//! 2. Walk the closure of the `default` feature (`dep:x`, `x/feat`, nested
//!    feature names, and the implicit feature an optional dependency creates).
//! 3. Any optional plugin dependency reached from `default` is a violation.
//!
//! Hard (non-optional) plugin dependencies, such as `umbral-admin` -> `umbral-auth`,
//! are real requirements of that plugin and are deliberately out of scope: the
//! rule is about integrations that should have been opt-in.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

/// Known violations, `(plugin crate, plugin crate its default features pull in)`.
///
/// These two predate the guard and are tracked as gaps8 #50: `umbral-logs` and
/// `umbral-tasks` both ship `default = ["admin"]` for an `admin_model()` helper.
/// They are listed so the guard can land green and still forbid every NEW
/// offender. The list is exact in both directions: a plugin that fixes its
/// default must also be removed from here (`known_violations_are_not_stale`),
/// so the allowlist can only shrink.
const KNOWN_VIOLATIONS: &[(&str, &str)] = &[
    // gaps8 #50: flip `default = []` and add the self dev-dependency, the way
    // umbral-rls did for gaps8 #33, then delete these two lines.
    ("umbral-logs", "umbral-admin"),
    ("umbral-tasks", "umbral-admin"),
];

fn plugins_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// Every `plugins/*/Cargo.toml`, keyed by the package name.
fn load_plugin_manifests() -> BTreeMap<String, toml::Table> {
    let mut out = BTreeMap::new();
    let dir = plugins_dir();
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let path = entry.unwrap().path().join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let table: toml::Table = text
            .parse()
            .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        let name = table["package"]["name"]
            .as_str()
            .unwrap_or_else(|| panic!("{} has no package.name", path.display()))
            .to_string();
        out.insert(name, table);
    }
    out
}

/// The plugin crates in `plugin_names` that `manifest` pulls in through its
/// `default` feature, by way of an optional dependency.
fn default_plugin_pulls(
    manifest: &toml::Table,
    self_name: &str,
    plugin_names: &BTreeSet<String>,
) -> BTreeSet<String> {
    // dependency key -> real package name, for optional plugin dependencies only.
    let mut optional_plugin_deps: BTreeMap<String, String> = BTreeMap::new();
    if let Some(deps) = manifest.get("dependencies").and_then(|d| d.as_table()) {
        for (key, spec) in deps {
            let Some(spec) = spec.as_table() else {
                continue;
            };
            if spec.get("optional").and_then(|o| o.as_bool()) != Some(true) {
                continue;
            }
            // `foo = { package = "umbral-foo", .. }` renames the key.
            let package = spec.get("package").and_then(|p| p.as_str()).unwrap_or(key);
            if package != self_name && plugin_names.contains(package) {
                optional_plugin_deps.insert(key.clone(), package.to_string());
            }
        }
    }

    let features = manifest
        .get("features")
        .and_then(|f| f.as_table())
        .cloned()
        .unwrap_or_default();

    // Walk the closure of `default`, collecting every dependency key it enables.
    let mut enabled_deps: BTreeSet<String> = BTreeSet::new();
    let mut seen_features: BTreeSet<String> = BTreeSet::new();
    let mut pending: Vec<String> = features
        .get("default")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    while let Some(entry) = pending.pop() {
        if let Some(dep) = entry.strip_prefix("dep:") {
            enabled_deps.insert(dep.to_string());
        } else if let Some((left, _feature)) = entry.split_once('/') {
            // `dep/feat` enables `dep`; `dep?/feat` is weak and does not.
            if !left.ends_with('?') {
                enabled_deps.insert(left.to_string());
            }
        } else if let Some(sub) = features.get(&entry).and_then(|f| f.as_array()) {
            if seen_features.insert(entry) {
                pending.extend(sub.iter().filter_map(|v| v.as_str().map(String::from)));
            }
        } else {
            // Not a declared feature: the implicit feature an optional
            // dependency creates when no `dep:` syntax is used for it.
            enabled_deps.insert(entry);
        }
    }

    enabled_deps
        .iter()
        .filter_map(|dep| optional_plugin_deps.get(dep).cloned())
        .collect()
}

/// `(plugin, pulled-in plugin)` for every default-feature plugin pull in the repo.
fn actual_violations() -> BTreeSet<(String, String)> {
    let manifests = load_plugin_manifests();
    let names: BTreeSet<String> = manifests.keys().cloned().collect();
    let mut out = BTreeSet::new();
    for (name, manifest) in &manifests {
        for pulled in default_plugin_pulls(manifest, name, &names) {
            out.insert((name.clone(), pulled));
        }
    }
    out
}

fn known() -> BTreeSet<(String, String)> {
    KNOWN_VIOLATIONS
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn no_plugin_pulls_another_plugin_in_by_default() {
    let new: Vec<_> = actual_violations().difference(&known()).cloned().collect();
    assert!(
        new.is_empty(),
        "these plugins pull another plugin crate into the dependency graph through their \
         DEFAULT cargo features: {new:?}. Make the feature opt-in (`default = []`, and a path-only \
         self dev-dependency with `features = [..]` so the plugin's own tests still build it), as \
         umbral-rls does (gaps8 #33). Do not add to KNOWN_VIOLATIONS."
    );
}

#[test]
fn known_violations_are_not_stale() {
    let stale: Vec<_> = known().difference(&actual_violations()).cloned().collect();
    assert!(
        stale.is_empty(),
        "KNOWN_VIOLATIONS lists {stale:?}, but those plugins no longer pull the other plugin in \
         by default. The fix landed: delete the entry so the allowlist shrinks (gaps8 #50)."
    );
}

/// The walker must actually see the manifests it is meant to police, or the two
/// tests above pass vacuously on an empty or misread tree.
#[test]
fn guard_sees_the_real_plugin_tree() {
    let manifests = load_plugin_manifests();
    assert!(
        manifests.len() >= 15,
        "expected the plugins/ tree, found only {:?}",
        manifests.keys().collect::<Vec<_>>()
    );
    let names: BTreeSet<String> = manifests.keys().cloned().collect();
    // umbral-rls has an optional umbral-admin integration, and (gaps8 #33) must
    // not reach it from `default`; the same dependency IS reached when the
    // `admin` feature is the thing being enabled, so the optional edge is real.
    let rls = &manifests["umbral-rls"];
    assert!(
        rls["dependencies"]["umbral-admin"]["optional"].as_bool() == Some(true),
        "umbral-rls no longer has an optional umbral-admin dependency; update this canary"
    );
    assert!(default_plugin_pulls(rls, "umbral-rls", &names).is_empty());
    // And the detector fires on a known offender, straight from the real tree.
    assert_eq!(
        default_plugin_pulls(&manifests["umbral-logs"], "umbral-logs", &names),
        BTreeSet::from(["umbral-admin".to_string()]),
        "umbral-logs is the known offender (gaps8 #50); if it was fixed, drop it from \
         KNOWN_VIOLATIONS and re-point this canary at another offender or a synthetic manifest"
    );
}

mod detector {
    use super::*;

    fn pulls(manifest: &str) -> BTreeSet<String> {
        let table: toml::Table = manifest.parse().unwrap();
        let names = ["umbral-admin", "umbral-auth", "umbral-x"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        default_plugin_pulls(&table, "umbral-x", &names)
    }

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    const DEPS: &str = r#"
        [package]
        name = "umbral-x"
        [dependencies]
        umbral-admin = { path = "../umbral-admin", optional = true }
        umbral-auth = { path = "../umbral-auth" }
    "#;

    #[test]
    fn direct_dep_feature_in_default_is_flagged() {
        let m = format!("{DEPS}\n[features]\ndefault = [\"dep:umbral-admin\"]");
        assert_eq!(pulls(&m), set(&["umbral-admin"]));
    }

    #[test]
    fn nested_feature_alias_in_default_is_flagged() {
        let m = format!(
            "{DEPS}\n[features]\ndefault = [\"admin\"]\nadmin = [\"ui\"]\nui = [\"dep:umbral-admin\"]"
        );
        assert_eq!(pulls(&m), set(&["umbral-admin"]));
    }

    #[test]
    fn dep_slash_feature_in_default_is_flagged_but_weak_form_is_not() {
        let strong = format!("{DEPS}\n[features]\ndefault = [\"umbral-admin/foo\"]");
        assert_eq!(pulls(&strong), set(&["umbral-admin"]));
        let weak = format!("{DEPS}\n[features]\ndefault = [\"umbral-admin?/foo\"]");
        assert!(pulls(&weak).is_empty());
    }

    #[test]
    fn implicit_optional_dep_feature_in_default_is_flagged() {
        let m = format!("{DEPS}\n[features]\ndefault = [\"umbral-admin\"]");
        assert_eq!(pulls(&m), set(&["umbral-admin"]));
    }

    #[test]
    fn opt_in_feature_not_in_default_is_clean() {
        let m = format!("{DEPS}\n[features]\ndefault = []\nadmin = [\"dep:umbral-admin\"]");
        assert!(pulls(&m).is_empty());
    }

    #[test]
    fn hard_plugin_dependency_is_out_of_scope() {
        // umbral-auth is a non-optional dependency: a real requirement, not an
        // integration that should have been opt-in.
        let m = format!("{DEPS}\n[features]\ndefault = []");
        assert!(pulls(&m).is_empty());
    }

    #[test]
    fn a_non_plugin_optional_dependency_is_ignored() {
        let m = r#"
            [package]
            name = "umbral-x"
            [dependencies]
            redis = { version = "0.27", optional = true }
            [features]
            default = ["dep:redis"]
        "#;
        assert!(pulls(m).is_empty());
    }

    #[test]
    fn renamed_dependency_is_resolved_to_its_package() {
        let m = r#"
            [package]
            name = "umbral-x"
            [dependencies]
            adm = { package = "umbral-admin", path = "../umbral-admin", optional = true }
            [features]
            default = ["dep:adm"]
        "#;
        assert_eq!(pulls(m), set(&["umbral-admin"]));
    }
}
