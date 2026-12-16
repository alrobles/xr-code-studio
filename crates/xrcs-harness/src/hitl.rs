//! Native `strands-rs` `HumanInTheLoop` intervention broker & audit sealing (`M5`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::json;
use strands::vended_interventions::hitl::{
    HumanInTheLoop, HumanInTheLoopAsk, HumanInTheLoopConfig,
};
use tokio::sync::oneshot;
use xrcs_core::StudioEngine;

use crate::ledger::{AuditDraft, ScientificAuditLedger};

pub const READ_ONLY_TOOLS: &[&str] = &[
    "editor_inspect",
    "editor_read_file",
    "data_inspect_schemas",
    "env_inspect_bindings",
    "packager_verify_lock",
    "worker_inspect_live_env",
    "dataframe_view_page",
    "package_check_all",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitlMode {
    Disabled,
    AutoApproveAudited,
    AutoDenyAudited,
    Stdio,
    WebApprovalQueue,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingHitlPrompt {
    pub id: String,
    pub prompt: String,
    pub created_at_ms: u128,
}

struct PendingEntry {
    info: PendingHitlPrompt,
    tx: oneshot::Sender<bool>,
}

#[derive(Clone)]
pub struct HitlApprovalBroker {
    mode: Arc<Mutex<HitlMode>>,
    pending: Arc<Mutex<BTreeMap<String, PendingEntry>>>,
    next_id: Arc<AtomicU64>,
    ledger: ScientificAuditLedger,
    engine: Arc<Mutex<StudioEngine>>,
    session_id: String,
}

impl HitlApprovalBroker {
    #[must_use]
    pub fn new(
        ledger: ScientificAuditLedger,
        engine: Arc<Mutex<StudioEngine>>,
        session_id: impl Into<String>,
    ) -> Self {
        Self {
            mode: Arc::new(Mutex::new(HitlMode::WebApprovalQueue)),
            pending: Arc::new(Mutex::new(BTreeMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
            ledger,
            engine,
            session_id: session_id.into(),
        }
    }

    #[must_use]
    pub fn mode(&self) -> HitlMode {
        *self.mode.lock().expect("hitl mode mutex")
    }

    pub fn set_mode(&self, new_mode: HitlMode) {
        *self.mode.lock().expect("hitl mode mutex") = new_mode;
    }

    #[must_use]
    pub fn pending_prompts(&self) -> Vec<PendingHitlPrompt> {
        self.pending
            .lock()
            .expect("hitl pending mutex")
            .values()
            .map(|e| e.info.clone())
            .collect()
    }

    pub fn decide(&self, id: &str, approved: bool) -> bool {
        let entry = self.pending.lock().expect("hitl pending mutex").remove(id);
        if let Some(e) = entry {
            let _ = e.tx.send(approved);
            true
        } else {
            false
        }
    }

    fn seal_decision(&self, actor: &str, prompt: &str, approved: bool) -> anyhow::Result<()> {
        let draft = AuditDraft {
            session_id: self.session_id.clone(),
            actor: actor.to_string(),
            event_kind: "hitl_decision".to_string(),
            component: "harness.hitl".to_string(),
            tool_name: "human_in_the_loop".to_string(),
            tool_input: json!({ "prompt": prompt }),
            ok: approved,
            result_summary: if approved {
                "HumanInTheLoop approved mutating tool call".to_string()
            } else {
                "HumanInTheLoop denied mutating tool call".to_string()
            },
            mutated_files_sha256: BTreeMap::new(),
        };
        let guard = self
            .engine
            .lock()
            .map_err(|_| anyhow::anyhow!("HITL fail-closed: engine mutex poisoned"))?;
        self.ledger.append(draft, &guard)?;
        Ok(())
    }

    /// Synchronous fail-closed HITL gate for blocking sandbox worker calls.
    pub fn authorize_sync_fail_closed(&self, actor: &str, prompt: &str) -> anyhow::Result<()> {
        match self.mode() {
            HitlMode::Disabled => Ok(()),
            HitlMode::AutoApproveAudited => {
                self.seal_decision(actor, prompt, true)?;
                Ok(())
            }
            mode @ (HitlMode::AutoDenyAudited | HitlMode::WebApprovalQueue | HitlMode::Stdio) => {
                self.seal_decision(actor, prompt, false)?;
                anyhow::bail!(
                    "HITL fail-closed: synchronous sandbox execution blocked under {:?} mode",
                    mode
                );
            }
        }
    }

    /// Asynchronous fail-closed HITL gate supporting `WebApprovalQueue` and `Stdio`.
    pub async fn authorize_async_fail_closed(
        &self,
        actor: &str,
        prompt: &str,
    ) -> anyhow::Result<()> {
        match self.mode() {
            HitlMode::Disabled => Ok(()),
            HitlMode::AutoApproveAudited => {
                self.seal_decision(actor, prompt, true)?;
                Ok(())
            }
            HitlMode::AutoDenyAudited => {
                self.seal_decision(actor, prompt, false)?;
                anyhow::bail!("HITL fail-closed: denied by AutoDenyAudited")
            }
            HitlMode::Stdio => {
                let prompt_c = prompt.to_string();
                let approved = tokio::task::spawn_blocking(move || {
                    use std::io::Write;
                    eprint!("[HITL] {prompt_c} [y/N]: ");
                    let _ = std::io::stderr().flush();
                    let mut line = String::new();
                    std::io::stdin().read_line(&mut line).is_ok()
                        && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
                })
                .await
                .unwrap_or(false);
                self.seal_decision(actor, prompt, approved)?;
                anyhow::ensure!(approved, "HITL fail-closed: denied via Stdio");
                Ok(())
            }
            HitlMode::WebApprovalQueue => {
                let id = format!("hitl-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
                let (tx, rx) = oneshot::channel::<bool>();
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis())
                    .unwrap_or(0);
                {
                    let mut map = self.pending.lock().expect("hitl pending mutex");
                    if map.len() >= 64 {
                        self.seal_decision(actor, prompt, false)?;
                        anyhow::bail!("HITL fail-closed: approval queue full");
                    }
                    map.insert(
                        id.clone(),
                        PendingEntry {
                            info: PendingHitlPrompt {
                                id: id.clone(),
                                prompt: prompt.to_string(),
                                created_at_ms: ts,
                            },
                            tx,
                        },
                    );
                }
                let approved = tokio::time::timeout(std::time::Duration::from_secs(120), rx)
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .unwrap_or(false);
                self.pending.lock().expect("hitl pending mutex").remove(&id);
                self.seal_decision(actor, prompt, approved)?;
                anyhow::ensure!(
                    approved,
                    "HITL fail-closed: denied or timed out in WebApprovalQueue"
                );
                Ok(())
            }
        }
    }

    #[must_use]
    pub fn build_intervention(&self, actor: &str) -> Option<HumanInTheLoop> {
        let mode = self.mode();
        if mode == HitlMode::Disabled {
            return None;
        }
        let allowed_tools: Vec<String> = READ_ONLY_TOOLS.iter().map(|s| (*s).to_string()).collect();
        let ask = match mode {
            HitlMode::Disabled => return None,
            HitlMode::Stdio => {
                let broker = self.clone();
                let actor_s = actor.to_string();
                HumanInTheLoopAsk::callback(move |prompt: String| {
                    let b = broker.clone();
                    let a = actor_s.clone();
                    async move {
                        let prompt_c = prompt.clone();
                        let approved = tokio::task::spawn_blocking(move || {
                            use std::io::Write;
                            eprint!("[HITL] {prompt_c} [y/N]: ");
                            let _ = std::io::stderr().flush();
                            let mut line = String::new();
                            std::io::stdin().read_line(&mut line).is_ok()
                                && matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
                        })
                        .await
                        .unwrap_or(false);
                        let sealed_ok = b.seal_decision(&a, &prompt, approved).is_ok();
                        Ok(Some(json!(if approved && sealed_ok {
                            "yes"
                        } else {
                            "no"
                        })))
                    }
                })
            }
            HitlMode::AutoApproveAudited => {
                let broker = self.clone();
                let actor_s = actor.to_string();
                HumanInTheLoopAsk::callback(move |prompt: String| {
                    let b = broker.clone();
                    let a = actor_s.clone();
                    async move {
                        let sealed_ok = b.seal_decision(&a, &prompt, true).is_ok();
                        Ok(Some(json!(if sealed_ok { "yes" } else { "no" })))
                    }
                })
            }
            HitlMode::AutoDenyAudited => {
                let broker = self.clone();
                let actor_s = actor.to_string();
                HumanInTheLoopAsk::callback(move |prompt: String| {
                    let b = broker.clone();
                    let a = actor_s.clone();
                    async move {
                        let _ = b.seal_decision(&a, &prompt, false);
                        Ok(Some(json!("no")))
                    }
                })
            }
            HitlMode::WebApprovalQueue => {
                let broker = self.clone();
                let actor_s = actor.to_string();
                HumanInTheLoopAsk::callback(move |prompt: String| {
                    let b = broker.clone();
                    let a = actor_s.clone();
                    async move {
                        let id = format!("hitl-{}", b.next_id.fetch_add(1, Ordering::Relaxed));
                        let (tx, rx) = oneshot::channel::<bool>();
                        let ts = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_millis())
                            .unwrap_or(0);
                        {
                            let mut map = b.pending.lock().expect("hitl pending mutex");
                            if map.len() >= 64 {
                                let _ = b.seal_decision(&a, &prompt, false);
                                return Ok(Some(json!("no")));
                            }
                            map.insert(
                                id.clone(),
                                PendingEntry {
                                    info: PendingHitlPrompt {
                                        id: id.clone(),
                                        prompt: prompt.clone(),
                                        created_at_ms: ts,
                                    },
                                    tx,
                                },
                            );
                        }
                        let approved =
                            tokio::time::timeout(std::time::Duration::from_secs(120), rx)
                                .await
                                .ok()
                                .and_then(Result::ok)
                                .unwrap_or(false);
                        b.pending.lock().expect("hitl pending mutex").remove(&id);
                        let sealed_ok = b.seal_decision(&a, &prompt, approved).is_ok();
                        Ok(Some(json!(if approved && sealed_ok {
                            "yes"
                        } else {
                            "no"
                        })))
                    }
                })
            }
        };

        Some(HumanInTheLoop::new(HumanInTheLoopConfig {
            allowed_tools,
            ask: Some(ask),
            ..HumanInTheLoopConfig::default()
        }))
    }
}
