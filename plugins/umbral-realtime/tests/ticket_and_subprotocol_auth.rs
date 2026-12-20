//! gaps8 #2: single-use handshake tickets (`POST {base}/ticket` + `?ticket=`)
//! and WebSocket `Sec-WebSocket-Protocol: bearer.<token>` authentication.

use std::time::Duration;

use axum::body::Body;
use futures_util::StreamExt;
use http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;
use umbral::prelude::*;
use umbral_realtime::{Realtime, RealtimePlugin};

#[tokio::test]
async fn ticket_flow_and_ws_bearer_subprotocol() {
    let url = "sqlite::memory:".to_string();
    let pool = umbral::db::connect(&url).await.unwrap();
    let mut settings = Settings::from_env().unwrap();
    settings.database_url = url.clone();

    let plugin = RealtimePlugin::new()
        .tickets_with_ttl(Duration::from_millis(120))
        .identity_resolver(|headers: HeaderMap| async move {
            let auth = headers.get(http::header::AUTHORIZATION)?.to_str().ok()?;
            match auth {
                "Bearer tok-alice" => Some("alice".to_string()),
                _ => None,
            }
        })
        .group_policy_fn(|user, group| {
            // Only authenticated users may join `private:*` rooms.
            if group.starts_with("private:") {
                user.is_some()
            } else {
                group.starts_with("public:")
            }
        });

    let app = App::builder()
        .settings(settings)
        .database("default", pool)
        .plugin(plugin)
        .build()
        .unwrap();

    assert!(Realtime::tickets_enabled());
    let router = app.router().clone();

    // 1. Unauthenticated POST /realtime/ticket → 401.
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/realtime/ticket")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 2. Authenticated POST /realtime/ticket → 200 with ticket + Cache-Control: no-store.
    let res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/realtime/ticket")
                .header(http::header::AUTHORIZATION, "Bearer tok-alice")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()
            .get(http::header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let body_bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body_json: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    let ticket = body_json["ticket"].as_str().unwrap().to_string();
    assert!(ticket.len() >= 32);

    // 3. Connect SSE to private room using `?ticket=` (NO Authorization header!) → 200 OK.
    let sse_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/realtime/sse?groups=private:shop&ticket={ticket}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        sse_res.status(),
        StatusCode::OK,
        "valid single-use ticket must authenticate SSE to private room"
    );

    // 4. Replaying the exact same ticket → 401 Unauthorized (single-use!).
    let replay_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!("/realtime/sse?groups=private:shop&ticket={ticket}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        replay_res.status(),
        StatusCode::UNAUTHORIZED,
        "replayed ticket must fail with 401"
    );

    // 5. Expired ticket → 401 Unauthorized.
    let (expiring_ticket, _) = Realtime::mint_ticket("alice").unwrap();
    tokio::time::sleep(Duration::from_millis(160)).await;
    let expired_res = router
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri(format!(
                    "/realtime/sse?groups=private:shop&ticket={expiring_ticket}"
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        expired_res.status(),
        StatusCode::UNAUTHORIZED,
        "expired ticket must fail with 401"
    );

    // 6. Real WebSocket handshake with `Sec-WebSocket-Protocol: bearer.tok-alice`
    //    authenticates into `private:shop` AND echoes the chosen subprotocol!
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });

    let mut req = format!("ws://{addr}/realtime/ws?groups=private:shop")
        .into_client_request()
        .unwrap();
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        "bearer.tok-alice".parse().unwrap(),
    );
    let (mut ws_stream, ws_resp) = tokio_tungstenite::connect_async(req)
        .await
        .expect("WS upgrade with bearer subprotocol must succeed");
    assert_eq!(
        ws_resp
            .headers()
            .get("sec-websocket-protocol")
            .and_then(|v| v.to_str().ok()),
        Some("bearer.tok-alice"),
        "server must echo chosen bearer subprotocol per RFC 6455"
    );

    // Verify targeted delivery to user `alice` reaches this WS connection!
    Realtime::to_user("alice")
        .send("ping", &serde_json::json!({ "ok": true }))
        .await;
    let frame = tokio::time::timeout(Duration::from_secs(2), ws_stream.next())
        .await
        .expect("WS frame timeout")
        .expect("WS stream open")
        .expect("WS message ok");
    let text = frame.into_text().unwrap();
    assert!(
        text.contains("\"event\":\"ping\"") && text.contains("\"ok\":true"),
        "unexpected WS frame: {text}"
    );

    // 7. Real WebSocket handshake with `?ticket=` also works and rejects replay!
    let (ws_ticket, _) = Realtime::mint_ticket("alice").unwrap();
    let ws_url = format!("ws://{addr}/realtime/ws?groups=private:shop&ticket={ws_ticket}");
    let (_ws2, _) = tokio_tungstenite::connect_async(&ws_url)
        .await
        .expect("WS upgrade with valid ticket must succeed");
    let replay_ws = tokio_tungstenite::connect_async(&ws_url).await;
    assert!(
        replay_ws.is_err(),
        "replaying WS ticket must be rejected before upgrade"
    );

    // 8. Served client.js exposes `fetchTicket`, `connectWs`, and `opts.ticket`.
    let client_res = app
        .router()
        .clone()
        .oneshot(
            Request::builder()
                .method("GET")
                .uri("/realtime/client.js")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let client_js = String::from_utf8(
        client_res
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap();
    assert!(client_js.contains("fetchTicket"));
    assert!(client_js.contains("connectWs"));
    assert!(client_js.contains("opts.ticket"));

    server.abort();
}
