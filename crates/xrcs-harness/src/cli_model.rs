//! `strands::models::Model` adapter backed by authenticated local US AI CLIs
//! (`agy`, `devin`, `muse`) so `xr-code-studio` executes real LLM co-scientist
//! turns out-of-the-box without requiring raw API key env vars.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::RwLock;

use futures::StreamExt;
use serde::Deserialize;
use serde_json::Value;
use strands::error::Error;
use strands::models::streaming::{
    ModelContentBlockDeltaEvent, ModelContentBlockStartEvent, ModelContentBlockStopEvent,
    ModelMessageStartEvent, ModelMessageStopEvent, ModelMetadataEvent, ModelStreamEvent, TextDelta,
    ToolUseInputDelta, ToolUseStart, Usage,
};
use strands::models::{BaseModelConfig, BoxStream, Model, ModelRequest};
use strands::types::{ContentBlock, Role, StopReason, SystemContentBlock, SystemPrompt, ToolSpec};
use xrcs_core::config::find_executable;

const SAFE_CLI_ENV_VARS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "LANG",
    "LC_ALL",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
    "SSH_CONNECTION",
    "SystemRoot",
    "SYSTEMROOT",
    "WINDIR",
    "USERPROFILE",
    "LOCALAPPDATA",
    "APPDATA",
    "TEMP",
    "TMP",
    "PATHEXT",
    "COMSPEC",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CliEngine {
    Agy,
    Devin,
    Muse,
}

impl CliEngine {
    #[must_use]
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.unwrap_or("agy").trim().to_ascii_lowercase().as_str() {
            "devin" => Self::Devin,
            "muse" => Self::Muse,
            _ => Self::Agy,
        }
    }

    #[must_use]
    pub const fn bin_name(self) -> &'static str {
        match self {
            Self::Agy => "agy",
            Self::Devin => "devin",
            Self::Muse => "muse",
        }
    }
}

#[derive(Debug)]
pub struct CliAgentModel {
    engine: CliEngine,
    config: RwLock<BaseModelConfig>,
}

impl CliAgentModel {
    #[must_use]
    pub fn new(engine: CliEngine, model_id: impl Into<String>) -> Self {
        let cfg = BaseModelConfig::builder().model_id(model_id.into()).build();
        Self {
            engine,
            config: RwLock::new(cfg),
        }
    }
}

#[derive(Debug, Deserialize)]
struct CliTurnEnvelope {
    #[serde(default)]
    reply: String,
    #[serde(default)]
    tool_calls: Vec<CliToolCall>,
}

#[derive(Debug, Deserialize)]
struct CliToolCall {
    name: String,
    #[serde(default = "empty_json_object")]
    input: Value,
}

fn empty_json_object() -> Value {
    Value::Object(serde_json::Map::new())
}

#[derive(Debug, Deserialize)]
struct AgyJsonOutput {
    #[serde(default)]
    response: String,
    #[serde(default)]
    structured_output: Option<Value>,
    #[serde(default)]
    usage: Option<AgyUsage>,
}

#[derive(Debug, Deserialize)]
struct AgyUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    total_tokens: u64,
}

impl Model for CliAgentModel {
    fn stream(
        &self,
        request: ModelRequest,
    ) -> BoxStream<'static, strands::Result<ModelStreamEvent>> {
        let engine = self.engine;
        let model_id = self
            .get_config()
            .model_id
            .unwrap_or_else(|| "gemini-4-neon-medium".to_string());

        let fut = async move {
            let prompt = build_bridge_prompt(&request);
            let allowed_names: Vec<String> =
                request.tool_specs.iter().map(|t| t.name.clone()).collect();
            let res = tokio::task::spawn_blocking(move || {
                invoke_cli_turn(engine, &model_id, &prompt, &allowed_names)
            })
            .await;

            match res {
                Ok(Ok((turn, usage))) => build_stream_events(turn, usage),
                Ok(Err(e)) => vec![Err(Error::other(e))],
                Err(e) => vec![Err(Error::other(format!("CLI model task join error: {e}")))],
            }
        };

