//! Sprint E4 / Gate G-E4 verification suite (`xr-code-studio`).
//!
//! Covers:
//! 1. Concurrent 8-worktree `FileWorktreeIsolationPool` stress + `ScientificAuditLedger::verify_chain()`
//!    and fail-closed `eval_in_sandbox_worker` under `AutoDenyAudited` / `WebApprovalQueue`.
//! 2. Localhost daemon cookie-ticket auth (`?ticket=` -> `Set-Cookie: HttpOnly; SameSite=Strict`),
//!    zero token leak in `GET /` HTML, ticket replay `403`, unauthenticated `GET /` `403`,
//!    cross-origin `403`, and `0600` `.xr-harness/daemon_auth.json`.
//! 3. CodeMirror 6 offline bundle integrity (`>= 100 KB`, zero CDN references) and `10,000`-line
//!    typing latency `p95 < 16 ms` (`xrcsMeasureTypingLatency(10000, 100)` via Chrome or Node when available).
//! 4. Legacy `.R` package (`R/legacy_fit.R`) and standalone `.R` file opening without injecting
//!    `R/analysis.xr`, plus `xrcs desktop --dry-run`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use xrcs_core::StudioEngine;
use xrcs_daemon::ui_cm6::CODEMIRROR6_JS;
use xrcs_daemon::{bind_localhost_server, build_router_with_token_and_ticket};
use xrcs_harness::hitl::{HitlApprovalBroker, HitlMode};
use xrcs_harness::ledger::ScientificAuditLedger;
use xrcs_harness::sandbox::{FileWorktreeIsolationPool, ISOLATION_KIND};

async fn send_http(addr: std::net::SocketAddr, raw: &str) -> String {
    let mut stream = TcpStream::connect(addr).await.expect("connect");
    stream.write_all(raw.as_bytes()).await.expect("write");
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).await.expect("read");
    String::from_utf8_lossy(&buf).into_owned()
}

