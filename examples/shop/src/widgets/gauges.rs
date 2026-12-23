//! Demo widgets for the newer dashboard kinds — radial gauge,
//! heatmap, and progress bar-list — all driven by real order data so
//! they double as a worked example of each `WidgetPayload`.
//!
//! - `fulfillment_radial`: a single-ring gauge — the share of orders
//!   that have reached a fulfilled/shipped/delivered state.
//! - `sales_heatmap`: the last 28 daily-sales values reshaped into a
//!   4-week × 7-day calendar grid.
//! - `order_status_progress`: order-status counts as a ranked bar list
//!   (the same data the donut shows, in the "top N" shape), each bar its
//!   share of ALL orders.

use ecommerce::models::{Order, OrderStatus};
use umbral::orm::Aggregate;
use umbral_admin::{
    HeatmapPayload, ProgressPayload, RadialPayload, Span, Widget, WidgetDataFn, WidgetKind,
    WidgetPayload,
};

use super::aggregates::{choice_label, daily_sales_trail};

/// `GROUP BY status` once, returning `(status, count)` pairs — shared
/// by the radial + progress widgets so neither pulls every order into
/// memory.
async fn status_counts() -> Vec<(String, f64)> {
    let rows = Order::objects()
        .only(&["id", "status"])
        .annotate(&["status"], &[("count", Aggregate::count())])
        .await
        .unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            match (
                row.get("status").and_then(|v| v.as_str()),
                row.get("count").and_then(|v| v.as_f64()),
            ) {
                (Some(s), Some(n)) => Some((s.to_string(), n)),
                _ => None,
            }
        })
        .collect()
}

/// Radial gauge — the share of orders that reached a
/// fulfilled/shipped/delivered state. One ring, percent in the centre.
pub fn shop_fulfillment_radial() -> Widget {
    Widget {
        key: "shop_fulfillment_radial",
        title: "Fulfillment rate".to_string(),
        kind: WidgetKind::Radial,
        default_span: Span { cols: 3, rows: 2 },
        permission: None,
        default_period: None,
        filters: Vec::new(),
        data: WidgetDataFn::new(|_user| async move {
            let counts = status_counts().await;
            let total: f64 = counts.iter().map(|(_, n)| *n).sum();
            let done: f64 = counts
                .iter()
                .filter(|(s, _)| matches!(s.as_str(), "fulfilled" | "shipped" | "delivered"))
                .map(|(_, n)| *n)
                .sum();
            let pct = if total > 0.0 {
                done / total * 100.0
            } else {
                0.0
            };
            WidgetPayload::Radial(RadialPayload::single("Fulfilled", pct))
        }),
    }
}

/// Heatmap — the last 28 days of sales reshaped into a 4-week × 7-day
/// calendar grid (week 1 oldest). `from_grid` pads/truncates, so a
/// short or long trail still renders a rectangular grid.
pub fn shop_sales_heatmap() -> Widget {
    Widget {
        key: "shop_sales_heatmap",
        title: "Daily sales, last 4 weeks".to_string(),
        kind: WidgetKind::Heatmap,
        default_span: Span { cols: 6, rows: 3 },
        permission: None,
        default_period: None,
        filters: Vec::new(),
        data: WidgetDataFn::new(|_user| async move {
            let trail = daily_sales_trail(28).await;
            let weeks = ["Week 1", "Week 2", "Week 3", "Week 4"];
            let cols = ["D1", "D2", "D3", "D4", "D5", "D6", "D7"];
            let grid: Vec<Vec<f64>> = (0..weeks.len())
                .map(|w| {
                    (0..cols.len())
                        .map(|d| trail.get(w * 7 + d).copied().unwrap_or(0.0))
                        .collect()
                })
                .collect();
            WidgetPayload::Heatmap(HeatmapPayload::from_grid(weeks, cols, grid))
        }),
    }
}

