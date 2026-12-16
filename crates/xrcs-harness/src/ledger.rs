//! Tamper-evident SHA-256 hash-chained audit ledger (`.xr-harness/audit_ledger.jsonl`)
//! recording every human and AI tool call side-by-side with code, `xr.lock`, and
//! diagnostic state hashes.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xrcs_core::StudioEngine;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLedgerEntry {
    pub seq: u64,
    pub timestamp_ms: u128,
    pub session_id: String,
    pub actor: String,
    pub event_kind: String,
    pub component: String,
    pub tool_name: String,
    pub tool_input: serde_json::Value,
    pub ok: bool,
    pub result_summary: String,
    pub active_file_sha256: String,
    pub xr_lock_sha256: Option<String>,
    pub diagnostic_codes: Vec<String>,
    pub dataframe_schemas_sha256: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mutated_files_sha256: BTreeMap<String, String>,
    pub prev_sha256: String,
    pub entry_sha256: String,
}

#[derive(Debug, Clone)]
pub struct AuditDraft {
    pub session_id: String,
    pub actor: String,
    pub event_kind: String,
    pub component: String,
    pub tool_name: String,
    pub tool_input: serde_json::Value,
    pub ok: bool,
    pub result_summary: String,
    pub mutated_files_sha256: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditVerificationReport {
    pub valid: bool,
    pub entries_checked: usize,
    pub head_sha256: String,
    pub tampered_seq: Option<u64>,
    pub error: Option<String>,
}

static LEDGER_LOCKS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

fn process_lock_for(path: &Path) -> Arc<Mutex<()>> {
    let key = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let map = LEDGER_LOCKS.get_or_init(|| Mutex::new(BTreeMap::new()));
    let mut guard = map.lock().expect("ledger lock registry");
    Arc::clone(guard.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

#[derive(Debug, Clone)]
pub struct ScientificAuditLedger {
    ledger_path: PathBuf,
    write_lock: Arc<Mutex<()>>,
}

impl ScientificAuditLedger {
    #[must_use]
    pub fn new(project_root: &Path) -> Self {
        let ledger_path = project_root.join(".xr-harness").join("audit_ledger.jsonl");
        let write_lock = process_lock_for(&ledger_path);
        Self {
            ledger_path,
            write_lock,
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.ledger_path
    }

    /// Appends a sealed hash-chained entry capturing current `.xr` source, `xr.lock`,
    /// diagnostic codes, and `DataFrame` schemas.
    pub fn append(
        &self,
        draft: AuditDraft,
        engine: &StudioEngine,
    ) -> anyhow::Result<AuditLedgerEntry> {
        if let Some(parent) = self.ledger_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let _mem_guard = self.write_lock.lock().expect("ledger mutex");
        let lock_path = self.ledger_path.with_extension("jsonl.lock");
        let lock_file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .with_context(|| format!("failed to open lock {}", lock_path.display()))?;
        lock_file
            .lock()
            .with_context(|| format!("failed to lock {}", lock_path.display()))?;

        let existing = self.read_entries()?;
        let (seq, prev_sha256) = match existing.last() {
            Some(last) => (last.seq + 1, last.entry_sha256.clone()),
            None => (1, "0".repeat(64)),
        };

        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);

        let active_file_sha256 = sha256_hex(engine.source.as_bytes());
        let xr_lock_path = engine.project_root.join("xr.lock");
        let xr_lock_sha256 = if xr_lock_path.is_file() {
            let bytes = fs::read(&xr_lock_path)?;
            Some(sha256_hex(&bytes))
        } else {
            None
        };

        let (diagnostics, _, _, dataframes, _) = engine.analyze();
        let diagnostic_codes: Vec<String> = diagnostics.iter().map(|d| d.code.clone()).collect();
        let df_json = serde_json::to_vec(&dataframes)?;
        let dataframe_schemas_sha256 = sha256_hex(&df_json);

        let mut entry = AuditLedgerEntry {
            seq,
            timestamp_ms,
            session_id: draft.session_id,
            actor: draft.actor,
            event_kind: draft.event_kind,
            component: draft.component,
            tool_name: draft.tool_name,
            tool_input: draft.tool_input,
            ok: draft.ok,
            result_summary: draft.result_summary,
            active_file_sha256,
            xr_lock_sha256,
            diagnostic_codes,
            dataframe_schemas_sha256,
            mutated_files_sha256: draft.mutated_files_sha256,
            prev_sha256,
            entry_sha256: String::new(),
        };
        entry.entry_sha256 = compute_entry_hash(&entry)?;

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.ledger_path)
            .with_context(|| format!("failed to open {}", self.ledger_path.display()))?;
        let line = serde_json::to_string(&entry)?;
        writeln!(file, "{line}")?;
        file.sync_data()?;
        Ok(entry)
    }

    pub fn read_entries(&self) -> anyhow::Result<Vec<AuditLedgerEntry>> {
        if !self.ledger_path.is_file() {
            return Ok(Vec::new());
        }
        let file = fs::File::open(&self.ledger_path)?;
        let reader = BufReader::new(file);
        let mut out = Vec::new();
        for (idx, line) in reader.lines().enumerate() {
            let raw = line?;
            if raw.trim().is_empty() {
                continue;
            }
            let entry: AuditLedgerEntry = serde_json::from_str(&raw).with_context(|| {
                format!(
                    "corrupt JSON in {} at line {}",
                    self.ledger_path.display(),
                    idx + 1
                )
            })?;
            out.push(entry);
        }
        Ok(out)
    }

    pub fn verify_chain(&self) -> anyhow::Result<AuditVerificationReport> {
        let _mem_guard = self.write_lock.lock().expect("ledger mutex");
        let _lock_file = if self.ledger_path.is_file() {
            let lock_path = self.ledger_path.with_extension("jsonl.lock");
            if let Some(parent) = lock_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let f = OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&lock_path)
                .with_context(|| format!("failed to open lock {}", lock_path.display()))?;
            f.lock()
                .with_context(|| format!("failed to lock {}", lock_path.display()))?;
            Some(f)
        } else {
            None
        };
        let entries = match self.read_entries() {
            Ok(e) => e,
            Err(err) => {
                return Ok(AuditVerificationReport {
                    valid: false,
                    entries_checked: 0,
                    head_sha256: "0".repeat(64),
                    tampered_seq: Some(1),
                    error: Some(err.to_string()),
                });
            }
        };

        let mut expected_prev = "0".repeat(64);

        for (checked, entry) in entries.iter().enumerate() {
            let expected_seq = (checked + 1) as u64;
            if entry.seq != expected_seq {
                return Ok(AuditVerificationReport {
                    valid: false,
                    entries_checked: checked,
                    head_sha256: expected_prev,
                    tampered_seq: Some(entry.seq),
                    error: Some(format!(
                        "non-contiguous seq {} (expected {expected_seq})",
                        entry.seq
                    )),
                });
            }
            if entry.prev_sha256 != expected_prev {
                return Ok(AuditVerificationReport {
                    valid: false,
                    entries_checked: checked,
                    head_sha256: expected_prev,
                    tampered_seq: Some(entry.seq),
                    error: Some(format!("broken prev_sha256 at seq {}", entry.seq)),
                });
            }
            let recomputed = compute_entry_hash(entry)?;
            if entry.entry_sha256 != recomputed {
                return Ok(AuditVerificationReport {
                    valid: false,
                    entries_checked: checked,
                    head_sha256: expected_prev,
                    tampered_seq: Some(entry.seq),
                    error: Some(format!(
                        "entry_sha256 mismatch at seq {} (tampered payload)",
                        entry.seq
                    )),
                });
            }
            expected_prev = entry.entry_sha256.clone();
        }

        Ok(AuditVerificationReport {
            valid: true,
            entries_checked: entries.len(),
            head_sha256: expected_prev,
            tampered_seq: None,
            error: None,
        })
    }

    pub fn export_provenance_markdown(&self, project_root: &Path) -> anyhow::Result<String> {
        let entries = self.read_entries()?;
        let verify = self.verify_chain()?;
        let mut md = String::new();
        md.push_str("# `xr-code-studio` — Bitácora de Auditoría y Proveniencia Científica\n\n");
        md.push_str(&format!(
            "- **Proyecto:** `{}`\n",
            project_root
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("workspace")
        ));
        md.push_str(&format!(
            "- **Integridad SHA-256:** `{}` ({} eventos, head `{}`)\n\n",
            if verify.valid { "VALID" } else { "TAMPERED" },
            verify.entries_checked,
            &verify.head_sha256[..16.min(verify.head_sha256.len())]
        ));
        md.push_str("| Seq | Actor | Componente | Herramienta | OK | Diagnósticos | `.xr` SHA-256 (prefix) | Resumen |\n");
        md.push_str("|---:|---|---|---|:---:|---|---|---|\n");
        for e in &entries {
            let diags = if e.diagnostic_codes.is_empty() {
                "0".to_string()
            } else {
                e.diagnostic_codes.join(",")
            };
            let sha_prefix = &e.active_file_sha256[..12.min(e.active_file_sha256.len())];
            let summary = e.result_summary.replace('|', "\\|").replace('\n', " ");
            md.push_str(&format!(
                "| {} | `{}` | `{}` | `{}` | {} | `{}` | `{}` | {} |\n",
                e.seq,
                e.actor,
                e.component,
                e.tool_name,
                if e.ok { "yes" } else { "no" },
                diags,
                sha_prefix,
                summary
            ));
        }
        Ok(md)
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn compute_entry_hash(entry: &AuditLedgerEntry) -> anyhow::Result<String> {
    #[derive(Serialize)]
    struct Canonical<'a> {
        seq: u64,
        timestamp_ms: u128,
        session_id: &'a str,
        actor: &'a str,
        event_kind: &'a str,
        component: &'a str,
        tool_name: &'a str,
        tool_input: &'a serde_json::Value,
        ok: bool,
        result_summary: &'a str,
        active_file_sha256: &'a str,
        xr_lock_sha256: &'a Option<String>,
        diagnostic_codes: &'a [String],
        dataframe_schemas_sha256: &'a str,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        mutated_files_sha256: &'a BTreeMap<String, String>,
        prev_sha256: &'a str,
    }
    let payload = Canonical {
        seq: entry.seq,
        timestamp_ms: entry.timestamp_ms,
        session_id: &entry.session_id,
        actor: &entry.actor,
        event_kind: &entry.event_kind,
        component: &entry.component,
        tool_name: &entry.tool_name,
        tool_input: &entry.tool_input,
        ok: entry.ok,
        result_summary: &entry.result_summary,
        active_file_sha256: &entry.active_file_sha256,
        xr_lock_sha256: &entry.xr_lock_sha256,
        diagnostic_codes: &entry.diagnostic_codes,
        dataframe_schemas_sha256: &entry.dataframe_schemas_sha256,
        mutated_files_sha256: &entry.mutated_files_sha256,
        prev_sha256: &entry.prev_sha256,
    };
    let bytes = serde_json::to_vec(&payload)?;
    Ok(sha256_hex(&bytes))
}
