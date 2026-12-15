//! Localhost-only `axum` HTTP daemon (`127.0.0.1`) for `xr-code-studio`, backed
//! by `StudioHarness` (`strands-rs`) and the SHA-256 `ScientificAuditLedger`.

pub mod routes_m4;
pub mod routes_m5;
pub mod ui_editor_js;
pub mod ui_html;
pub mod ui_m5_js;
pub mod ui_script;
pub mod ui_style;

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use xrcs_core::StudioEngine;
use xrcs_core::intent::plan_intent;
use xrcs_harness::StudioHarness;
use xrcs_harness::sandbox::AgentWorktreePool;
use xrcs_protocol::{
    AiProviderProfile, ComponentId, ExecutionReceipt, IntentModality, IntentRequest,
};

pub type SharedEngine = Arc<Mutex<StudioEngine>>;

#[derive(Debug, Deserialize)]
pub struct BindAiPayload {
    pub component: String,
    pub profile: AiProviderProfile,
}

#[derive(Debug, Deserialize)]
pub struct UpdateEditorPayload {
    pub source: String,
}

#[derive(Debug, Deserialize)]
pub struct PackagePayload {
    #[serde(default)]
    pub tarball: bool,
}

#[derive(Debug, Deserialize)]
pub struct RunCellPayload {
    #[serde(default = "default_cell_all")]
    pub cell_id: String,
}

#[derive(Debug, Deserialize)]
pub struct ReplPayload {
    pub code: String,
}

fn default_cell_all() -> String {
    "all".to_string()
}

#[derive(Debug, Deserialize)]
pub struct AgentPayload {
    pub prompt: String,
    #[serde(default)]
    pub voice: bool,
    pub component: Option<ComponentId>,
}

#[derive(Clone)]
pub struct DaemonState {
    pub harness: Arc<StudioHarness>,
    pub worktrees: Arc<AgentWorktreePool>,
    pub session_token: Option<String>,
}

fn new_worktree_pool(harness: &StudioHarness) -> Arc<AgentWorktreePool> {
    Arc::new(AgentWorktreePool::new(
        Arc::clone(&harness.engine),
        harness.ledger.clone(),
        harness.hitl.clone(),
        &harness.session_id,
    ))
}

/// Builds the localhost `axum` router with an explicit `StudioHarness`.
pub fn build_router_with_harness(harness: Arc<StudioHarness>) -> Router {
    let worktrees = new_worktree_pool(&harness);
    build_router_inner(DaemonState {
        harness,
        worktrees,
        session_token: None,
    })
}

fn build_router_inner(state: DaemonState) -> Router {
    Router::new()
        .route("/", get(index_handler))
        .route("/api/state", get(state_handler))
        .route("/api/audit", get(audit_handler))
        .route("/api/bind-ai", post(bind_ai_handler))
        .route("/api/editor/update", post(update_editor_handler))
        .route("/api/editor/format-lint", post(format_lint_handler))
        .route("/api/intent", post(intent_handler))
        .route("/api/agent", post(agent_handler))
        .route("/api/package", post(package_handler))
        .route("/api/worker/run-cell", post(run_cell_handler))
        .route("/api/worker/repl", post(repl_handler))
        .route("/api/worker/stop", post(routes_m4::stop_worker_handler))
        .route(
            "/api/worker/clear-repl",
            post(routes_m4::clear_repl_handler),
        )
        .route("/api/buffer/switch", post(routes_m4::switch_buffer_handler))
        .route(
            "/api/buffer/new-scratch",
            post(routes_m4::new_scratch_handler),
        )
        .route("/api/buffer/close", post(routes_m4::close_buffer_handler))
        .route(
            "/api/buffer/promote",
            post(routes_m4::promote_buffer_handler),
        )
        .route("/api/data/slice", post(routes_m4::data_slice_handler))
        .route("/api/provenance", post(routes_m4::provenance_handler))
        .route(
            "/api/package/cran-check",
            post(routes_m5::cran_check_handler),
        )
        .route(
            "/api/package/materialize",
            post(routes_m5::materialize_handler),
        )
        .route("/api/worktree/list", get(routes_m5::worktree_list_handler))
        .route(
            "/api/worktree/create",
            post(routes_m5::worktree_create_handler),
        )
        .route("/api/worktree/run", post(routes_m5::worktree_run_handler))
        .route("/api/worktree/diff", post(routes_m5::worktree_diff_handler))
        .route(
            "/api/worktree/promote",
            post(routes_m5::worktree_promote_handler),
        )
        .route(
            "/api/worktree/remove",
            post(routes_m5::worktree_remove_handler),
        )
        .route("/api/hitl/mode", post(routes_m5::hitl_mode_handler))
        .route("/api/hitl/pending", get(routes_m5::hitl_pending_handler))
        .route("/api/hitl/decide", post(routes_m5::hitl_decide_handler))
        .route(
            "/api/stt/transcribe",
            post(routes_m5::stt_transcribe_handler),
        )
        .with_state(state)
}

