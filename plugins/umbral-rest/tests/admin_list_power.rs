//! gaps8 #1: admin-style list endpoints built on ONE `RestPlugin` resource —
//! async `hydrate_page` (zero N+1), declarative correlated-subquery `Annotation`
//! (filterable + sortable in SQL), reverse-FK `EXISTS` filters across multiple
//! child predicates, `custom_filter`, and pluggable `error_renderer`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::body::Body;
use chrono::{DateTime, Duration, Utc};
use http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use sea_query::{Alias, Condition, Expr, ExprTrait};
use serde::{Deserialize, Serialize};
use tower::ServiceExt;
use umbral::auth::{Authentication, Identity};
use umbral::orm::ForeignKey;
use umbral::prelude::*;
use umbral::web::{IntoResponse, Json};
use umbral_rest::permission::IsStaff;
use umbral_rest::{Action, Annotation, PageNumberPagination, ResourceConfig, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "sisi_vendor")]
struct Vendor {
    pub id: i64,
    pub phone: String,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "sisi_shop")]
struct Shop {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub vendor_id: ForeignKey<Vendor>,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "sisi_shop_listing")]
struct ShopListing {
    pub id: i64,
    pub shop_id: ForeignKey<Shop>,
    pub market: String,
    pub stall: String,
    pub active: bool,
}

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, Model)]
#[umbral(table = "sisi_sale")]
struct Sale {
    pub id: i64,
    pub shop_id: ForeignKey<Shop>,
    pub total: i64,
    pub created_at: DateTime<Utc>,
}

struct StaffTokenAuth;

#[umbral::async_trait]
impl Authentication for StaffTokenAuth {
    async fn authenticate(&self, headers: &HeaderMap) -> Option<Identity> {
        let auth = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
        if auth == "Bearer admin-token" {
            Some(Identity::user("admin-1").staff())
        } else {
            None
        }
    }
}

