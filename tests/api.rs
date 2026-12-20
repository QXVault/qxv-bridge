//! API tests for QXV Bridge.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use qxv_bridge::app;
use serde_json::{json, Value};
use tower::ServiceExt;

async fn get(path: &str) -> (StatusCode, Value) {
    let response = app()
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json)
}

async fn post_json(path: &str, payload: Value) -> (StatusCode, Value) {
    let response = app()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn health_returns_ok() {
    let (status, json) = get("/health").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ok");
    assert_eq!(json["version"], "0.1.0");
}

// ---------- Lock ----------

#[tokio::test]
async fn lock_valid() {
    let (_, json) = post_json(
        "/lock",
        json!({ "user": "@alice", "asset": "QXV", "amount": "1000", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["status"], "locked");
    assert!(json["op_id"].is_string());
}

#[tokio::test]
async fn lock_invalid_user() {
    let (_, json) = post_json(
        "/lock",
        json!({ "user": "alice", "asset": "QXV", "amount": "1000", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "invalid_user");
}

#[tokio::test]
async fn lock_unsupported_asset() {
    let (_, json) = post_json(
        "/lock",
        json!({ "user": "@alice", "asset": "DOGE", "amount": "1000", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "unsupported_asset");
}

#[tokio::test]
async fn lock_cannot_lock_wrapped() {
    let (_, json) = post_json(
        "/lock",
        json!({ "user": "@alice", "asset": "wQXV", "amount": "1000", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "cannot_lock_wrapped");
}

#[tokio::test]
async fn lock_empty_proof() {
    let (_, json) = post_json(
        "/lock",
        json!({ "user": "@alice", "asset": "QXV", "amount": "1000", "proof": "" }),
    )
    .await;
    assert_eq!(json["reason"], "empty_proof");
}

// ---------- Mint ----------

#[tokio::test]
async fn mint_insufficient_reserves() {
    let (_, json) = post_json(
        "/mint",
        json!({ "user": "@alice", "asset": "QXV", "amount": "1000", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "insufficient_reserves");
}

#[tokio::test]
async fn mint_cannot_mint_wrapped() {
    let (_, json) = post_json(
        "/mint",
        json!({ "user": "@alice", "asset": "wQXV", "amount": "100", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "cannot_mint_wrapped");
}

// ---------- Burn ----------

#[tokio::test]
async fn burn_insufficient_balance() {
    let (_, json) = post_json(
        "/burn",
        json!({ "user": "@alice", "asset": "QXV", "amount": "1000" }),
    )
    .await;
    assert_eq!(json["reason"], "insufficient_balance");
}

#[tokio::test]
async fn burn_cannot_burn_wrapped() {
    let (_, json) = post_json(
        "/burn",
        json!({ "user": "@alice", "asset": "wQXV", "amount": "100" }),
    )
    .await;
    assert_eq!(json["reason"], "cannot_burn_wrapped");
}

// ---------- Release ----------

#[tokio::test]
async fn release_insufficient_liquidity() {
    let (_, json) = post_json(
        "/release",
        json!({ "user": "@alice", "asset": "QXV", "amount": "1000", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "insufficient_liquidity");
}

#[tokio::test]
async fn release_cannot_release_wrapped() {
    let (_, json) = post_json(
        "/release",
        json!({ "user": "@alice", "asset": "wQXV", "amount": "100", "proof": "0xproof" }),
    )
    .await;
    assert_eq!(json["reason"], "cannot_release_wrapped");
}

// ---------- Reserves ----------

#[tokio::test]
async fn reserves_empty() {
    let (status, json) = get("/reserves").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(json["status"], "ok");
    assert!(json["reserves"].is_object());
    assert!(json["total_minted"].is_object());
}

#[tokio::test]
async fn asset_reserve_unsupported() {
    let (_, json) = get("/reserves/DOGE").await;
    assert_eq!(json["status"], "unsupported_asset");
    assert_eq!(json["reserves_match_supply"], false);
}

// ---------- Full lifecycle ----------

#[tokio::test]
async fn full_lifecycle_lock_mint_burn_release() {
    let router = app();

    // 1. Lock 1000 QXV
    let r = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/lock")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "user": "@alice", "asset": "QXV", "amount": "1000", "proof": "0xproof" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["status"], "locked");

    // 2. Reserve is 1000
    let r = router
        .clone()
        .oneshot(
            Request::builder()
                .uri("/reserves/QXV")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["reserve"], "1000");
    assert_eq!(j["reserves_match_supply"], true);

    // 3. Mint 500 wQXV to bob
    let r = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/mint")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "user": "@bob", "asset": "QXV", "amount": "500", "proof": "0xproof" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["status"], "minted");

    // 4. Burn 200
    let r = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/burn")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "user": "@bob", "asset": "QXV", "amount": "200" }).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["status"], "burned");

    // 5. Release 200 back to bob
    let r = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/release")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({ "user": "@bob", "asset": "QXV", "amount": "200", "proof": "0xproof" })
                        .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["status"], "released");

    // 6. Reserve is now 800 (1000 - 200), total_minted 300 (500 - 200), reserves >= minted
    let r = router
        .oneshot(
            Request::builder()
                .uri("/reserves/QXV")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["reserve"], "800");
    assert_eq!(j["total_minted"], "300");
    assert_eq!(j["reserves_match_supply"], true);
}

#[tokio::test]
async fn duplicate_lock_rejected() {
    let router = app();
    let payload = json!({ "user": "@alice", "asset": "QXV", "amount": "1000", "proof": "0xproof" });
    // 1st lock
    let r = router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/lock")
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["status"], "locked");

    // 2nd lock -> duplicate
    let r = router
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/lock")
                .header("content-type", "application/json")
                .body(Body::from(payload.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    let j: Value = serde_json::from_slice(&b).unwrap();
    assert_eq!(j["reason"], "duplicate_operation");
}
