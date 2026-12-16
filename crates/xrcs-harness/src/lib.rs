//! `xrcs-harness`: bridges `xr-code-studio` with `alrobles/harness-sdk` (`strands-rs`)
//! so every human and AI operation is executed through typed `#[strands::tools]`,
//! persisted with `SessionManager`, and sealed in a SHA-256 hash-chained audit ledger.

pub mod cli_model;
pub mod hitl;
pub mod ledger;
pub mod sandbox;
pub mod tools;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::bail;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use strands::hooks::{AfterInvocationEvent, AfterToolCallEvent, BeforeToolCallEvent};
use strands::models::anthropic::AnthropicModel;
use strands::models::openai::{OpenAIApi, OpenAIClientConfig, OpenAIModel};
use strands::storage::{LocalFileStorage, Storage};
use strands::testing::{MockModel, MockTurn};
use strands::types::{ContentBlock, ToolResultContent, ToolUseBlock};
use strands::{Agent, SessionManager};
use xr_worker::WorkerControlHandle;
use xrcs_core::StudioEngine;
use xrcs_core::intent::plan_intent;
use xrcs_protocol::{
    AiProviderProfile, ComponentId, IntentModality, IntentRequest, ProviderKind,
    validate_provider_policy,
};

use crate::cli_model::{CliAgentModel, CliEngine};
use crate::hitl::HitlApprovalBroker;
use crate::ledger::{AuditDraft, AuditLedgerEntry, AuditVerificationReport, ScientificAuditLedger};
use crate::tools::{ALLOWED_TOOLS, StudioComponentTools, tool_component_name};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessTurnReceipt {
    pub session_id: String,
    pub actor: String,
    pub provider: AiProviderProfile,
    pub reply: String,
    pub executed_entries: Vec<AuditLedgerEntry>,
    pub verification: AuditVerificationReport,
}

pub struct StudioHarness {
    pub engine: Arc<Mutex<StudioEngine>>,
    pub worker_control: WorkerControlHandle,
    pub tools: Arc<StudioComponentTools>,
    pub ledger: ScientificAuditLedger,
    pub hitl: HitlApprovalBroker,
    pub session_id: String,
    pub actor_prefix: String,
    pub storage_dir: PathBuf,
}

struct TurnAuditState {
    entries: Mutex<Vec<AuditLedgerEntry>>,
    error: Mutex<Option<String>>,
}

impl TurnAuditState {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(Vec::new()),
            error: Mutex::new(None),
        })
    }

    fn record_error(&self, msg: String) {
        if let Ok(mut slot) = self.error.lock()
            && slot.is_none()
        {
            *slot = Some(msg);
        }
    }
}

impl StudioHarness {
    #[must_use]
    pub fn new(engine: Arc<Mutex<StudioEngine>>, session_id: impl Into<String>) -> Self {
        let project_root = engine.lock().expect("engine mutex").project_root.clone();
        let sid = session_id.into();
        let ledger = ScientificAuditLedger::new(&project_root);
        let hitl = HitlApprovalBroker::new(ledger.clone(), Arc::clone(&engine), sid.clone());
        Self::new_with_shared(engine, ledger, hitl, sid, "agent".to_string())
    }

    #[must_use]
    pub fn new_with_shared(
        engine: Arc<Mutex<StudioEngine>>,
        ledger: ScientificAuditLedger,
        hitl: HitlApprovalBroker,
        session_id: impl Into<String>,
        actor_prefix: String,
    ) -> Self {
        let (project_root, worker_control) = {
            let guard = engine.lock().expect("engine mutex");
            (guard.project_root.clone(), guard.worker_control())
        };
        let storage_dir = project_root.join(".xr-harness").join("sessions");
        let tools = Arc::new(StudioComponentTools::new(Arc::clone(&engine)));
        Self {
            engine,
            worker_control,
            tools,
            ledger,
            hitl,
            session_id: session_id.into(),
            actor_prefix,
            storage_dir,
        }
    }

