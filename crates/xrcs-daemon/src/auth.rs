//! Loopback authority, `Host`/`Origin` anti-CSWSH guards, CSPRNG tokens, and
//! `HttpOnly; SameSite=Strict` cookie + `0600` `daemon_auth.json` helpers.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::http::{HeaderMap, StatusCode};
use serde_json::json;
use sha2::{Digest, Sha256};

pub fn generate_session_token() -> anyhow::Result<String> {
    let mut entropy = [0_u8; 32];
    getrandom::getrandom(&mut entropy)
        .map_err(|e| anyhow::anyhow!("OS CSPRNG getrandom failed: {e}"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut hasher = Sha256::new();
    hasher.update(entropy);
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    Ok(hex::encode(hasher.finalize()))
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn write_daemon_auth_file(
    project_root: &Path,
    url: &str,
    ticket: &str,
    token: &str,
) -> anyhow::Result<()> {
    let dir = project_root.join(".xr-harness");
    fs::create_dir_all(&dir)?;
    let path = dir.join("daemon_auth.json");
    let body = serde_json::to_string_pretty(&json!({
        "url": url,
        "bootstrap_url": format!("{url}?ticket={ticket}"),
        "token": token,
    }))?;
    fs::write(&path, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn extract_cookie_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get("cookie")?.to_str().ok()?;
    for part in raw.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix("xrcs_session=") {
            return Some(val.trim());
        }
    }
    None
}

pub fn has_valid_session_auth(headers: &HeaderMap, expected_token: &str) -> bool {
    if let Some(hdr) = headers.get("x-xrcs-token").and_then(|v| v.to_str().ok())
        && constant_time_eq(hdr.as_bytes(), expected_token.as_bytes())
    {
        return true;
    }
    if let Some(cookie_tok) = extract_cookie_token(headers)
        && constant_time_eq(cookie_tok.as_bytes(), expected_token.as_bytes())
    {
        return true;
    }
    false
}

pub fn is_valid_loopback_authority(authority: &str) -> bool {
    if authority.is_empty()
        || !authority.is_ascii()
        || authority.contains('@')
        || authority.contains('/')
        || authority.contains('\\')
    {
        return false;
    }
    if let Some(after_bracket) = authority.strip_prefix("[::1]") {
        return after_bracket.is_empty()
            || after_bracket
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    }
    match authority.split_once(':') {
        Some((host, port)) => {
            matches!(host, "127.0.0.1" | "localhost")
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
        }
        None => matches!(authority, "127.0.0.1" | "localhost"),
    }
}

pub fn check_loopback_host(headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    let Some(raw) = headers.get("host") else {
        return Err((
            StatusCode::FORBIDDEN,
            "missing Host header (fail-closed loopback policy)".to_string(),
        ));
    };
    let Ok(host_hdr) = raw.to_str() else {
        return Err((
            StatusCode::FORBIDDEN,
            "blocked non-UTF8 Host header".to_string(),
        ));
    };
    if !is_valid_loopback_authority(host_hdr) {
        return Err((
            StatusCode::FORBIDDEN,
            format!("blocked non-loopback Host header '{host_hdr}'"),
        ));
    }
    Ok(())
}

pub fn check_local_origin(headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
    check_loopback_host(headers)?;
    if let Some(origin_hdr) = headers.get("origin") {
        let Ok(origin) = origin_hdr.to_str() else {
            return Err((
                StatusCode::FORBIDDEN,
                "blocked non-UTF8 Origin header".to_string(),
            ));
        };
        if !is_exact_loopback_origin(origin) {
            return Err((
                StatusCode::FORBIDDEN,
                format!("blocked non-local Origin header '{origin}' (anti-CSWSH)"),
            ));
        }
    }
    Ok(())
}

fn is_exact_loopback_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    is_valid_loopback_authority(rest)
}

pub fn check_authenticated_get(
    headers: &HeaderMap,
    expected_token: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    check_local_origin(headers)?;
    if let Some(tok) = expected_token
        && !has_valid_session_auth(headers, tok)
    {
        return Err((
            StatusCode::FORBIDDEN,
            "missing or invalid session cookie or X-XRCS-Token".to_string(),
        ));
    }
    Ok(())
}

pub fn check_mutating_request(
    headers: &HeaderMap,
    expected_token: Option<&str>,
) -> Result<(), (StatusCode, String)> {
    check_local_origin(headers)?;
    if let Some(tok) = expected_token {
        if !has_valid_session_auth(headers, tok) {
            return Err((
                StatusCode::FORBIDDEN,
                "missing or invalid session cookie or X-XRCS-Token".to_string(),
            ));
        }
        let has_csrf_guard = headers.contains_key("origin")
            || headers.contains_key("x-xrcs-token")
            || headers
                .get("x-xrcs-requested-with")
                .and_then(|v| v.to_str().ok())
                == Some("xrcs-studio");
        if !has_csrf_guard {
            return Err((
                StatusCode::FORBIDDEN,
                "missing Origin or X-XRCS-Requested-With header".to_string(),
            ));
        }
    }
    Ok(())
}
