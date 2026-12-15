//! Component action dispatch for `StudioEngine` intent execution.

use std::fs;

use xr_diagnostic::{Certainty, FixApplicability, validate_and_apply_fix};
use xr_mcp::{check_source_with_bindings, check_source_with_timings};
use xr_pkg::XrLockfile;
use xr_transpile::format_xr_source;
use xrcs_protocol::{ComponentId, StepResult};

use crate::StudioEngine;
use crate::analysis::metadata_from_inferred;
use crate::packager::build_cran_package;

impl StudioEngine {
    pub(crate) fn execute_step(
        &mut self,
        step: usize,
        component: ComponentId,
        action: &str,
        args: &serde_json::Value,
    ) -> anyhow::Result<StepResult> {
        match action {
            "apply_safe_fixes" => {
                let path_str = self.active_file.to_string_lossy().to_string();
                let (diags, _) =
                    check_source_with_timings(&path_str, &self.source, self.document_version);
                let mut applied = 0usize;
                let mut current = self.source.clone();
                for d in &diags {
                    if d.facts.certainty != Certainty::ProvenClosedProfile {
                        continue;
                    }
                    if let Some(fix) = d
                        .fixes
                        .iter()
                        .find(|f| f.applicability == FixApplicability::MachineApplicable)
                        && let Ok(patched) =
                            validate_and_apply_fix(&current, fix, d.facts.certainty)
                    {
                        current = patched;
                        applied += 1;
                    }
                }
                if applied > 0 {
                    self.update_source(current)?;
                }
                Ok(StepResult {
                    step,
                    component,
                    action: action.to_string(),
                    ok: true,
                    message: format!("Applied {applied} trivia-safe fix(es)"),
                    artifact_path: None,
                })
            }
            "format_buffer" => {
                let formatted = format_xr_source(&self.source)?;
                let changed = formatted != self.source;
                if changed {
                    self.update_source(formatted)?;
                }
                Ok(StepResult {
                    step,
                    component,
                    action: action.to_string(),
                    ok: true,
                    message: if changed {
                        "Formatted active .xr buffer via lossless CST".to_string()
                    } else {
                        "Active .xr buffer already formatted".to_string()
                    },
                    artifact_path: Some(self.active_file.to_string_lossy().to_string()),
                })
            }
            "check_diagnostics" => {
                let path_str = self.active_file.to_string_lossy();
                let (diags, timings) =
                    check_source_with_timings(&path_str, &self.source, self.document_version);
                Ok(StepResult {
                    step,
                    component,
                    action: action.to_string(),
                    ok: diags.is_empty(),
                    message: format!("{} diagnostic(s) in {} µs", diags.len(), timings.total_us),
                    artifact_path: None,
                })
            }
            "verify_lockfile" => {
                let lock_path = self.project_root.join("xr.lock");
                if !lock_path.is_file() {
                    return Ok(StepResult {
                        step,
                        component,
                        action: action.to_string(),
                        ok: false,
                        message: "xr.lock not found in project root".to_string(),
                        artifact_path: None,
                    });
                }
                let raw = fs::read_to_string(&lock_path)?;
                let lock = XrLockfile::from_toml_str(&raw)?;
                lock.validate()?;
                Ok(StepResult {
                    step,
                    component,
                    action: action.to_string(),
                    ok: true,
                    message: format!("xr.lock valid ({} package(s))", lock.packages.len()),
                    artifact_path: Some(lock_path.to_string_lossy().to_string()),
                })
            }
            "inspect_schemas" => {
                let path_str = self.active_file.to_string_lossy();
                let (_, _, inferred) =
                    check_source_with_bindings(&path_str, &self.source, self.document_version);
                let (dataframes, _) = metadata_from_inferred(&inferred);
                Ok(StepResult {
                    step,
                    component,
                    action: action.to_string(),
                    ok: true,
                    message: format!("Extracted {} DataFrame schema(s)", dataframes.len()),
                    artifact_path: None,
                })
            }
            "build_cran" => {
                let tarball = args
                    .get("tarball")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let report = build_cran_package(&self.project_root, tarball)?;
                let artifact = report
                    .tarball_path
                    .clone()
                    .unwrap_or_else(|| report.cran_output_root.clone());
                let msg = format!(
                    "CRAN build ready ({} .xr transpiled, lock={}, diags={})",
                    report.transpiled_files, report.lockfile_verified, report.diagnostics_count
                );
                self.last_package_report = Some(report);
                Ok(StepResult {
                    step,
                    component,
                    action: action.to_string(),
                    ok: true,
                    message: msg,
                    artifact_path: Some(artifact),
                })
            }
            _ => Ok(StepResult {
                step,
                component,
                action: action.to_string(),
                ok: true,
                message: format!("Snapshot inspected for {}", component.as_str()),
                artifact_path: None,
            }),
        }
    }
}
