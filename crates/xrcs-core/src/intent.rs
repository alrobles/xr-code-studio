//! Bilingual (ES/EN) multimodal intent planner for text and voice commands.

use serde_json::json;
use xrcs_protocol::{ActionPlan, ComponentId, IntentRequest, PlannedAction};

/// Compiles a natural-language or voice-transcript request into an auditable
/// sequence of typed component actions (`ActionPlan`).
#[must_use]
pub fn plan_intent(req: &IntentRequest, provider_used: &str) -> ActionPlan {
    let lower = req.utterance.to_ascii_lowercase();
    let mut steps = Vec::new();

    let wants_refactor = lower.contains("refactor")
        || lower.contains("multifile")
        || lower.contains("multi-archivo");
    let wants_as_cran = lower.contains("as-cran") || lower.contains("--as-cran");
    let wants_package = !wants_as_cran
        && (lower.contains("empaquet")
            || lower.contains("packag")
            || lower.contains("cran")
            || lower.contains("tarball")
            || lower.contains("build"));
    let wants_format = lower.contains("format") || lower.contains("formate");
    let wants_fix = lower.contains("fix") || lower.contains("corrig") || lower.contains("repar");
    let wants_check = lower.contains("check")
        || lower.contains("revis")
        || lower.contains("diagn")
        || lower.contains("analiz");
    let wants_lock = lower.contains("lock") || lower.contains("integr");
    let wants_data = lower.contains("data") || lower.contains("tabla") || lower.contains("column");

    if wants_refactor {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::EditorBuffer,
            action: "refactor_multifile".to_string(),
            args: json!({}),
            rationale: "Refactor multi-file R package sources and validate NAMESPACE/DESCRIPTION"
                .to_string(),
            requires_confirmation: true,
        });
    }

    if wants_as_cran {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::ProjectPackager,
            action: "check_as_cran".to_string(),
            args: json!({}),
            rationale: "Build tarball and run R CMD check --as-cran --no-manual".to_string(),
            requires_confirmation: true,
        });
    }

    if wants_fix {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::EditorBuffer,
            action: "apply_safe_fixes".to_string(),
            args: json!({}),
            rationale: "Apply machine-applicable trivia-safe fixes to active .xr buffer"
                .to_string(),
            requires_confirmation: false,
        });
    }

    if wants_format {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::EditorBuffer,
            action: "format_buffer".to_string(),
            args: json!({}),
            rationale: "Format active .xr buffer via lossless CST formatter".to_string(),
            requires_confirmation: false,
        });
    }

    if wants_check || wants_package {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::EditorBuffer,
            action: "check_diagnostics".to_string(),
            args: json!({}),
            rationale: "Run static xr-syntax -> xr-hir -> xr-types check".to_string(),
            requires_confirmation: false,
        });
    }

    if wants_lock || wants_package {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::ProjectPackager,
            action: "verify_lockfile".to_string(),
            args: json!({}),
            rationale: "Verify canonical xr.lock SHA-256 invariants".to_string(),
            requires_confirmation: false,
        });
    }

    if wants_data {
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::DataExplorer,
            action: "inspect_schemas".to_string(),
            args: json!({}),
            rationale: "Extract static DataFrame<{...}> RowSchemas".to_string(),
            requires_confirmation: false,
        });
    }

    if wants_package {
        let tarball = lower.contains("tarball") || lower.contains("tar.gz");
        steps.push(PlannedAction {
            step: steps.len() + 1,
            component: ComponentId::ProjectPackager,
            action: "build_cran".to_string(),
            args: json!({ "tarball": tarball }),
            rationale: "Transpile .xr sources to CRAN-compatible .R package".to_string(),
            requires_confirmation: true,
        });
    }

    if steps.is_empty() {
        let target = req.target_component.unwrap_or(ComponentId::EditorBuffer);
        steps.push(PlannedAction {
            step: 1,
            component: target,
            action: "inspect_snapshot".to_string(),
            args: json!({}),
            rationale: "Inspect component state and static diagnostics".to_string(),
            requires_confirmation: false,
        });
    }

    ActionPlan {
        modality: req.modality,
        utterance: req.utterance.clone(),
        provider_used: provider_used.to_string(),
        steps,
    }
}
