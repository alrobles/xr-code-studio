//! E2E tests for `xrcs-core`: 6 AI-connectable components, KU policy guard,
//! bilingual voice-transcript intent routing, and CRAN packaging.

use xrcs_core::StudioEngine;
use xrcs_protocol::{
    AiProviderProfile, ComponentId, IntentModality, IntentRequest, PolicyError, ProviderKind,
};

#[test]
fn component_ai_binding_policy_and_voice_cran_packaging() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut engine = StudioEngine::init_demo(tmp.path()).expect("init demo");

    // 1. All 6 UI components expose capability snapshots
    let snaps = engine.snapshots();
    assert_eq!(snaps.len(), 6);
    assert!(snaps.iter().any(|s| s.id == ComponentId::ProjectPackager));
    assert!(snaps.iter().any(|s| s.id == ComponentId::DataExplorer));

    // 2. Local (Ollama/vLLM) & Paid US (Gemini) providers bind cleanly
    engine
        .bind_ai(
            ComponentId::EditorBuffer,
            AiProviderProfile {
                id: "local-ollama".to_string(),
                label: "Local Llama 3.3".to_string(),
                kind: ProviderKind::LocalOpenAiCompatible,
                endpoint: Some("http://127.0.0.1:11434/v1".to_string()),
                model: "llama-3.3-70b".to_string(),
                api_key_env: None,
            },
        )
        .expect("local US/open model allowed");

    engine
        .bind_ai(
            ComponentId::ProjectPackager,
            AiProviderProfile {
                id: "paid-gemini".to_string(),
                label: "Gemini 2.5 Pro".to_string(),
                kind: ProviderKind::PaidCloudUs,
                endpoint: Some(
                    "https://generativelanguage.googleapis.com/v1beta/openai".to_string(),
                ),
                model: "gemini-2.5-pro".to_string(),
                api_key_env: Some("GEMINI_API_KEY".to_string()),
            },
        )
        .expect("paid US provider allowed");

    // 3. Prohibited Chinese AI models/providers are rejected (POLICY-no-chinese-ai.md)
    for bad_model in ["deepseek-coder-v2", "qwen2.5-coder", "hermes-agent"] {
        let err = engine
            .bind_ai(
                ComponentId::DataExplorer,
                AiProviderProfile {
                    id: "blocked".to_string(),
                    label: "Blocked".to_string(),
                    kind: ProviderKind::LocalOpenAiCompatible,
                    endpoint: Some("http://127.0.0.1:11434/v1".to_string()),
                    model: bad_model.to_string(),
                    api_key_env: None,
                },
            )
            .expect_err("must reject prohibited Chinese AI");
        assert!(matches!(err, PolicyError::ProhibitedChineseAi(_)));
    }

    // 4. Voice transcript intent: format + check + verify xr.lock + build CRAN package
    let receipt = engine
        .handle_intent(IntentRequest {
            modality: IntentModality::VoiceTranscript,
            utterance: "empaqueta el proyecto para CRAN y formatea el código".to_string(),
            target_component: Some(ComponentId::ProjectPackager),
            execute: true,
        })
        .expect("voice intent execution");

    assert!(receipt.executed);
    assert!(receipt.results.iter().all(|r| r.ok), "{receipt:#?}");
    let cran_dir = tmp.path().with_file_name(format!(
        "{}-cran",
        tmp.path().file_name().and_then(|s| s.to_str()).unwrap()
    ));
    assert!(cran_dir.join("R/analysis.R").is_file());
    assert!(!cran_dir.join("R/analysis.xr").exists());
}
