//! Typed `#[strands::tools]` capability surface exposing every `xr-code-studio`
//! component to both human actions and `strands::Agent` co-scientist loops.

use std::sync::{Arc, Mutex};

use serde_json::json;
use strands::{ToolError, ToolSource, tools};
use xr_diagnostic::{Certainty, FixApplicability, validate_and_apply_fix};
use xr_mcp::check_source_with_timings;
use xr_pkg::XrLockfile;
use xr_transpile::format_xr_source;
use xrcs_core::StudioEngine;
use xrcs_core::packager::build_cran_package;

pub const ALLOWED_TOOLS: &[&str] = &[
    "editor_inspect",
    "editor_read_file",
    "editor_write_file",
    "editor_update_source",
    "editor_format",
    "editor_apply_safe_fixes",
    "data_inspect_schemas",
    "env_inspect_bindings",
    "packager_verify_lock",
    "packager_build_cran",
    "packager_check_as_cran",
    "package_check_all",
    "worker_run_cell",
    "worker_eval_repl",
    "worker_inspect_live_env",
    "dataframe_view_page",
    "provenance_export",
];

#[must_use]
pub fn tool_component_name(tool_name: &str) -> &'static str {
    match tool_name {
        "editor_inspect"
        | "editor_read_file"
        | "editor_write_file"
        | "editor_update_source"
        | "editor_format"
        | "editor_apply_safe_fixes" => "editor.buffer",
        "data_inspect_schemas" | "dataframe_view_page" => "data.explorer",
        "env_inspect_bindings" | "worker_inspect_live_env" => "env.inspector",
        "worker_run_cell" | "worker_eval_repl" => "repl.console",
        "packager_verify_lock"
        | "packager_build_cran"
        | "packager_check_as_cran"
        | "package_check_all"
        | "provenance_export" => "pkg.packager",
        _ => "harness.agent",
    }
}

fn validate_pkg_rel_path(rel_path: &str) -> Result<(), ToolError> {
    let p = std::path::Path::new(rel_path);
    if rel_path.is_empty()
        || p.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(ToolError::msg("invalid relative package path"));
    }
    let allowed = matches!(rel_path, "DESCRIPTION" | "NAMESPACE" | "LICENSE")
        || rel_path.starts_with("R/")
        || rel_path.starts_with("man/")
        || rel_path.starts_with("tests/");
    if !allowed {
        return Err(ToolError::msg(format!(
            "path '{rel_path}' outside allowed R package surface"
        )));
    }
    Ok(())
}

fn ensure_contained_path(
    root: &std::path::Path,
    target: &std::path::Path,
) -> Result<(), ToolError> {
    let canon_root = root
        .canonicalize()
        .map_err(|e| ToolError::msg(e.to_string()))?;
    let rel = target
        .strip_prefix(root)
        .map_err(|_| ToolError::msg("path is outside project root"))?;

    let mut cur = root.to_path_buf();
    let mut deepest_existing = root.to_path_buf();
    let mut missing_seen = false;

    for comp in rel.components() {
        let std::path::Component::Normal(seg) = comp else {
            return Err(ToolError::msg("non-normal path component forbidden"));
        };
        if seg == ".xr-harness" || seg == ".git" {
            return Err(ToolError::msg(
                "access to .xr-harness and .git is forbidden",
            ));
        }
        cur.push(seg);
        if !missing_seen {
            match std::fs::symlink_metadata(&cur) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(ToolError::msg("symlink component forbidden in path"));
                    }
                    deepest_existing = cur.clone();
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    missing_seen = true;
                }
                Err(e) => return Err(ToolError::msg(e.to_string())),
            }
        }
    }

    let canon_ancestor = deepest_existing
        .canonicalize()
        .map_err(|e| ToolError::msg(e.to_string()))?;
    if !canon_ancestor.starts_with(&canon_root) {
        return Err(ToolError::msg("path escapes project root"));
    }
    Ok(())
}

pub struct StudioComponentTools {
    pub engine: Arc<Mutex<StudioEngine>>,
}

impl StudioComponentTools {
    #[must_use]
    pub fn new(engine: Arc<Mutex<StudioEngine>>) -> Self {
        Self { engine }
    }

    #[must_use]
    pub fn tool_sources(self: &Arc<Self>) -> Vec<ToolSource> {
        self.tools()
    }
}