/// Convenience wrapper creating a default `StudioHarness` for `engine`.
pub fn build_router(engine: SharedEngine) -> Router {
    let harness = Arc::new(StudioHarness::new(engine, "web-studio-session"));
    build_router_with_harness(harness)
}

/// Builds a router protected by an explicit session token (for security/auth tests).
pub fn build_router_with_token(engine: SharedEngine, token: impl Into<String>) -> Router {
    let harness = Arc::new(StudioHarness::new(engine, "web-studio-session"));
    let worktrees = new_worktree_pool(&harness);
    build_router_inner(DaemonState {
        harness,
        worktrees,
        session_token: Some(token.into()),
    })
}

pub async fn bind_localhost_server(
    engine: StudioEngine,
    port: u16,
) -> anyhow::Result<(SocketAddr, tokio::task::JoinHandle<anyhow::Result<()>>)> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    let harness = Arc::new(StudioHarness::new(
        Arc::new(Mutex::new(engine)),
        "web-studio-session",
    ));
    let token = generate_session_token()?;
    let worktrees = new_worktree_pool(&harness);
    let router = build_router_inner(DaemonState {
        harness,
        worktrees,
        session_token: Some(token),
    });
    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await?;
        Ok(())
    });
    Ok((local_addr, handle))
}

/// Serves `xr-code-studio` strictly on `127.0.0.1:<port>` (never `0.0.0.0`)
/// with a per-daemon CSPRNG `X-XRCS-Token` and strict loopback `Origin`/`Host` guard.
pub async fn serve_localhost(engine: StudioEngine, port: u16) -> anyhow::Result<()> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    println!("xr-code-studio Web Studio listening on http://{local_addr}");
    let harness = Arc::new(StudioHarness::new(
        Arc::new(Mutex::new(engine)),
        "web-studio-session",
    ));
    let token = generate_session_token()?;
    let worktrees = new_worktree_pool(&harness);
    let router = build_router_inner(DaemonState {
        harness,
        worktrees,
        session_token: Some(token),
    });
    axum::serve(listener, router).await?;
    Ok(())
}

