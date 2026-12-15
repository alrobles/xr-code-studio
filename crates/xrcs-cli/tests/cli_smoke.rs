//! CLI + TUI snapshot + localhost axum daemon smoke tests.

use std::process::Command;
use std::sync::{Arc, Mutex};

use tokio::net::TcpListener;
use xrcs_core::StudioEngine;
use xrcs_daemon::{build_router, build_router_with_token};

fn studio_bin() -> &'static str {
    env!("CARGO_BIN_EXE_xrcs")
}

#[test]
fn cli_init_bind_voice_intent_and_tui_snapshot() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("demo");

    // 1. init-demo
    let init = Command::new(studio_bin())
        .arg("init-demo")
        .arg(&proj)
        .output()
        .unwrap();
    assert!(init.status.success(), "init-demo failed: {init:?}");

    // 2. bind-ai accepts valid US/local provider and rejects banned Chinese AI
    let ok_bind = Command::new(studio_bin())
        .env("XRCS_FORCE_OFFLINE", "1")
        .args([
            "bind-ai",
            "--project",
            proj.to_str().unwrap(),
            "--component",
            "plot.deck",
            "--kind",
            "local",
            "--model",
            "llama-3.3-70b",
            "--endpoint",
            "http://127.0.0.1:11434/v1",
        ])
        .output()
        .unwrap();
    assert!(
        ok_bind.status.success(),
        "valid bind-ai failed: {ok_bind:?}"
    );

    let bad_bind = Command::new(studio_bin())
        .args([
            "bind-ai",
            "--project",
            proj.to_str().unwrap(),
            "--component",
            "editor.buffer",
            "--kind",
            "local",
            "--model",
            "deepseek-r1",
            "--endpoint",
            "http://127.0.0.1:11434/v1",
        ])
        .output()
        .unwrap();
    assert!(!bad_bind.status.success(), "banned AI must fail");

    // 3. voice intent builds CRAN package (deterministic offline harness)
    let intent = Command::new(studio_bin())
        .env("XRCS_FORCE_OFFLINE", "1")
        .args([
            "intent",
            "--project",
            proj.to_str().unwrap(),
            "empaqueta el proyecto para CRAN",
            "--voice",
            "--execute",
        ])
        .output()
        .unwrap();
    assert!(intent.status.success(), "voice intent failed: {intent:?}");
    assert!(tmp.path().join("demo-cran/R/analysis.R").is_file());

    // 4. Audit verify & export after traced voice intent
    let verify = Command::new(studio_bin())
        .args(["audit", "verify", "--project", proj.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(verify.status.success(), "audit verify failed: {verify:?}");
    let verify_json: serde_json::Value = serde_json::from_slice(&verify.stdout).unwrap();
    assert_eq!(verify_json["valid"], true);
    assert!(verify_json["entries_checked"].as_u64().unwrap_or(0) >= 2);

    let md_out = tmp.path().join("PROVENANCE.md");
    let export = Command::new(studio_bin())
        .args([
            "audit",
            "export",
            "--project",
            proj.to_str().unwrap(),
            "--out",
            md_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(export.status.success(), "audit export failed: {export:?}");
    assert!(std::fs::read_to_string(&md_out).unwrap().contains("VALID"));

    // 5. TUI deterministic snapshot
    let tui = Command::new(studio_bin())
        .env("XRCS_FORCE_OFFLINE", "1")
        .args(["tui", "--project", proj.to_str().unwrap(), "--snapshot"])
        .output()
        .unwrap();
    assert!(tui.status.success(), "tui snapshot failed: {tui:?}");
    let out = String::from_utf8_lossy(&tui.stdout);
    assert!(out.contains("xr-code-studio"));
    assert!(out.contains("pkg.packager"));
    assert!(out.contains("SHA-256 OK"));
}

#[tokio::test]
async fn localhost_daemon_serves_state_and_blocks_nonlocal_origin() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let engine = StudioEngine::init_demo(tmp.path()).expect("init demo");
    let router = build_router(Arc::new(Mutex::new(engine)));

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    // Minimal HTTP/1.1 GET /api/state over loopback TCP
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut buf = String::new();
    stream.read_to_string(&mut buf).await.unwrap();
    assert!(buf.starts_with("HTTP/1.1 200 OK"), "{buf}");
    assert!(buf.contains("project_packager"));

    // Cross-origin POST must be rejected with 403 Forbidden (anti-CSWSH),
    // including prefix-spoofed http://localhost.evil.tld
    for bad_origin in [
        "https://evil.example",
        "http://localhost.evil.tld",
        "http://127.0.0.1:80@evil.example",
    ] {
        let mut evil = tokio::net::TcpStream::connect(addr).await.unwrap();
        let body = r#"{"tarball":false}"#;
        let req = format!(
            "POST /api/package HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: {bad_origin}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        evil.write_all(req.as_bytes()).await.unwrap();
        let mut evil_resp = String::new();
        evil.read_to_string(&mut evil_resp).await.unwrap();
        assert!(
            evil_resp.starts_with("HTTP/1.1 403"),
            "{bad_origin}: {evil_resp}"
        );
    }

    // Verify Web Studio HTML serves RStudio-style Alt+- (<-) & Alt+Shift+M (|>) shortcuts
    let mut html_stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    html_stream
        .write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut html_resp = String::new();
    html_stream.read_to_string(&mut html_resp).await.unwrap();
    assert!(html_resp.contains("insertSmartOperator"));
    assert!(html_resp.contains("Alt+-"));
    assert!(html_resp.contains("Alt+Shift+M"));
    assert!(html_resp.contains("KeyM"));
    assert!(html_resp.contains("editorHighlight"));
    assert!(html_resp.contains("highlightXr"));
    assert!(html_resp.contains("tok-kw"));
    assert!(html_resp.contains("tok-op"));
    assert!(html_resp.contains("tok-ty"));
    assert!(html_resp.contains("bufferTabs"));
    assert!(html_resp.contains("dataTable"));
    assert!(html_resp.contains("clearConsole"));
    assert!(html_resp.contains("appendConsoleHtml"));
    assert!(html_resp.contains("--code-font: 16px"));
    assert!(html_resp.contains("adjustFontSize"));
    assert!(html_resp.contains("applyServerEditorSource"));
    assert!(html_resp.contains("stopComputation"));
    assert!(html_resp.contains("/api/worker/stop"));
    assert!(html_resp.contains("KeyL"));
    assert!(html_resp.contains("runCranCheck"));
    assert!(html_resp.contains("tabBtn-worktrees"));
    assert!(html_resp.contains("hitlBanner"));

    // Verify POST /api/editor/format-lint rewrites both response JSON and file on disk
    let messy_payload = serde_json::json!({
        "source": "# %% test\nclean_mpg = function(x = 1) {  if(x==NA) T else x*2}\na<-1; b<-2\n"
    })
    .to_string();
    let mut fmt_stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let fmt_req = format!(
        "POST /api/editor/format-lint HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        messy_payload.len(),
        messy_payload
    );
    fmt_stream.write_all(fmt_req.as_bytes()).await.unwrap();
    let mut fmt_resp = String::new();
    fmt_stream.read_to_string(&mut fmt_resp).await.unwrap();
    assert!(fmt_resp.starts_with("HTTP/1.1 200 OK"), "{fmt_resp}");
    let (_, body_str) = fmt_resp.split_once("\r\n\r\n").expect("http body");
    let view: serde_json::Value = serde_json::from_str(body_str).expect("state json");
    let expected_clean = "# %% test\nclean_mpg <- function(x = 1) {\n  if (is.na(x)) TRUE else x * 2\n}\na <- 1\nb <- 2\n";
    assert_eq!(view["source"].as_str(), Some(expected_clean));
    let on_disk = std::fs::read_to_string(tmp.path().join("R/analysis.xr")).unwrap();
    assert_eq!(on_disk, expected_clean);

    // Verify concurrent POST /api/worker/stop interrupts a tight R loop while preserving .GlobalEnv
    async fn post_json(addr: std::net::SocketAddr, path: &str, body: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    let seed = post_json(addr, "/api/worker/repl", r#"{"code":"keep_var <- 456L"}"#).await;
    assert!(seed.starts_with("HTTP/1.1 200 OK"), "{seed}");

    let busy_task = tokio::spawn(async move {
        post_json(
            addr,
            "/api/worker/repl",
            r#"{"code":"while (TRUE) { z <- 1 + 1 }"}"#,
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let stop_resp = post_json(addr, "/api/worker/stop", "{}").await;
    assert!(stop_resp.starts_with("HTTP/1.1 200 OK"), "{stop_resp}");
    assert!(stop_resp.contains("\"stopped\":true"), "{stop_resp}");

    let busy_resp = tokio::time::timeout(std::time::Duration::from_secs(3), busy_task)
        .await
        .expect("busy /api/worker/repl must unblock promptly")
        .expect("join busy_task");
    assert!(
        busy_resp.starts_with("HTTP/1.1 400")
            && (busy_resp.contains("SIGINT")
                || busy_resp.contains("exited unexpectedly")
                || busy_resp.contains("interrupted")),
        "{busy_resp}"
    );

    let bad_slice = post_json(
        addr,
        "/api/data/slice",
        r#"{"binding":"no_such_df","offset":0,"limit":10}"#,
    )
    .await;
    assert!(bad_slice.starts_with("HTTP/1.1 400"), "{bad_slice}");

    #[cfg(not(windows))]
    {
        let after = post_json(addr, "/api/worker/repl", r#"{"code":"keep_var"}"#).await;
        assert!(after.starts_with("HTTP/1.1 200 OK"), "{after}");
        assert!(
            after.contains("456"),
            "expected keep_var preserved: {after}"
        );
    }
    #[cfg(windows)]
    {
        assert!(
            stop_resp.contains("\"mode\":\"sigkill_restarted_worker\""),
            "expected Windows stop to respawn worker cleanly: {stop_resp}"
        );
        let after = post_json(addr, "/api/worker/repl", r#"{"code":"200L + 256L"}"#).await;
        assert!(after.starts_with("HTTP/1.1 200 OK"), "{after}");
        assert!(
            after.contains("456"),
            "expected respawned worker to evaluate cleanly: {after}"
        );
    }

    // Verify format-lint returns 400 on syntax error and preserves local T/F params
    let bad_fmt = post_json(addr, "/api/editor/format-lint", r#"{"source":"x <- ("}"#).await;
    assert!(bad_fmt.starts_with("HTTP/1.1 400"), "{bad_fmt}");

    let scoped_tf_payload = serde_json::json!({
        "source": "fn_tf <- function(T, F = 1) {\n  T + F\n}\n"
    })
    .to_string();
    let ok_tf = post_json(addr, "/api/editor/format-lint", &scoped_tf_payload).await;
    assert!(ok_tf.starts_with("HTTP/1.1 200 OK"), "{ok_tf}");
    assert!(
        !ok_tf.contains("TRUE"),
        "local param T must stay T: {ok_tf}"
    );

    // Verify immediate export -> verify provenance succeeds deterministically
    let exp = post_json(addr, "/api/provenance", r#"{"verify":false}"#).await;
    assert!(exp.starts_with("HTTP/1.1 200 OK"), "{exp}");
    let ver = post_json(addr, "/api/provenance", r#"{"verify":true}"#).await;
    assert!(ver.starts_with("HTTP/1.1 200 OK"), "{ver}");
    assert!(ver.contains("\"valid\":true"), "{ver}");
    assert!(ver.contains("\"audit_head_matches\":true"), "{ver}");

    let ledger_path = tmp.path().join(".xr-harness/audit_ledger.jsonl");
    let ledger_raw = std::fs::read_to_string(&ledger_path).unwrap();
    let tampered = ledger_raw.replacen("\"ok\":true", "\"ok\":false", 1);
    std::fs::write(&ledger_path, tampered).unwrap();
    let ver_tampered = post_json(addr, "/api/provenance", r#"{"verify":true}"#).await;
    assert!(
        ver_tampered.starts_with("HTTP/1.1 200 OK"),
        "{ver_tampered}"
    );
    assert!(ver_tampered.contains("\"valid\":false"), "{ver_tampered}");

    let mut wt_stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    wt_stream
        .write_all(
            b"GET /api/worktree/list HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
    let mut wt_resp = String::new();
    wt_stream.read_to_string(&mut wt_resp).await.unwrap();
    assert!(wt_resp.starts_with("HTTP/1.1 200 OK"), "{wt_resp}");

    let mut hitl_stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    hitl_stream
        .write_all(
            b"GET /api/hitl/pending HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        )
        .await
        .unwrap();
    let mut hitl_resp = String::new();
    hitl_stream.read_to_string(&mut hitl_resp).await.unwrap();
    assert!(hitl_resp.starts_with("HTTP/1.1 200 OK"), "{hitl_resp}");
    assert!(hitl_resp.contains("\"pending\""), "{hitl_resp}");

    // Verify token-protected GET /api/state and Host header loopback guard
    let tok_tmp = tempfile::tempdir().expect("tempdir");
    let tok_engine = StudioEngine::init_demo(tok_tmp.path()).expect("init demo");
    let tok_router = build_router_with_token(Arc::new(Mutex::new(tok_engine)), "secret-tok-123");
    let tok_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tok_addr = tok_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(tok_listener, tok_router).await;
    });
    let mut no_tok = tokio::net::TcpStream::connect(tok_addr).await.unwrap();
    no_tok
        .write_all(b"GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut no_tok_resp = String::new();
    no_tok.read_to_string(&mut no_tok_resp).await.unwrap();
    assert!(no_tok_resp.starts_with("HTTP/1.1 403"), "{no_tok_resp}");

    let mut bad_host = tokio::net::TcpStream::connect(tok_addr).await.unwrap();
    bad_host
        .write_all(b"GET / HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut bad_host_resp = String::new();
    bad_host.read_to_string(&mut bad_host_resp).await.unwrap();
    assert!(bad_host_resp.starts_with("HTTP/1.1 403"), "{bad_host_resp}");

    let mut no_host = tokio::net::TcpStream::connect(tok_addr).await.unwrap();
    no_host
        .write_all(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut no_host_resp = String::new();
    no_host.read_to_string(&mut no_host_resp).await.unwrap();
    assert!(no_host_resp.starts_with("HTTP/1.1 403"), "{no_host_resp}");
}

#[test]
fn cli_xrproj_view_data_and_provenance_verify() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("m4demo");
    let init = std::process::Command::new(env!("CARGO_BIN_EXE_xrcs"))
        .env("XRCS_FORCE_OFFLINE", "1")
        .args(["init-demo"])
        .arg(&proj)
        .output()
        .expect("init-demo");
    assert!(init.status.success(), "{init:?}");
    let xrproj = proj.join("m4demo.xrproj");
    assert!(xrproj.is_file(), "expected m4demo.xrproj");

    let vd = std::process::Command::new(env!("CARGO_BIN_EXE_xrcs"))
        .env("XRCS_FORCE_OFFLINE", "1")
        .args(["view-data", "--project"])
        .arg(&xrproj)
        .args(["mtcars", "--limit", "5"])
        .output()
        .expect("view-data");
    assert!(vd.status.success(), "{vd:?}");
    let vd_out = String::from_utf8_lossy(&vd.stdout);
    assert!(vd_out.contains("\"total_rows\": 32"), "{vd_out}");

    let prov = std::process::Command::new(env!("CARGO_BIN_EXE_xrcs"))
        .env("XRCS_FORCE_OFFLINE", "1")
        .args(["provenance", "--project"])
        .arg(&xrproj)
        .output()
        .expect("provenance");
    assert!(prov.status.success(), "{prov:?}");
    assert!(proj.join(".xr-provenance.json").is_file());

    let ver = std::process::Command::new(env!("CARGO_BIN_EXE_xrcs"))
        .env("XRCS_FORCE_OFFLINE", "1")
        .args(["provenance", "--project"])
        .arg(&xrproj)
        .arg("--verify")
        .output()
        .expect("provenance verify");
    assert!(ver.status.success(), "{ver:?}");
    let ver_out = String::from_utf8_lossy(&ver.stdout);
    assert!(ver_out.contains("\"valid\": true"), "{ver_out}");
}
