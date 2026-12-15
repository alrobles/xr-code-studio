//! Static cell extraction, inferred metadata summaries, and component snapshots for `xrcs-core`.

use serde_json::json;
use xr_diagnostic::DiagnosticIr;
use xr_mcp::CheckTimings;
use xr_types::XrType;
use xrcs_protocol::{ComponentActionSpec, ComponentId, ComponentSnapshot};

use crate::{CellSummary, DataFrameSummary, EnvBindingSummary, StudioEngine};

pub(crate) fn build_component_snapshots(
    engine: &StudioEngine,
    diagnostics: &[DiagnosticIr],
    timings: CheckTimings,
    cells: &[CellSummary],
    dataframes: &[DataFrameSummary],
    env_bindings: &[EnvBindingSummary],
) -> Vec<ComponentSnapshot> {
    ComponentId::ALL
        .iter()
        .map(|&id| {
            let ai_binding = engine
                .ai_bindings
                .get(&id)
                .cloned()
                .unwrap_or_default();
            match id {
                ComponentId::EditorBuffer => ComponentSnapshot {
                    id,
                    title: "Editor & Cell DAG (.xr)".to_string(),
                    ai_binding,
                    summary: format!(
                        "{} cells · {} diagnostics · {} µs",
                        cells.len(),
                        diagnostics.len(),
                        timings.total_us
                    ),
                    actions: vec![
                        action_spec("check_diagnostics", "Run static xr typecheck", false),
                        action_spec("format_buffer", "Format active .xr file via CST", true),
                        action_spec("apply_safe_fixes", "Apply machine-applicable fixes", true),
                    ],
                    payload: json!({
                        "active_file": engine.active_file.file_name().and_then(|s| s.to_str()).unwrap_or("analysis.xr"),
                        "cells": cells,
                        "diagnostics_count": diagnostics.len(),
                        "timings": timings,
                    }),
                },
                ComponentId::DataExplorer => ComponentSnapshot {
                    id,
                    title: "DataFrame & RowSchema Explorer".to_string(),
                    ai_binding,
                    summary: format!("{} static DataFrame schemas", dataframes.len()),
                    actions: vec![action_spec(
                        "inspect_schemas",
                        "Extract static DataFrame<{...}> columns",
                        false,
                    )],
                    payload: json!({ "dataframes": dataframes }),
                },
                ComponentId::PlotDeck => ComponentSnapshot {
                    id,
                    title: "Plot & Artifact Deck".to_string(),
                    ai_binding,
                    summary: if engine.plots.is_empty() {
                        "Ready for out-of-process SVG figure capture".to_string()
                    } else {
                        format!("{} SVG plot(s) captured", engine.plots.len())
                    },
                    actions: vec![action_spec(
                        "inspect_snapshot",
                        "List tracked SVG plots",
                        false,
                    )],
                    payload: json!({
                        "count": engine.plots.len(),
                        "latest_path": engine.plots.last().map(|p| &p.file_path),
                    }),
                },
                ComponentId::EnvInspector => ComponentSnapshot {
                    id,
                    title: "Environment Inspector (PROMSXP-safe)".to_string(),
                    ai_binding,
                    summary: format!("{} static bindings (0% libR)", env_bindings.len()),
                    actions: vec![action_spec(
                        "inspect_snapshot",
                        "Inspect lexical bindings without forcing promises",
                        false,
                    )],
                    payload: json!({ "bindings": env_bindings }),
                },
                ComponentId::ReplConsole => ComponentSnapshot {
                    id,
                    title: "Out-of-Process R Worker Console".to_string(),
                    ai_binding,
                    summary: "Isolated Rscript --vanilla subprocess boundary".to_string(),
                    actions: vec![action_spec(
                        "inspect_snapshot",
                        "Check worker boundary status",
                        false,
                    )],
                    payload: json!({ "in_process_libr": false }),
                },
                ComponentId::ProjectPackager => {
                    let summary = match &engine.last_package_report {
                        Some(rep) => format!(
                            "CRAN ready ({} .xr transpiled, lock={})",
                            rep.transpiled_files, rep.lockfile_verified
                        ),
                        None => "CRAN & xr.lock Packager ready".to_string(),
                    };
                    ComponentSnapshot {
                        id,
                        title: "CRAN & xr.lock Packager".to_string(),
                        ai_binding,
                        summary,
                        actions: vec![
                            action_spec("verify_lockfile", "Validate canonical xr.lock", false),
                            action_spec("build_cran", "Transpile & build CRAN package", true),
                        ],
                        payload: json!({ "last_report": engine.last_package_report }),
                    }
                }
            }
        })
        .collect()
}

fn action_spec(action: &str, description: &str, mutates_workspace: bool) -> ComponentActionSpec {
    ComponentActionSpec {
        action: action.to_string(),
        description: description.to_string(),
        mutates_workspace,
    }
}

pub(crate) fn extract_cells(source: &str) -> Vec<CellSummary> {
    let mut cells = Vec::new();
    let lines: Vec<&str> = source.lines().collect();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# %%") {
            let line_no = idx + 1;
            if let Some(prev) = cells.last_mut() {
                let prev_cell: &mut CellSummary = prev;
                prev_cell.end_line = line_no.saturating_sub(1);
            }
            let id = if rest.trim().is_empty() {
                format!("cell_{}", cells.len() + 1)
            } else {
                rest.trim().to_string()
            };
            cells.push(CellSummary {
                id,
                start_line: line_no,
                end_line: lines.len(),
            });
        }
    }
    cells
}

pub(crate) fn metadata_from_inferred(
    inferred_bindings: &[(String, XrType)],
) -> (Vec<DataFrameSummary>, Vec<EnvBindingSummary>) {
    let mut dataframes = Vec::new();
    let mut bindings = Vec::new();

    for (name, ty) in inferred_bindings {
        if let XrType::DataFrame(schema) = ty {
            let cols = schema
                .fields
                .iter()
                .map(|(col, col_ty)| (col.clone(), col_ty.display_name()))
                .collect();
            dataframes.push(DataFrameSummary {
                binding: name.clone(),
                columns: cols,
                open_row: schema.open_row_var.is_some(),
            });
        }
        bindings.push(EnvBindingSummary {
            name: name.clone(),
            annotation: Some(ty.detailed_schema_name()),
            eval_state: "static_inferred".to_string(),
        });
    }

    (dataframes, bindings)
}
