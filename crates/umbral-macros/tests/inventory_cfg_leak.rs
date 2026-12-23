//! The derive/attribute macros must not leak `inventory`'s lint noise into the crate that uses them.
//!
//! `inventory` >= 0.3.26 expands `cfg(target_os = "qnx")` inside `submit!`. rustc 1.96's check-cfg does not
//! know `qnx` (the OS is `nto`), and `unexpected_cfgs` is evaluated in the EXPANDING crate, so every
//! `#[derive(Model)]`, `#[derive(Dto)]` and `#[umbral::task]` in a downstream crate warned (a hard error under
//! `-D warnings`, which is what `umbral startproject` + `cargo check` runs in `umbral-cli`'s
//! `scaffold_compiles`). See `planning/gaps8.md` #41.
//!
//! - The `pass` fixture sets `#![deny(unexpected_cfgs)]` and uses all three registering macros: if any of
//!   them still leaks the lint, it fails to compile.
//! - The `compile_fail` fixture proves the fix is NARROW: the macros allow the lint only around their own
//!   `inventory::submit!` block, so a genuine cfg typo written by the USER in the same crate is still
//!   reported. A blanket `#[allow]` on the user's struct or module would hide it.

#[test]
fn derived_registrations_leak_no_unexpected_cfgs_lint() {
    let t = trybuild::TestCases::new();
    t.pass("tests/inventory_cfg_leak_fixtures/derived_items_are_cfg_clean.rs");
}

#[test]
fn a_users_own_cfg_typo_is_still_reported() {
    let t = trybuild::TestCases::new();
    t.compile_fail("tests/inventory_cfg_leak_fixtures/user_cfg_typo_still_flagged.rs");
}
