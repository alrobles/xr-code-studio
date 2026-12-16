//! Multi-agent `git worktree` sandbox pool with a dedicated `xr-worker` per agent (`M5`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use xrcs_core::StudioEngine;
use xrcs_core::plots::ReplEntry;
use xrcs_core::worktree::{
    WorktreeDiffReport, WorktreeInfo, WorktreePromoteReport, create_worktree, diff_worktree,
    list_worktrees, promote_worktree_to_main_workspace, remove_worktree, validate_agent_id,
};
use xrcs_protocol::{ComponentId, IntentModality};

use crate::hitl::HitlApprovalBroker;
use crate::ledger::{AuditDraft, ScientificAuditLedger};
use crate::{HarnessTurnReceipt, StudioHarness};

pub const ISOLATION_KIND: &str = "FileWorktreeIsolation";
pub type FileWorktreeIsolationPool = AgentWorktreePool;

pub struct AgentWorktreePool {
    project_root: PathBuf,
    main_engine: Arc<Mutex<StudioEngine>>,
    shared_ledger: ScientificAuditLedger,
    shared_hitl: HitlApprovalBroker,
    session_id: String,
    sandboxes: Mutex<BTreeMap<String, Arc<StudioHarness>>>,
}

impl AgentWorktreePool {
    #[must_use]
    pub fn new(
        main_engine: Arc<Mutex<StudioEngine>>,
        shared_ledger: ScientificAuditLedger,
        shared_hitl: HitlApprovalBroker,
        session_id: impl Into<String>,
    ) -> Self {
        let project_root = main_engine
            .lock()
            .expect("engine mutex")
            .project_root
            .clone();
        Self {
            project_root,
            main_engine,
            shared_ledger,
            shared_hitl,
            session_id: session_id.into(),
            sandboxes: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn create_sandbox(&self, agent_id: &str) -> anyhow::Result<WorktreeInfo> {
        let info = create_worktree(&self.project_root, agent_id)?;
        let wt_path = PathBuf::from(&info.path);
        let engine = Arc::new(Mutex::new(StudioEngine::open_or_init(&wt_path)?));
        let mut harness = StudioHarness::new_with_shared(
            engine,
            self.shared_ledger.clone(),
            self.shared_hitl.clone(),
            format!("{}-{}", self.session_id, agent_id),
            format!("sandbox:{agent_id}"),
        );
        harness.storage_dir = self
            .project_root
            .join(".xr-harness")
            .join("sessions")
            .join(agent_id);
        self.sandboxes
            .lock()
            .expect("sandboxes mutex")
            .insert(agent_id.to_string(), Arc::new(harness));
        Ok(info)
    }

    pub fn list_sandboxes(&self) -> anyhow::Result<Vec<WorktreeInfo>> {
        list_worktrees(&self.project_root)
    }

    fn get_or_open_sandbox(&self, agent_id: &str) -> anyhow::Result<Arc<StudioHarness>> {
        validate_agent_id(agent_id)?;
        let mut guard = self.sandboxes.lock().expect("sandboxes mutex");
        if let Some(existing) = guard.get(agent_id) {
            return Ok(Arc::clone(existing));
        }
        let wt_path = self
            .project_root
            .join(".xr-harness")
            .join("worktrees")
            .join(agent_id);
        anyhow::ensure!(wt_path.is_dir(), "sandbox '{agent_id}' does not exist");
        let engine = Arc::new(Mutex::new(StudioEngine::open_or_init(&wt_path)?));
        let mut harness = StudioHarness::new_with_shared(
            engine,
            self.shared_ledger.clone(),
            self.shared_hitl.clone(),
            format!("{}-{}", self.session_id, agent_id),
            format!("sandbox:{agent_id}"),
        );
        harness.storage_dir = self
            .project_root
            .join(".xr-harness")
            .join("sessions")
            .join(agent_id);
        let arc = Arc::new(harness);
        guard.insert(agent_id.to_string(), Arc::clone(&arc));
        Ok(arc)
    }

    pub async fn run_agent_in_sandbox(
        &self,
        agent_id: &str,
        prompt: &str,
        modality: IntentModality,
        component: Option<ComponentId>,
    ) -> anyhow::Result<HarnessTurnReceipt> {
        let sb = self.get_or_open_sandbox(agent_id)?;
        sb.invoke_coscientist(prompt, modality, component).await
    }

    pub fn eval_in_sandbox_worker(&self, agent_id: &str, code: &str) -> anyhow::Result<ReplEntry> {
        let actor = format!("sandbox:{agent_id}");
        self.shared_hitl.authorize_sync_fail_closed(
            &actor,
            &format!("eval_in_sandbox_worker({agent_id}): {code}"),
        )?;
        let sb = self.get_or_open_sandbox(agent_id)?;
        let mut guard = sb.engine.lock().expect("sandbox engine mutex");
        let res = guard.eval_repl(code);
        let draft = AuditDraft {
            session_id: self.session_id.clone(),
            actor,
            event_kind: "sandbox_worker_eval".to_string(),
            component: "harness.sandbox".to_string(),
            tool_name: "sandbox_worker_eval_repl".to_string(),
            tool_input: serde_json::json!({ "agent_id": agent_id, "code": code }),
            ok: res.is_ok(),
            result_summary: match &res {
                Ok(_) => format!("Evaluated sandbox REPL in {ISOLATION_KIND} ({agent_id})"),
                Err(e) => format!("Sandbox REPL failed: {e}"),
            },
            mutated_files_sha256: BTreeMap::new(),
        };
        self.shared_ledger.append(draft, &guard)?;
        res
    }

    pub async fn eval_in_sandbox_worker_async(
        &self,
        agent_id: &str,
        code: &str,
    ) -> anyhow::Result<ReplEntry> {
        let actor = format!("sandbox:{agent_id}");
        self.shared_hitl
            .authorize_async_fail_closed(
                &actor,
                &format!("eval_in_sandbox_worker({agent_id}): {code}"),
            )
            .await?;
        let sb = self.get_or_open_sandbox(agent_id)?;
        let mut guard = sb.engine.lock().expect("sandbox engine mutex");
        let res = guard.eval_repl(code);
        let draft = AuditDraft {
            session_id: self.session_id.clone(),
            actor,
            event_kind: "sandbox_worker_eval".to_string(),
            component: "harness.sandbox".to_string(),
            tool_name: "sandbox_worker_eval_repl".to_string(),
            tool_input: serde_json::json!({ "agent_id": agent_id, "code": code }),
            ok: res.is_ok(),
            result_summary: match &res {
                Ok(_) => format!("Evaluated sandbox REPL in {ISOLATION_KIND} ({agent_id})"),
                Err(e) => format!("Sandbox REPL failed: {e}"),
            },
            mutated_files_sha256: BTreeMap::new(),
        };
        self.shared_ledger.append(draft, &guard)?;
        res
    }

    pub fn diff_sandbox(&self, agent_id: &str) -> anyhow::Result<WorktreeDiffReport> {
        diff_worktree(&self.project_root, agent_id)
    }

    pub fn promote_sandbox(&self, agent_id: &str) -> anyhow::Result<WorktreePromoteReport> {
        let actor = format!("sandbox:{agent_id}");
        self.shared_hitl
            .authorize_sync_fail_closed(&actor, &format!("promote_sandbox({agent_id})"))?;

        let mut guard = self.main_engine.lock().expect("main engine mutex");
        let backup = tempfile::Builder::new()
            .prefix("xrcs-promote-backup-")
            .tempdir()?;
        snapshot_package_surface(&guard.project_root, backup.path())?;

        let promote_and_validate = (|| -> anyhow::Result<WorktreePromoteReport> {
            let rep = promote_worktree_to_main_workspace(&self.project_root, agent_id)?;
            let post_check = xr_mcp::pkg_check::check_package_dir(&guard.project_root)?;
            let post_errors = post_check
                .diagnostics
                .iter()
                .filter(|d| d.severity == xr_diagnostic::Severity::Error)
                .count();
            anyhow::ensure!(
                post_errors == 0,
                "post-promotion check_package_dir failed with {post_errors} error(s)"
            );
            let lock_path = guard.project_root.join("xr.lock");
            if lock_path.is_file() {
                let raw = fs::read_to_string(&lock_path)?;
                let lock = xr_pkg::XrLockfile::from_toml_str(&raw)?;
                lock.validate()?;
            }
            Ok(rep)
        })();

        let rep = match promote_and_validate {
            Ok(rep) => rep,
            Err(err) => {
                let _ = restore_package_surface(backup.path(), &guard.project_root);
                return Err(err);
            }
        };

        let active_path = guard.active_file.clone();
        if active_path.is_file()
            && let Ok(fresh_src) = fs::read_to_string(&active_path)
        {
            guard.source = fresh_src;
            guard.document_version = guard.document_version.saturating_add(1);
        }
        guard.buffers = xrcs_core::project::build_buffer_list(
            &guard.project_root,
            &guard.xrproj.editor_state.open_buffers,
        )?;
        guard.executed_cell_hashes.clear();

        let mutated_files_sha256: BTreeMap<String, String> =
            rep.promoted_files.iter().cloned().collect();
        let draft = AuditDraft {
            session_id: self.session_id.clone(),
            actor,
            event_kind: "worktree_promote".to_string(),
            component: "harness.sandbox".to_string(),
            tool_name: "promote_sandbox".to_string(),
            tool_input: serde_json::json!({ "agent_id": agent_id }),
            ok: true,
            result_summary: format!(
                "Promoted {} file(s) from sandbox '{agent_id}'",
                rep.promoted_files.len()
            ),
            mutated_files_sha256,
        };
        self.shared_ledger.append(draft, &guard)?;
        Ok(rep)
    }

    pub fn remove_sandbox(&self, agent_id: &str) -> anyhow::Result<()> {
        validate_agent_id(agent_id)?;
        // Drop sandbox StudioEngine first so its dedicated xr-worker terminates cleanly.
        drop(
            self.sandboxes
                .lock()
                .expect("sandboxes mutex")
                .remove(agent_id),
        );
        remove_worktree(&self.project_root, agent_id)
    }
}

const PKG_FIXED_FILES: &[&str] = &["DESCRIPTION", "NAMESPACE", "LICENSE", "xr.toml", "xr.lock"];
const PKG_SUBDIRS: &[&str] = &["R", "man", "tests"];

fn copy_tree_plain(src: &Path, dst: &Path) -> anyhow::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if s.is_dir() {
            copy_tree_plain(&s, &d)?;
        } else if s.is_file() {
            fs::copy(&s, &d)?;
        }
    }
    Ok(())
}

fn snapshot_package_surface(project_root: &Path, backup_root: &Path) -> anyhow::Result<()> {
    for fixed in PKG_FIXED_FILES {
        let src = project_root.join(fixed);
        if src.is_file() {
            fs::copy(&src, backup_root.join(fixed))?;
        }
    }
    for sub in PKG_SUBDIRS {
        let sdir = project_root.join(sub);
        if sdir.is_dir() {
            copy_tree_plain(&sdir, &backup_root.join(sub))?;
        }
    }
    Ok(())
}

fn restore_package_surface(backup_root: &Path, project_root: &Path) -> anyhow::Result<()> {
    for fixed in PKG_FIXED_FILES {
        let b = backup_root.join(fixed);
        let dst = project_root.join(fixed);
        if b.is_file() {
            fs::copy(&b, &dst)?;
        } else if dst.is_file() {
            fs::remove_file(&dst)?;
        }
    }
    for sub in PKG_SUBDIRS {
        let bdir = backup_root.join(sub);
        let ddir = project_root.join(sub);
        if ddir.is_dir() {
            fs::remove_dir_all(&ddir)?;
        }
        if bdir.is_dir() {
            copy_tree_plain(&bdir, &ddir)?;
        }
    }
    Ok(())
}
