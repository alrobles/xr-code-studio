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
            mode: Arc::new(Mutex::new(HitlMode::Disabled)),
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

    fn seal_decision(&self, actor: &str, prompt: &str, approved: bool) {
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
        };
        if let Ok(guard) = self.engine.lock() {
            let _ = self.ledger.append(draft, &guard);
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
                        b.seal_decision(&a, &prompt, approved);
                        Ok(Some(json!(if approved { "yes" } else { "no" })))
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
                        b.seal_decision(&a, &prompt, true);
                        Ok(Some(json!("yes")))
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
                        b.seal_decision(&a, &prompt, false);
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
                                b.seal_decision(&a, &prompt, false);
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
                        b.seal_decision(&a, &prompt, approved);
                        Ok(Some(json!(if approved { "yes" } else { "no" })))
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
