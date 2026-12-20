//! QXV Bridge — wQXV lock/mint, burn/release, reserve audit, STARK validity proofs.
//!
//! Stage 0: axum HTTP service + in-memory store + validation + tests.
//! Stage 2: PostgreSQL, relayer listening to source-chain events, STARK proofs via qxv-zkvm,
//!          on-chain wQXV contract calls.

use axum::{
    extract::{Path, State},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use sha3::{Digest, Sha3_256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct AppState {
    pub inner: Arc<Mutex<BridgeState>>,
}

#[derive(Default)]
pub struct BridgeState {
    /// asset -> reserve (locked on source chain)
    pub reserves: HashMap<String, u128>,
    /// asset -> total_minted wQXV
    pub total_minted: HashMap<String, u128>,
    /// user -> asset -> wQXV balance
    pub balances: HashMap<String, HashMap<String, u128>>,
    /// processed operations (idempotency)
    pub used_ops: HashMap<String, bool>,
}

const ASSETS: [&str; 6] = ["QXV", "wQXV", "QC20", "BTC", "ETH", "USDT"];

pub fn app() -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/lock", post(lock))
        .route("/mint", post(mint))
        .route("/burn", post(burn))
        .route("/release", post(release))
        .route("/reserves", get(all_reserves))
        .route("/reserves/{asset}", get(asset_reserve))
        .with_state(AppState::default())
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    version: &'static str,
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

fn sha3_256_hex(input: &str) -> String {
    let mut hasher = Sha3_256::new();
    hasher.update(input.as_bytes());
    format!("0x{}", hex::encode(hasher.finalize()))
}

// ---------- Lock ----------

#[derive(Deserialize)]
struct LockRequest {
    user: String,
    asset: String,
    amount: String,
    proof: String,
}

#[derive(Serialize)]
struct LockResponse {
    status: &'static str,
    op_id: Option<String>,
    reason: Option<String>,
}

fn lock_rejected(reason: &str) -> Json<LockResponse> {
    Json(LockResponse {
        status: "rejected",
        op_id: None,
        reason: Some(reason.to_string()),
    })
}

async fn lock(State(state): State<AppState>, Json(req): Json<LockRequest>) -> Json<LockResponse> {
    if !req.user.starts_with('@') {
        return lock_rejected("invalid_user");
    }
    if !ASSETS.contains(&req.asset.as_str()) {
        return lock_rejected("unsupported_asset");
    }
    if req.asset == "wQXV" {
        return lock_rejected("cannot_lock_wrapped");
    }
    let amount: u128 = match req.amount.parse() {
        Ok(v) if v > 0 => v,
        _ => return lock_rejected("invalid_amount"),
    };
    if req.proof.is_empty() {
        return lock_rejected("empty_proof");
    }

    let op_id = sha3_256_hex(&format!("lock:{}:{}:{}", req.user, req.asset, req.amount));
    let mut st = state.inner.lock().unwrap();
    if st.used_ops.contains_key(&op_id) {
        return lock_rejected("duplicate_operation");
    }
    st.used_ops.insert(op_id.clone(), true);

    let r = st.reserves.entry(req.asset.clone()).or_insert(0);
    *r = r.saturating_add(amount);

    Json(LockResponse {
        status: "locked",
        op_id: Some(op_id),
        reason: None,
    })
}

// ---------- Mint (relayer) ----------

#[derive(Deserialize)]
struct MintRequest {
    user: String,
    asset: String,
    amount: String,
    proof: String,
}

#[derive(Serialize)]
struct MintResponse {
    status: &'static str,
    op_id: Option<String>,
    reason: Option<String>,
}

fn mint_rejected(reason: &str) -> Json<MintResponse> {
    Json(MintResponse {
        status: "rejected",
        op_id: None,
        reason: Some(reason.to_string()),
    })
}

async fn mint(State(state): State<AppState>, Json(req): Json<MintRequest>) -> Json<MintResponse> {
    if !req.user.starts_with('@') {
        return mint_rejected("invalid_user");
    }
    if !ASSETS.contains(&req.asset.as_str()) {
        return mint_rejected("unsupported_asset");
    }
    if req.asset == "wQXV" {
        return mint_rejected("cannot_mint_wrapped");
    }
    let amount: u128 = match req.amount.parse() {
        Ok(v) if v > 0 => v,
        _ => return mint_rejected("invalid_amount"),
    };
    if req.proof.is_empty() {
        return mint_rejected("empty_proof");
    }

    let mut st = state.inner.lock().unwrap();
    let reserve = *st.reserves.get(&req.asset).unwrap_or(&0);
    let minted = *st.total_minted.get(&req.asset).unwrap_or(&0);
    if minted.saturating_add(amount) > reserve {
        return mint_rejected("insufficient_reserves");
    }

    let op_id = sha3_256_hex(&format!("mint:{}:{}:{}", req.user, req.asset, req.amount));
    if st.used_ops.contains_key(&op_id) {
        return mint_rejected("duplicate_operation");
    }
    st.used_ops.insert(op_id.clone(), true);

    *st.total_minted.entry(req.asset.clone()).or_insert(0) += amount;
    let user_bal = st.balances.entry(req.user.clone()).or_default();
    *user_bal.entry(req.asset.clone()).or_insert(0) += amount;

    Json(MintResponse {
        status: "minted",
        op_id: Some(op_id),
        reason: None,
    })
}

// ---------- Burn ----------

#[derive(Deserialize)]
struct BurnRequest {
    user: String,
    asset: String,
    amount: String,
}

#[derive(Serialize)]
struct BurnResponse {
    status: &'static str,
    op_id: Option<String>,
    reason: Option<String>,
}

fn burn_rejected(reason: &str) -> Json<BurnResponse> {
    Json(BurnResponse {
        status: "rejected",
        op_id: None,
        reason: Some(reason.to_string()),
    })
}

async fn burn(State(state): State<AppState>, Json(req): Json<BurnRequest>) -> Json<BurnResponse> {
    if !req.user.starts_with('@') {
        return burn_rejected("invalid_user");
    }
    if !ASSETS.contains(&req.asset.as_str()) {
        return burn_rejected("unsupported_asset");
    }
    if req.asset == "wQXV" {
        return burn_rejected("cannot_burn_wrapped");
    }
    let amount: u128 = match req.amount.parse() {
        Ok(v) if v > 0 => v,
        _ => return burn_rejected("invalid_amount"),
    };

    let mut st = state.inner.lock().unwrap();
    let bal = *st
        .balances
        .get(&req.user)
        .and_then(|m| m.get(&req.asset))
        .unwrap_or(&0);
    if bal < amount {
        return burn_rejected("insufficient_balance");
    }

    let op_id = sha3_256_hex(&format!("burn:{}:{}:{}", req.user, req.asset, req.amount));
    if st.used_ops.contains_key(&op_id) {
        return burn_rejected("duplicate_operation");
    }
    st.used_ops.insert(op_id.clone(), true);

    let ub = st.balances.get_mut(&req.user).unwrap();
    let e = ub.get_mut(&req.asset).unwrap();
    *e -= amount;

    let m = st.total_minted.entry(req.asset.clone()).or_insert(0);
    *m = m.saturating_sub(amount);

    Json(BurnResponse {
        status: "burned",
        op_id: Some(op_id),
        reason: None,
    })
}

// ---------- Release (relayer) ----------

#[derive(Deserialize)]
struct ReleaseRequest {
    user: String,
    asset: String,
    amount: String,
    proof: String,
}

#[derive(Serialize)]
struct ReleaseResponse {
    status: &'static str,
    op_id: Option<String>,
    reason: Option<String>,
}

fn release_rejected(reason: &str) -> Json<ReleaseResponse> {
    Json(ReleaseResponse {
        status: "rejected",
        op_id: None,
        reason: Some(reason.to_string()),
    })
}

async fn release(
    State(state): State<AppState>,
    Json(req): Json<ReleaseRequest>,
) -> Json<ReleaseResponse> {
    if !req.user.starts_with('@') {
        return release_rejected("invalid_user");
    }
    if !ASSETS.contains(&req.asset.as_str()) {
        return release_rejected("unsupported_asset");
    }
    if req.asset == "wQXV" {
        return release_rejected("cannot_release_wrapped");
    }
    let amount: u128 = match req.amount.parse() {
        Ok(v) if v > 0 => v,
        _ => return release_rejected("invalid_amount"),
    };
    if req.proof.is_empty() {
        return release_rejected("empty_proof");
    }

    let mut st = state.inner.lock().unwrap();
    let reserve = *st.reserves.get(&req.asset).unwrap_or(&0);
    if reserve < amount {
        return release_rejected("insufficient_liquidity");
    }

    let op_id = sha3_256_hex(&format!(
        "release:{}:{}:{}",
        req.user, req.asset, req.amount
    ));
    if st.used_ops.contains_key(&op_id) {
        return release_rejected("duplicate_operation");
    }
    st.used_ops.insert(op_id.clone(), true);

    let r = st.reserves.get_mut(&req.asset).unwrap();
    *r -= amount;

    Json(ReleaseResponse {
        status: "released",
        op_id: Some(op_id),
        reason: None,
    })
}

// ---------- Reserves ----------

#[derive(Serialize)]
struct AllReservesResponse {
    status: &'static str,
    reserves: HashMap<String, String>,
    total_minted: HashMap<String, String>,
}

async fn all_reserves(State(state): State<AppState>) -> Json<AllReservesResponse> {
    let st = state.inner.lock().unwrap();
    let reserves: HashMap<String, String> = st
        .reserves
        .iter()
        .map(|(k, v)| (k.clone(), v.to_string()))
        .collect();
    let total_minted: HashMap<String, String> = st
        .total_minted
        .iter()
        .map(|(k, v)| (k.clone(), v.to_string()))
        .collect();
    Json(AllReservesResponse {
        status: "ok",
        reserves,
        total_minted,
    })
}

#[derive(Serialize)]
struct AssetReserveResponse {
    status: &'static str,
    asset: String,
    reserve: String,
    total_minted: String,
    reserves_match_supply: bool,
}

async fn asset_reserve(
    State(state): State<AppState>,
    Path(asset): Path<String>,
) -> Json<AssetReserveResponse> {
    if !ASSETS.contains(&asset.as_str()) {
        return Json(AssetReserveResponse {
            status: "unsupported_asset",
            asset,
            reserve: "0".to_string(),
            total_minted: "0".to_string(),
            reserves_match_supply: false,
        });
    }
    let st = state.inner.lock().unwrap();
    let reserve = *st.reserves.get(&asset).unwrap_or(&0);
    let minted = *st.total_minted.get(&asset).unwrap_or(&0);
    Json(AssetReserveResponse {
        status: "ok",
        asset,
        reserve: reserve.to_string(),
        total_minted: minted.to_string(),
        reserves_match_supply: reserve >= minted,
    })
}
