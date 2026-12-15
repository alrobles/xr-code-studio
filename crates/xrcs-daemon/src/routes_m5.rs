//! M5 HTTP routes for `R CMD check --as-cran`, offline CAS `.xr/library/` materialization,
//! isolated multi-agent `git worktree` sandboxes, `HumanInTheLoop` approvals, and STT (`M5`).

use std::path::PathBuf;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::json;
use xr_pkg::{CasStore, materialize_offline_library};
use xrcs_core::packager::run_cran_check_gate;
use xrcs_core::stt::{SttRequest, transcribe_push_to_talk};
use xrcs_harness::hitl::HitlMode;
use xrcs_protocol::{AiProviderProfile, ComponentId, IntentModality};

use crate::routes_m4::seal_m4_mutation;
use crate::{DaemonState, check_authenticated_get, check_mutating_request};

#[derive(Debug, Deserialize)]
pub struct MaterializePayload {
    #[serde(default)]
    pub cas_dir: String,
}

#[derive(Debug, Deserialize)]
pub struct WorktreeIdPayload {
    pub agent_id: String,
}

#[derive(Debug, Deserialize)]
pub struct WorktreeRunPayload {
    pub agent_id: String,
    pub prompt: String,
    #[serde(default)]
    pub voice: bool,
    #[serde(default)]
    pub component: Option<ComponentId>,
}

#[derive(Debug, Deserialize)]
pub struct HitlModePayload {
    pub mode: HitlMode,
}

#[derive(Debug, Deserialize)]
pub struct HitlDecidePayload {
    pub id: String,
    pub approved: bool,
}

