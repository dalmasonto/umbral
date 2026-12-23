// Every macro that registers through `inventory::submit!`, in one crate that DENIES `unexpected_cfgs`.
// If any expansion leaks `cfg(target_os = "qnx")` this does not compile.
#![deny(unexpected_cfgs)]
#![allow(dead_code)]

use serde::Serialize;
use umbral::orm::Model;
use umbral::typegen::Dto;

#[derive(Debug, Clone, sqlx::FromRow, serde::Serialize, serde::Deserialize, Model)]
pub struct Widget {
    id: i64,
    name: String,
}

#[derive(Serialize, Dto)]
struct WidgetCard {
    name: String,
}

// NB: `#[umbral::task] async fn ping` also generates a typed handle named `Ping`, so the payload must not be.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct PingPayload {
    n: i64,
}

#[umbral::task]
async fn ping(payload: PingPayload) -> Result<(), String> {
    let _ = payload.n;
    Ok(())
}

fn main() {}
