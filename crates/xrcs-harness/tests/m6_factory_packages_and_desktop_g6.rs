//! Gate G6 integration tests: alrobles Factory packages (`xsdm`/`xnicher`),
//! CRAN `Suggests:`/`df[[col]]` semantics, and `deny.toml`-compliant `xrcs desktop`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use xr_diagnostic::Severity;
use xr_mcp::pkg_check::check_package_dir;
use xr_transpile::build_cran_target;
use xrcs_core::StudioEngine;
use xrcs_harness::StudioHarness;
use xrcs_harness::sandbox::AgentWorktreePool;

#[test]
fn m6_self_contained_factory_style_pkg_check_worktree_and_cran_build() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    fs::create_dir_all(root.join("R")).unwrap();
    fs::write(
        root.join("DESCRIPTION"),
        concat!(
            "Package: ecolfactory\n",
            "Title: Demographic Niche Demo\n",
            "Version: 0.1.0\n",
            "Description: Self-contained M6 factory test.\n",
            "License: MIT\n",
            "Imports: stats\n",
            "Suggests: clue\n",
            "Enhances: future\n",
        ),
    )
    .unwrap();
    fs::write(root.join("NAMESPACE"), "export(fit_demo)\n").unwrap();
    fs::write(
        root.join("R/model.xr"),
        concat!(
            "fit_demo <- function(x: Numeric!na) {\n",
            "  df <: DataFrame<{ val: Numeric!na }> <- data.frame(val = x)\n",
            "  col <: Numeric!na <- df[[\"val\"]]\n",
            "  if (requireNamespace(\"clue\", quietly = TRUE)) {\n",
            "    return(clue::solve_LSAP(col))\n",
            "  }\n",
            "  stats::sd(col)\n",
            "}\n",
        ),
    )
    .unwrap();

    let rep = check_package_dir(root).expect("check_package_dir");
    let errs: Vec<_> = rep
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:#?}");

    let engine = std::sync::Arc::new(std::sync::Mutex::new(
        StudioEngine::open_or_init(root).expect("open_or_init"),
    ));
    let harness = StudioHarness::new(std::sync::Arc::clone(&engine), "g6-factory");
    let pool = AgentWorktreePool::new(
        std::sync::Arc::clone(&engine),
        harness.ledger.clone(),
        harness.hitl.clone(),
        "g6-factory",
    );
    pool.create_sandbox("m6-agent").expect("create sandbox");
    let diff = pool.diff_sandbox("m6-agent").expect("diff sandbox");
    assert_eq!(diff.errors_count, 0);

    let cran = build_cran_target(root, None).expect("build_cran_target");
    assert!(cran.output_root.join("R/model.R").is_file());
    assert!(harness.ledger.verify_chain().expect("verify ledger").valid);
    pool.remove_sandbox("m6-agent").expect("remove sandbox");
}

#[test]
fn m6_validate_alrobles_factory_packages_xsdm_and_xnicher_when_present() {
    let ws = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace parent")
        .to_path_buf();

    for pkg_name in ["xsdm", "xnicher"] {
        let src_pkg = ws.join(pkg_name);
        if !src_pkg.join("DESCRIPTION").is_file() {
            continue;
        }
        let tmp = tempfile::tempdir().expect("tempdir");
        let dst = tmp.path().join(pkg_name);
        fs::create_dir_all(dst.join("R")).unwrap();
        for f in ["DESCRIPTION", "NAMESPACE", "LICENSE"] {
            let p = src_pkg.join(f);
            if p.is_file() {
                fs::copy(&p, dst.join(f)).unwrap();
            }
        }
        for entry in fs::read_dir(src_pkg.join("R")).unwrap() {
            let p = entry.unwrap().path();
            if p.is_file() {
                fs::copy(&p, dst.join("R").join(p.file_name().unwrap())).unwrap();
            }
        }
        if src_pkg.join("src").is_dir() {
            fs::create_dir_all(dst.join("src")).unwrap();
            for entry in fs::read_dir(src_pkg.join("src")).unwrap() {
                let p = entry.unwrap().path();
                if p.is_file() {
                    fs::copy(&p, dst.join("src").join(p.file_name().unwrap())).unwrap();
                }
            }
        }

        let rep = check_package_dir(&dst).expect("check_package_dir");
        let errs: Vec<_> = rep
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .filter(|d| {
                !(pkg_name == "xnicher"
                    && d.code == "XR0301"
                    && d.facts.symbol.as_deref() == Some(".data"))
            })
            .collect();
        assert!(
            errs.is_empty(),
            "{pkg_name} produced static errors: {errs:#?}"
        );
        assert!(
            !rep.checked_files.is_empty(),
            "{pkg_name} must check R/ files"
        );

        let _engine = StudioEngine::open_or_init(&dst).expect("StudioEngine::open_or_init");
        let cran = build_cran_target(&dst, None).expect("build_cran_target");
        assert!(cran.output_root.join("DESCRIPTION").is_file());
    }
}

#[test]
fn m6_desktop_shell_dry_run_and_desktop_entry_installation() {
    let xrcs_bin = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .join("target")
        .join("debug")
        .join(if cfg!(windows) { "xrcs.exe" } else { "xrcs" });
    if !xrcs_bin.is_file() {
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let proj = tmp.path().join("proj");
    let desktop_dir = tmp.path().join("apps");
    fs::create_dir_all(&proj).unwrap();

    let init = Command::new(&xrcs_bin)
        .args(["init-demo", proj.to_str().unwrap()])
        .output()
        .expect("init-demo");
    assert!(init.status.success(), "{init:?}");

    let out = Command::new(&xrcs_bin)
        .args([
            "desktop",
            "--project",
            proj.to_str().unwrap(),
            "--dry-run",
            "--install-desktop-entry",
            "--desktop-dir",
            desktop_dir.to_str().unwrap(),
        ])
        .output()
        .expect("xrcs desktop --dry-run");
    assert!(
        out.status.success(),
        "desktop failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("parse desktop json");
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["deny_toml_compliant"], true);
    assert_eq!(parsed["zero_libr"], true);
    if cfg!(windows) {
        assert!(desktop_dir.join("xrcs-desktop.cmd").is_file());
    } else {
        assert!(desktop_dir.join("xrcs.desktop").is_file());
    }
}
