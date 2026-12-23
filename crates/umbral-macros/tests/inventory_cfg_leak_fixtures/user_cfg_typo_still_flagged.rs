// The Model derive allows `unexpected_cfgs` only around its own registration block. A typo of the USER's
// (`feature = "nope"`, not declared in Cargo.toml) in the same crate must still be reported, and it must be
// the ONLY diagnostic: nothing about `qnx`.
#![deny(unexpected_cfgs)]

use umbral::orm::Model;

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize, Model)]
pub struct Widget {
    id: i64,
    name: String,
}

#[cfg(feature = "nope")]
fn only_with_nope() {}

fn main() {}
