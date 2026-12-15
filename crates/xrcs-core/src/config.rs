//! AI provider auto-detection (`agy` / `devin` / `muse` / offline) and
//! per-project persistence in `.xr-harness/studio_config.json`.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use xrcs_protocol::{AiProviderProfile, ComponentId, ProviderKind, validate_provider_policy};

const STUDIO_CONFIG_REL: &str = ".xr-harness/studio_config.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedStudioConfig {
    version: u32,
    bindings: BTreeMap<ComponentId, AiProviderProfile>,
}

/// Resolves an executable on `PATH` or `$HOME/.local/bin` (zero hardcoded host paths).
#[must_use]
pub fn find_executable(name: &str) -> Option<PathBuf> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let local_cand = PathBuf::from(home).join(".local").join("bin").join(name);
        if local_cand.is_file() {
            return Some(local_cand);
        }
    }
    None
}

/// Auto-detects the best authenticated US AI CLI available on this machine
/// (`agy` -> `devin` -> `muse`), falling back to `xr Deterministic Engine`.
#[must_use]
pub fn detect_default_ai_profile() -> AiProviderProfile {
    if env::var_os("XRCS_FORCE_OFFLINE").is_some() {
        return AiProviderProfile::default();
    }
    if find_executable("agy").is_some() {
        return AiProviderProfile {
            id: "agy-cli".to_string(),
            label: "Antigravity CLI (US)".to_string(),
            kind: ProviderKind::AuthenticatedCli,
            endpoint: Some("agy".to_string()),
            model: "gemini-4-neon-medium".to_string(),
            api_key_env: None,
        };
    }
    if find_executable("devin").is_some() {
        return AiProviderProfile {
            id: "devin-cli".to_string(),
            label: "Devin CLI (US)".to_string(),
            kind: ProviderKind::AuthenticatedCli,
            endpoint: Some("devin".to_string()),
            model: "swe-2-flash-high".to_string(),
            api_key_env: None,
        };
    }
    if find_executable("muse").is_some() {
        return AiProviderProfile {
            id: "muse-cli".to_string(),
            label: "Muse Code CLI (US)".to_string(),
            kind: ProviderKind::AuthenticatedCli,
            endpoint: Some("muse".to_string()),
            model: "default".to_string(),
            api_key_env: None,
        };
    }
    AiProviderProfile::default()
}

/// Loads persisted component AI bindings from `.xr-harness/studio_config.json`,
/// or falls back to `fallback_profile` if no config exists yet.
#[must_use]
pub fn load_bindings(
    project_root: &Path,
    fallback_profile: &AiProviderProfile,
) -> BTreeMap<ComponentId, AiProviderProfile> {
    let mut bindings = BTreeMap::new();
    for id in ComponentId::ALL {
        bindings.insert(id, fallback_profile.clone());
    }

    let cfg_path = project_root.join(STUDIO_CONFIG_REL);
    if let Ok(raw) = fs::read_to_string(&cfg_path)
        && let Ok(parsed) = serde_json::from_str::<PersistedStudioConfig>(&raw)
    {
        for (id, prof) in parsed.bindings {
            if validate_provider_policy(&prof).is_ok() {
                bindings.insert(id, prof);
            }
        }
    }
    bindings
}

/// Saves component AI bindings to `<project_root>/.xr-harness/studio_config.json`.
pub fn save_bindings(
    project_root: &Path,
    bindings: &BTreeMap<ComponentId, AiProviderProfile>,
) -> anyhow::Result<()> {
    let cfg_path = project_root.join(STUDIO_CONFIG_REL);
    if let Some(parent) = cfg_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = PersistedStudioConfig {
        version: 1,
        bindings: bindings.clone(),
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&payload)?)?;
    Ok(())
}