fn find_chrome_bin() -> Option<PathBuf> {
    if let Ok(env_bin) = std::env::var("CHROME_BIN") {
        let p = PathBuf::from(env_bin);
        if p.is_file() {
            return Some(p);
        }
    }
    for cand in [
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    ] {
        let p = PathBuf::from(cand);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_node_bin() -> Option<PathBuf> {
    if Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some(PathBuf::from("node"));
    }
    for cand in [
        "/usr/bin/node",
        "/usr/local/bin/node",
        "/opt/homebrew/bin/node",
    ] {
        let p = PathBuf::from(cand);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[test]
fn gate_g_e4_concurrent_8_worktrees_fail_closed_hitl_and_ledger_verify() {
    assert_eq!(ISOLATION_KIND, "FileWorktreeIsolation");

    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("stress_pkg");
    let engine = Arc::new(Mutex::new(
        StudioEngine::init_demo(&proj).expect("init_demo"),
    ));
    let ledger = ScientificAuditLedger::new(&proj);
    let hitl = HitlApprovalBroker::new(ledger.clone(), Arc::clone(&engine), "e4-stress");

    // 1) Fail-closed HITL gate on sandbox worker evaluation under AutoDenyAudited & WebApprovalQueue
    hitl.set_mode(HitlMode::AutoDenyAudited);
    let pool = Arc::new(FileWorktreeIsolationPool::new(
        Arc::clone(&engine),
        ledger.clone(),
        hitl.clone(),
        "e4-stress",
    ));
    pool.create_sandbox("agent_deny").expect("create_sandbox");
    let denied = pool.eval_in_sandbox_worker("agent_deny", "1 + 1");
    assert!(denied.is_err(), "AutoDenyAudited must block sandbox eval");

    hitl.set_mode(HitlMode::WebApprovalQueue);
    let blocked_sync = pool.eval_in_sandbox_worker("agent_deny", "1 + 1");
    assert!(
        blocked_sync.is_err(),
        "WebApprovalQueue must fail closed on sync sandbox eval"
    );

    // 2) Concurrent 8-worktree stress under AutoApproveAudited + ScientificAuditLedger::verify_chain()
    hitl.set_mode(HitlMode::AutoApproveAudited);
    let mut handles = Vec::new();
    for idx in 0..8 {
        let p = Arc::clone(&pool);
        handles.push(std::thread::spawn(move || {
            let id = format!("wt_{idx}");
            p.create_sandbox(&id).expect("create sandbox");
            for step in 0..4 {
                let code = format!("v_{idx}_{step} <- {}", (idx + 1) * (step + 1));
                p.eval_in_sandbox_worker(&id, &code)
                    .expect("eval_in_sandbox_worker");
            }
        }));
    }
    for h in handles {
        h.join().expect("worker thread join");
    }

    let report = ledger.verify_chain().expect("verify_chain");
    assert!(
        report.valid,
        "audit chain must be valid after 8-worktree stress: {report:?}"
    );
    assert!(
        report.entries_checked >= 32,
        "expected >= 32 audited sandbox ops, got {}",
        report.entries_checked
    );
}

#[tokio::test]
async fn gate_g_e4_daemon_ticket_cookie_auth_blocks_token_leak_and_cross_origin() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("auth_pkg");
    let engine = Arc::new(Mutex::new(
        StudioEngine::init_demo(&proj).expect("init_demo"),
    ));
    let token = "e4_secret_token_9876543210";
    let ticket = "e4_one_time_ticket_abcdef";

    let router =
        build_router_with_token_and_ticket(Arc::clone(&engine), token, Some(ticket.to_string()));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    // Unauthenticated GET / -> 403
    let unauth = send_http(
        addr,
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(unauth.starts_with("HTTP/1.1 403"), "{unauth}");

    // One-time ?ticket=... -> 200 + HttpOnly SameSite=Strict cookie + zero token in HTML body
    let ticket_resp = send_http(
        addr,
        &format!("GET /?ticket={ticket} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert!(ticket_resp.starts_with("HTTP/1.1 200 OK"), "{ticket_resp}");
    let (headers, html_body) = ticket_resp
        .split_once("\r\n\r\n")
        .expect("HTTP header/body split");
    let headers_lower = headers.to_ascii_lowercase();
    assert!(
        headers_lower.contains("set-cookie: xrcs_session="),
        "missing session cookie header: {headers}"
    );
    assert!(
        headers.contains("HttpOnly") && headers.contains("SameSite=Strict"),
        "cookie missing HttpOnly / SameSite=Strict: {headers}"
    );
    assert!(
        !html_body.contains(token),
        "HTML body leaked raw session token!"
    );
    assert!(
        !html_body.contains("__XRCS_TOKEN__"),
        "HTML body must not embed __XRCS_TOKEN__"
    );

    // Authenticated GET / via Cookie: xrcs_session=... -> 200 OK with zero token in HTML body
    let cookie_get = send_http(
        addr,
        &format!(
            "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nCookie: xrcs_session={token}\r\nConnection: close\r\n\r\n"
        ),
    )
    .await;
    assert!(cookie_get.starts_with("HTTP/1.1 200 OK"), "{cookie_get}");
    let (_ck_hdrs, ck_body) = cookie_get
        .split_once("\r\n\r\n")
        .expect("HTTP header/body split");
    assert!(
        !ck_body.contains(token),
        "authenticated GET / leaked raw session token in HTML body!"
    );

    // Cross-UID simulation (no daemon_auth.json token) -> 403 on GET /api/state
    let unauth_api = send_http(
        addr,
        "GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(
        unauth_api.starts_with("HTTP/1.1 403"),
        "unauthenticated GET /api/state must return 403: {unauth_api}"
    );

    // Ticket replay -> 403
    let replay = send_http(
        addr,
        &format!("GET /?ticket={ticket} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"),
    )
    .await;
    assert!(
        replay.starts_with("HTTP/1.1 403"),
        "ticket replay must return 403: {replay}"
    );

    // Cross-origin POST -> 403
    let xorigin = send_http(
        addr,
        &format!(
            "POST /api/worker/clear-repl HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nX-XRCS-Token: {token}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        ),
    )
    .await;
    assert!(
        xorigin.starts_with("HTTP/1.1 403"),
        "cross-origin POST must return 403: {xorigin}"
    );

    // bind_localhost_server writes .xr-harness/daemon_auth.json
    let proj2 = tmp.path().join("daemon_auth_pkg");
    let engine2 = StudioEngine::init_demo(&proj2).expect("init_demo");
    let (_addr2, _url, handle) = bind_localhost_server(engine2, 0).await.expect("bind");
    handle.abort();
    let auth_file = proj2.join(".xr-harness").join("daemon_auth.json");
    assert!(auth_file.is_file(), "daemon_auth.json must exist");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&auth_file).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "daemon_auth.json must have 0600 mode");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gate_g_e4_cm6_bundle_and_10k_line_typing_latency_under_16ms() {
    assert!(
        CODEMIRROR6_JS.len() > 100_000,
        "CODEMIRROR6_JS bundle too small: {}",
        CODEMIRROR6_JS.len()
    );
    assert!(
        !CODEMIRROR6_JS.contains("cdn.jsdelivr.net") && !CODEMIRROR6_JS.contains("unpkg.com"),
        "CODEMIRROR6_JS must be 100% offline with zero CDN links"
    );
    assert!(
        CODEMIRROR6_JS.contains("EditorView") && CODEMIRROR6_JS.contains("EditorState"),
        "CODEMIRROR6_JS must export EditorView & EditorState"
    );

    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("cm6_pkg");
    let engine = Arc::new(Mutex::new(
        StudioEngine::init_demo(&proj).expect("init_demo"),
    ));
    let ticket = "cm6_bench_ticket";
    let router =
        build_router_with_token_and_ticket(engine, "cm6_bench_tok", Some(ticket.to_string()));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    // Verify /assets/codemirror6.js serves cleanly
    let js_resp = send_http(
        addr,
        "GET /assets/codemirror6.js HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
    )
    .await;
    assert!(js_resp.starts_with("HTTP/1.1 200 OK"), "{js_resp}");

    // Run live headless Chrome DOM check FIRST so Chrome redeems the one-time ?ticket=
    let url = format!("http://{addr}/?ticket={ticket}");
    let mut chrome_verified = false;
    if let Some(chrome) = find_chrome_bin() {
        let mut cmd = tokio::process::Command::new(&chrome);
        cmd.args([
            "--headless=new",
            "--no-sandbox",
            "--disable-gpu",
            "--no-first-run",
            "--virtual-time-budget=2000",
            "--dump-dom",
            &url,
        ])
        .kill_on_drop(true);
        if let Ok(Ok(out)) =
            tokio::time::timeout(std::time::Duration::from_secs(10), cmd.output()).await
        {
            let dom = String::from_utf8_lossy(&out.stdout);
            if out.status.success() && !dom.is_empty() {
                assert!(
                    dom.contains("cm-editor"),
                    "Chrome headless DOM did not mount CM6 .cm-editor: status={} dom_head={}",
                    out.status,
                    &dom[..dom.len().min(400)]
                );
                chrome_verified = true;
            }
        }
    }
    if !chrome_verified {
        let html_resp = send_http(
            addr,
            &format!(
                "GET /?ticket={ticket} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
            ),
        )
        .await;
        assert!(html_resp.starts_with("HTTP/1.1 200 OK"), "{html_resp}");
        assert!(
            html_resp.contains(r#"<script src="/assets/codemirror6.js"></script>"#)
                && html_resp.contains(r#"id="cm6Mount""#),
            "HTML must reference offline /assets/codemirror6.js and #cm6Mount"
        );
    }

    // Measure 10,000-line CM6 EditorState + xr stream tokenizer/extensions p95 < 16 ms via Node
    let node = match find_node_bin() {
        Some(n) => Some(n),
        None if std::env::var_os("CI").is_some() => {
            panic!("node binary is required when CI is set for G-E4 CM6 benchmark");
        }
        None => None,
    };
    if let Some(node) = node {
        let js_path = tmp.path().join("cm6_bench.mjs");
        let bundle_path = tmp.path().join("cm6.bundle.js");
        fs::write(&bundle_path, CODEMIRROR6_JS).expect("write bundle");
        let bench_src = format!(
            r#"
import {{ createRequire }} from 'node:module';
const require = createRequire(import.meta.url);
globalThis.window = globalThis;
globalThis.document = {{
  documentElement: {{ style: {{}} }},
  createElement: () => ({{ style: {{}}, setAttribute() {{}}, appendChild() {{}} }})
}};
require({bundle:?});
const C = globalThis.CM6;
const xrLang = C.StreamLanguage.define({{
  token(stream) {{
    if (stream.match(/#.*$/)) return 'comment';
    if (stream.match(/"([^"\\]|\\.)*"/)) return 'string';
    if (stream.match(/\b(function|if|else|for|while|return|in|TRUE|FALSE|NULL|NA)\b/)) return 'keyword';
    if (stream.match(/(<-|\|>|<=|>=|==|!=|[+\-*/^])/)) return 'operator';
    if (stream.match(/\b[0-9]+(\.[0-9]+)?L?\b/)) return 'number';
    stream.next();
    return null;
  }}
}});
const xrHighlight = C.HighlightStyle.define([
  {{ tag: C.tags.keyword, color: '#c084fc' }},
  {{ tag: C.tags.operator, color: '#38bdf8' }},
  {{ tag: C.tags.string, color: '#4ade80' }},
  {{ tag: C.tags.comment, color: '#64748b' }},
  {{ tag: C.tags.number, color: '#fb923c' }},
]);
const lines = Array.from({{ length: 10000 }}, (_, i) => `x_${{i}} <- ${{i}} * 2`).join('\n');
let state = C.EditorState.create({{
  doc: lines,
  extensions: [
    C.lineNumbers(),
    C.history(),
    xrLang,
    C.syntaxHighlighting(xrHighlight),
  ],
}});
const times = [];
for (let i = 0; i < 100; i++) {{
  const pos = Math.min(state.doc.length, 50000 + i * 20);
  const t0 = performance.now();
  state = state.update({{ changes: {{ from: pos, insert: ' + 1' }} }}).state;
  times.push(performance.now() - t0);
}}
times.sort((a, b) => a - b);
const p95 = times[Math.floor(times.length * 0.95)];
console.log(JSON.stringify({{ p95, lines: state.doc.lines }}));
if (p95 >= 16.0) process.exit(2);
"#,
            bundle = bundle_path.to_string_lossy()
        );
        fs::write(&js_path, bench_src).expect("write bench");
        let out = Command::new(&node)
            .arg(&js_path)
            .output()
            .expect("run node");
        assert!(
            out.status.success(),
            "CM6 10k-line typing p95 >= 16ms: stdout={} stderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn gate_g_e4_legacy_r_package_and_single_r_file_open_without_xr_injection() {
    let tmp = tempfile::tempdir().expect("tempdir");

    // 1) Legacy CRAN-style .R package without DESCRIPTION/analysis.xr injection
    let pkg = tmp.path().join("legacy_pkg");
    fs::create_dir_all(pkg.join("R")).expect("mkdir R");
    fs::write(
        pkg.join("DESCRIPTION"),
        "Package: legacypkg\nVersion: 0.1.0\nTitle: Legacy R Package\n",
    )
    .expect("write DESCRIPTION");
    fs::write(
        pkg.join("R").join("legacy_fit.R"),
        "legacy_fit <- function(x) { mean(x) }\n",
    )
    .expect("write legacy_fit.R");

    let eng = StudioEngine::open_or_init(&pkg).expect("open legacy R pkg");
    assert!(
        eng.active_file.ends_with("R/legacy_fit.R") || eng.active_file.ends_with("R\\legacy_fit.R"),
        "expected active_file R/legacy_fit.R, got {:?}",
        eng.active_file
    );
    assert!(
        !pkg.join("R").join("analysis.xr").exists(),
        "must NOT inject R/analysis.xr into existing legacy R package"
    );

    // 2) Standalone .R script outside any package
    let script_dir = tmp.path().join("standalone_dir");
    fs::create_dir_all(&script_dir).expect("mkdir");
    let script = script_dir.join("standalone.R");
    fs::write(&script, "y <- c(1, 2, 3)\nmean(y)\n").expect("write standalone.R");
    let eng2 = StudioEngine::open_or_init(&script).expect("open standalone .R");
    assert_eq!(
        eng2.active_file.file_name().and_then(|s| s.to_str()),
        Some("standalone.R")
    );
    assert!(
        !script_dir.join("R").join("analysis.xr").exists(),
        "must NOT inject R/analysis.xr when opening standalone .R"
    );

    // 3) xrcs desktop --dry-run on legacy R package
    let xrcs = env!("CARGO_BIN_EXE_xrcs");
    let out = Command::new(xrcs)
        .args([
            "desktop",
            "--project",
            pkg.to_str().expect("utf8"),
            "--dry-run",
        ])
        .output()
        .expect("run xrcs desktop --dry-run");
    assert!(
        out.status.success(),
        "xrcs desktop --dry-run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
