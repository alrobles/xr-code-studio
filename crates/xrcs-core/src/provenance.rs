//! Scientific reproducibility manifest `.xr-provenance.json` (`xr.provenance.v1`)
//! capturing project inputs, R package session hash, `.Random.seed`, DAG cells, and audit head.

use std::fs;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xr_worker::WorkerProvenance;

use crate::dag::ExecutedCellRecord;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RngProvenance {
    pub kind: String,
    pub seed_present: bool,
    pub seed_sha256: Option<String>,
    pub seed_head: Vec<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExecutedCellProvenance {
    pub cell_id: String,
    pub effective_sha256: String,
    pub exec_seq: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProvenanceManifestV1 {
    pub schema_version: String,
    pub project_name: String,
    pub xrproj_file: String,
    pub worker_generation: u64,
    pub inputs_sha256: String,
    pub r_version: String,
    pub package_session_sha256: String,
    pub loaded_packages: Vec<(String, String)>,
    pub rng_state: RngProvenance,
    pub executed_cells: Vec<ExecutedCellProvenance>,
    pub audit_head_sha256: String,
    pub manifest_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProvenanceVerification {
    pub valid: bool,
    pub manifest_sha256_matches: bool,
    pub inputs_sha256_matches: bool,
    pub audit_head_matches: bool,
    pub manifest_sha256: String,
}

fn collect_files_recursive(
    root: &Path,
    dir: &Path,
    include_all_files: bool,
    out: &mut Vec<(String, std::path::PathBuf)>,
) -> anyhow::Result<()> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.is_dir() {
            collect_files_recursive(root, &p, include_all_files, out)?;
        } else if p.is_file() {
            let ext = p.extension().and_then(|s| s.to_str());
            let keep = include_all_files || matches!(ext, Some("xr" | "R" | "r"));
            if keep && let Ok(rel) = p.strip_prefix(root) {
                out.push((rel.to_string_lossy().replace('\\', "/"), p));
            }
        }
    }
    Ok(())
}

pub fn compute_inputs_sha256(project_root: &Path) -> anyhow::Result<String> {
    let mut files = Vec::new();
    for fixed in ["xr.toml", "xr.lock", "DESCRIPTION", "NAMESPACE", "LICENSE"] {
        let p = project_root.join(fixed);
        if p.is_file() {
            files.push((fixed.to_string(), p));
        }
    }
    collect_files_recursive(project_root, &project_root.join("R"), false, &mut files)?;
    collect_files_recursive(project_root, &project_root.join("man"), true, &mut files)?;
    collect_files_recursive(project_root, &project_root.join("tests"), true, &mut files)?;
    collect_files_recursive(
        project_root,
        &project_root.join(".xr-harness/scratchpad"),
        false,
        &mut files,
    )?;
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    for (rel, path) in files {
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        let bytes = fs::read(&path)?;
        hasher.update(bytes);
        hasher.update(b"\0");
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn build_and_export_provenance(
    project_root: &Path,
    project_name: &str,
    xrproj_file_name: &str,
    worker_generation: u64,
    worker_prov: &WorkerProvenance,
    executed_cells_map: &std::collections::BTreeMap<String, ExecutedCellRecord>,
    audit_head_sha256: &str,
) -> anyhow::Result<ProvenanceManifestV1> {
    let inputs_sha256 = compute_inputs_sha256(project_root)?;
    let mut executed_cells: Vec<ExecutedCellProvenance> = executed_cells_map
        .iter()
        .map(|(cell_id, rec)| ExecutedCellProvenance {
            cell_id: cell_id.clone(),
            effective_sha256: rec.effective_sha256.clone(),
            exec_seq: rec.exec_seq,
        })
        .collect();
    executed_cells.sort_by_key(|c| c.exec_seq);

    let mut manifest = ProvenanceManifestV1 {
        schema_version: "xr.provenance.v1".to_string(),
        project_name: project_name.to_string(),
        xrproj_file: xrproj_file_name.to_string(),
        worker_generation,
        inputs_sha256,
        r_version: worker_prov.r_version.clone(),
        package_session_sha256: worker_prov.package_session_sha256.clone(),
        loaded_packages: worker_prov.loaded_packages.clone(),
        rng_state: RngProvenance {
            kind: worker_prov.rng_kind.clone(),
            seed_present: worker_prov.rng_seed_present,
            seed_sha256: worker_prov.rng_seed_sha256.clone(),
            seed_head: worker_prov.rng_seed_head.clone(),
        },
        executed_cells,
        audit_head_sha256: audit_head_sha256.to_string(),
        manifest_sha256: String::new(),
    };
    manifest.manifest_sha256 = compute_manifest_sha256(&manifest)?;

    let out_path = project_root.join(".xr-provenance.json");
    let tmp_path = project_root.join(".xr-provenance.json.tmp");
    fs::write(&tmp_path, serde_json::to_string_pretty(&manifest)?)
        .with_context(|| format!("failed to write {}", tmp_path.display()))?;
    fs::rename(&tmp_path, &out_path).with_context(|| {
        format!(
            "failed to rename {} to {}",
            tmp_path.display(),
            out_path.display()
        )
    })?;
    Ok(manifest)
}

pub fn verify_provenance_file(
    project_root: &Path,
    expected_audit_head: Option<&str>,
) -> anyhow::Result<ProvenanceVerification> {
    let path = project_root.join(".xr-provenance.json");
    let raw = fs::read_to_string(&path).with_context(|| format!("missing {}", path.display()))?;
    let manifest: ProvenanceManifestV1 = serde_json::from_str(&raw)?;
    let recomputed = compute_manifest_sha256(&manifest)?;
    let manifest_sha256_matches = recomputed == manifest.manifest_sha256;
    let current_inputs = compute_inputs_sha256(project_root)?;
    let inputs_sha256_matches = current_inputs == manifest.inputs_sha256;
    let audit_head_matches = expected_audit_head.is_none_or(|h| h == manifest.audit_head_sha256);
    Ok(ProvenanceVerification {
        valid: manifest_sha256_matches && inputs_sha256_matches && audit_head_matches,
        manifest_sha256_matches,
        inputs_sha256_matches,
        audit_head_matches,
        manifest_sha256: manifest.manifest_sha256,
    })
}

fn compute_manifest_sha256(m: &ProvenanceManifestV1) -> anyhow::Result<String> {
    let mut clone = m.clone();
    clone.manifest_sha256.clear();
    let canonical = serde_json::to_vec(&clone)?;
    Ok(hex::encode(Sha256::digest(&canonical)))
}
