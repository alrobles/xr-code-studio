//! Core engine for `xr-code-studio`: component capability registry, AI provider
//! bindings (`POLICY-no-chinese-ai.md` enforced), static `# %%` cell & `DataFrame`
//! extraction, and multimodal intent execution (`ADR-003`: 0% `libR`).

pub mod analysis;
pub mod config;
pub mod dag;
pub mod dataview;
mod dispatch;
pub mod intent;
pub mod packager;
pub mod plots;
pub mod project;
pub mod provenance;
pub mod stt;
pub mod worktree;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use xr_diagnostic::DiagnosticIr;
use xr_mcp::{CheckTimings, check_source_with_bindings};
use xr_worker::{
    DataFramePage, RWorkerSession, WorkerBindingInfo, WorkerControlHandle, WorkerEvalReport,
};
use xrcs_protocol::{
    AiProviderProfile, ComponentId, ComponentSnapshot, ExecutionReceipt, IntentRequest,
    PolicyError, validate_provider_policy,
};

use crate::analysis::{build_component_snapshots, extract_cells, metadata_from_inferred};

use crate::config::{detect_default_ai_profile, load_bindings, save_bindings};
use crate::dag::{DagCellNode, ExecutedCellRecord, compute_cell_dag};
use crate::intent::plan_intent;
use crate::packager::{PackageBuildReport, init_sample_project};
use crate::plots::{PlotArtifact, ReplEntry, persist_plot_svg};
use crate::project::{
    BufferDescriptor, XrProjectFile, buffer_disk_path, build_buffer_list, create_next_scratchpad,
    discover_or_init_xrproj, discover_project_xr_rel_paths, promote_scratchpad_to_r,
    resolve_project_target, save_xrproj,
};
use crate::provenance::{
    ProvenanceManifestV1, ProvenanceVerification, build_and_export_provenance,
    verify_provenance_file,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CellSummary {
    pub id: String,
    pub start_line: usize,
    pub end_line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DataFrameSummary {
    pub binding: String,
    pub columns: Vec<(String, String)>,
    pub open_row: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvBindingSummary {
    pub name: String,
    pub annotation: Option<String>,
    pub eval_state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StudioStateView {
    pub project_root: String,
    pub xrproj_file: String,
    pub active_file: String,
    pub active_buffer_id: String,
    pub buffers: Vec<BufferDescriptor>,
    pub active_ai: AiProviderProfile,
    pub source: String,
    pub diagnostics: Vec<DiagnosticIr>,
    pub timings: CheckTimings,
    pub cells: Vec<CellSummary>,
    pub dag_cells: Vec<DagCellNode>,
    pub worker_generation: u64,
    pub live_env: Vec<WorkerBindingInfo>,
    pub dataframes: Vec<DataFrameSummary>,
    pub env_bindings: Vec<EnvBindingSummary>,
    pub components: Vec<ComponentSnapshot>,
    pub audit_log: Vec<ExecutionReceipt>,
    pub last_package_report: Option<PackageBuildReport>,
    pub plots: Vec<PlotArtifact>,
    pub repl_history: Vec<ReplEntry>,
    pub last_data_page: Option<DataFramePage>,
}

pub struct StudioEngine {
    pub project_root: PathBuf,
    pub xrproj_path: PathBuf,
    pub xrproj: XrProjectFile,
    pub active_file: PathBuf,
    pub active_buffer_id: String,
    pub buffers: Vec<BufferDescriptor>,
    pub source: String,
    pub document_version: u64,
    pub ai_bindings: BTreeMap<ComponentId, AiProviderProfile>,
    pub audit_log: Vec<ExecutionReceipt>,
    pub last_package_report: Option<PackageBuildReport>,
    pub executed_cell_hashes: BTreeMap<String, ExecutedCellRecord>,
    pub next_exec_seq: u64,
    pub last_live_env: Vec<WorkerBindingInfo>,
    pub plots: Vec<PlotArtifact>,
    pub repl_history: Vec<ReplEntry>,
    pub last_data_page: Option<DataFramePage>,
    worker_control: WorkerControlHandle,
    worker: Option<RWorkerSession>,
}

impl StudioEngine {
    /// Initializes a brand-new demo `xr` project in `project_root` and opens it.
    pub fn init_demo(project_root: &Path) -> anyhow::Result<Self> {
        let active_file = init_sample_project(project_root)?;
        Self::open_project(project_root, Some(active_file))
    }

    /// Opens an existing `xr` project (or creates a demo file if `R/` is empty),
    /// defaulting unconfigured components to `AiProviderProfile::default()` unless
    /// `.xr-harness/studio_config.json` already exists.
    pub fn open_or_init(project_input: &Path) -> anyhow::Result<Self> {
        let target = resolve_project_target(project_input);
        let project_root = target.project_root;
        let has_existing_sources = target.explicit_source_file.is_some()
            || !discover_project_xr_rel_paths(&project_root).is_empty();
        if !project_root.exists() || !has_existing_sources {
            let active_file = init_sample_project(&project_root)?;
            return Self::open_project_with_manifest(
                &project_root,
                target.explicit_xrproj.as_deref(),
                Some(active_file),
            );
        }
        Self::open_project_with_manifest(
            &project_root,
            target.explicit_xrproj.as_deref(),
            target.explicit_source_file,
        )
    }

    /// Interactive entry point for CLI/TUI/Web Studio: auto-detects authenticated
    /// US AI CLIs (`agy` / `devin` / `muse`) when no `studio_config.json` exists yet.
    pub fn open_or_init_interactive(project_input: &Path) -> anyhow::Result<Self> {
        let mut engine = Self::open_or_init(project_input)?;
        let cfg_path = engine.project_root.join(".xr-harness/studio_config.json");
        if !cfg_path.is_file() {
            let detected = detect_default_ai_profile();
            for id in ComponentId::ALL {
                engine.ai_bindings.insert(id, detected.clone());
            }
        }
        Ok(engine)
    }

    /// Opens an existing `xr` project directory.
    pub fn open_project(
        project_root: &Path,
        explicit_file: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        Self::open_project_with_manifest(project_root, None, explicit_file)
    }

    fn open_project_with_manifest(
        project_root: &Path,
        explicit_xrproj: Option<&Path>,
        explicit_file: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        let (xrproj_path, mut xrproj) = discover_or_init_xrproj(project_root, explicit_xrproj)?;
        let buffers = build_buffer_list(project_root, &xrproj.editor_state.open_buffers)?;
        let explicit_rel = explicit_file.as_ref().and_then(|ef| {
            ef.strip_prefix(project_root)
                .ok()
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .or_else(|| ef.file_name().and_then(|s| s.to_str()).map(str::to_string))
        });
        let active_buffer_id = if let Some(ref rel) = explicit_rel
            && buffers.iter().any(|b| &b.id == rel)
        {
            rel.clone()
        } else if explicit_file.is_none()
            && buffers
                .iter()
                .any(|b| b.id == xrproj.editor_state.active_buffer)
        {
            xrproj.editor_state.active_buffer.clone()
        } else {
            buffers
                .first()
                .map(|b| b.id.clone())
                .unwrap_or_else(|| "R/analysis.xr".to_string())
        };
        let active_file = match explicit_file {
            Some(p) => p,
            None => buffer_disk_path(project_root, &active_buffer_id)
                .unwrap_or_else(|_| project_root.join("R/analysis.xr")),
        };
        if !active_file.is_file() {
            let _ = init_sample_project(project_root)?;
        }
        xrproj.editor_state.active_buffer = active_buffer_id.clone();
        let source = fs::read_to_string(&active_file)
            .with_context(|| format!("failed to read {}", active_file.display()))?;
        let ai_bindings = load_bindings(project_root, &AiProviderProfile::default());

        Ok(Self {
            project_root: project_root.to_path_buf(),
            xrproj_path,
            xrproj,
            active_file,
            active_buffer_id,
            buffers,
            source,
            document_version: 1,
            ai_bindings,
            audit_log: Vec::new(),
            last_package_report: None,
            executed_cell_hashes: BTreeMap::new(),
            next_exec_seq: 1,
            last_live_env: Vec::new(),
            plots: Vec::new(),
            repl_history: Vec::new(),
            last_data_page: None,
            worker_control: WorkerControlHandle::new(),
            worker: None,
        })
    }

    #[must_use]
    pub fn worker_control(&self) -> WorkerControlHandle {
        self.worker_control.clone()
    }

    pub fn restart_worker_if_present(&mut self) -> anyhow::Result<u64> {
        if let Some(worker) = self.worker.as_mut() {
            return worker.restart();
        }
        Ok(0)
    }

    #[must_use]
    pub fn worker_generation(&self) -> u64 {
        self.worker
            .as_ref()
            .map_or(0, RWorkerSession::worker_generation)
    }

    fn ensure_worker(&mut self) -> anyhow::Result<&mut RWorkerSession> {
        if self.worker.is_none() {
            self.worker = Some(RWorkerSession::spawn_from_path_with_control(
                self.worker_control.clone(),
            )?);
        }
        let worker = self.worker.as_mut().expect("worker initialized");
        worker.ensure_alive()?;
        Ok(worker)
    }

    fn executed_cells_for_active_buffer(&self) -> BTreeMap<String, ExecutedCellRecord> {
        let prefix = format!("{}::", self.active_buffer_id);
        self.executed_cell_hashes
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix(&prefix)
                    .map(|cell_id| (cell_id.to_string(), v.clone()))
            })
            .collect()
    }

    /// Evaluates a `# %% [id]` cell (or `"all"`) in the persistent out-of-process `xr-worker`,
    /// updating `executed_cell_hashes` for `(buffer_id, worker_generation, source_sha256)` DAG freshness.
    pub fn run_cell(&mut self, cell_id_or_all: &str) -> anyhow::Result<Vec<WorkerEvalReport>> {
        let gen_id = self.ensure_worker()?.worker_generation();
        let active_exec = self.executed_cells_for_active_buffer();
        let dag = compute_cell_dag(&self.source, gen_id, &active_exec);
        let mut reports = Vec::new();

        for node in dag {
            if cell_id_or_all == "all" || node.id == cell_id_or_all {
                let rep = self.ensure_worker()?.eval_cell(&node.id, &node.source)?;
                for svg in &rep.plots_svg {
                    let next_id = self.plots.len() + 1;
                    if let Ok(art) = persist_plot_svg(&self.project_root, next_id, &node.id, svg) {
                        self.plots.push(art);
                    }
                }
                let seq = self.next_exec_seq;
                self.next_exec_seq = self.next_exec_seq.saturating_add(1);
                let prefix = format!("{}::", self.active_buffer_id);
                if node.has_dynamic_barrier {
                    self.executed_cell_hashes
                        .retain(|k, _| k.starts_with(&prefix));
                } else if !node.defines.is_empty() {
                    self.executed_cell_hashes.retain(|k, r| {
                        k.starts_with(&prefix)
                            || !node.defines.iter().any(|d| r.symbols.contains(d))
                    });
                }
                let mut symbols: std::collections::BTreeSet<String> =
                    node.defines.iter().cloned().collect();
                symbols.extend(node.uses.iter().cloned());
                let key = format!("{}::{}", self.active_buffer_id, node.id);
                self.executed_cell_hashes.insert(
                    key,
                    ExecutedCellRecord {
                        worker_generation: rep.worker_generation,
                        effective_sha256: node.effective_sha256,
                        exec_seq: seq,
                        symbols,
                    },
                );
                reports.push(rep);
            }
        }
        if reports.is_empty() {
            anyhow::bail!("no '# %%' cell matched '{cell_id_or_all}'");
        }
        self.last_live_env = self.ensure_worker()?.inspect_env()?;
        Ok(reports)
    }

    /// Evaluates an interactive `xr>` REPL expression in the persistent `xr-worker`,
    /// capturing auto-printed output, inferred `xr` types, and any SVG plots.
    pub fn eval_repl(&mut self, code: &str) -> anyhow::Result<ReplEntry> {
        let trimmed = code.trim();
        if trimmed.is_empty() {
            anyhow::bail!("empty REPL expression");
        }
        if let Some(binding) = dataview::parse_view_call(trimmed) {
            let page = self.view_dataframe_page(&binding, 0, 100)?;
            let entry = ReplEntry {
                input: trimmed.to_string(),
                inferred_types: Vec::new(),
                stdout: format!(
                    "[xrcs DataViewer] Abriendo tabla '{binding}' ({} filas × {} cols en {} µs)",
                    page.total_rows, page.total_cols, page.query_us
                ),
                stderr: String::new(),
                plots_created: 0,
            };
            self.repl_history.push(entry.clone());
            return Ok(entry);
        }
        let mut combined = self.source.clone();
        for prev in &self.repl_history {
            if prev.stderr.is_empty() && dataview::parse_view_call(&prev.input).is_none() {
                combined.push('\n');
                combined.push_str(&prev.input);
            }
        }
        let prev_len = combined.len();
        combined.push('\n');
        combined.push_str(trimmed);
        let (diags, _, bindings) = check_source_with_bindings("<repl>.xr", &combined, 1);
        let new_errors: Vec<_> = diags
            .into_iter()
            .filter(|d| (d.primary_span.byte_start as usize) >= prev_len)
            .filter(|d| d.severity == xr_diagnostic::Severity::Error)
            .collect();
        if let Some(first_err) = new_errors.first() {
            anyhow::bail!("[{}] {}", first_err.code, first_err.message);
        }

        let rep = self.ensure_worker()?.eval_cell("repl", trimmed)?;
        let mut plots_created = 0usize;
        for svg in &rep.plots_svg {
            let next_id = self.plots.len() + 1;
            if let Ok(art) = persist_plot_svg(&self.project_root, next_id, "repl", svg) {
                self.plots.push(art);
                plots_created += 1;
            }
        }
        self.last_live_env = self.ensure_worker()?.inspect_env()?;

        // Invalidate DAG freshness if the REPL statement mutated bindings or hit a barrier
        let repl_dag = compute_cell_dag(trimmed, 0, &BTreeMap::new());
        if repl_dag
            .iter()
            .any(|n| !n.defines.is_empty() || n.has_dynamic_barrier)
        {
            self.executed_cell_hashes.clear();
        }

        let inferred_types = bindings
            .into_iter()
            .map(|(n, ty)| (n, ty.detailed_schema_name()))
            .collect();
        let entry = ReplEntry {
            input: trimmed.to_string(),
            inferred_types,
            stdout: rep.stdout,
            stderr: rep.stderr,
            plots_created,
        };
        self.repl_history.push(entry.clone());
        Ok(entry)
    }

    /// Inspects the live `.GlobalEnv` of `xr-worker` without forcing `PROMSXP` promises.
    pub fn inspect_live_env(&mut self) -> anyhow::Result<Vec<WorkerBindingInfo>> {
        let env = self.ensure_worker()?.inspect_env()?;
        self.last_live_env = env.clone();
        Ok(env)
    }

    pub fn view_dataframe_page(
        &mut self,
        binding: &str,
        offset: usize,
        limit: usize,
    ) -> anyhow::Result<DataFramePage> {
        let worker = self.ensure_worker()?;
        let page = dataview::slice_worker_dataframe(worker, binding, offset, limit)?;
        self.last_data_page = Some(page.clone());
        Ok(page)
    }

    pub fn switch_buffer(&mut self, buffer_id: &str) -> anyhow::Result<()> {
        let _ = fs::write(&self.active_file, &self.source);
        let path = buffer_disk_path(&self.project_root, buffer_id)?;
        let content = fs::read_to_string(&path)
            .with_context(|| format!("failed to read buffer {}", path.display()))?;
        self.active_buffer_id = buffer_id.to_string();
        self.active_file = path;
        self.source = content;
        self.document_version = self.document_version.saturating_add(1);
        if !self
            .xrproj
            .editor_state
            .open_buffers
            .iter()
            .any(|b| b == buffer_id)
        {
            self.xrproj
                .editor_state
                .open_buffers
                .push(buffer_id.to_string());
        }
        self.xrproj.editor_state.active_buffer = buffer_id.to_string();
        save_xrproj(&self.xrproj_path, &self.xrproj)?;
        self.buffers =
            build_buffer_list(&self.project_root, &self.xrproj.editor_state.open_buffers)?;
        Ok(())
    }

    pub fn new_scratchpad(&mut self) -> anyhow::Result<BufferDescriptor> {
        let _ = fs::write(&self.active_file, &self.source);
        let desc = create_next_scratchpad(&self.project_root)?;
        self.xrproj.editor_state.open_buffers.push(desc.id.clone());
        save_xrproj(&self.xrproj_path, &self.xrproj)?;
        self.switch_buffer(&desc.id)?;
        Ok(desc)
    }

    pub fn close_buffer(&mut self, buffer_id: &str) -> anyhow::Result<()> {
        if self.buffers.len() <= 1 {
            anyhow::bail!("cannot close the last open buffer");
        }
        self.xrproj
            .editor_state
            .open_buffers
            .retain(|b| b != buffer_id);
        save_xrproj(&self.xrproj_path, &self.xrproj)?;
        let fallback = self
            .buffers
            .iter()
            .find(|b| b.id != buffer_id)
            .map(|b| b.id.clone())
            .context("no remaining buffer")?;
        if self.active_buffer_id == buffer_id {
            self.switch_buffer(&fallback)?;
        } else {
            self.buffers =
                build_buffer_list(&self.project_root, &self.xrproj.editor_state.open_buffers)?;
        }
        Ok(())
    }

    pub fn promote_scratchpad(
        &mut self,
        scratch_id: &str,
        target_rel_path: &str,
    ) -> anyhow::Result<BufferDescriptor> {
        let override_src = (self.active_buffer_id == scratch_id).then_some(self.source.as_str());
        let desc = promote_scratchpad_to_r(
            &self.project_root,
            scratch_id,
            target_rel_path,
            override_src,
        )?;
        if !self
            .xrproj
            .editor_state
            .open_buffers
            .iter()
            .any(|b| b == &desc.id)
        {
            self.xrproj.editor_state.open_buffers.push(desc.id.clone());
        }
        save_xrproj(&self.xrproj_path, &self.xrproj)?;
        self.switch_buffer(&desc.id)?;
        Ok(desc)
    }

    pub fn capture_worker_provenance(
        &mut self,
    ) -> anyhow::Result<(u64, xr_worker::WorkerProvenance)> {
        let gen_id = self.ensure_worker()?.worker_generation();
        let worker_prov = self.ensure_worker()?.provenance()?;
        Ok((gen_id, worker_prov))
    }

    pub fn export_provenance(
        &mut self,
        audit_head_sha256: &str,
    ) -> anyhow::Result<ProvenanceManifestV1> {
        let gen_id = self.ensure_worker()?.worker_generation();
        let worker_prov = self.ensure_worker()?.provenance()?;
        let xrproj_name = self
            .xrproj_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("project.xrproj")
            .to_string();
        build_and_export_provenance(
            &self.project_root,
            &self.xrproj.workspace.name,
            &xrproj_name,
            gen_id,
            &worker_prov,
            &self.executed_cell_hashes,
            audit_head_sha256,
        )
    }

    pub fn verify_provenance(
        &self,
        expected_audit_head: Option<&str>,
    ) -> anyhow::Result<ProvenanceVerification> {
        verify_provenance_file(&self.project_root, expected_audit_head)
    }

    /// Binds a local or paid US AI provider to a single component after enforcing
    /// `POLICY-no-chinese-ai.md`, and persists to `.xr-harness/studio_config.json`.
    pub fn bind_ai(
        &mut self,
        component: ComponentId,
        profile: AiProviderProfile,
    ) -> Result<(), PolicyError> {
        validate_provider_policy(&profile)?;
        self.ai_bindings.insert(component, profile);
        let _ = save_bindings(&self.project_root, &self.ai_bindings);
        Ok(())
    }

    /// Binds an AI provider profile to every component in the studio and persists it.
    pub fn bind_ai_all(&mut self, profile: AiProviderProfile) -> Result<(), PolicyError> {
        validate_provider_policy(&profile)?;
        for id in ComponentId::ALL {
            self.ai_bindings.insert(id, profile.clone());
        }
        let _ = save_bindings(&self.project_root, &self.ai_bindings);
        Ok(())
    }

    /// Updates the active `.xr` buffer in memory and persists it to disk.
    pub fn update_source(&mut self, new_source: String) -> anyhow::Result<()> {
        fs::write(&self.active_file, &new_source)
            .with_context(|| format!("failed to write {}", self.active_file.display()))?;
        self.source = new_source;
        self.document_version = self.document_version.saturating_add(1);
        Ok(())
    }

    #[must_use]
    pub fn analyze(
        &self,
    ) -> (
        Vec<DiagnosticIr>,
        CheckTimings,
        Vec<CellSummary>,
        Vec<DataFrameSummary>,
        Vec<EnvBindingSummary>,
    ) {
        let path_str = self.active_file.to_string_lossy();
        let (diags, timings, inferred_bindings) =
            check_source_with_bindings(&path_str, &self.source, self.document_version);
        let cells = extract_cells(&self.source);
        let (dataframes, env_bindings) = metadata_from_inferred(&inferred_bindings);
        (diags, timings, cells, dataframes, env_bindings)
    }

    #[must_use]
    pub fn state_view(&self) -> StudioStateView {
        let (diagnostics, timings, cells, dataframes, env_bindings) = self.analyze();
        let gen_id = self.worker_generation();
        let active_exec = self.executed_cells_for_active_buffer();
        let dag_cells = compute_cell_dag(&self.source, gen_id, &active_exec);
        let components = build_component_snapshots(
            self,
            &diagnostics,
            timings,
            &cells,
            &dataframes,
            &env_bindings,
        );
        let active_ai = self
            .ai_bindings
            .get(&ComponentId::EditorBuffer)
            .cloned()
            .unwrap_or_default();
        let xrproj_file = self
            .xrproj_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("project.xrproj")
            .to_string();
        StudioStateView {
            project_root: self.project_root.to_string_lossy().to_string(),
            xrproj_file,
            active_file: self.active_file.to_string_lossy().to_string(),
            active_buffer_id: self.active_buffer_id.clone(),
            buffers: self.buffers.clone(),
            active_ai,
            source: self.source.clone(),
            diagnostics,
            timings,
            cells,
            dag_cells,
            worker_generation: gen_id,
            live_env: self.last_live_env.clone(),
            dataframes,
            env_bindings,
            components,
            audit_log: self.audit_log.clone(),
            last_package_report: self.last_package_report.clone(),
            plots: self.plots.clone(),
            repl_history: self.repl_history.clone(),
            last_data_page: self.last_data_page.clone(),
        }
    }

    #[must_use]
    pub fn snapshots(&self) -> Vec<ComponentSnapshot> {
        let (diagnostics, timings, cells, dataframes, env_bindings) = self.analyze();
        build_component_snapshots(
            self,
            &diagnostics,
            timings,
            &cells,
            &dataframes,
            &env_bindings,
        )
    }

    /// Plans and optionally executes a text or voice intent across components.
    pub fn handle_intent(&mut self, req: IntentRequest) -> anyhow::Result<ExecutionReceipt> {
        let key_comp = req.target_component.unwrap_or(ComponentId::ProjectPackager);
        let provider_used = self
            .ai_bindings
            .get(&key_comp)
            .map(|p| format!("{} ({})", p.label, p.model))
            .unwrap_or_else(|| "xr-static-v1".to_string());

        let plan = plan_intent(&req, &provider_used);
        let mut results = Vec::new();

        if req.execute {
            for step in &plan.steps {
                let res = self.execute_step(step.step, step.component, &step.action, &step.args)?;
                results.push(res);
            }
        }

        let receipt = ExecutionReceipt {
            plan,
            executed: req.execute,
            results,
        };
        self.audit_log.push(receipt.clone());
        Ok(receipt)
    }
}