#[tokio::test]
async fn admin_shops_list_hydrate_annotate_reverse_exists_and_error_renderer() {
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let url = format!("sqlite://{}?mode=rwc", tmp.path().display());
    let pool = umbral::db::connect(&url).await.unwrap();
    let mut settings = Settings::from_env().unwrap();
    settings.database_url = url.clone();

    let hydrate_calls = Arc::new(AtomicUsize::new(0));
    let hydrate_calls_clone = hydrate_calls.clone();

    let shop_resource = ResourceConfig::new("sisi_shop")
        .permission(IsStaff)
        .views([Action::List, Action::Retrieve])
        .embed("listings", "sisi_shop_listing")
        .annotate(
            "sold_today",
            Annotation::sum("sisi_sale", "shop_id", "total").filter_fn(|_params, _ctx| {
                let cutoff = Utc::now() - Duration::hours(12);
                Some(Condition::all().add(
                    Expr::col((Alias::new("__umbral_ann"), Alias::new("created_at"))).gte(cutoff),
                ))
            }),
        )
        .custom_filter("q", |term, _ctx| {
            let pat = format!("%{}%", umbral::orm::escape_like_literal(term));
            Ok(Some(
                Condition::all().add(Expr::col(Alias::new("name")).like(pat)),
            ))
        })
        .hydrate_page(move |mut rows, _ctx| {
            let counter = hydrate_calls_clone.clone();
            async move {
                counter.fetch_add(1, Ordering::SeqCst);
                let vendor_ids: Vec<i64> = rows
                    .iter()
                    .filter_map(|r| r.get("vendor_id").and_then(|v| v.as_i64()))
                    .collect();
                let shop_ids: Vec<i64> = rows
                    .iter()
                    .filter_map(|r| r.get("id").and_then(|v| v.as_i64()))
                    .collect();

                let vendors = if vendor_ids.is_empty() {
                    Vec::new()
                } else {
                    Vendor::objects()
                        .filter(vendor::ID.in_(&vendor_ids))
                        .fetch()
                        .await
                        .unwrap_or_default()
                };
                let phone_by_vendor: HashMap<i64, String> =
                    vendors.into_iter().map(|v| (v.id, v.phone)).collect();

                let listings = if shop_ids.is_empty() {
                    Vec::new()
                } else {
                    ShopListing::objects()
                        .filter(shop_listing::SHOP_ID.in_(&shop_ids))
                        .filter(shop_listing::ACTIVE.eq(true))
                        .fetch()
                        .await
                        .unwrap_or_default()
                };
                let mut stalls_by_shop: HashMap<i64, HashMap<String, String>> = HashMap::new();
                for l in listings {
                    stalls_by_shop
                        .entry(l.shop_id.id())
                        .or_default()
                        .insert(l.market, l.stall);
                }

                for row in &mut rows {
                    if let Some(vid) = row.get("vendor_id").and_then(|v| v.as_i64())
                        && let Some(phone) = phone_by_vendor.get(&vid)
                    {
                        row.insert("vendor_phone".into(), serde_json::json!(phone));
                    }
                    if let Some(sid) = row.get("id").and_then(|v| v.as_i64()) {
                        let stalls = stalls_by_shop.remove(&sid).unwrap_or_default();
                        row.insert("active_stalls".into(), serde_json::json!(stalls));
                    }
                }
                Ok(rows)
            }
        });

    let rest = RestPlugin::new()
        .at("/api/admin/rest")
        .include_only(["sisi_shop"])
        .authenticate(StaffTokenAuth)
        .default_permission(IsStaff)
        .paginate(PageNumberPagination::new(2).with_max_page_size(50))
        .error_renderer(|err| {
            (
                err.status,
                Json(serde_json::json!({
                    "error": {
                        "code": err.code,
                        "message": err.message,
                        "fields": err.field_errors,
                    }
                })),
            )
                .into_response()
        })
        .resource(shop_resource);

    let app = App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<Vendor>()
        .model::<Shop>()
        .model::<ShopListing>()
        .model::<Sale>()
        .plugin(rest)
        .build()
        .unwrap();
    umbral::migrate::create_tables_for_tests().await.unwrap();

    // Seed 3 vendors, 3 shops, listings, and today + yesterday sales.
    let v1 = Vendor::objects()
        .save(Vendor {
            id: 0,
            phone: "+254700000001".into(),
        })
        .await
        .unwrap();
    let v2 = Vendor::objects()
        .save(Vendor {
            id: 0,
            phone: "+254700000002".into(),
        })
        .await
        .unwrap();

    let s_coastal = Shop::objects()
        .save(Shop {
            id: 0,
            name: "Coastal Fresh".into(),
            status: "active".into(),
            vendor_id: ForeignKey::new(v1.id),
        })
        .await
        .unwrap();
    let s_highland = Shop::objects()
        .save(Shop {
            id: 0,
            name: "Highland Brew".into(),
            status: "active".into(),
            vendor_id: ForeignKey::new(v2.id),
        })
        .await
        .unwrap();
    let s_mixed = Shop::objects()
        .save(Shop {
            id: 0,
            name: "Mixed Goods".into(),
            status: "active".into(),
            vendor_id: ForeignKey::new(v2.id),
        })
        .await
        .unwrap();

    // s_coastal: ACTIVE in kilifi (stall A1)
    ShopListing::objects()
        .save(ShopListing {
            id: 0,
            shop_id: ForeignKey::new(s_coastal.id),
            market: "kilifi".into(),
            stall: "A1".into(),
            active: true,
        })
        .await
        .unwrap();
    // s_highland: ACTIVE in nairobi (stall B4)
    ShopListing::objects()
        .save(ShopListing {
            id: 0,
            shop_id: ForeignKey::new(s_highland.id),
            market: "nairobi".into(),
            stall: "B4".into(),
            active: true,
        })
        .await
        .unwrap();
    // s_mixed: INACTIVE in kilifi AND ACTIVE in nairobi — must NOT match
    // `?listings__market=kilifi&listings__active=true`!
    ShopListing::objects()
        .save(ShopListing {
            id: 0,
            shop_id: ForeignKey::new(s_mixed.id),
            market: "kilifi".into(),
            stall: "C9".into(),
            active: false,
        })
        .await
        .unwrap();
    ShopListing::objects()
        .save(ShopListing {
            id: 0,
            shop_id: ForeignKey::new(s_mixed.id),
            market: "nairobi".into(),
            stall: "C1".into(),
            active: true,
        })
        .await
        .unwrap();

    let now = Utc::now();
    let yesterday = now - Duration::days(2);
    // s_coastal: 300 today + 1000 yesterday => sold_today = 300
    Sale::objects()
        .save(Sale {
            id: 0,
            shop_id: ForeignKey::new(s_coastal.id),
            total: 300,
            created_at: now,
        })
        .await
        .unwrap();
    Sale::objects()
        .save(Sale {
            id: 0,
            shop_id: ForeignKey::new(s_coastal.id),
            total: 1000,
            created_at: yesterday,
        })
        .await
        .unwrap();
    // s_highland: 700 + 250 today => sold_today = 950
    Sale::objects()
        .save(Sale {
            id: 0,
            shop_id: ForeignKey::new(s_highland.id),
            total: 700,
            created_at: now,
        })
        .await
        .unwrap();
    Sale::objects()
        .save(Sale {
            id: 0,
            shop_id: ForeignKey::new(s_highland.id),
            total: 250,
            created_at: now,
        })
        .await
        .unwrap();
    // s_mixed: 0 sales => sold_today = 0

    let router = app.router().clone();

    // 1. Unauthenticated request → custom error_renderer envelope (`{"error": {"code": "unauthenticated", ...}}`).
    let unauth = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/rest/sisi_shop/")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let unauth_json: serde_json::Value =
        serde_json::from_slice(&unauth.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(unauth_json["error"]["code"], "unauthenticated");

    // 2. Non-allowlisted table (`sisi_vendor`) → 404 in custom error envelope.
    let blocked = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/rest/sisi_vendor/")
                .header(http::header::AUTHORIZATION, "Bearer admin-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(blocked.status(), StatusCode::NOT_FOUND);
    let blocked_json: serde_json::Value =
        serde_json::from_slice(&blocked.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(blocked_json["error"]["code"], "not_found");

    // 3. Paginated list sorted by `-sold_today`: page 1 (size 2) returns
    //    Highland Brew (950) then Coastal Fresh (300), hydrated in ONE call!
    hydrate_calls.store(0, Ordering::SeqCst);
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/rest/sisi_shop/?ordering=-sold_today&page=1&page_size=2")
                .header(http::header::AUTHORIZATION, "Bearer admin-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let page1: serde_json::Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(page1["count"], 3);
    let results = page1["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["name"], "Highland Brew");
    assert_eq!(results[0]["sold_today"], 950);
    assert_eq!(results[0]["vendor_phone"], "+254700000002");
    assert_eq!(results[0]["active_stalls"]["nairobi"], "B4");
    assert_eq!(results[1]["name"], "Coastal Fresh");
    assert_eq!(results[1]["sold_today"], 300);
    assert_eq!(results[1]["vendor_phone"], "+254700000001");
    assert_eq!(results[1]["active_stalls"]["kilifi"], "A1");
    assert_eq!(
        hydrate_calls.load(Ordering::SeqCst),
        1,
        "hydrate_page must run ONCE per page (no N+1)"
    );

    // 4. Filter by aggregate annotation (`?sold_today__gte=500`) → only Highland Brew.
    let agg_filter = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/rest/sisi_shop/?sold_today__gte=500")
                .header(http::header::AUTHORIZATION, "Bearer admin-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(agg_filter.status(), StatusCode::OK);
    let agg_json: serde_json::Value =
        serde_json::from_slice(&agg_filter.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(agg_json["count"], 1);
    assert_eq!(agg_json["results"][0]["name"], "Highland Brew");

    // 5. Correlated reverse-FK EXISTS filter (`?listings__market=kilifi&listings__active=true`):
    //    matches ONLY Coastal Fresh (NOT Mixed Goods which has inactive kilifi + active nairobi!).
    let exists_res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/rest/sisi_shop/?listings__market=kilifi&listings__active=true")
                .header(http::header::AUTHORIZATION, "Bearer admin-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(exists_res.status(), StatusCode::OK);
    let exists_json: serde_json::Value =
        serde_json::from_slice(&exists_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(exists_json["count"], 1);
    assert_eq!(exists_json["results"][0]["name"], "Coastal Fresh");

    // 6. Custom filter (`?q=Brew`) → only Highland Brew.
    let q_res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/admin/rest/sisi_shop/?q=Brew")
                .header(http::header::AUTHORIZATION, "Bearer admin-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(q_res.status(), StatusCode::OK);
    let q_json: serde_json::Value =
        serde_json::from_slice(&q_res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(q_json["count"], 1);
    assert_eq!(q_json["results"][0]["name"], "Highland Brew");

    // 7. Retrieve endpoint ALSO runs annotation + hydrate_page!
    let detail_res = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/admin/rest/sisi_shop/{}", s_coastal.id))
                .header(http::header::AUTHORIZATION, "Bearer admin-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(detail_res.status(), StatusCode::OK);
    let detail_json: serde_json::Value =
        serde_json::from_slice(&detail_res.into_body().collect().await.unwrap().to_bytes())
            .unwrap();
    assert_eq!(detail_json["name"], "Coastal Fresh");
    assert_eq!(detail_json["sold_today"], 300);
    assert_eq!(detail_json["vendor_phone"], "+254700000001");
    assert_eq!(detail_json["active_stalls"]["kilifi"], "A1");
}
