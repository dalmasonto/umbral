//! Drift guard for `RESERVED_PLUGIN_COMMAND_NAMES` (gaps8 #131).
//!
//! `umbral-cli` cannot depend on every built-in plugin crate (that would create
//! a workspace cycle and pull optional plugins into the CLI), so it keeps the
//! hand-listed `RESERVED_PLUGIN_COMMAND_NAMES`. This test scans `plugins/*/src/`
//! for every `PluginCommand` command registered via `clap::Command::new(...)`
//! and asserts bidirectional equality with `RESERVED_PLUGIN_COMMAND_NAMES`:
//!
//! - Adding a command to a built-in plugin without reserving it fails here.
//! - Leaving a stale name in `RESERVED_PLUGIN_COMMAND_NAMES` after removing a
//!   plugin command also fails here.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use umbral_cli::scaffold::RESERVED_PLUGIN_COMMAND_NAMES;

fn plugins_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Extract literal string arguments from `clap::Command::new("...")` calls.
fn extract_command_new_literals(src: &str) -> Vec<String> {
    let needle = "clap::Command::new(\"";
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(idx) = rest.find(needle) {
        let after = &rest[idx + needle.len()..];
        if let Some(end) = after.find('"') {
            out.push(after[..end].to_string());
            rest = &after[end + 1..];
        } else {
            break;
        }
    }
    out
}

/// Extract the command names returned by `ScaffoldClass::command_name` in
/// `plugins/umbral-rest/src/commands.rs`, where `clap::Command::new` takes a
/// helper call instead of a string literal.
fn extract_rest_scaffold_commands(src: &str) -> Vec<String> {
    let Some(start) = src.find("pub fn command_name(") else {
        return Vec::new();
    };
    let fn_body = &src[start..];
    let Some(close) = fn_body.find("\n    }") else {
        return Vec::new();
    };
    let body = &fn_body[..close];
    let mut out = Vec::new();
    for line in body.lines() {
        if let Some((_, rhs)) = line.split_once("=> \"")
            && let Some(end) = rhs.find('"')
        {
            out.push(rhs[..end].to_string());
        }
    }
    out
}

fn discovered_plugin_commands() -> BTreeSet<String> {
    let mut files = Vec::new();
    let dir = plugins_dir();
    for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let src_dir = entry.unwrap().path().join("src");
        if src_dir.is_dir() {
            collect_rs_files(&src_dir, &mut files);
        }
    }
    assert!(
        !files.is_empty(),
        "expected plugin source files under {}",
        dir.display()
    );

    let mut found = BTreeSet::new();
    for file in files {
        let text = fs::read_to_string(&file).unwrap();
        for name in extract_command_new_literals(&text) {
            found.insert(name);
        }
        if file.ends_with("umbral-rest/src/commands.rs") {
            for name in extract_rest_scaffold_commands(&text) {
                found.insert(name);
            }
        }
    }
    found
}

#[test]
fn reserved_plugin_command_names_match_all_builtin_plugins() {
    let discovered = discovered_plugin_commands();
    let reserved: BTreeSet<String> = RESERVED_PLUGIN_COMMAND_NAMES
        .iter()
        .map(|s| s.to_string())
        .collect();

    let missing: Vec<_> = discovered.difference(&reserved).cloned().collect();
    let stale: Vec<_> = reserved.difference(&discovered).cloned().collect();

    assert!(
        missing.is_empty() && stale.is_empty(),
        "RESERVED_PLUGIN_COMMAND_NAMES has drifted from built-in plugin commands (gaps8 #131).\n\
         missing (in plugin `commands()` but not reserved): {missing:?}\n\
         stale (in RESERVED_PLUGIN_COMMAND_NAMES but no plugin registers it): {stale:?}"
    );
}
