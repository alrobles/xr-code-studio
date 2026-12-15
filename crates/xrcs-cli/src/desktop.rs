//! `deny.toml`-compliant Desktop Shell launcher (`xrcs desktop`, `ADR-004`).
//!
//! Binds `xrcs-daemon` strictly to loopback (`127.0.0.1`), isolates browser
//! environment variables (`Command::env_clear()`), and launches a chromeless
//! native `--app=http://127.0.0.1:<port>/` window without LGPL/libR bindings.

use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use serde_json::json;
use xrcs_core::StudioEngine;
use xrcs_daemon::bind_localhost_server;

#[derive(Debug, Clone)]
pub struct DesktopArgs {
    pub project: PathBuf,
    pub host: String,
    pub port: u16,
    pub install_desktop_entry: bool,
    pub desktop_dir: Option<PathBuf>,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellMode {
    ChromelessApp,
    FirefoxWindow,
    XdgOpen,
    WindowsStart,
    HeadlessProbe,
}

impl ShellMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::ChromelessApp => "chromeless-app",
            Self::FirefoxWindow => "firefox-window",
            Self::XdgOpen => "xdg-open",
            Self::WindowsStart => "windows-start",
            Self::HeadlessProbe => "headless-probe",
        }
    }
}

pub fn run_desktop(args: DesktopArgs) -> anyhow::Result<()> {
    let clean_host = args.host.trim();
    anyhow::ensure!(
        matches!(clean_host, "127.0.0.1" | "localhost"),
        "ADR-004 / POLICY-ku-network-separation forbids non-loopback desktop host '{clean_host}'"
    );

    if args.install_desktop_entry {
        let desktop_path = write_desktop_entry(args.desktop_dir.as_deref())?;
        if args.dry_run {
            let payload = json!({
                "ok": true,
                "version": env!("CARGO_PKG_VERSION"),
                "desktop_entry": desktop_path.to_string_lossy(),
                "deny_toml_compliant": true,
                "zero_libr": true,
            });
            println!("{}", serde_json::to_string_pretty(&payload)?);
            return Ok(());
        }
    }

    let engine = StudioEngine::open_or_init_interactive(&args.project)?;
    let profile_dir = resolve_browser_profile_dir(&engine.project_root);
    let (shell_mode, launcher_bin) = detect_launcher();

    let rt = tokio::runtime::Runtime::new()?;
    let (addr, bootstrap_ticket, server_handle) =
        rt.block_on(bind_localhost_server(engine, args.port))?;
    let url = format!("http://{addr}/");
    let launch_url = format!("{url}?ticket={bootstrap_ticket}");

    if args.dry_run {
        let unauth_line = probe_loopback_http(addr, "/")?;
        anyhow::ensure!(
            unauth_line.contains("403"),
            "expected unauthenticated GET / to fail closed with 403, got: {unauth_line}"
        );
        let status_line = probe_loopback_http(addr, &format!("/?ticket={bootstrap_ticket}"))?;
        server_handle.abort();
        let payload = json!({
            "ok": status_line.contains("200"),
            "version": env!("CARGO_PKG_VERSION"),
            "bind_addr": addr.to_string(),
            "url": url,
            "http_status": status_line,
            "shell_mode": shell_mode.as_str(),
            "launcher_bin": launcher_bin.as_ref().map(|p| p.to_string_lossy().to_string()),
            "deny_toml_compliant": true,
            "zero_libr": true,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    let bin = launcher_bin.context("no desktop browser launcher found on PATH")?;
    let mut cmd = build_launcher_command(shell_mode, &bin, &launch_url, &profile_dir)?;
    let launched_at = std::time::Instant::now();
    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to launch desktop shell via {}", bin.display()))?;
    println!("xr-code-studio Desktop Shell running at {url}");
    let _ = child.wait();
    if should_hold_server_until_ctrl_c(shell_mode, launched_at.elapsed()) {
        println!(
            "Desktop browser delegated; keeping localhost server alive at {url} (Ctrl+C to stop)"
        );
        let _ = rt.block_on(tokio::signal::ctrl_c());
    }
    server_handle.abort();
    Ok(())
}

fn should_hold_server_until_ctrl_c(mode: ShellMode, child_lifetime: std::time::Duration) -> bool {
    matches!(mode, ShellMode::WindowsStart | ShellMode::XdgOpen)
        || child_lifetime < std::time::Duration::from_secs(3)
}

fn resolve_browser_profile_dir(project_root: &Path) -> PathBuf {
    if cfg!(windows)
        && let Some(local) = env::var_os("LOCALAPPDATA")
        && !local.is_empty()
    {
        return PathBuf::from(local)
            .join("xrcs")
            .join("profiles")
            .join("default");
    }
    project_root.join(".xr-harness").join("desktop-profile")
}

fn write_desktop_entry(desktop_dir: Option<&Path>) -> anyhow::Result<PathBuf> {
    if cfg!(windows) {
        let dir = match desktop_dir {
            Some(d) => d.to_path_buf(),
            None => env::var_os("APPDATA")
                .map(|a| {
                    PathBuf::from(a)
                        .join("Microsoft")
                        .join("Windows")
                        .join("Start Menu")
                        .join("Programs")
                })
                .context("cannot determine Windows Start Menu directory; pass --desktop-dir")?,
        };
        fs::create_dir_all(&dir)?;
        let path = dir.join("xrcs-desktop.cmd");
        fs::write(
            &path,
            "@echo off\r\nstart \"\" \"%~dp0xrcs.exe\" desktop %*\r\n",
        )?;
        return Ok(path);
    }

    let dir = match desktop_dir {
        Some(d) => d.to_path_buf(),
        None => {
            if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
                PathBuf::from(xdg).join("applications")
            } else if let Some(home) = env::var_os("HOME") {
                PathBuf::from(home).join(".local/share/applications")
            } else {
                bail!("cannot determine applications directory; pass --desktop-dir")
            }
        }
    };
    fs::create_dir_all(&dir)?;
    let path = dir.join("xrcs.desktop");
    let content = concat!(
        "[Desktop Entry]\n",
        "Type=Application\n",
        "Name=xr-code-studio\n",
        "Comment=Co-scientist Workbench for Extended R (xr)\n",
        "Exec=xrcs desktop\n",
        "Terminal=false\n",
        "Categories=Development;Science;\n",
    );
    fs::write(&path, content)?;
    Ok(path)
}

fn detect_launcher() -> (ShellMode, Option<PathBuf>) {
    let chromeless_names: &[&str] = if cfg!(windows) {
        &["msedge.exe", "chrome.exe", "brave.exe"]
    } else {
        &[
            "google-chrome",
            "chromium",
            "chromium-browser",
            "brave-browser",
            "microsoft-edge",
        ]
    };
    for name in chromeless_names {
        if let Some(p) = find_on_path(name) {
            return (ShellMode::ChromelessApp, Some(p));
        }
    }
    if cfg!(windows) {
        let mut roots = Vec::new();
        for key in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(val) = env::var_os(key) {
                roots.push(PathBuf::from(val));
            }
        }
        if let Some(p) = find_windows_browser_in_roots(&roots) {
            return (ShellMode::ChromelessApp, Some(p));
        }
        if let Some(cmd) = find_on_path("cmd.exe") {
            return (ShellMode::WindowsStart, Some(cmd));
        }
    }
    let ff_name = if cfg!(windows) {
        "firefox.exe"
    } else {
        "firefox"
    };
    if let Some(p) = find_on_path(ff_name) {
        return (ShellMode::FirefoxWindow, Some(p));
    }
    if let Some(p) = find_on_path("xdg-open") {
        return (ShellMode::XdgOpen, Some(p));
    }
    (ShellMode::HeadlessProbe, None)
}

fn find_windows_browser_in_roots(roots: &[PathBuf]) -> Option<PathBuf> {
    let rels = [
        Path::new("Microsoft")
            .join("Edge")
            .join("Application")
            .join("msedge.exe"),
        Path::new("Google")
            .join("Chrome")
            .join("Application")
            .join("chrome.exe"),
        Path::new("BraveSoftware")
            .join("Brave-Browser")
            .join("Application")
            .join("brave.exe"),
    ];
    for root in roots {
        for rel in &rels {
            let cand = root.join(rel);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn build_launcher_command(
    mode: ShellMode,
    bin: &Path,
    url: &str,
    profile_dir: &Path,
) -> anyhow::Result<Command> {
    let mut cmd = Command::new(bin);
    cmd.env_clear();
    for key in [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
        "DBUS_SESSION_BUS_ADDRESS",
        "HOME",
        "PATH",
        "XAUTHORITY",
        "LANG",
        "SystemRoot",
        "SYSTEMROOT",
        "WINDIR",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "TEMP",
        "TMP",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Some(val) = env::var_os(key) {
            cmd.env(key, val);
        }
    }
    match mode {
        ShellMode::ChromelessApp => {
            fs::create_dir_all(profile_dir)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(profile_dir, fs::Permissions::from_mode(0o700))?;
            }
            cmd.arg(format!("--app={url}"))
                .arg(format!("--user-data-dir={}", profile_dir.display()))
                .arg("--no-first-run")
                .arg("--no-default-browser-check");
        }
        ShellMode::FirefoxWindow => {
            cmd.arg("--new-window").arg(url);
        }
        ShellMode::WindowsStart => {
            cmd.args(["/C", "start", "", url]);
        }
        ShellMode::XdgOpen | ShellMode::HeadlessProbe => {
            cmd.arg(url);
        }
    }
    Ok(cmd)
}

fn probe_loopback_http(addr: std::net::SocketAddr, path: &str) -> anyhow::Result<String> {
    let mut stream = TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3))?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(3)))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut buf = [0u8; 512];
    let n = stream.read(&mut buf)?;
    let resp = String::from_utf8_lossy(&buf[..n]);
    Ok(resp.lines().next().unwrap_or("").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_windows_edge_under_spanish_utf8_profile_root() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp
            .path()
            .join("Usuarios")
            .join("María José")
            .join("AppData");
        let edge = root
            .join("Microsoft")
            .join("Edge")
            .join("Application")
            .join("msedge.exe");
        fs::create_dir_all(edge.parent().unwrap()).unwrap();
        fs::write(&edge, b"stub").unwrap();
        let found = find_windows_browser_in_roots(&[root]).unwrap();
        assert_eq!(found, edge);
    }

    #[test]
    fn holds_server_alive_for_fire_and_forget_or_fast_handoff_launchers() {
        assert!(should_hold_server_until_ctrl_c(
            ShellMode::WindowsStart,
            std::time::Duration::from_secs(30)
        ));
        assert!(should_hold_server_until_ctrl_c(
            ShellMode::XdgOpen,
            std::time::Duration::from_secs(30)
        ));
        assert!(should_hold_server_until_ctrl_c(
            ShellMode::ChromelessApp,
            std::time::Duration::from_millis(150)
        ));
        assert!(!should_hold_server_until_ctrl_c(
            ShellMode::ChromelessApp,
            std::time::Duration::from_secs(30)
        ));
    }
}
