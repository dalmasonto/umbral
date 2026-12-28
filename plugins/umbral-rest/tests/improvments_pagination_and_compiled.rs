//! improvments #3: `CompiledResource` + single-query `COUNT(*) OVER()`
//! pagination + built-in `CursorPagination` (keyset `LIMIT + 1`).
//!
//! Own binary because `RestPlugin`'s `CONFIG` is a process-wide `OnceLock`.

use axum::body::Body;
use http::{Request, StatusCode};
use serde::{Deserialize, Serialize};
use tower::ServiceExt;
use umbral_rest::{CursorPagination, RestPlugin};

#[derive(Debug, Clone, sqlx::FromRow, Serialize, Deserialize, umbral::orm::Model)]
#[umbral(table = "kp_item")]
struct KpItem {
    id: i64,
    label: String,
    category: String,
}

async fn boot_cursor() -> axum::Router {
    let pool = umbral::db::connect_sqlite("sqlite::memory:")
        .await
        .expect("sqlite memory");
    let mut settings = umbral::Settings::from_env().expect("settings");
    settings.database_url = "sqlite::memory:".to_string();

    let app = umbral::App::builder()
        .settings(settings)
        .database("default", pool)
        .model::<KpItem>()
        .plugin(
            RestPlugin::default()
                .include_only(["kp_item"])
                .paginate(CursorPagination::new(2).with_max_limit(10)),
        )
        .build()
        .expect("App::build");

    umbral::migrate::create_tables_for_tests()
        .await
        .expect("create tables");

    app.into_router()
}

async fn get_json(router: &axum::Router, uri: &str) -> (StatusCode, serde_json::Value) {
    let resp = router
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .expect("oneshot");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 256)
        .await
        .unwrap();
    let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    (status, json)
}

#[tokio::test]
async fn cursor_pagination_walks_ascending_descending_filtered_and_rejects_bad_cursor() {
    let router = boot_cursor().await;

    for i in 1..=5 {
        let cat = if i % 2 == 0 { "even" } else { "odd" };
        KpItem::objects()
            .create(KpItem {
                id: 0,
                label: format!("item-{i}"),
                category: cat.into(),
            })
            .await
            .expect("seed item");
    }

    // Page 1 (default limit 2): rows 1, 2; has_next = true; next_cursor = "2".
    let (s1, p1) = get_json(&router, "/api/kp_item/").await;
    assert_eq!(s1, StatusCode::OK);
    let r1 = p1["results"].as_array().unwrap();
    assert_eq!(r1.len(), 2);
    assert_eq!(r1[0]["label"], "item-1");
    assert_eq!(r1[1]["label"], "item-2");
    assert_eq!(p1["has_next"], true);
    assert_eq!(p1["limit"], 2);
    let c1 = p1["next_cursor"].as_str().expect("next_cursor");

    // Page 2: rows 3, 4; has_next = true.
    let (s2, p2) = get_json(&router, &format!("/api/kp_item/?cursor={c1}")).await;
    assert_eq!(s2, StatusCode::OK);
    let r2 = p2["results"].as_array().unwrap();
    assert_eq!(r2.len(), 2);
    assert_eq!(r2[0]["label"], "item-3");
    assert_eq!(r2[1]["label"], "item-4");
    assert_eq!(p2["has_next"], true);
    let c2 = p2["next_cursor"].as_str().expect("next_cursor");

    // Page 3 (final): row 5; has_next = false; next_cursor = null.
    let (s3, p3) = get_json(&router, &format!("/api/kp_item/?cursor={c2}")).await;
    assert_eq!(s3, StatusCode::OK);
    let r3 = p3["results"].as_array().unwrap();
    assert_eq!(r3.len(), 1);
    assert_eq!(r3[0]["label"], "item-5");
    assert_eq!(p3["has_next"], false);
    assert!(p3["next_cursor"].is_null());

    // Descending keyset walk (`?ordering=-id&limit=2`): 5, 4 -> cursor=4 -> 3, 2.
    let (sd1, pd1) = get_json(&router, "/api/kp_item/?ordering=-id&limit=2").await;
    assert_eq!(sd1, StatusCode::OK);
    assert_eq!(pd1["results"][0]["label"], "item-5");
    assert_eq!(pd1["results"][1]["label"], "item-4");
    let cd1 = pd1["next_cursor"].as_str().unwrap();

    let (sd2, pd2) = get_json(
        &router,
        &format!("/api/kp_item/?ordering=-id&limit=2&cursor={cd1}"),
    )
    .await;
    assert_eq!(sd2, StatusCode::OK);
    assert_eq!(pd2["results"][0]["label"], "item-3");
    assert_eq!(pd2["results"][1]["label"], "item-2");

    // Filtered keyset walk: only `odd` rows (1, 3, 5).
    let (sf, pf) = get_json(&router, "/api/kp_item/?category=odd&limit=2").await;
    assert_eq!(sf, StatusCode::OK);
    assert_eq!(pf["results"][0]["label"], "item-1");
    assert_eq!(pf["results"][1]["label"], "item-3");
    assert_eq!(pf["has_next"], true);

    // Sparse flat `?fields=id,label` on direct JSON fast path returns only requested columns.
    let (ssp, psp) = get_json(&router, "/api/kp_item/?fields=id,label&limit=2").await;
    assert_eq!(ssp, StatusCode::OK);
    let first_obj = psp["results"][0].as_object().unwrap();
    assert!(first_obj.contains_key("id"));
    assert!(first_obj.contains_key("label"));
    assert!(
        !first_obj.contains_key("category"),
        "unrequested column must be omitted by direct JSON projection"
    );

    // Invalid cursor -> 400.
    let (s_bad, _) = get_json(&router, "/api/kp_item/?cursor=not-an-int").await;
    assert_eq!(s_bad, StatusCode::BAD_REQUEST);

    // gaps8 #34: non-pk `?ordering=` under keyset pagination -> 400 (instead of
    // silently mis-paging by comparing `pk > cursor` while sorted on `label`).
    let (s_ord, p_ord) = get_json(&router, "/api/kp_item/?ordering=label").await;
    assert_eq!(s_ord, StatusCode::BAD_REQUEST);
    let msg = p_ord.to_string();
    assert!(
        msg.contains("label") && msg.contains("id"),
        "expected error naming offending ordering column and pk, got: {msg}"
    );
}
