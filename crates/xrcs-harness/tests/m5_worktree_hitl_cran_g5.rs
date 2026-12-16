//! Gate G5 E2E tests: offline `0444` CAS -> `.xr/library/`, isolated multi-agent
//! `git worktree` + dedicated `xr-worker`, `strands-rs` `HumanInTheLoop` + STT,
//! side-by-side multi-file refactoring, and `R CMD check --as-cran` with 0 errors/warnings.

use std::fs;
use std::sync::{Arc, Mutex};

use xr_mcp::pkg_check::check_package_dir;
use xr_pkg::{CasStore, LockedPackage, XrLockfile, materialize_offline_library};
use xr_worker::find_rscript_bin;
use xrcs_core::StudioEngine;
use xrcs_core::stt::{SttRequest, transcribe_push_to_talk};
use xrcs_harness::StudioHarness;
use xrcs_harness::hitl::HitlMode;
use xrcs_harness::sandbox::AgentWorktreePool;
use xrcs_protocol::{AiProviderProfile, IntentModality, PolicyError, ProviderKind};

#[test]
fn m5_offline_cas_materialization_and_multifile_check() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cas_dir = tmp.path().join("cas");
    let cas = CasStore::new(&cas_dir);

    let dep_src = tmp.path().join("dep-src");
    fs::create_dir_all(dep_src.join("helperpkg/R")).unwrap();
    fs::write(
        dep_src.join("helperpkg/DESCRIPTION"),
        "Package: helperpkg\nVersion: 0.1.0\nTitle: Helper\nDescription: Helper.\nLicense: MIT\n",
    )
    .unwrap();
    fs::write(dep_src.join("helperpkg/NAMESPACE"), "export(scale2)\n").unwrap();
    fs::write(
        dep_src.join("helperpkg/R/scale.R"),
        "scale2 <- function(x) x * 2\n",
    )
    .unwrap();

    let tgz = tmp.path().join("helperpkg_0.1.0.tar.gz");
    let (_, _, tgz_bytes) = xr_pkg::build_dual_xran_tarball(&dep_src.join("helperpkg")).unwrap();
    fs::write(&tgz, tgz_bytes).unwrap();
    let entry = cas
        .ingest_tarball_file("helperpkg", "0.1.0", &tgz, "noarch")
        .unwrap();

    let proj = tmp.path().join("pkg");
    let mut engine = StudioEngine::init_demo(&proj).unwrap();
    fs::write(
        proj.join("DESCRIPTION"),
        "Package: xrsample\nType: Package\nTitle: Demo\nVersion: 0.1.0\nDescription: Demo.\nLicense: MIT\nImports: helperpkg, stats, datasets\n",
    )
    .unwrap();
    fs::write(
        proj.join("NAMESPACE"),
        "export(clean_mpg)\nimportFrom(helperpkg, scale2)\n",
    )
    .unwrap();
    let lock = XrLockfile {
        lock_version: 1,
        packages: vec![LockedPackage {
            name: "helperpkg".to_string(),
            version: "0.1.0".to_string(),
            source: Some("cran".to_string()),
            source_tarball_sha256: entry.tarball_sha256,
            d_xr_sha256: None,
            tree_sha256: None,
            audit_sha256: None,
            signer_pubkey: None,
            ed25519_signature: None,
        }],
    };
    fs::write(proj.join("xr.lock"), lock.to_toml_pretty().unwrap()).unwrap();
    engine
        .update_source("clean_mpg <- function(x = 1) {\n  helperpkg::scale2(x)\n}\n".to_string())
        .unwrap();

    let mat = materialize_offline_library(&proj, &cas, None).unwrap();
    assert_eq!(mat.materialized_packages.len(), 1);
    let rep = check_package_dir(&proj).unwrap();
    assert!(rep.diagnostics.is_empty(), "{:?}", rep.diagnostics);
    assert_eq!(rep.materialized_packages, vec!["helperpkg"]);

    cas.unfreeze_cas_for_cleanup().unwrap();
}