/// Progress bar-list — order-status counts ranked descending, each bar its
/// share of ALL orders (so the bars say how the orders split, and only add up
/// to a full bar together), labelled as the admin labels a status.
pub fn shop_order_status_progress() -> Widget {
    Widget {
        key: "shop_order_status_progress",
        title: "Orders by status".to_string(),
        kind: WidgetKind::Progress,
        default_span: Span { cols: 3, rows: 3 },
        permission: None,
        default_period: None,
        filters: Vec::new(),
        data: WidgetDataFn::new(|_user| async move {
            WidgetPayload::Progress(order_status_shares(status_counts().await))
        }),
    }
}

/// The status counts as bars ranked descending, each sized against the TOTAL
/// number of orders, with the label the admin shows for the status.
///
/// `ProgressPayload::from_pairs` would size every bar against the largest
/// bucket, so the biggest status is always a full bar and the others look
/// like fractions of it; sizing against the total makes each bar read as its
/// share. No orders at all gives no bars, not a divide by zero.
fn order_status_shares(mut counts: Vec<(String, f64)>) -> ProgressPayload {
    counts.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let total: f64 = counts.iter().map(|(_, n)| *n).sum();
    let pairs: Vec<(String, f64)> = counts
        .into_iter()
        .map(|(stored, n)| (choice_label::<OrderStatus>(&stored), n))
        .collect();
    ProgressPayload::from_pairs_of(pairs, total)
}

#[cfg(test)]
mod tests {
    use super::order_status_shares;

    fn counts(pairs: &[(&str, f64)]) -> Vec<(String, f64)> {
        pairs.iter().map(|(s, n)| (s.to_string(), *n)).collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn each_bar_is_its_share_of_all_orders() {
        let payload = order_status_shares(counts(&[
            ("pending", 2.0),
            ("paid", 6.0),
            ("cancelled", 2.0),
        ]));
        let shown: Vec<(&str, f64)> = payload
            .items
            .iter()
            .map(|item| (item.label.as_str(), item.percent))
            .collect();
        // Largest first; 6 of 10 orders is 60%, not a full bar.
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[0].0, "Paid");
        assert!(close(shown[0].1, 60.0), "{shown:?}");
        assert!(close(shown[1].1, 20.0), "{shown:?}");
        assert!(close(shown[2].1, 20.0), "{shown:?}");
    }

    #[test]
    fn the_bars_add_up_to_the_whole() {
        let payload = order_status_shares(counts(&[
            ("pending", 1.0),
            ("paid", 4.0),
            ("shipped", 3.0),
            ("refunded", 2.0),
        ]));
        let sum: f64 = payload.items.iter().map(|item| item.percent).sum();
        assert!(close(sum, 100.0), "{sum}");
        // No bar is full unless one status holds every order.
        assert!(payload.items.iter().all(|item| item.percent < 100.0));
    }

    #[test]
    fn one_status_holding_every_order_is_the_only_full_bar() {
        let payload = order_status_shares(counts(&[("delivered", 5.0)]));
        assert_eq!(payload.items.len(), 1);
        assert!(close(payload.items[0].percent, 100.0));
        assert_eq!(payload.items[0].label, "Delivered");
    }

    #[test]
    fn a_status_the_enum_does_not_know_keeps_its_stored_name() {
        let payload = order_status_shares(counts(&[("on_hold", 1.0), ("paid", 1.0)]));
        let labels: Vec<&str> = payload.items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"on_hold"), "{labels:?}");
        assert!(labels.contains(&"Paid"), "{labels:?}");
    }

    #[test]
    fn no_orders_gives_no_bars_and_no_division_by_zero() {
        let payload = order_status_shares(Vec::new());
        assert!(payload.items.is_empty());
        let zero = order_status_shares(counts(&[("paid", 0.0)]));
        assert!(zero.items.iter().all(|item| item.percent == 0.0));
    }
}