pub(crate) async fn cran_check_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let root = state
        .harness
        .engine
        .lock()
        .expect("engine mutex")
        .project_root
        .clone();
    let res = tokio::task::spawn_blocking(move || run_cran_check_gate(&root)).await;
    match res {
        Ok(Ok(rep)) => {
            if let Err(err) = seal_m4_mutation(
                &state,
                "pkg.packager",
                "packager_check_as_cran",
                json!({ "passed": rep.passed_zero_errors_warnings }),
                format!(
                    "R CMD check --as-cran: {} (errors={}, warnings={})",
                    rep.status_line, rep.errors_count, rep.warnings_count
                ),
            ) {
                return err.into_response();
            }
            let status = if rep.passed_zero_errors_warnings {
                StatusCode::OK
            } else {
                StatusCode::UNPROCESSABLE_ENTITY
            };
            (status, Json(rep)).into_response()
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

pub(crate) async fn materialize_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<MaterializePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let root = state
        .harness
        .engine
        .lock()
        .expect("engine mutex")
        .project_root
        .clone();
    let xr_dir = root.join(".xr");
    let _ = std::fs::create_dir_all(&xr_dir);
    let canon_xr = match std::fs::canonicalize(&xr_dir) {
        Ok(p) => p,
        Err(err) => return (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    };
    let cas_path = if payload.cas_dir.trim().is_empty() {
        canon_xr.join("cas")
    } else {
        let requested = PathBuf::from(payload.cas_dir.trim());
        let candidate = if requested.is_absolute() {
            requested
        } else {
            root.join(requested)
        };
        let Ok(canon_cas) = std::fs::canonicalize(&candidate) else {
            return (StatusCode::BAD_REQUEST, "cas_dir does not exist").into_response();
        };
        if !canon_cas.starts_with(&canon_xr) {
            return (StatusCode::BAD_REQUEST, "cas_dir must be inside .xr/").into_response();
        }
        canon_cas
    };
    let cas = CasStore::new(&cas_path);
    let res =
        tokio::task::spawn_blocking(move || materialize_offline_library(&root, &cas, None)).await;
    match res {
        Ok(Ok(rep)) => {
            if let Err(err) = seal_m4_mutation(
                &state,
                "pkg.packager",
                "materialize_library",
                json!({ "packages": rep.materialized_packages.len() }),
                format!(
                    "Materialized {} package(s) into {}",
                    rep.materialized_packages.len(),
                    rep.library_dir.display()
                ),
            ) {
                return err.into_response();
            }
            (StatusCode::OK, Json(rep)).into_response()
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

pub(crate) async fn worktree_list_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = check_authenticated_get(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state.worktrees.list_sandboxes() {
        Ok(list) => (StatusCode::OK, Json(list)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

pub(crate) async fn worktree_create_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<WorktreeIdPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let pool = std::sync::Arc::clone(&state.worktrees);
    let id = payload.agent_id.clone();
    let res = tokio::task::spawn_blocking(move || pool.create_sandbox(&id)).await;
    match res {
        Ok(Ok(info)) => {
            if let Err(err) = seal_m4_mutation(
                &state,
                "harness.agent",
                "worktree_create",
                json!({ "agent_id": payload.agent_id }),
                format!("Created worktree sandbox {}", info.branch),
            ) {
                return err.into_response();
            }
            (StatusCode::OK, Json(info)).into_response()
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

pub(crate) async fn worktree_run_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<WorktreeRunPayload>,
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
        .worktrees
        .run_agent_in_sandbox(
            &payload.agent_id,
            &payload.prompt,
            modality,
            payload.component,
        )
        .await
    {
        Ok(receipt) => (StatusCode::OK, Json(receipt)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

pub(crate) async fn worktree_diff_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<WorktreeIdPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let pool = std::sync::Arc::clone(&state.worktrees);
    let id = payload.agent_id;
    let res = tokio::task::spawn_blocking(move || pool.diff_sandbox(&id)).await;
    match res {
        Ok(Ok(rep)) => (StatusCode::OK, Json(rep)).into_response(),
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

pub(crate) async fn worktree_promote_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<WorktreeIdPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let pool = std::sync::Arc::clone(&state.worktrees);
    let id = payload.agent_id.clone();
    let res = tokio::task::spawn_blocking(move || pool.promote_sandbox(&id)).await;
    match res {
        Ok(Ok(rep)) => {
            if let Err(err) = seal_m4_mutation(
                &state,
                "harness.agent",
                "worktree_promote",
                json!({ "agent_id": payload.agent_id, "files": rep.promoted_files.len() }),
                format!(
                    "Promoted {} file(s) from sandbox {}",
                    rep.promoted_files.len(),
                    payload.agent_id
                ),
            ) {
                return err.into_response();
            }
            (StatusCode::OK, Json(rep)).into_response()
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

pub(crate) async fn worktree_remove_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<WorktreeIdPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let pool = std::sync::Arc::clone(&state.worktrees);
    let id = payload.agent_id.clone();
    let res = tokio::task::spawn_blocking(move || pool.remove_sandbox(&id)).await;
    match res {
        Ok(Ok(())) => {
            if let Err(err) = seal_m4_mutation(
                &state,
                "harness.agent",
                "worktree_remove",
                json!({ "agent_id": payload.agent_id }),
                format!("Removed worktree sandbox {}", payload.agent_id),
            ) {
                return err.into_response();
            }
            (StatusCode::OK, Json(json!({ "removed": payload.agent_id }))).into_response()
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

pub(crate) async fn hitl_mode_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<HitlModePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    state.harness.hitl.set_mode(payload.mode);
    if let Err(err) = seal_m4_mutation(
        &state,
        "harness.hitl",
        "hitl_set_mode",
        json!({ "mode": payload.mode }),
        format!("Set HITL mode to {:?}", payload.mode),
    ) {
        return err.into_response();
    }
    (StatusCode::OK, Json(json!({ "mode": payload.mode }))).into_response()
}

pub(crate) async fn hitl_pending_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = check_authenticated_get(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    (
        StatusCode::OK,
        Json(json!({
            "mode": state.harness.hitl.mode(),
            "pending": state.harness.hitl.pending_prompts(),
        })),
    )
        .into_response()
}

pub(crate) async fn hitl_decide_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<HitlDecidePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let found = state.harness.hitl.decide(&payload.id, payload.approved);
    if found {
        (
            StatusCode::OK,
            Json(json!({ "decided": true, "approved": payload.approved })),
        )
            .into_response()
    } else {
        (StatusCode::NOT_FOUND, "unknown or expired HITL prompt id").into_response()
    }
}

pub(crate) async fn stt_transcribe_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(mut payload): Json<SttRequest>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    if payload.provider.model.trim().is_empty() {
        payload.provider = AiProviderProfile::default();
    }
    let res = tokio::task::spawn_blocking(move || transcribe_push_to_talk(&payload)).await;
    match res {
        Ok(Ok(rep)) => {
            if let Err(err) = seal_m4_mutation(
                &state,
                "harness.agent",
                "stt_transcribe",
                json!({ "provider": rep.provider_id, "model": rep.model }),
                format!("Transcribed {} chars via STT", rep.transcript.len()),
            ) {
                return err.into_response();
            }
            (StatusCode::OK, Json(rep)).into_response()
        }
        Ok(Err(err)) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}