fn lint_and_format_source(
    path_str: &str,
    source: &str,
    doc_version: u64,
    only_lint_codes: bool,
) -> (String, usize, bool) {
    let mut clean = source.to_string();
    let mut auto_fixed = 0usize;
    for _ in 0..64 {
        let (diags, _) = check_source_with_timings(path_str, &clean, doc_version);
        let Some(d) = diags.iter().find(|d| {
            (!only_lint_codes || d.code.starts_with("XR04"))
                && d.facts.certainty == Certainty::ProvenClosedProfile
                && d.fixes
                    .iter()
                    .any(|f| f.applicability == FixApplicability::MachineApplicable)
        }) else {
            break;
        };
        let fix = d
            .fixes
            .iter()
            .find(|f| f.applicability == FixApplicability::MachineApplicable)
            .expect("fix");
        if let Ok(patched) = validate_and_apply_fix(&clean, fix, d.facts.certainty) {
            clean = patched;
            auto_fixed += 1;
        } else {
            break;
        }
    }
    let mut formatted = false;
    if let Ok(fmt_src) = format_xr_source(&clean) {
        formatted = fmt_src != clean;
        clean = fmt_src;
    }
    (clean, auto_fixed, formatted)
}

#[tools]
impl StudioComponentTools {
    /// Inspect the active `.xr` file, `# %%` cell DAG, static diagnostics, and timings.
    #[tool]
    async fn editor_inspect(&self) -> Result<String, ToolError> {
        let guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let (diags, timings, cells, _, _) = guard.analyze();
        let payload = json!({
            "active_file": guard.active_file.file_name().and_then(|s| s.to_str()).unwrap_or("analysis.xr"),
            "cells": cells,
            "diagnostics": diags.iter().map(|d| json!({
                "code": d.code,
                "message": d.message,
                "line": d.primary_span.utf8_1based.start_line,
                "fixes": d.fixes.len(),
            })).collect::<Vec<_>>(),
            "timings": timings,
        });
        Ok(payload.to_string())
    }

    /// Replace the active `.xr` source buffer on disk, respecting `auto_format_on_save`
    /// (lossless CST formatting only, never applying semantic `XR04xx` autofixes implicitly).
    #[tool]
    async fn editor_update_source(
        &self,
        /// Full updated `.xr` source text.
        source: String,
    ) -> Result<String, ToolError> {
        let mut guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let mut clean = source;
        let mut formatted = false;
        if guard.xrproj.workspace.auto_format_on_save
            && let Ok(fmt_src) = format_xr_source(&clean)
        {
            formatted = fmt_src != clean;
            clean = fmt_src;
        }
        guard
            .update_source(clean)
            .map_err(|e| ToolError::msg(e.to_string()))?;
        let (diags, timings, _, _, _) = guard.analyze();
        Ok(json!({
            "updated": true,
            "formatted": formatted,
            "auto_fixed_lints": 0,
            "diagnostics_count": diags.len(),
            "diagnostics": diags.iter().map(|d| json!({
                "code": d.code,
                "message": d.message,
                "line": d.primary_span.utf8_1based.start_line,
            })).collect::<Vec<_>>(),
            "total_us": timings.total_us,
        })
        .to_string())
    }

    /// Format the active `.xr` buffer cleanly using the lossless CST formatter.
    #[tool]
    async fn editor_format(&self) -> Result<String, ToolError> {
        let mut guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let formatted =
            format_xr_source(&guard.source).map_err(|e| ToolError::msg(e.to_string()))?;
        let changed = formatted != guard.source;
        if changed {
            guard
                .update_source(formatted)
                .map_err(|e| ToolError::msg(e.to_string()))?;
        }
        Ok(json!({ "formatted": true, "changed": changed }).to_string())
    }

    /// Apply machine-applicable, trivia-safe diagnostic fixes (`ProvenClosedProfile`).
    #[tool]
    async fn editor_apply_safe_fixes(&self) -> Result<String, ToolError> {
        let mut guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let path_str = guard.active_file.to_string_lossy().to_string();
        let (current, applied, formatted) =
            lint_and_format_source(&path_str, &guard.source, guard.document_version, false);
        if current != guard.source {
            guard
                .update_source(current)
                .map_err(|e| ToolError::msg(e.to_string()))?;
        }
        Ok(json!({ "applied_fixes": applied, "formatted": formatted }).to_string())
    }

