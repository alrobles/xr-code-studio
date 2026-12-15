//! Push-to-talk STT adapter enforcing `POLICY-no-chinese-ai.md` (`M5`).

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use xrcs_protocol::{AiProviderProfile, ProviderKind, validate_provider_policy};

static STT_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Deserialize)]
pub struct SttRequest {
    pub provider: AiProviderProfile,
    #[serde(default)]
    pub transcript_hint: Option<String>,
    #[serde(default)]
    pub audio_wav_base64: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SttReceipt {
    pub transcript: String,
    pub provider_id: String,
    pub model: String,
}

pub fn transcribe_push_to_talk(req: &SttRequest) -> anyhow::Result<SttReceipt> {
    validate_provider_policy(&req.provider)?;

    if let Some(hint) = req
        .transcript_hint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(SttReceipt {
            transcript: hint.to_string(),
            provider_id: req.provider.id.clone(),
            model: req.provider.model.clone(),
        });
    }

    if matches!(req.provider.kind, ProviderKind::DeterministicOffline) {
        bail!("deterministic offline STT requires non-empty transcript_hint");
    }

    if let Some(lang) = &req.language {
        let valid_lang = !lang.is_empty()
            && lang.len() <= 16
            && lang
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        anyhow::ensure!(valid_lang, "invalid STT language tag '{lang}'");
    }

    let audio_b64 = req
        .audio_wav_base64
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("missing transcript_hint or audio_wav_base64")?;

    let wav_bytes = decode_base64(audio_b64)?;
    let endpoint = req
        .provider
        .endpoint
        .as_deref()
        .unwrap_or("http://127.0.0.1:8080/v1");
    anyhow::ensure!(
        is_allowed_stt_endpoint(endpoint),
        "STT endpoint '{endpoint}' is not in the loopback/US allowlist"
    );
    let url = format!("{}/audio/transcriptions", endpoint.trim_end_matches('/'));

    let seq = STT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_wav = std::env::temp_dir().join(format!("xrcs_stt_{}_{seq}.wav", std::process::id()));
    {
        use std::io::Write;
        let mut opts = std::fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp_wav)?;
        f.write_all(&wav_bytes)?;
    }

    let mut curl_cfg = String::new();
    if let Some(env_name) = &req.provider.api_key_env {
        let clean_env = env_name.trim();
        anyhow::ensure!(
            is_allowed_stt_api_key_env(clean_env),
            "api_key_env '{clean_env}' is not permitted for STT"
        );
        if let Ok(key) = std::env::var(clean_env) {
            let clean_key = key.replace(['\r', '\n', '"'], "");
            curl_cfg.push_str(&format!("header = \"Authorization: Bearer {clean_key}\"\n"));
        }
    }

    let mut cmd = std::process::Command::new("curl");
    cmd.env_clear();
    for key in ["PATH", "HOME", "TMPDIR", "LANG", "LC_ALL"] {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    cmd.args([
        "-fsS",
        "--proto",
        "=http,https",
        "--max-time",
        "30",
        "--config",
        "-",
        "-X",
        "POST",
        &url,
    ])
    .arg("--form-string")
    .arg(format!("model={}", req.provider.model))
    .arg("-F")
    .arg(format!("file=@{};type=audio/wav", tmp_wav.display()));
    if let Some(lang) = &req.language {
        cmd.arg("--form-string").arg(format!("language={lang}"));
    }
    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let out = match cmd.spawn() {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(curl_cfg.as_bytes());
            }
            child.wait_with_output()
        }
        Err(e) => Err(e),
    };
    let _ = std::fs::remove_file(&tmp_wav);
    let out = out.context("failed to execute curl for STT transcription")?;
    if !out.status.success() {
        bail!(
            "STT endpoint failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let transcript = json
        .get("text")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .context("STT response missing 'text'")?
        .to_string();

    Ok(SttReceipt {
        transcript,
        provider_id: req.provider.id.clone(),
        model: req.provider.model.clone(),
    })
}

fn is_allowed_stt_endpoint(endpoint: &str) -> bool {
    let lower = endpoint.trim().to_ascii_lowercase();
    if lower.starts_with("http://127.0.0.1:")
        || lower.starts_with("http://127.0.0.1/")
        || lower == "http://127.0.0.1"
        || lower.starts_with("http://localhost:")
        || lower.starts_with("http://localhost/")
        || lower == "http://localhost"
        || lower.starts_with("http://[::1]:")
    {
        return !lower.contains('@');
    }
    matches!(
        lower.trim_end_matches('/'),
        "https://api.openai.com/v1"
            | "https://api.groq.com/openai/v1"
            | "https://api.deepgram.com/v1"
    )
}

fn is_allowed_stt_api_key_env(name: &str) -> bool {
    matches!(
        name,
        "OPENAI_API_KEY" | "GROQ_API_KEY" | "DEEPGRAM_API_KEY" | "XRCS_STT_API_KEY"
    ) || name.starts_with("XRCS_STT_")
}

fn decode_base64(input: &str) -> anyhow::Result<Vec<u8>> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        bail!("invalid base64 length");
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, &b) in chunk.iter().enumerate() {
            vals[i] = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => {
                    pad += 1;
                    0
                }
                _ => bail!("invalid base64 byte"),
            };
        }
        out.push((vals[0] << 2) | (vals[1] >> 4));
        if pad < 2 {
            out.push((vals[1] << 4) | (vals[2] >> 2));
        }
        if pad == 0 {
            out.push((vals[2] << 6) | vals[3]);
        }
    }
    Ok(out)
}