    fn active_profile(&self, component: Option<ComponentId>) -> AiProviderProfile {
        let guard = self.engine.lock().expect("engine mutex");
        let key = component.unwrap_or(ComponentId::ProjectPackager);
        guard.ai_bindings.get(&key).cloned().unwrap_or_default()
    }

    fn build_agent_with_hooks(
        &self,
        profile: &AiProviderProfile,
        prompt: &str,
        modality: IntentModality,
        component: Option<ComponentId>,
        actor_label: String,
        turn_audit: Arc<TurnAuditState>,
    ) -> anyhow::Result<Agent> {
        validate_provider_policy(profile)?;

        let storage: Arc<dyn Storage> = Arc::new(LocalFileStorage::new(&self.storage_dir));
        let session_manager = SessionManager::builder()
            .session_id(&self.session_id)
            .storage(storage)
            .build()?;

        let workspace_ctx = {
            let guard = self.engine.lock().expect("engine mutex");
            let (diags, _, _, dfs, _) = guard.analyze();
            format!(
                "Active file: {}\nDiagnostics: {} | Inferred DataFrames: {}\nCurrent buffer:\n```xr\n{}\n```",
                guard
                    .active_file
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("analysis.xr"),
                diags.len(),
                dfs.len(),
                guard.source
            )
        };
        let system_prompt = format!(
            "You are the xr-code-studio co-scientist agent for Extended R (xr) and R.\n\
             Write clean, idiomatic, Tidyverse-aligned R/xr code without forcing manual `<: DataFrame<{{...}}>` boilerplate unless asked.\n\
             Follow `xr lint` (lintr/jarl) style: use `<-` (not `=`) for assignment, `|>` for pipes, `TRUE`/`FALSE` (never `T`/`F`), `is.na()`/`is.null()`/`is.nan()` (never `== NA/NULL/NaN`), `seq_along()`/`seq_len(nrow())` (never `1:length()`), `inherits()`, and `anyNA()`.\n\
             When asked to generate or modify code, call `editor_update_source` (which auto-aligns and auto-lints, preserving existing `# %%` cells or adding a new `# %%` cell) and then call `worker_run_cell` so the user gets live R output.\n\
             Always inspect diagnostics or schemas when debugging, preserve comments, and use packager tools for CRAN builds.\n\n\
             {workspace_ctx}"
        );

        let hitl_opt = self.hitl.build_intervention(&actor_label);
        macro_rules! finish_agent {
            ($b:expr) => {{
                let b = $b;
                if let Some(h) = hitl_opt {
                    b.intervention(h).build()?
                } else {
                    b.build()?
                }
            }};
        }

        let agent = match profile.kind {
            ProviderKind::DeterministicOffline => {
                let model = build_offline_mock_model(prompt, modality, component, &profile.model);
                finish_agent!(
                    Agent::builder()
                        .name("xr-code-studio")
                        .system_prompt(system_prompt.clone())
                        .model(model)
                        .tools(self.tools.tool_sources())
                        .session_manager(session_manager)
                        .printer(false)
                )
            }
            ProviderKind::AuthenticatedCli => {
                let cli_engine = CliEngine::parse(profile.endpoint.as_deref());
                let model = CliAgentModel::new(cli_engine, &profile.model);
                finish_agent!(
                    Agent::builder()
                        .name("xr-code-studio")
                        .system_prompt(system_prompt.clone())
                        .model(model)
                        .tools(self.tools.tool_sources())
                        .session_manager(session_manager)
                        .printer(false)
                )
            }
            ProviderKind::LocalOpenAiCompatible => {
                let endpoint = profile
                    .endpoint
                    .as_deref()
                    .unwrap_or("http://127.0.0.1:11434/v1");
                let api_key = profile
                    .api_key_env
                    .as_deref()
                    .and_then(|k| std::env::var(k).ok())
                    .unwrap_or_else(|| "local-no-key".to_string());
                let client_cfg = OpenAIClientConfig::builder().base_url(endpoint).build();
                let model = OpenAIModel::builder()
                    .api(OpenAIApi::Chat)
                    .model_id(&profile.model)
                    .api_key(api_key)
                    .client_config(client_cfg)
                    .build()?;
                finish_agent!(
                    Agent::builder()
                        .name("xr-code-studio")
                        .system_prompt(system_prompt)
                        .model(model)
                        .tools(self.tools.tool_sources())
                        .session_manager(session_manager)
                        .printer(false)
                )
            }
            ProviderKind::PaidCloudUs => {
                let env_name = profile.api_key_env.as_deref().unwrap_or("OPENAI_API_KEY");
                let Ok(api_key) = std::env::var(env_name) else {
                    bail!(
                        "missing API key environment variable '{env_name}' for paid provider '{}'",
                        profile.label
                    );
                };
                let lower_model = profile.model.to_ascii_lowercase();
                let lower_ep = profile
                    .endpoint
                    .as_deref()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if lower_model.contains("claude") || lower_ep.contains("anthropic") {
                    let model = AnthropicModel::builder()
                        .model_id(&profile.model)
                        .max_tokens(4096)
                        .api_key(api_key)
                        .build()?;
                    finish_agent!(
                        Agent::builder()
                            .name("xr-code-studio")
                            .system_prompt(system_prompt)
                            .model(model)
                            .tools(self.tools.tool_sources())
                            .session_manager(session_manager)
                            .printer(false)
                    )
                } else {
                    let client_cfg = match &profile.endpoint {
                        Some(ep) => OpenAIClientConfig::builder().base_url(ep).build(),
                        None => OpenAIClientConfig::default(),
                    };
                    let model = OpenAIModel::builder()
                        .api(OpenAIApi::Chat)
                        .model_id(&profile.model)
                        .api_key(api_key)
                        .client_config(client_cfg)
                        .build()?;
                    finish_agent!(
                        Agent::builder()
                            .name("xr-code-studio")
                            .system_prompt(system_prompt)
                            .model(model)
                            .tools(self.tools.tool_sources())
                            .session_manager(session_manager)
                            .printer(false)
                    )
                }
            }
        };

        agent.add_hook(|event: &mut BeforeToolCallEvent| {
            let name = event.tool_use().name.as_str();
            if !ALLOWED_TOOLS.contains(&name) {
                event.set_cancel(format!(
                    "tool '{name}' is outside xr-code-studio capability policy"
                ));
            }
        });

        let ledger_for_tool = self.ledger.clone();
        let engine_for_tool = Arc::clone(&self.engine);
        let session_for_tool = self.session_id.clone();
        let actor_for_tool = actor_label.clone();
        let audit_for_tool = Arc::clone(&turn_audit);

        agent.add_hook(move |event: &mut AfterToolCallEvent| {
            let tool_name = event.tool_use().name.clone();
            let tool_input = event.tool_use().input.clone();
            let ok = event.error().is_none();
            let summary = event
                .result()
                .content
                .iter()
                .filter_map(|b| match b {
                    ToolResultContent::Text(t) => Some(t.text.clone()),
                    ToolResultContent::Json(j) => Some(j.json.to_string()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(" ");
            match engine_for_tool.lock() {
                Ok(mut guard) => {
                    let mutated_files_sha256 = collect_mutated_files_sha256(
                        &guard.project_root,
                        &tool_name,
                        &tool_input,
                        ok,
                    );
                    let draft = AuditDraft {
                        session_id: session_for_tool.clone(),
                        actor: actor_for_tool.clone(),
                        event_kind: "tool_call".to_string(),
                        component: tool_component_name(&tool_name).to_string(),
                        tool_name,
                        tool_input,
                        ok,
                        result_summary: summary,
                        mutated_files_sha256,
                    };
                    match ledger_for_tool.append(draft, &guard) {
                        Ok(entry) => {
                            if entry.tool_name == "provenance_export"
                                && entry.ok
                                && let Ok(chain) = ledger_for_tool.verify_chain()
                                && chain.valid
                                && let Err(e) = guard.export_provenance(&chain.head_sha256)
                            {
                                audit_for_tool
                                    .record_error(format!("provenance export failed: {e}"));
                            }
                            if let Ok(mut list) = audit_for_tool.entries.lock() {
                                list.push(entry);
                            }
                        }
                        Err(e) => {
                            audit_for_tool
                                .record_error(format!("ledger.append failed in tool hook: {e}"));
                        }
                    }
                }
                Err(_) => {
                    audit_for_tool.record_error("engine mutex poisoned in tool hook".to_string());
                }
            }
        });

        let ledger_for_inv = self.ledger.clone();
        let engine_for_inv = Arc::clone(&self.engine);
        let session_for_inv = self.session_id.clone();
        let actor_for_inv = actor_label;
        let audit_for_inv = turn_audit;

        agent.add_hook(move |event: &mut AfterInvocationEvent<'_>| {
            let msg_count = event.agent().messages().len();
            let draft = AuditDraft {
                session_id: session_for_inv.clone(),
                actor: actor_for_inv.clone(),
                event_kind: "agent_turn_complete".to_string(),
                component: "harness.agent".to_string(),
                tool_name: "session_checkpoint".to_string(),
                tool_input: json!({ "messages": msg_count }),
                ok: true,
                result_summary: format!("Turn completed ({msg_count} messages in session)"),
                mutated_files_sha256: std::collections::BTreeMap::new(),
            };
            match engine_for_inv.lock() {
                Ok(guard) => {
                    if let Err(e) = ledger_for_inv.append(draft, &guard) {
                        audit_for_inv
                            .record_error(format!("ledger.append failed in invocation hook: {e}"));
                    }
                }
                Err(_) => {
                    audit_for_inv
                        .record_error("engine mutex poisoned in invocation hook".to_string());
                }
            }
        });

        Ok(agent)
    }

    /// Invokes the co-scientist `strands::Agent` loop (offline deterministic or live LLM)
    /// and seals all tool calls in the SHA-256 audit ledger.
    pub async fn invoke_coscientist(
        &self,
        prompt: &str,
        modality: IntentModality,
        component: Option<ComponentId>,
    ) -> anyhow::Result<HarnessTurnReceipt> {
        let profile = self.active_profile(component);
        let actor_label = format!("{}:{}:{}", self.actor_prefix, profile.id, profile.model);
        let turn_audit = TurnAuditState::new();

        let mut agent = self.build_agent_with_hooks(
            &profile,
            prompt,
            modality,
            component,
            actor_label.clone(),
            Arc::clone(&turn_audit),
        )?;

        let result = agent.invoke(prompt).await?;
        let reply = result.to_string();
        agent.shutdown().await?;
        if let Some(err) = turn_audit.error.lock().ok().and_then(|mut g| g.take()) {
            anyhow::bail!("audit ledger error: {err}");
        }

        let executed_entries = turn_audit
            .entries
            .lock()
            .map(|v| v.clone())
            .unwrap_or_default();
        let verification = self.ledger.verify_chain()?;

        Ok(HarnessTurnReceipt {
            session_id: self.session_id.clone(),
            actor: actor_label,
            provider: profile,
            reply,
            executed_entries,
            verification,
        })
    }

    /// Executes a single human UI/CLI action through the exact same `strands::Agent`
    /// tool executor and seals it in the SHA-256 audit ledger.
    pub async fn invoke_human_tool(
        &self,
        tool_name: &str,
        input: serde_json::Value,
        actor_surface: &str,
    ) -> anyhow::Result<AuditLedgerEntry> {
        anyhow::ensure!(
            ALLOWED_TOOLS.contains(&tool_name),
            "tool '{tool_name}' is outside xr-code-studio capability policy"
        );
        let offline = AiProviderProfile::default();
        let actor_label = format!("human:{actor_surface}");
        let turn_audit = TurnAuditState::new();

        let mut agent = self.build_agent_with_hooks(
            &offline,
            "",
            IntentModality::UiAction,
            None,
            actor_label.clone(),
            Arc::clone(&turn_audit),
        )?;

        let res = agent.tool(tool_name).invoke(input.clone()).await?;
        agent.shutdown().await?;
        if let Some(err) = turn_audit.error.lock().ok().and_then(|mut g| g.take()) {
            anyhow::bail!("audit ledger error: {err}");
        }

        if let Some(e) = turn_audit
            .entries
            .lock()
            .ok()
            .and_then(|v| v.last().cloned())
        {
            return Ok(e);
        }

        // Direct `agent.tool(...).invoke(...)` bypasses `Agent::invoke` hooks, so seal
        // the human tool execution directly in the SHA-256 ledger.
        let ok = res.error.is_none();
        let summary = res
            .content
            .iter()
            .filter_map(|b| match b {
                ToolResultContent::Text(t) => Some(t.text.clone()),
                ToolResultContent::Json(j) => Some(j.json.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        let mut guard = self.engine.lock().expect("engine mutex");
        let mutated_files_sha256 =
            collect_mutated_files_sha256(&guard.project_root, tool_name, &input, ok);
        let draft = AuditDraft {
            session_id: self.session_id.clone(),
            actor: actor_label,
            event_kind: "tool_call".to_string(),
            component: tool_component_name(tool_name).to_string(),
            tool_name: tool_name.to_string(),
            tool_input: input,
            ok,
            result_summary: summary,
            mutated_files_sha256,
        };
        let entry = self.ledger.append(draft, &guard)?;
        if entry.tool_name == "provenance_export" && entry.ok {
            let chain = self.ledger.verify_chain()?;
            anyhow::ensure!(
                chain.valid,
                "refusing provenance export on tampered audit ledger"
            );
            guard.export_provenance(&chain.head_sha256)?;
        }
        Ok(entry)
    }

    pub async fn export_provenance_sealed(
        &self,
        actor_surface: &str,
    ) -> anyhow::Result<xrcs_core::provenance::ProvenanceManifestV1> {
        let pre_chain = self.ledger.verify_chain()?;
        anyhow::ensure!(
            pre_chain.valid,
            "refusing provenance export on tampered audit ledger"
        );
        let entry = self
            .invoke_human_tool("provenance_export", json!({}), actor_surface)
            .await?;
        anyhow::ensure!(entry.ok, "{}", entry.result_summary);
        let path = {
            let guard = self.engine.lock().expect("engine mutex");
            guard.project_root.join(".xr-provenance.json")
        };
        let raw = std::fs::read_to_string(&path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    pub fn verify_provenance_sealed(
        &self,
    ) -> anyhow::Result<xrcs_core::provenance::ProvenanceVerification> {
        let chain = self.ledger.verify_chain()?;
        let guard = self.engine.lock().expect("engine mutex");
        let mut rep = guard.verify_provenance(Some(&chain.head_sha256))?;
        if !chain.valid {
            rep.valid = false;
            rep.audit_head_matches = false;
        }
        Ok(rep)
    }

    pub fn list_sessions(&self) -> anyhow::Result<Vec<String>> {
        if !self.storage_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut sessions = Vec::new();
        for entry in std::fs::read_dir(&self.storage_dir)? {
            let entry = entry?;
            if let Some(name) = entry.file_name().to_str() {
                sessions.push(name.to_string());
            }
        }
        sessions.sort();
        Ok(sessions)
    }
}

fn build_offline_mock_model(
    prompt: &str,
    modality: IntentModality,
    component: Option<ComponentId>,
    model_name: &str,
) -> MockModel {
    let plan = plan_intent(
        &IntentRequest {
            modality,
            utterance: prompt.to_string(),
            target_component: component,
            execute: true,
        },
        model_name,
    );

    let mut tool_blocks = Vec::new();
    let mut step_labels = Vec::new();
    for step in &plan.steps {
        if step.action == "refactor_multifile" {
            let utils_src = "clean_mpg <- function(x = 1) {\n  x * 2\n}\n";
            let analysis_src = concat!(
                "summarize_mpg <- function(min_mpg = 18) {\n",
                "  df <- base::subset(datasets::mtcars, datasets::mtcars$mpg > min_mpg)\n",
                "  fit <- stats::lm(mpg ~ wt, data = df)\n",
                "  data.frame(n = nrow(df), prom_mpg = mean(clean_mpg(df$mpg), na.rm = TRUE), slope = unname(fit$coefficients[2L]))\n",
                "}\n",
            );
            let ns_src = "export(clean_mpg)\nexport(summarize_mpg)\nimportFrom(stats, lm)\n";
            let ops = [
                (
                    "editor_write_file",
                    json!({ "rel_path": "R/utils.xr", "source": utils_src }),
                ),
                (
                    "editor_write_file",
                    json!({ "rel_path": "R/analysis.xr", "source": analysis_src }),
                ),
                (
                    "editor_write_file",
                    json!({ "rel_path": "NAMESPACE", "source": ns_src }),
                ),
                ("package_check_all", json!({})),
            ];
            for (i, (tname, targs)) in ops.into_iter().enumerate() {
                step_labels.push(tname.to_string());
                tool_blocks.push(ContentBlock::ToolUse(ToolUseBlock::new(
                    tname,
                    format!("step_{}_{i}", step.step),
                    targs,
                )));
            }
            continue;
        }
        let (tool_name, args) = map_action_to_tool(&step.action, &step.args);
        step_labels.push(tool_name.to_string());
        tool_blocks.push(ContentBlock::ToolUse(ToolUseBlock::new(
            tool_name,
            format!("step_{}", step.step),
            args,
        )));
    }

    let summary = format!(
        "Executed {} co-scientist tool(s) via strands-rs harness: {}",
        step_labels.len(),
        step_labels.join(", ")
    );

    MockModel::from_turns([MockTurn::content(tool_blocks), MockTurn::text(summary)])
}

fn map_action_to_tool(action: &str, args: &serde_json::Value) -> (&'static str, serde_json::Value) {
    match action {
        "apply_safe_fixes" => ("editor_apply_safe_fixes", json!({})),
        "format_buffer" => ("editor_format", json!({})),
        "check_diagnostics" => ("editor_inspect", json!({})),
        "verify_lockfile" => ("packager_verify_lock", json!({})),
        "inspect_schemas" => ("data_inspect_schemas", json!({})),
        "build_cran" => (
            "packager_build_cran",
            json!({
                "tarball": args.get("tarball").and_then(|v| v.as_bool()).unwrap_or(false)
            }),
        ),
        "check_as_cran" => ("packager_check_as_cran", json!({})),
        _ => ("editor_inspect", json!({})),
    }
}

fn collect_mutated_files_sha256(
    project_root: &std::path::Path,
    tool_name: &str,
    tool_input: &serde_json::Value,
    ok: bool,
) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    if !ok || tool_name != "editor_write_file" {
        return map;
    }
    if let Some(rel_path) = tool_input.get("rel_path").and_then(|v| v.as_str()) {
        let target = project_root.join(rel_path);
        if let Ok(bytes) = std::fs::read(&target) {
            let digest = hex::encode(Sha256::digest(&bytes));
            map.insert(rel_path.to_string(), digest);
        }
    }
    map
}
