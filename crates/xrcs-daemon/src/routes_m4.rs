//! M4 HTTP routes for `.xrproj` multi-buffer scratchpad, paginated `DataFrame`
//! explorer (`<= 500` rows), and `.xr-provenance.json` v1 export/verify.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use serde::Deserialize;
use serde_json::json;

use crate::{DaemonState, check_mutating_request};
use xrcs_harness::ledger::AuditDraft;

pub(crate) fn seal_m4_mutation(
    state: &DaemonState,
    component: &str,
    tool_name: &str,
    tool_input: serde_json::Value,
    result_summary: String,
) -> Result<(), (StatusCode, String)> {
    let guard = state.harness.engine.lock().expect("engine mutex");
    let draft = AuditDraft {
        session_id: state.harness.session_id.clone(),
        actor: "human:web-ui".to_string(),
        event_kind: "tool_call".to_string(),
        component: component.to_string(),
        tool_name: tool_name.to_string(),
        tool_input,
        ok: true,
        result_summary,
        mutated_files_sha256: std::collections::BTreeMap::new(),
    };
    state
        .harness
        .ledger
        .append(draft, &guard)
        .map(|_| ())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

#[derive(Debug, Deserialize)]
pub struct BufferSwitchPayload {
    pub buffer_id: String,
}

#[derive(Debug, Deserialize)]
pub struct PromotePayload {
    pub scratch_id: String,
    pub target_rel_path: String,
}

#[derive(Debug, Deserialize)]
pub struct DataSlicePayload {
    pub binding: String,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_limit() -> usize {
    100
}

#[derive(Debug, Deserialize)]
pub struct ProvenancePayload {
    #[serde(default)]
    pub verify: bool,
}

pub(crate) async fn switch_buffer_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<BufferSwitchPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let resp = {
        let mut guard = state.harness.engine.lock().expect("engine mutex");
        match guard.switch_buffer(&payload.buffer_id) {
            Ok(()) => Ok(guard.state_view()),
            Err(err) => Err((StatusCode::BAD_REQUEST, err.to_string())),
        }
    };
    match resp {
        Ok(view) => {
            if let Err(e) = seal_m4_mutation(
                &state,
                "editor.buffer",
                "buffer_switch",
                json!({ "buffer_id": payload.buffer_id }),
                format!("Switched to {}", view.active_buffer_id),
            ) {
                return e.into_response();
            }
            (StatusCode::OK, Json(view)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

pub(crate) async fn new_scratch_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let resp = {
        let mut guard = state.harness.engine.lock().expect("engine mutex");
        match guard.new_scratchpad() {
            Ok(desc) => Ok((desc.id, guard.state_view())),
            Err(err) => Err((StatusCode::BAD_REQUEST, err.to_string())),
        }
    };
    match resp {
        Ok((id, view)) => {
            if let Err(e) = seal_m4_mutation(
                &state,
                "editor.buffer",
                "buffer_new_scratch",
                json!({}),
                format!("Created {id}"),
            ) {
                return e.into_response();
            }
            (StatusCode::OK, Json(view)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

pub(crate) async fn close_buffer_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<BufferSwitchPayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let resp = {
        let mut guard = state.harness.engine.lock().expect("engine mutex");
        match guard.close_buffer(&payload.buffer_id) {
            Ok(()) => Ok(guard.state_view()),
            Err(err) => Err((StatusCode::BAD_REQUEST, err.to_string())),
        }
    };
    match resp {
        Ok(view) => {
            if let Err(e) = seal_m4_mutation(
                &state,
                "editor.buffer",
                "buffer_close",
                json!({ "buffer_id": payload.buffer_id }),
                format!("Closed {}", payload.buffer_id),
            ) {
                return e.into_response();
            }
            (StatusCode::OK, Json(view)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

pub(crate) async fn promote_buffer_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<PromotePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    let resp = {
        let mut guard = state.harness.engine.lock().expect("engine mutex");
        match guard.promote_scratchpad(&payload.scratch_id, &payload.target_rel_path) {
            Ok(desc) => Ok((desc.id, guard.state_view())),
            Err(err) => Err((StatusCode::BAD_REQUEST, err.to_string())),
        }
    };
    match resp {
        Ok((id, view)) => {
            if let Err(e) = seal_m4_mutation(
                &state,
                "editor.buffer",
                "buffer_promote",
                json!({ "scratch_id": payload.scratch_id, "target": payload.target_rel_path }),
                format!("Promoted to {id}"),
            ) {
                return e.into_response();
            }
            (StatusCode::OK, Json(view)).into_response()
        }
        Err(e) => e.into_response(),
    }
}

pub(crate) async fn data_slice_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<DataSlicePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    match state
        .harness
        .invoke_human_tool(
            "dataframe_view_page",
            json!({
                "binding": payload.binding,
                "offset": payload.offset,
                "limit": payload.limit.clamp(1, 500),
            }),
            "web-ui",
        )
        .await
    {
        Ok(entry) if !entry.ok => (StatusCode::BAD_REQUEST, entry.result_summary).into_response(),
        Ok(_) => {
            let guard = state.harness.engine.lock().expect("engine mutex");
            (StatusCode::OK, Json(guard.last_data_page.clone())).into_response()
        }
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}

pub(crate) async fn clear_repl_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    {
        let mut guard = state.harness.engine.lock().expect("engine mutex");
        guard.repl_history.clear();
    }
    if let Err(e) = seal_m4_mutation(
        &state,
        "repl.console",
        "worker_clear_repl",
        json!({}),
        "Cleared REPL history".to_string(),
    ) {
        return e.into_response();
    }
    (StatusCode::OK, Json(json!({ "cleared": true }))).into_response()
}

pub(crate) async fn stop_worker_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    if !state.harness.worker_control.is_evaluating() {
        let gen_id = state
            .harness
            .engine
            .try_lock()
            .map(|g| g.worker_generation())
            .unwrap_or(0);
        return (
            StatusCode::OK,
            Json(json!({
                "stopped": true,
                "was_busy": false,
                "mode": "idle",
                "worker_generation": gen_id,
            })),
        )
            .into_response();
    }

    #[cfg(not(windows))]
    {
        let _ = state.harness.worker_control.send_sigint();
        for _ in 0..12 {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            if !state.harness.worker_control.is_evaluating()
                && let Ok(guard) = state.harness.engine.try_lock()
            {
                let gen_id = guard.worker_generation();
                drop(guard);
                let _ = seal_m4_mutation(
                    &state,
                    "repl.console",
                    "worker_stop",
                    json!({ "mode": "sigint_preserved_env" }),
                    format!("Stopped worker gen {gen_id} via SIGINT"),
                );
                return (
                    StatusCode::OK,
                    Json(json!({
                        "stopped": true,
                        "was_busy": true,
                        "mode": "sigint_preserved_env",
                        "worker_generation": gen_id,
                    })),
                )
                    .into_response();
            }
        }
    }

    let _ = state.harness.worker_control.send_sigkill();
    let engine = std::sync::Arc::clone(&state.harness.engine);
    let worker_gen = tokio::task::spawn_blocking(move || {
        let mut guard = engine.lock().expect("engine mutex");
        let _ = guard.restart_worker_if_present();
        guard.worker_generation()
    })
    .await
    .unwrap_or(0);
    let _ = seal_m4_mutation(
        &state,
        "repl.console",
        "worker_stop",
        json!({ "mode": "sigkill_restarted_worker" }),
        format!("Restarted worker gen {worker_gen} via SIGKILL"),
    );

    (
        StatusCode::OK,
        Json(json!({
            "stopped": true,
            "was_busy": true,
            "mode": "sigkill_restarted_worker",
            "worker_generation": worker_gen,
        })),
    )
        .into_response()
}

pub(crate) async fn provenance_handler(
    State(state): State<DaemonState>,
    headers: HeaderMap,
    Json(payload): Json<ProvenancePayload>,
) -> impl IntoResponse {
    if let Err(e) = check_mutating_request(&headers, state.session_token.as_deref()) {
        return e.into_response();
    }
    if payload.verify {
        return match state.harness.verify_provenance_sealed() {
            Ok(rep) => (StatusCode::OK, Json(rep)).into_response(),
            Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
        };
    }
    match state.harness.export_provenance_sealed("web-ui").await {
        Ok(manifest) => (StatusCode::OK, Json(manifest)).into_response(),
        Err(err) => (StatusCode::BAD_REQUEST, err.to_string()).into_response(),
    }
}
