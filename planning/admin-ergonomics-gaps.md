# gaps8 — Umbral Admin Ergonomics: Enum Badges, Status Icons & Pre-Designed Observability Widgets

> Optional high-leverage framework enhancements identified during the `#TSK1638` Umbral Admin UI design pass. Not a hard blocker for v1 of the new admin shell, but high-impact differentiators that make `umbral-admin` feel like a first-class product out of the box (comparable to Filament/Laravel Nova and Supabase Studio).

---

## 1. Declarative Colors & Semantic Icons for Enums and Model Status Fields

### Problem
Today, `#[derive(Choices)]` and model fields render as plain text or generic neutral pills in `umbral-admin` DataTables, detail headers, and filter chips. In data-intensive consoles, operators scan hundreds of rows per minute for state anomalies (`Active` vs `Pending` vs `Overdue` vs `Suspended` vs `Failed`). Without semantic color + icon encoding at the model/enum definition layer, every team ends up writing repetitive custom template overrides or losing visual scannability.

### Proposed API (Additive, Ergonomic)
Extend `#[umbral(...)]` / `Choices` metadata (and `AdminModel` runtime overrides) so a developer can attach **semantic tone tokens** and **Lucide icon names** directly to enum variants or boolean/status model fields:

```rust
#[derive(Debug, Clone, Choices)]
pub enum MembershipStatus {
    #[umbral(label = "Active", tone = "success", icon = "check-circle")]
    Active,
    #[umbral(label = "Pending Review", tone = "warning", icon = "clock")]
    Pending,
    #[umbral(label = "Overdue", tone = "warning", icon = "alert-triangle")]
    Overdue,
    #[umbral(label = "Suspended", tone = "destructive", icon = "ban")]
    Suspended,
    #[umbral(label = "Revoked", tone = "destructive", icon = "x-circle")]
    Revoked,
}
```

And for non-enum fields (booleans, computed status columns, or model-level overrides via `AdminModel`):

```rust
AdminModel::new("memberships")
    .field_badge("is_verified", BadgeMap::bool()
        .when_true("Verified", Tone::Success, "check-circle")
        .when_false("Unverified", Tone::Muted, "alert-circle"))
```

### Why Semantic Tones (Not Raw Hex)
- Tones bind to a fixed semantic enum (`Primary`, `Success`, `Warning`, `Info`, `Destructive`, `Accent`, `Muted`) mapped to the admin's shadcn OKLCH tokens.
- Every badge automatically preserves WCAG AA contrast across **all customer themes** (Light, Dark, Cobalt, Amber, Iris, etc.) with zero manual dark-mode overrides.
- Pairing a semantic icon (`check-circle`, `x-circle`, `alert-triangle`, `alert-circle`, `clock`, `ban`, `star`) with color ensures **accessibility for color-blind operators** (color is never the sole status indicator).

### UI Surfaces That Benefit Automatically
1. **DataTable cells & filter chips** (`/admin/models`)
2. **Record detail header & segmented status editors** (`/admin/record`)
3. **Schema column inspector (`pg_enum` variants)** (`/admin/schema`)
4. **Global Command Palette (`⌘K`) record previews**

---

## 2. Pre-Designed Operational Widgets Bundled with `umbral-logs`

### Problem
`umbral-logs` already captures every HTTP request into `logs_requestlog` (`method`, `path`, `status`, `duration_ms`, `user_id`, `ip`, `created_at`) and exposes a read-only `AdminModel`. However, browsing raw log rows alone forces operators to mentally aggregate whether error rates are spiking or which endpoint is slow.

### Proposal
Ship a small bundle of **opt-in composable widgets** directly from `umbral-logs` (behind its existing `admin` feature flag), mountable either on the main Overview dashboard or as a header strip above the `RequestLog` changelist:

1. **`logs_2xx_rate` (Metric + Sparkline)**: 2xx success percentage, total request count, p50 latency, click-to-filter `status < 300`.
2. **`logs_4xx_summary` (Metric + Top Path)**: 4xx client error rate and highest-volume failing route (e.g., `/api/v1/invites/claim`), click-to-filter `400..499`.
3. **`logs_5xx_spikes` (Alert Card + Error Sparkline)**: 5xx count with spike delta badge and top crashing endpoint, click-to-filter `status >= 500`.
4. **`logs_status_distribution` (Stacked Bar Chart)**: 24h bucketed 2xx / 4xx / 5xx request volume + slow-request (`> 200 ms`) quick filter.

### Why This Fits Umbral's Architecture
- Uses the exact same **Composable Block Widget API** proposed in `#TSK1638` (`MetricBlock`, `SparklineBlock`, `ChartBlock`, `StatusPillBlock`), dogfooding third-party plugin widget authoring inside a vendored crate.
- Zero new tables or background workers: queries run against `logs_requestlog` (or an optional materialized rollup view on Postgres) and automatically inherit customer themes and RBAC permissions (`logs.view_requestlog`).

---

## 3. Declarative User Avatar Field Binding (`#TSK1637` Alignment)

Expose a single builder call on `AdminBranding`:

```rust
AdminBranding::new("Umbral Admin")
    .user_avatar_field("accounts", "avatar_url")
```

When configured, `umbral-admin` automatically resolves and renders user avatars (with deterministic token-tinted monogram fallbacks) in the sidebar operator footer, topbar, FK user columns in DataTables, `AdminAuditLog` actor column, `RequestLog` attributed user column, and `⌘K` search results.