fn generate_session_token() -> anyhow::Result<String> {
    let mut entropy = [0_u8; 32];
    getrandom::getrandom(&mut entropy)
        .map_err(|e| anyhow::anyhow!("OS CSPRNG getrandom failed: {e}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut hasher = Sha256::new();
    hasher.update(entropy);
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    Ok(hex::encode(hasher.finalize()))
}

fn is_valid_loopback_authority(authority: &str) -> bool {
    if authority.is_empty()
        || !authority.is_ascii()
        || authority.contains('@')
        || authority.contains('/')
        || authority.contains('\\')
    {
        return false;
    }
    if let Some(after_bracket) = authority.strip_prefix("[::1]") {
        return after_bracket.is_empty()
            || after_bracket
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    }
    match authority.split_once(':') {
        Some((host, port)) => {
            matches!(host, "127.0.0.1" | "localhost")
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
        }
        None => matches!(authority, "127.0.0.1" | "localhost"),
    }
}

fn check_loopback_host(headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    let Some(raw) = headers.get("host") else {
        return Err((
            StatusCode::FORBIDDEN,
            "missing Host header (fail-closed loopback policy)".to_string(),
        ));
    };
    let Ok(host_hdr) = raw.to_str() else {
        return Err((
            StatusCode::FORBIDDEN,
            "blocked non-UTF8 Host header".to_string(),
        ));
    };
    if !is_valid_loopback_authority(host_hdr) {
        return Err((
            StatusCode::FORBIDDEN,
            format!("blocked non-loopback Host header '{host_hdr}'"),
        ));
    }
    Ok(())
}

fn check_local_origin(headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    check_loopback_host(headers)?;
    if let Some(origin_hdr) = headers.get("origin") {
        let Ok(origin) = origin_hdr.to_str() else {
            return Err((
                StatusCode::FORBIDDEN,
                "blocked non-UTF8 Origin header".to_string(),
            ));
        };
        if !is_exact_loopback_origin(origin) {
            return Err((
                StatusCode::FORBIDDEN,
                format!("blocked non-local Origin header '{origin}' (anti-CSWSH)"),
            ));
        }
    }
    Ok(())
}

fn is_exact_loopback_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    is_valid_loopback_authority(rest)
}

fn check_authenticated_get(
    headers: &HeaderMap,
    expected_token: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    check_local_origin(headers)?;
    if let Some(tok) = expected_token {
        let provided = headers
            .get("x-xrcs-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if provided != tok {
            return Err((
                StatusCode::FORBIDDEN,
                "missing or invalid X-XRCS-Token header".to_string(),
            ));
        }
    }
    Ok(())
}

fn check_mutating_request(
    headers: &HeaderMap,
    expected_token: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    check_local_origin(headers)?;
    if let Some(tok) = expected_token {
        let provided = headers
            .get("x-xrcs-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if provided != tok {
            return Err((
                StatusCode::FORBIDDEN,
                "missing or invalid X-XRCS-Token header".to_string(),
            ));
        }
    }
    Ok(())
}

async fn index_handler(State(state): State<DaemonState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(e) = check_loopback_host(&headers) {
        return e.into_response();
    }
    let token = state.session_token.as_deref().unwrap_or("");
    Html(ui_html::render_index_html(token)).into_response()
}

async fn state_handler(State(state): State<DaemonState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(e) = check_authenticated_get(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let guard = state.harness.engine.lock().expect("engine mutex");
    (StatusCode::OK, Json(guard.state_view())).into_response()
}

async fn audit_handler(State(state): State<DaemonState>, headers: HeaderMap) -> impl IntoResponse {
    if let Err(e) = check_authenticated_get(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let verification = state.harness.ledger.verify_chain();
    let entries = state.harness.ledger.read_entries();
    let sessions = state.harness.list_sessions();
    match (verification, entries, sessions) {
        (Ok(verification), Ok(entries), Ok(sessions)) => (
            StatusCode::OK,
            Json(json!({
                "session_id": state.harness.session_id,
                "verification": verification,
                "entries": entries,
                "sessions": sessions,
            })),
        )
            .into_response(),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
            (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
        }
    }
}

async fn bind_ai_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<BindAiPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let view = {
        let mut guard = state.harness.engine.lock().expect("engine mutex");
        let res = if payload.component.eq_ignore_ascii_case("all") {
            guard.bind_ai_all(payload.profile.clone())
        } else if let Some(id) = ComponentId::parse_id(&payload.component) {
            guard.bind_ai(id, payload.profile.clone())
        } else {
            return (
                StatusCode::BAD_REQUEST,
                format!("unknown component '{}'", payload.component),
            )
                .into_response();
        };
        match res {
            Ok(()) => Ok(guard.state_view()),
            Err(err) => Err((StatusCode::BAD_REQUEST, err.to_string())),
        }
    };
    match view {
        Ok(v) => {
            if let Err(e) = routes_m4::seal_m4_mutation(
                &state,
                "harness.agent",
                "bind_ai",
                json!({ "component": payload.component, "model": payload.profile.model }),
                format!("Bound AI provider '{}'", payload.profile.id),
            ) {
                return e.into_response();
            }
            (StatusCode::OK, Json(v)).into_response()
        }
        Err(err) => err.into_response(),
    }
}

async fn update_editor_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<UpdateEditorPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state
        .harness
        .invoke_human_tool(
            "editor_update_source",
            json!({ "source": payload.source }),
            "web-ui",
        )
        .await
    {
        Ok(entry) if !entry.ok => (StatusCode::BAD_REQUEST, entry.result_summary).into_response(),
        Ok(_) => {
            let guard = state.harness.engine.lock().expect("engine mutex");
            (StatusCode::OK, Json(guard.state_view())).into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

async fn format_lint_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<UpdateEditorPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state
        .harness
        .invoke_human_tool(
            "editor_update_source",
            json!({ "source": payload.source }),
            "web-ui",
        )
        .await
    {
        Ok(entry) if !entry.ok => {
            return (StatusCode::BAD_REQUEST, entry.result_summary).into_response();
        }
        Err(err) => return (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Ok(_) => {}
    }
    match state
        .harness
        .invoke_human_tool("editor_apply_safe_fixes", json!({}), "web-ui")
        .await
    {
        Ok(entry) if !entry.ok => {
            return (StatusCode::BAD_REQUEST, entry.result_summary).into_response();
        }
        Err(err) => return (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Ok(_) => {}
    }
    match state
        .harness
        .invoke_human_tool("editor_format", json!({}), "web-ui")
        .await
    {
        Ok(entry) if !entry.ok => {
            return (StatusCode::BAD_REQUEST, entry.result_summary).into_response();
        }
        Err(err) => return (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Ok(_) => {}
    }
    let guard = state.harness.engine.lock().expect("engine mutex");
    (StatusCode::OK, Json(guard.state_view())).into_response()
}

async fn intent_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(req): Json<IntentRequest>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    if !req.execute {
        let plan = plan_intent(&req, "xr-code-studio-harness");
        return (
            StatusCode::OK,
            Json(ExecutionReceipt {
                plan,
                executed: false,
                results: Vec::new(),
            }),
        )
            .into_response();
    }
    match state
        .harness
        .invoke_coscientist(&req.utterance, req.modality, req.target_component)
        .await
    {
        Ok(receipt) => (StatusCode::OK, Json(receipt)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

async fn agent_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<AgentPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let modality = if payload.voice {
        IntentModality::VoiceTranscript
    } else {
        IntentModality::TextPrompt
    };
    match state
        .harness
        .invoke_coscientist(&payload.prompt, modality, payload.component)
        .await
    {
        Ok(receipt) => (StatusCode::OK, Json(receipt)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

async fn package_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<PackagePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state
        .harness
        .invoke_human_tool(
            "packager_build_cran",
            json!({ "tarball": payload.tarball }),
            "web-ui",
        )
        .await
    {
        Ok(entry) if entry.ok => {
            let guard = state.harness.engine.lock().expect("engine mutex");
            (StatusCode::OK, Json(guard.last_package_report.clone())).into_response()
        }
        Ok(entry) => (StatusCode::BAD_REQUEST, entry.result_summary).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

async fn run_cell_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<RunCellPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state
        .harness
        .invoke_human_tool(
            "worker_run_cell",
            json!({ "cell_id": payload.cell_id }),
            "web-ui",
        )
        .await
    {
        Ok(entry) if entry.ok => (StatusCode::OK, Json(entry)).into_response(),
        Ok(entry) => (StatusCode::BAD_REQUEST, entry.result_summary).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

async fn repl_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<ReplPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state
        .harness
        .invoke_human_tool(
            "worker_eval_repl",
            json!({ "code": payload.code }),
            "web-ui",
        )
        .await
    {
        Ok(entry) if entry.ok => {
            let guard = state.harness.engine.lock().expect("engine mutex");
            (
                StatusCode::OK,
                Json(json!({
                    "audit": entry,
                    "repl": guard.repl_history.last(),
                    "plots_count": guard.plots.len(),
                })),
            )
                .into_response()
        }
        Ok(entry) => (StatusCode::BAD_REQUEST, entry.result_summary).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_unique_256bit_hex_session_tokens_cross_platform() {
        let t1 = generate_session_token().expect("first CSPRNG token");
        let t2 = generate_session_token().expect("second CSPRNG token");
        assert_eq!(t1.len(), 64);
        assert_eq!(t2.len(), 64);
        assert_ne!(t1, t2);
        assert!(t1.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}