        Box::pin(futures::stream::once(fut).flat_map(futures::stream::iter))
    }

    fn get_config(&self) -> BaseModelConfig {
        self.config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn update_config(&self, config: BaseModelConfig) -> strands::Result<()> {
        self.config
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .merge(config);
        Ok(())
    }
}

fn build_bridge_prompt(request: &ModelRequest) -> String {
    let mut out = String::new();
    out.push_str(
        "IMPORTANT: Respond ONLY with a single raw JSON object (no markdown fences, no commentary outside JSON, and do NOT invoke any external CLI tools yourself).\n",
    );
    out.push_str(
        "Required JSON schema: {\"reply\": \"<short natural-language answer>\", \"tool_calls\": [{\"name\": \"<tool_name>\", \"input\": {<args>}}]}\n\n",
    );

    if let Some(sys) = &request.system_prompt {
        out.push_str("## System Context\n");
        match sys {
            SystemPrompt::Text(t) => {
                out.push_str(t);
                out.push('\n');
            }
            SystemPrompt::Blocks(blocks) => {
                for block in blocks {
                    if let SystemContentBlock::Text(tb) = block {
                        out.push_str(&tb.text);
                        out.push('\n');
                    }
                }
            }
            _ => {}
        }
        out.push('\n');
    }

    if !request.tool_specs.is_empty() {
        out.push_str("## Available Studio Tools\n");
        for ToolSpec {
            name,
            description,
            input_schema,
            ..
        } in &request.tool_specs
        {
            let schema_str = input_schema
                .as_ref()
                .and_then(|v| serde_json::to_string(v).ok())
                .unwrap_or_else(|| "{}".to_string());
            out.push_str(&format!("- {name}: {description} | schema: {schema_str}\n"));
        }
        out.push('\n');
    }

    out.push_str("## Conversation History\n");
    for msg in &request.messages {
        let role = match msg.role {
            Role::User => "USER",
            Role::Assistant => "ASSISTANT",
            _ => "OTHER",
        };
        out.push_str(&format!("[{role}]\n"));
        for block in &msg.content {
            match block {
                ContentBlock::Text(t) => {
                    out.push_str(&t.text);
                    out.push('\n');
                }
                ContentBlock::ToolUse(tu) => {
                    out.push_str(&format!(
                        "ToolCall {}({}): {}\n",
                        tu.name, tu.tool_use_id, tu.input
                    ));
                }
                ContentBlock::ToolResult(tr) => {
                    out.push_str(&format!(
                        "ToolResult ({}, {:?}): {:?}\n",
                        tr.tool_use_id, tr.status, tr.content
                    ));
                }
                _ => {}
            }
        }
    }
    out
}