    /// Extract static `DataFrame<{...}>` column schemas without launching R.
    #[tool]
    async fn data_inspect_schemas(&self) -> Result<String, ToolError> {
        let guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let (_, _, _, dataframes, _) = guard.analyze();
        serde_json::to_string(&dataframes).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Inspect lexical bindings without forcing unevaluated R promises (`PROMSXP`-safe).
    #[tool]
    async fn env_inspect_bindings(&self) -> Result<String, ToolError> {
        let guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let (_, _, _, _, bindings) = guard.analyze();
        serde_json::to_string(&bindings).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Validate canonical `xr.lock` SHA-256 invariants in the project root.
    #[tool]
    async fn packager_verify_lock(&self) -> Result<String, ToolError> {
        let guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let lock_path = guard.project_root.join("xr.lock");
        if !lock_path.is_file() {
            return Err(ToolError::msg("xr.lock not found in project root"));
        }
        let raw = std::fs::read_to_string(&lock_path).map_err(|e| ToolError::msg(e.to_string()))?;
        let lock = XrLockfile::from_toml_str(&raw).map_err(|e| ToolError::msg(e.to_string()))?;
        lock.validate().map_err(|e| ToolError::msg(e.to_string()))?;
        Ok(json!({
            "lockfile_verified": true,
            "lock_version": lock.lock_version,
            "packages": lock.packages.len(),
        })
        .to_string())
    }

    /// Transpile `.xr` files and emit a CRAN-compatible package (optionally `.tar.gz`).
    #[tool]
    async fn packager_build_cran(
        &self,
        /// Set true to also run out-of-process `R CMD build --no-build-vignettes`.
        tarball: bool,
    ) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let report = tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
            let report = build_cran_package(&guard.project_root, tarball)
                .map_err(|e| ToolError::msg(e.to_string()))?;
            guard.last_package_report = Some(report.clone());
            Ok::<_, ToolError>(report)
        })
        .await
        .map_err(|e| ToolError::msg(format!("packager task failed: {e}")))??;
        serde_json::to_string(&report).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Evaluate a `# %% [id]` cell (or `"all"`) in the persistent out-of-process `xr-worker`.
    #[tool]
    async fn worker_run_cell(
        &self,
        /// Cell identifier (e.g., `"ingest"`, `"model"`, or `"all"`).
        cell_id: String,
    ) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let reports = tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
            guard
                .run_cell(&cell_id)
                .map_err(|e| ToolError::msg(e.to_string()))
        })
        .await
        .map_err(|e| ToolError::msg(format!("worker task failed: {e}")))??;
        serde_json::to_string(&reports).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Evaluate an interactive `xr>` REPL expression in the persistent out-of-process `xr-worker`.
    #[tool]
    async fn worker_eval_repl(
        &self,
        /// Expression or statement to evaluate interactively in `.GlobalEnv`.
        code: String,
    ) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let entry = tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
            guard
                .eval_repl(&code)
                .map_err(|e| ToolError::msg(e.to_string()))
        })
        .await
        .map_err(|e| ToolError::msg(format!("worker task failed: {e}")))??;
        serde_json::to_string(&entry).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Inspect live `.GlobalEnv` bindings in `xr-worker` without forcing `PROMSXP` promises.
    #[tool]
    async fn worker_inspect_live_env(&self) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let env = tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
            guard
                .inspect_live_env()
                .map_err(|e| ToolError::msg(e.to_string()))
        })
        .await
        .map_err(|e| ToolError::msg(format!("inspect task failed: {e}")))??;
        serde_json::to_string(&env).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Fetch a paginated `DataFrame` / `Matrix` slice (`<= 500` rows) from `xr-worker`.
    #[tool]
    async fn dataframe_view_page(
        &self,
        /// Binding name in `.GlobalEnv` or attached datasets (e.g., `"mtcars"`).
        binding: String,
        /// Zero-based row offset.
        offset: usize,
        /// Page size (clamped to 1..=500).
        limit: usize,
    ) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let page = tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
            guard
                .view_dataframe_page(&binding, offset, limit)
                .map_err(|e| ToolError::msg(e.to_string()))
        })
        .await
        .map_err(|e| ToolError::msg(format!("slice task failed: {e}")))??;
        serde_json::to_string(&page).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Validate provenance inputs and worker state for `.xr-provenance.json` (`xr.provenance.v1`).
    #[tool]
    async fn provenance_export(&self) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let summary = tokio::task::spawn_blocking(move || {
            let mut guard = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
            let inputs_sha = xrcs_core::provenance::compute_inputs_sha256(&guard.project_root)
                .map_err(|e| ToolError::msg(e.to_string()))?;
            let (gen_id, _) = guard
                .capture_worker_provenance()
                .map_err(|e| ToolError::msg(e.to_string()))?;
            Ok::<_, ToolError>(json!({
                "status": "provenance capture validated",
                "worker_generation": gen_id,
                "inputs_sha256": inputs_sha,
            }))
        })
        .await
        .map_err(|e| ToolError::msg(format!("provenance task failed: {e}")))??;
        serde_json::to_string(&summary).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Read a package file (`DESCRIPTION`, `NAMESPACE`, `R/*`, `man/*`, `tests/*`).
    #[tool]
    async fn editor_read_file(&self, rel_path: String) -> Result<String, ToolError> {
        validate_pkg_rel_path(&rel_path)?;
        let guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let target = guard.project_root.join(&rel_path);
        ensure_contained_path(&guard.project_root, &target)?;
        std::fs::read_to_string(&target).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Write a package file (`DESCRIPTION`, `NAMESPACE`, `R/*`, `man/*`, `tests/*`).
    #[tool]
    async fn editor_write_file(
        &self,
        rel_path: String,
        source: String,
    ) -> Result<String, ToolError> {
        validate_pkg_rel_path(&rel_path)?;
        let mut guard = self
            .engine
            .lock()
            .map_err(|_| ToolError::msg("engine mutex poisoned"))?;
        let target = guard.project_root.join(&rel_path);
        ensure_contained_path(&guard.project_root, &target)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ToolError::msg(e.to_string()))?;
        }
        ensure_contained_path(&guard.project_root, &target)?;
        let to_write = if rel_path.ends_with(".xr") {
            format_xr_source(&source).unwrap_or(source)
        } else {
            source
        };
        std::fs::write(&target, &to_write).map_err(|e| ToolError::msg(e.to_string()))?;
        if guard.active_buffer_id == rel_path {
            guard.source = to_write;
            guard.document_version = guard.document_version.saturating_add(1);
        }
        guard.buffers = xrcs_core::project::build_buffer_list(
            &guard.project_root,
            &guard.xrproj.editor_state.open_buffers,
        )
        .map_err(|e| ToolError::msg(e.to_string()))?;
        Ok(format!("wrote {rel_path}"))
    }

    /// Run multi-file static `xr check <pkg_dir>` across `DESCRIPTION`, `NAMESPACE`, and `R/`.
    #[tool]
    async fn package_check_all(&self) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let rep = tokio::task::spawn_blocking(move || {
            let root = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?
                .project_root
                .clone();
            xr_mcp::pkg_check::check_package_dir(&root).map_err(|e| ToolError::msg(e.to_string()))
        })
        .await
        .map_err(|e| ToolError::msg(format!("package check task failed: {e}")))??;
        serde_json::to_string(&rep).map_err(|e| ToolError::msg(e.to_string()))
    }

    /// Transpile, build `.tar.gz`, and run `R CMD check --as-cran --no-manual`.
    #[tool]
    async fn packager_check_as_cran(&self) -> Result<String, ToolError> {
        let engine = Arc::clone(&self.engine);
        let rep = tokio::task::spawn_blocking(move || {
            let root = engine
                .lock()
                .map_err(|_| ToolError::msg("engine mutex poisoned"))?
                .project_root
                .clone();
            xrcs_core::packager::run_cran_check_gate(&root)
                .map_err(|e| ToolError::msg(e.to_string()))
        })
        .await
        .map_err(|e| ToolError::msg(format!("cran check task failed: {e}")))??;
        if !rep.passed_zero_errors_warnings {
            return Err(ToolError::msg(format!(
                "R CMD check --as-cran failed (errors={}, warnings={}): {}",
                rep.errors_count, rep.warnings_count, rep.status_line
            )));
        }
        serde_json::to_string(&rep).map_err(|e| ToolError::msg(e.to_string()))
    }
}
