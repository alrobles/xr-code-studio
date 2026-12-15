//! Shared protocol types for `xr-code-studio`: component capability ports,
//! local/paid AI provider bindings with KU policy enforcement, and multimodal
//! (text + voice) intent plans.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Every graphical/terminal component in `xr-code-studio` exposes a typed port
/// that can be inspected and controlled by an attached AI provider or voice command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentId {
    EditorBuffer,
    DataExplorer,
    PlotDeck,
    EnvInspector,
    ReplConsole,
    ProjectPackager,
}

impl ComponentId {
    pub const ALL: [Self; 6] = [
        Self::EditorBuffer,
        Self::DataExplorer,
        Self::PlotDeck,
        Self::EnvInspector,
        Self::ReplConsole,
        Self::ProjectPackager,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EditorBuffer => "editor.buffer",
            Self::DataExplorer => "data.explorer",
            Self::PlotDeck => "plot.deck",
            Self::EnvInspector => "env.inspector",
            Self::ReplConsole => "repl.console",
            Self::ProjectPackager => "pkg.packager",
        }
    }

    #[must_use]
    pub fn parse_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "editor.buffer" | "editor_buffer" | "editor" => Some(Self::EditorBuffer),
            "data.explorer" | "data_explorer" | "data" => Some(Self::DataExplorer),
            "plot.deck" | "plot_deck" | "plot" | "plots" => Some(Self::PlotDeck),
            "env.inspector" | "env_inspector" | "env" => Some(Self::EnvInspector),
            "repl.console" | "repl_console" | "repl" => Some(Self::ReplConsole),
            "pkg.packager" | "pkg_packager" | "packager" | "pkg" | "cran" => {
                Some(Self::ProjectPackager)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    /// Built-in deterministic `xr` static/compiler engine (no network, 0% LLM).
    DeterministicOffline,
    /// Authenticated local US AI CLI (`agy`, `devin`, `muse`) bridged into `strands-rs`.
    AuthenticatedCli,
    /// Local OpenAI-compatible runtime (e.g., Ollama, vLLM, llama.cpp on 127.0.0.1).
    LocalOpenAiCompatible,
    /// Paid US cloud AI provider (e.g., Gemini, GPT-Astra, Claude), key via env var name only.
    PaidCloudUs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProviderProfile {
    pub id: String,
    pub label: String,
    pub kind: ProviderKind,
    pub endpoint: Option<String>,
    pub model: String,
    /// Name of the environment variable holding the API key (never the raw secret).
    pub api_key_env: Option<String>,
}

impl Default for AiProviderProfile {
    fn default() -> Self {
        Self {
            id: "xr-deterministic".to_string(),
            label: "xr Deterministic Engine (Offline)".to_string(),
            kind: ProviderKind::DeterministicOffline,
            endpoint: None,
            model: "xr-static-v1".to_string(),
            api_key_env: None,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PolicyError {
    #[error("KU policy violation (POLICY-no-chinese-ai.md): prohibited model/provider token '{0}'")]
    ProhibitedChineseAi(String),
    #[error("local or paid provider '{0}' requires a non-empty model name")]
    MissingModel(String),
    #[error("local/paid provider '{0}' requires an endpoint URL")]
    MissingEndpoint(String),
    #[error("invalid api_key_env identifier '{0}' (expected POSIX env var name, not raw key)")]
    InvalidApiKeyEnv(String),
}

fn is_valid_env_ident(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=128).contains(&bytes.len())
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'_')
}

const PROHIBITED_AI_TOKENS: &[&str] = &[
    "deepseek",
    "qwen",
    "qwq",
    "glm",
    "zhipu",
    "chatglm",
    "kimi",
    "moonshot",
    "minimax",
    "yi-",
    "yi:",
    "yi/",
    "baichuan",
    "doubao",
    "ernie",
    "wenxin",
    "hermes",
    "dashscope",
    "siliconflow",
    "sensevoice",
    "funasr",
    "paraformer",
    "cosyvoice",
    "firered",
    "iflytek",
    "xinghuo",
    "sparkdesk",
    "hunyuan",
    "stepfun",
    "internlm",
    "volcengine",
    "modelscope",
    "bigmodel",
    "aliyuncs",
];

/// Enforces `POLICY-no-chinese-ai.md` and basic endpoint/model hygiene before binding
/// an AI provider to any UI component.
pub fn validate_provider_policy(profile: &AiProviderProfile) -> Result<(), PolicyError> {
    if profile.model.trim().is_empty() {
        return Err(PolicyError::MissingModel(profile.id.clone()));
    }
    if matches!(profile.kind, ProviderKind::AuthenticatedCli)
        && let Some(ep) = profile.endpoint.as_deref()
    {
        let clean = ep.trim().to_ascii_lowercase();
        if !matches!(clean.as_str(), "agy" | "devin" | "muse") {
            return Err(PolicyError::MissingEndpoint(format!(
                "{} (expected CLI engine 'agy', 'devin', or 'muse', got '{ep}')",
                profile.id
            )));
        }
    }

    if matches!(profile.kind, ProviderKind::LocalOpenAiCompatible)
        && profile
            .endpoint
            .as_deref()
            .is_none_or(|e| e.trim().is_empty())
    {
        return Err(PolicyError::MissingEndpoint(profile.id.clone()));
    }

    if let Some(env_name) = profile.api_key_env.as_deref() {
        let trimmed = env_name.trim();
        if !trimmed.is_empty() && !is_valid_env_ident(trimmed) {
            return Err(PolicyError::InvalidApiKeyEnv(trimmed.to_string()));
        }
    }

    let haystack = format!(
        "{} {} {} {} {}",
        profile.id,
        profile.label,
        profile.model,
        profile.endpoint.as_deref().unwrap_or(""),
        profile.api_key_env.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();

    for token in PROHIBITED_AI_TOKENS {
        if haystack.contains(token) {
            return Err(PolicyError::ProhibitedChineseAi((*token).to_string()));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentActionSpec {
    pub action: String,
    pub description: String,
    pub mutates_workspace: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentSnapshot {
    pub id: ComponentId,
    pub title: String,
    pub ai_binding: AiProviderProfile,
    pub summary: String,
    pub actions: Vec<ComponentActionSpec>,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentModality {
    TextPrompt,
    VoiceTranscript,
    UiAction,
    AgentRpc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentRequest {
    pub modality: IntentModality,
    pub utterance: String,
    pub target_component: Option<ComponentId>,
    pub execute: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedAction {
    pub step: usize,
    pub component: ComponentId,
    pub action: String,
    pub args: serde_json::Value,
    pub rationale: String,
    pub requires_confirmation: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionPlan {
    pub modality: IntentModality,
    pub utterance: String,
    pub provider_used: String,
    pub steps: Vec<PlannedAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepResult {
    pub step: usize,
    pub component: ComponentId,
    pub action: String,
    pub ok: bool,
    pub message: String,
    pub artifact_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionReceipt {
    pub plan: ActionPlan,
    pub executed: bool,
    pub results: Vec<StepResult>,
}
