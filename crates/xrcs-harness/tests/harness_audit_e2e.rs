//! E2E tests for `xrcs-harness`: side-by-side Human <-> AI tool execution via
//! `strands::Agent`, `SessionManager` persistence, and tamper-evident SHA-256 ledger.

use std::fs;
use std::sync::{Arc, Mutex};

use serde_json::json;
use xrcs_core::StudioEngine;
use xrcs_harness::StudioHarness;
use xrcs_protocol::IntentModality;

#[tokio::test]
async fn side_by_side_human_and_agent_hash_chained_audit() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let engine = Arc::new(Mutex::new(
        StudioEngine::init_demo(tmp.path()).expect("init demo"),
    ));
    let harness = StudioHarness::new(Arc::clone(&engine), "lab-session-01");

    // 1. Human edits code via Web UI tool, introducing a column typo (XR0201)
    let bad_code = concat!(
        "# %% ingest\n",
        "df <: DataFrame<{ mpg: Numeric!na, wt: Numeric!na }> <- mtcars\n",
        "bad_col <- df$mpgg\n",
    );
    let human_entry = harness
        .invoke_human_tool(
            "editor_update_source",
            json!({ "source": bad_code }),
            "web-ui",
        )
        .await
        .expect("human update");
    assert_eq!(human_entry.seq, 1);
    assert_eq!(human_entry.actor, "human:web-ui");
    assert!(
        human_entry.diagnostic_codes.contains(&"XR0201".to_string()),
        "expected XR0201 in {:?}",
        human_entry.diagnostic_codes
    );

    // 2. AI Co-Scientist fixes typo, formats, verifies xr.lock, and builds CRAN package
    let receipt = harness
        .invoke_coscientist(
            "corrige errores, formatea el código y empaqueta el proyecto para CRAN",
            IntentModality::VoiceTranscript,
            None,
        )
        .await
        .expect("coscientist turn");

    assert!(
        receipt.executed_entries.len() >= 4,
        "expected >= 4 tool entries, got {}",
        receipt.executed_entries.len()
    );
    assert!(receipt.executed_entries.iter().all(|e| e.ok));
    assert!(receipt.verification.valid);

    {
        let guard = engine.lock().unwrap();
        let (diags, _, _, _, _) = guard.analyze();
        assert!(
            diags.is_empty(),
            "expected 0 diagnostics after fix: {diags:#?}"
        );
    }

    let cran_r = tmp
        .path()
        .with_file_name(format!(
            "{}-cran",
            tmp.path().file_name().and_then(|s| s.to_str()).unwrap()
        ))
        .join("R/analysis.R");
    assert!(cran_r.is_file(), "missing CRAN output {}", cran_r.display());

    // 3. SessionManager persisted session state under .xr-harness/sessions
    let harness2 = StudioHarness::new(Arc::clone(&engine), "lab-session-01");
    assert!(!harness2.list_sessions().unwrap().is_empty());

    // 4. Cryptographic tamper detection on audit_ledger.jsonl
    let verify_ok = harness.ledger.verify_chain().unwrap();
    assert!(verify_ok.valid);
    assert!(verify_ok.entries_checked >= 5);

    let ledger_path = harness.ledger.path();
    let original = fs::read_to_string(ledger_path).unwrap();
    let tampered = original.replacen("human:web-ui", "human:evil-ui", 1);
    fs::write(ledger_path, tampered).unwrap();

    let verify_bad = harness.ledger.verify_chain().unwrap();
    assert!(!verify_bad.valid);
    assert_eq!(verify_bad.tampered_seq, Some(1));
}