#[tokio::test]
async fn gate_g5_isolated_worktree_hitl_stt_refactor_and_as_cran() {
    assert!(
        find_rscript_bin().is_some(),
        "Gate G5 requires Rscript on PATH"
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let engine = Arc::new(Mutex::new(
        StudioEngine::init_demo(tmp.path()).expect("init demo"),
    ));
    let harness = StudioHarness::new(Arc::clone(&engine), "g5-session");
    let pool = AgentWorktreePool::new(
        Arc::clone(&engine),
        harness.ledger.clone(),
        harness.hitl.clone(),
        "g5-session",
    );

    // 1. STT policy check: reject prohibited Chinese STT model, allow offline/US STT
    let bad_stt = transcribe_push_to_talk(&SttRequest {
        provider: AiProviderProfile {
            id: "bad-stt".to_string(),
            label: "Bad".to_string(),
            kind: ProviderKind::LocalOpenAiCompatible,
            endpoint: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "qwen-audio-asr".to_string(),
            api_key_env: None,
        },
        transcript_hint: Some("refactor".to_string()),
        audio_wav_base64: None,
        language: None,
    })
    .expect_err("must reject prohibited Chinese STT model");
    assert!(matches!(
        bad_stt.downcast_ref::<PolicyError>(),
        Some(PolicyError::ProhibitedChineseAi(_))
    ));

    let stt_ok = transcribe_push_to_talk(&SttRequest {
        provider: AiProviderProfile::default(),
        transcript_hint: Some("refactoriza multi-archivo R/utils.xr y R/analysis.xr".to_string()),
        audio_wav_base64: None,
        language: Some("es".to_string()),
    })
    .expect("offline STT");

    // 2. Worker isolation: human vs sandbox xr-worker
    {
        let mut guard = engine.lock().unwrap();
        guard.eval_repl("human_only <- 101L").expect("human repl");
    }
    let wt_info = pool
        .create_sandbox("agent-refactor")
        .expect("create sandbox");
    assert!(std::path::Path::new(&wt_info.path).is_dir());
    harness.hitl.set_mode(HitlMode::Disabled);
    pool.eval_in_sandbox_worker("agent-refactor", "agent_only <- 999L")
        .expect("sandbox repl");
    {
        let mut guard = engine.lock().unwrap();
        let human_env = guard.inspect_live_env().expect("inspect human env");
        assert!(human_env.iter().any(|b| b.name == "human_only"));
        assert!(!human_env.iter().any(|b| b.name == "agent_only"));
    }

    // 3. HITL AutoDenyAudited blocks mutating refactor inside sandbox & seals denial in ledger
    harness.hitl.set_mode(HitlMode::AutoDenyAudited);
    let _denied = pool
        .run_agent_in_sandbox(
            "agent-refactor",
            &stt_ok.transcript,
            IntentModality::VoiceTranscript,
            None,
        )
        .await
        .expect("agent turn completes even when HITL denies tool");
    assert!(
        !std::path::Path::new(&wt_info.path)
            .join("R/utils.xr")
            .exists(),
        "denied HITL must block editor_write_file"
    );

    // 4. HITL WebApprovalQueue approves mutating tools concurrently via human decision
    harness.hitl.set_mode(HitlMode::WebApprovalQueue);
    let hitl_approver = harness.hitl.clone();
    let stop_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_clone = Arc::clone(&stop_flag);
    let approver_task = tokio::spawn(async move {
        while !stop_clone.load(std::sync::atomic::Ordering::Relaxed) {
            for p in hitl_approver.pending_prompts() {
                hitl_approver.decide(&p.id, true);
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
    });

    let approved_receipt = pool
        .run_agent_in_sandbox(
            "agent-refactor",
            &stt_ok.transcript,
            IntentModality::VoiceTranscript,
            None,
        )
        .await
        .expect("approved multi-file refactor in sandbox");
    stop_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = approver_task.await;
    assert!(
        approved_receipt.executed_entries.iter().all(|e| e.ok),
        "{:#?}",
        approved_receipt.executed_entries
    );

    // Main workspace must remain untouched before promotion
    assert!(!tmp.path().join("R/utils.xr").exists());
    let diff = pool.diff_sandbox("agent-refactor").expect("diff sandbox");
    assert_eq!(diff.errors_count, 0);
    assert!(diff.git_status.contains("utils.xr"));

    // 5. Promote sandbox -> main workspace and run R CMD check --as-cran (0 errors, 0 warnings)
    harness.hitl.set_mode(HitlMode::AutoApproveAudited);
    let promo = pool
        .promote_sandbox("agent-refactor")
        .expect("promote sandbox");
    assert!(!promo.promoted_files.is_empty());
    assert!(tmp.path().join("R/utils.xr").is_file());

    let cran_rep = xrcs_core::packager::run_cran_check_gate(tmp.path())
        .expect("run R CMD check --as-cran gate");
    assert!(
        cran_rep.passed_zero_errors_warnings,
        "R CMD check --as-cran failed: {cran_rep:#?}"
    );
    assert_eq!(cran_rep.errors_count, 0);
    assert_eq!(cran_rep.warnings_count, 0);

    // 6. Export sealed provenance & SHA-256 audit report
    let _manifest = harness
        .export_provenance_sealed("cli")
        .await
        .expect("export provenance");
    let ver_prov = harness
        .verify_provenance_sealed()
        .expect("verify provenance");
    assert!(ver_prov.valid);

    let chain = harness.ledger.verify_chain().expect("verify ledger");
    assert!(chain.valid);
    let entries = harness.ledger.read_entries().expect("read entries");
    assert!(entries.iter().any(|e| e.event_kind == "hitl_decision"));
    assert!(
        entries
            .iter()
            .any(|e| e.actor.starts_with("sandbox:agent-refactor:"))
    );

    pool.remove_sandbox("agent-refactor")
        .expect("remove sandbox");
}

#[test]
fn m5_security_stt_rejects_chinese_stt_tokens_ssrf_and_invalid_lang() {
    let chinese_stt = transcribe_push_to_talk(&SttRequest {
        provider: AiProviderProfile {
            id: "bad-cn-stt".to_string(),
            label: "Bad".to_string(),
            kind: ProviderKind::LocalOpenAiCompatible,
            endpoint: Some("http://127.0.0.1:8080/v1".to_string()),
            model: "sensevoice-small".to_string(),
            api_key_env: None,
        },
        transcript_hint: Some("hola".to_string()),
        audio_wav_base64: None,
        language: None,
    })
    .expect_err("must reject Chinese STT token");
    assert!(chinese_stt.to_string().contains("POLICY-no-chinese-ai"));

    let bad_lang = transcribe_push_to_talk(&SttRequest {
        provider: AiProviderProfile {
            id: "us-stt".to_string(),
            label: "US".to_string(),
            kind: ProviderKind::PaidCloudUs,
            endpoint: Some("https://api.openai.com/v1".to_string()),
            model: "whisper-1".to_string(),
            api_key_env: Some("OPENAI_API_KEY".to_string()),
        },
        transcript_hint: None,
        audio_wav_base64: Some("AAAA".to_string()),
        language: Some("en;@/etc/passwd".to_string()),
    })
    .expect_err("must reject unsafe language tag");
    assert!(bad_lang.to_string().contains("invalid STT language"));

    let bad_endpoint = transcribe_push_to_talk(&SttRequest {
        provider: AiProviderProfile {
            id: "ssrf".to_string(),
            label: "SSRF".to_string(),
            kind: ProviderKind::PaidCloudUs,
            endpoint: Some("https://evil.example.com/v1".to_string()),
            model: "whisper-1".to_string(),
            api_key_env: Some("HOME".to_string()),
        },
        transcript_hint: None,
        audio_wav_base64: Some("AAAA".to_string()),
        language: Some("en".to_string()),
    })
    .expect_err("must reject non-allowlisted STT endpoint");
    assert!(bad_endpoint.to_string().contains("allowlist"));
}
