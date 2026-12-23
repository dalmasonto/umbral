//! Shop dashboard widgets — grouped by kind so each file stays
//! small and focused on one rendering shape.
//!
//! The submodules:
//!   - `aggregates`  — per-window helpers (sales/orders/customers
//!                     between, daily trail vectors). Foundation
//!                     for the cards + charts.
//!   - `cards`       — KPI tiles: Total sales / Orders /
//!                     Customers / Average order value.
//!   - `charts`      — line + donut: Daily sales, Activity
//!                     (multi-series), Order status.
//!   - `tables`      — Recent orders.
//!   - `content`     — Posts + Subscribers (content plugin).
//!
//! Every widget builder is re-exported at the module root, so
//! `main.rs` calls them as `widgets::shop_total_sales_widget()`
//! without having to know which file owns each one.

pub mod aggregates;
pub mod cards;
pub mod charts;
pub mod content;
pub mod gauges;
pub mod tables;

pub use cards::*;
pub use charts::*;
pub use content::*;
pub use gauges::*;
pub use tables::*;
