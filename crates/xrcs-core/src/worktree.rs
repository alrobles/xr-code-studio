//! Isolated `git worktree` sandbox manager for multi-agent side-by-side editing (`M5`).

use std::env;
use std::fs;
use std::path::{Component, Path};
use std::process::{Command, Output};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xr_diagnostic::Severity;
use xr_mcp::pkg_check::check_package_dir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub agent_id: String,
    pub branch: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreeDiffReport {
    pub agent_id: String,
    pub worktree_path: String,
    pub git_status: String,
    pub git_diff: String,
    pub diagnostics_count: usize,
    pub errors_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorktreePromoteReport {
    pub agent_id: String,
    pub promoted_files: Vec<(String, String)>,
}

pub fn validate_agent_id(agent_id: &str) -> anyhow::Result<()> {
    let valid = !agent_id.is_empty()
        && agent_id.len() <= 48
        && agent_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    anyhow::ensure!(
        valid,
        "invalid agent_id '{agent_id}' (expected ^[A-Za-z0-9_-]{{1,48}}$)"
    );
    Ok(())
}

fn git_cmd(cwd: &Path, args: &[&str]) -> anyhow::Result<Output> {
    let mut cmd = Command::new("git");
    cmd.env_clear();
    for key in xr_worker::allowed_worker_env_keys() {
        if let Some(val) = env::var_os(key) {
            cmd.env(key, val);
        }
    }
    cmd.current_dir(cwd)
        .args(args)
        .output()
        .with_context(|| format!("failed to run git {:?} in {}", args, cwd.display()))
}

fn ensure_contained_leaf(root: &Path, path: &Path) -> anyhow::Result<()> {
    let canon_root = root.canonicalize()?;
    let rel = path.strip_prefix(root).with_context(|| {
        format!(
            "path '{}' is outside root '{}'",
            path.display(),
            root.display()
        )
    })?;
    let mut cur = root.to_path_buf();
    let mut deepest_existing = root.to_path_buf();
    let mut missing_seen = false;
    for comp in rel.components() {
        let Component::Normal(seg) = comp else {
            bail!("non-normal path component in '{}'", path.display());
        };
        cur.push(seg);
        if !missing_seen {
            match fs::symlink_metadata(&cur) {
                Ok(md) => {
                    anyhow::ensure!(
                        !md.file_type().is_symlink(),
                        "refusing symlink at '{}'",
                        cur.display()
                    );
                    deepest_existing = cur.clone();
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    missing_seen = true;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
    let canon_ancestor = deepest_existing.canonicalize()?;
    anyhow::ensure!(
        canon_ancestor.starts_with(&canon_root),
        "path '{}' escapes root '{}'",
        path.display(),
        root.display()
    );
    Ok(())
}

pub fn ensure_git_repo_initialized(project_root: &Path) -> anyhow::Result<()> {
    if project_root.join(".git").exists() {
        return Ok(());
    }
    let gitignore_path = project_root.join(".gitignore");
    if !gitignore_path.exists() {
        fs::write(
            &gitignore_path,
            concat!(
                ".xr-harness/\n",
                "dist-cran/\n",
                "dist-tarball/\n",
                "dist-cran-check/\n",
                ".xr/library/\n",
            ),
        )?;
    } else {
        let existing = fs::read_to_string(&gitignore_path)?;
        if !existing
            .lines()
            .any(|l| l.trim() == ".xr-harness/" || l.trim() == ".xr-harness")
        {
            let mut updated = existing;
            if !updated.ends_with('\n') && !updated.is_empty() {
                updated.push('\n');
            }
            updated.push_str(".xr-harness/\n");
            fs::write(&gitignore_path, updated)?;
        }
    }
    let init = git_cmd(project_root, &["init", "-b", "main"])?;
    if !init.status.success() {
        bail!("git init failed: {}", String::from_utf8_lossy(&init.stderr));
    }
    let add = git_cmd(project_root, &["add", "-A"])?;
    if !add.status.success() {
        bail!("git add failed: {}", String::from_utf8_lossy(&add.stderr));
    }
    let commit = git_cmd(
        project_root,
        &[
            "-c",
            "user.name=xrcs-factory",
            "-c",
            "user.email=xrcs@localhost",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "chore(xrcs): baseline snapshot",
        ],
    )?;
    if !commit.status.success() {
        bail!(
            "git baseline commit failed: {}",
            String::from_utf8_lossy(&commit.stderr)
        );
    }
    Ok(())
}

pub fn create_worktree(project_root: &Path, agent_id: &str) -> anyhow::Result<WorktreeInfo> {
    validate_agent_id(agent_id)?;
    ensure_git_repo_initialized(project_root)?;

    let wt_root = project_root.join(".xr-harness").join("worktrees");
    fs::create_dir_all(&wt_root)?;
    let wt_path = wt_root.join(agent_id);
    let branch = format!("xrcs/agent/{agent_id}");
    if wt_path.exists() {
        let st = git_cmd(&wt_path, &["status", "--porcelain"])?;
        anyhow::ensure!(
            String::from_utf8_lossy(&st.stdout).trim().is_empty(),
            "refusing to recreate worktree '{agent_id}': uncommitted changes exist"
        );
        let _ = git_cmd(
            project_root,
            &["worktree", "remove", "--force", &wt_path.to_string_lossy()],
        );
        if wt_path.exists() {
            fs::remove_dir_all(&wt_path)?;
        }
    }
    let add = git_cmd(
        project_root,
        &["worktree", "add", "-B", &branch, &wt_path.to_string_lossy()],
    )?;
    if !add.status.success() {
        bail!(
            "git worktree add failed: {}",
            String::from_utf8_lossy(&add.stderr)
        );
    }

    sync_package_files(project_root, &wt_path)?;

    Ok(WorktreeInfo {
        agent_id: agent_id.to_string(),
        branch,
        path: wt_path.to_string_lossy().to_string(),
    })
}

pub fn list_worktrees(project_root: &Path) -> anyhow::Result<Vec<WorktreeInfo>> {
    let wt_root = project_root.join(".xr-harness").join("worktrees");
    if !wt_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&wt_root)? {
        let p = entry?.path();
        if p.is_dir()
            && let Some(id) = p.file_name().and_then(|s| s.to_str())
            && validate_agent_id(id).is_ok()
        {
            out.push(WorktreeInfo {
                agent_id: id.to_string(),
                branch: format!("xrcs/agent/{id}"),
                path: p.to_string_lossy().to_string(),
            });
        }
    }
    out.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
    Ok(out)
}

pub fn diff_worktree(project_root: &Path, agent_id: &str) -> anyhow::Result<WorktreeDiffReport> {
    validate_agent_id(agent_id)?;
    let wt_path = project_root
        .join(".xr-harness")
        .join("worktrees")
        .join(agent_id);
    anyhow::ensure!(wt_path.is_dir(), "worktree '{agent_id}' does not exist");

    let st = git_cmd(&wt_path, &["status", "--porcelain"])?;
    let df = git_cmd(&wt_path, &["diff"])?;
    let pkg_rep = check_package_dir(&wt_path)?;
    let errors_count = pkg_rep
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();

    Ok(WorktreeDiffReport {
        agent_id: agent_id.to_string(),
        worktree_path: wt_path.to_string_lossy().to_string(),
        git_status: String::from_utf8_lossy(&st.stdout).to_string(),
        git_diff: String::from_utf8_lossy(&df.stdout).to_string(),
        diagnostics_count: pkg_rep.diagnostics.len(),
        errors_count,
    })
}

pub fn promote_worktree_to_main_workspace(
    project_root: &Path,
    agent_id: &str,
) -> anyhow::Result<WorktreePromoteReport> {
    validate_agent_id(agent_id)?;
    let wt_path = project_root
        .join(".xr-harness")
        .join("worktrees")
        .join(agent_id);
    anyhow::ensure!(wt_path.is_dir(), "worktree '{agent_id}' does not exist");

    let pkg_rep = check_package_dir(&wt_path)?;
    let err_count = pkg_rep
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    anyhow::ensure!(
        err_count == 0,
        "refusing to promote worktree '{agent_id}': {err_count} static package error(s)"
    );

    let promoted_files = sync_package_files(&wt_path, project_root)?;
    Ok(WorktreePromoteReport {
        agent_id: agent_id.to_string(),
        promoted_files,
    })
}

pub fn remove_worktree(project_root: &Path, agent_id: &str) -> anyhow::Result<()> {
    validate_agent_id(agent_id)?;
    let wt_path = project_root
        .join(".xr-harness")
        .join("worktrees")
        .join(agent_id);
    if wt_path.exists() {
        let out = git_cmd(
            project_root,
            &["worktree", "remove", "--force", &wt_path.to_string_lossy()],
        )?;
        if !out.status.success() && wt_path.exists() {
            fs::remove_dir_all(&wt_path)?;
        }
    }
    Ok(())
}

fn sync_package_files(src_root: &Path, dst_root: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let mut copied = Vec::new();
    for fixed in ["DESCRIPTION", "NAMESPACE", "LICENSE", "xr.toml", "xr.lock"] {
        let src = src_root.join(fixed);
        if src.is_file() {
            ensure_contained_leaf(src_root, &src)?;
            let dst = dst_root.join(fixed);
            ensure_contained_leaf(dst_root, &dst)?;
            let bytes = fs::read(&src)?;
            fs::write(&dst, &bytes)?;
            copied.push((fixed.to_string(), hex::encode(Sha256::digest(&bytes))));
        }
    }
    for sub in ["R", "man", "tests"] {
        let sdir = src_root.join(sub);
        let ddir = dst_root.join(sub);
        if sdir.is_dir() {
            copy_dir_filtered(src_root, dst_root, &sdir, sub, &mut copied)?;
        }
        if ddir.is_dir() {
            prune_stale_files(&sdir, &ddir)?;
        }
    }
    Ok(copied)
}

fn prune_stale_files(src_dir: &Path, dst_dir: &Path) -> anyhow::Result<()> {
    for entry in fs::read_dir(dst_dir)? {
        let entry = entry?;
        let dst_p = entry.path();
        let src_p = src_dir.join(entry.file_name());
        let md = fs::symlink_metadata(&dst_p)?;
        if md.file_type().is_symlink() {
            fs::remove_file(&dst_p)?;
            continue;
        }
        if md.is_dir() {
            if src_p.is_dir() {
                prune_stale_files(&src_p, &dst_p)?;
            } else {
                fs::remove_dir_all(&dst_p)?;
            }
        } else if !src_p.is_file() {
            fs::remove_file(&dst_p)?;
        }
    }
    Ok(())
}

fn copy_dir_filtered(
    src_root: &Path,
    dst_root: &Path,
    dir: &Path,
    rel_prefix: &str,
    out: &mut Vec<(String, String)>,
) -> anyhow::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        ensure_contained_leaf(src_root, &p)?;
        let fname = entry.file_name().to_string_lossy().to_string();
        let rel = format!("{rel_prefix}/{fname}");
        if p.is_dir() {
            copy_dir_filtered(src_root, dst_root, &p, &rel, out)?;
        } else if p.is_file() {
            let safe = Path::new(&rel)
                .components()
                .all(|c| matches!(c, Component::Normal(_)));
            if !safe {
                continue;
            }
            let dst = dst_root.join(&rel);
            ensure_contained_leaf(dst_root, &dst)?;
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            ensure_contained_leaf(dst_root, &dst)?;
            let bytes = fs::read(&p)?;
            fs::write(&dst, &bytes)?;
            out.push((rel, hex::encode(Sha256::digest(&bytes))));
        }
    }
    Ok(())
}