fn invoke_cli_turn(
    engine: CliEngine,
    model_id: &str,
    prompt: &str,
    allowed_tools: &[String],
) -> Result<(CliTurnEnvelope, Option<Usage>), String> {
    let bin_path = resolve_cli_bin(engine)?;
    let ws_dir = tempfile::Builder::new()
        .prefix("xrcs-cli-bridge-")
        .tempdir()
        .map_err(|e| format!("failed to create cli bridge tempdir: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(ws_dir.path(), fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("failed to chmod 0700 cli bridge tempdir: {e}"))?;
    }

    let mut cmd = Command::new(&bin_path);
    cmd.current_dir(ws_dir.path());
    cmd.env_clear();
    for key in SAFE_CLI_ENV_VARS {
        if let Some(val) = env::var_os(key) {
            cmd.env(key, val);
        }
    }

    match engine {
        CliEngine::Agy => {
            cmd.args([
                "--disable-slash-commands",
                "--model",
                model_id,
                "--output-format",
                "json",
                "-p",
                prompt,
            ]);
        }
        CliEngine::Devin => {
            cmd.args([
                "--permission-mode",
                "normal",
                "--verbosity",
                "0",
                "--model",
                model_id,
                "-p",
                prompt,
            ]);
        }
        CliEngine::Muse => {
            cmd.args([
                "exec",
                "--disable-write",
                "--disable-shell",
                "--disable-web-tools",
                "--no-session-log",
            ]);
            if model_id != "default" && !model_id.trim().is_empty() {
                cmd.args(["--model", model_id]);
            }
            cmd.arg(prompt);
        }
    }

    let output = cmd.output().map_err(|e| {
        format!(
            "failed to execute {} ({}): {e}",
            engine.bin_name(),
            bin_path.display()
        )
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(format!(
            "{} exited with {}: {}{}",
            engine.bin_name(),
            output.status,
            stderr.trim(),
            if stdout.trim().is_empty() {
                ""
            } else {
                stdout.trim()
            }
        ));
    }

    let stdout_str = String::from_utf8_lossy(&output.stdout).to_string();
    let (raw_text, usage) = match engine {
        CliEngine::Agy => parse_agy_envelope(&stdout_str)?,
        CliEngine::Devin | CliEngine::Muse => (stdout_str, None),
    };

    let mut turn = extract_turn_json(&raw_text)?;
    turn.tool_calls
        .retain(|tc| allowed_tools.iter().any(|allowed| allowed == &tc.name));
    Ok((turn, usage))
}

fn resolve_cli_bin(engine: CliEngine) -> Result<PathBuf, String> {
    if let Some(override_bin) = env::var_os("XRCS_CLI_BIN_OVERRIDE") {
        let path = PathBuf::from(override_bin);
        if path.is_file() {
            return Ok(path);
        }
    }
    find_executable(engine.bin_name()).ok_or_else(|| {
        format!(
            "CLI '{}' not found on PATH or $HOME/.local/bin",
            engine.bin_name()
        )
    })
}

fn parse_agy_envelope(raw: &str) -> Result<(String, Option<Usage>), String> {
    let parsed: AgyJsonOutput = serde_json::from_str(raw.trim())
        .map_err(|e| format!("failed to parse agy JSON output: {e} (raw: {raw})"))?;
    let usage = parsed
        .usage
        .map(|u| Usage::new(u.input_tokens, u.output_tokens, u.total_tokens));
    if let Some(so) = parsed.structured_output {
        return Ok((so.to_string(), usage));
    }
    Ok((parsed.response, usage))
}

fn extract_turn_json(raw: &str) -> Result<CliTurnEnvelope, String> {
    let trimmed = raw.trim();
    if let Ok(env) = serde_json::from_str::<CliTurnEnvelope>(trimmed) {
        return Ok(env);
    }
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}'))
        && start < end
        && let Ok(env) = serde_json::from_str::<CliTurnEnvelope>(&trimmed[start..=end])
    {
        return Ok(env);
    }
    Ok(CliTurnEnvelope {
        reply: trimmed.to_string(),
        tool_calls: Vec::new(),
    })
}

fn build_stream_events(
    turn: CliTurnEnvelope,
    usage: Option<Usage>,
) -> Vec<strands::Result<ModelStreamEvent>> {
    let has_tools = !turn.tool_calls.is_empty();
    let mut events = vec![Ok(ModelMessageStartEvent::new(Role::Assistant).into())];

    if !turn.reply.trim().is_empty() {
        events.push(Ok(ModelContentBlockStartEvent::new().into()));
        events.push(Ok(ModelContentBlockDeltaEvent::new(TextDelta::new(
            turn.reply,
        ))
        .into()));
        events.push(Ok(ModelContentBlockStopEvent::new().into()));
    }

    for (idx, tc) in turn.tool_calls.into_iter().enumerate() {
        let tool_id = format!("cli_tc_{idx}");
        events.push(Ok(ModelContentBlockStartEvent::new()
            .with_start(ToolUseStart::new(tc.name, tool_id))
            .into()));
        events.push(Ok(ModelContentBlockDeltaEvent::new(
            ToolUseInputDelta::new(tc.input.to_string()),
        )
        .into()));
        events.push(Ok(ModelContentBlockStopEvent::new().into()));
    }

    let stop = if has_tools {
        StopReason::ToolUse
    } else {
        StopReason::EndTurn
    };
    events.push(Ok(ModelMessageStopEvent::new(stop).into()));
    if let Some(u) = usage {
        events.push(Ok(ModelMetadataEvent::new().with_usage(u).into()));
    }
    events
}
