//! Clean-room `.xrproj` project manifest (`alrobles Factory` TOML format) and
//! implicit multi-buffer scratchpad notepad (`Scratch-1.xr`, ...).

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use xr_transpile::format_xr_source;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceSection {
    pub format_version: u32,
    pub name: String,
    pub default_entry: String,
    pub encoding: String,
    pub indent_spaces: usize,
    pub auto_format_on_save: bool,
    pub restore_scratchpad: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct REngineSection {
    pub r_version: String,
    pub cran_target_dir: String,
    pub provenance_file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EditorStateSection {
    pub open_buffers: Vec<String>,
    pub active_buffer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct XrProjectFile {
    pub workspace: WorkspaceSection,
    pub r_engine: REngineSection,
    pub editor_state: EditorStateSection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BufferKind {
    ProjectFile,
    Scratchpad,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BufferDescriptor {
    pub id: String,
    pub title: String,
    pub kind: BufferKind,
    pub rel_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedProjectTarget {
    pub project_root: PathBuf,
    pub explicit_xrproj: Option<PathBuf>,
    pub explicit_source_file: Option<PathBuf>,
}

/// Resolves `--project <dir_or_xrproj_or_file>` into `(project_root, optional_xrproj, optional_source_file)`.
#[must_use]
pub fn resolve_project_target(input: &Path) -> ResolvedProjectTarget {
    if input.extension().and_then(|s| s.to_str()) == Some("xrproj") {
        let root = input
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        return ResolvedProjectTarget {
            project_root: root,
            explicit_xrproj: Some(input.to_path_buf()),
            explicit_source_file: None,
        };
    }
    let is_source_ext = matches!(
        input.extension().and_then(|s| s.to_str()),
        Some("xr" | "R" | "r")
    );
    if input.is_file() || is_source_ext {
        let parent = input
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let root = if parent
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("r"))
            && let Some(grand) = parent.parent().filter(|p| !p.as_os_str().is_empty())
        {
            grand.to_path_buf()
        } else {
            parent.to_path_buf()
        };
        return ResolvedProjectTarget {
            project_root: root,
            explicit_xrproj: None,
            explicit_source_file: Some(input.to_path_buf()),
        };
    }
    ResolvedProjectTarget {
        project_root: input.to_path_buf(),
        explicit_xrproj: None,
        explicit_source_file: None,
    }
}

/// Resolves `--project <dir_or_xrproj>` into `(project_root, optional_xrproj_path)`.
#[must_use]
pub fn resolve_project_input(input: &Path) -> (PathBuf, Option<PathBuf>) {
    let t = resolve_project_target(input);
    (t.project_root, t.explicit_xrproj)
}

pub fn discover_or_init_xrproj(
    project_root: &Path,
    explicit_xrproj: Option<&Path>,
) -> anyhow::Result<(PathBuf, XrProjectFile)> {
    if let Some(p) = explicit_xrproj
        && p.is_file()
    {
        return Ok((p.to_path_buf(), load_xrproj(p)?));
    }
    if let Ok(entries) = fs::read_dir(project_root) {
        let mut found: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("xrproj"))
            .collect();
        found.sort();
        if let Some(first) = found.into_iter().next() {
            return Ok((first.clone(), load_xrproj(&first)?));
        }
    }

    let proj_name = project_root
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && *s != ".")
        .unwrap_or("xrsample")
        .to_string();
    let xrproj_path = explicit_xrproj
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_root.join(format!("{proj_name}.xrproj")));

    let default_entry = if project_root.join("R/analysis.xr").is_file() {
        "R/analysis.xr".to_string()
    } else {
        discover_project_xr_rel_paths(project_root)
            .into_iter()
            .next()
            .unwrap_or_else(|| "R/analysis.xr".to_string())
    };
    let scratch_id = ensure_default_scratchpad(project_root)?;
    let manifest = XrProjectFile {
        workspace: WorkspaceSection {
            format_version: 1,
            name: proj_name,
            default_entry: default_entry.clone(),
            encoding: "UTF-8".to_string(),
            indent_spaces: 2,
            auto_format_on_save: true,
            restore_scratchpad: true,
        },
        r_engine: REngineSection {
            r_version: "4.3.3".to_string(),
            cran_target_dir: "dist-cran".to_string(),
            provenance_file: ".xr-provenance.json".to_string(),
        },
        editor_state: EditorStateSection {
            open_buffers: vec![default_entry.clone(), scratch_id],
            active_buffer: default_entry,
        },
    };
    save_xrproj(&xrproj_path, &manifest)?;
    Ok((xrproj_path, manifest))
}

pub fn load_xrproj(path: &Path) -> anyhow::Result<XrProjectFile> {
    let raw =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    toml::from_str(&raw).with_context(|| format!("invalid .xrproj TOML in {}", path.display()))
}

pub fn save_xrproj(path: &Path, manifest: &XrProjectFile) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let body = toml::to_string_pretty(manifest)?;
    fs::write(path, body).with_context(|| format!("failed to write {}", path.display()))
}

pub fn scratchpad_dir(project_root: &Path) -> PathBuf {
    project_root.join(".xr-harness").join("scratchpad")
}

pub fn ensure_default_scratchpad(project_root: &Path) -> anyhow::Result<String> {
    let dir = scratchpad_dir(project_root);
    fs::create_dir_all(&dir)?;
    let mut existing: Vec<String> = fs::read_dir(&dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("xr"))
        .filter_map(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| format!("scratch:{n}"))
        })
        .collect();
    existing.sort();
    if let Some(first) = existing.into_iter().next() {
        return Ok(first);
    }
    let path = dir.join("Scratch-1.xr");
    fs::write(
        &path,
        "# Bloc de notas implícito (.xr) — prueba ideas libremente o guárdalo en R/\n",
    )?;
    Ok("scratch:Scratch-1.xr".to_string())
}

pub fn create_next_scratchpad(project_root: &Path) -> anyhow::Result<BufferDescriptor> {
    let dir = scratchpad_dir(project_root);
    fs::create_dir_all(&dir)?;
    let mut idx = 1usize;
    loop {
        let fname = format!("Scratch-{idx}.xr");
        let candidate = dir.join(&fname);
        if !candidate.exists() {
            fs::write(
                &candidate,
                "# Bloc de notas implícito (.xr) — prueba ideas libremente o guárdalo en R/\n",
            )?;
            return Ok(BufferDescriptor {
                id: format!("scratch:{fname}"),
                title: fname.clone(),
                kind: BufferKind::Scratchpad,
                rel_path: format!(".xr-harness/scratchpad/{fname}"),
            });
        }
        idx += 1;
    }
}

pub fn discover_project_xr_rel_paths(project_root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let r_dir = project_root.join("R");
    if let Ok(entries) = fs::read_dir(&r_dir) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_file()
                && matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("xr" | "R" | "r")
                )
                && let Some(name) = path.file_name().and_then(|s| s.to_str())
            {
                out.push(format!("R/{name}"));
            }
        }
    }
    if out.is_empty()
        && let Ok(entries) = fs::read_dir(project_root)
    {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_file()
                && matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some("xr" | "R" | "r")
                )
                && let Some(name) = path.file_name().and_then(|s| s.to_str())
            {
                out.push(name.to_string());
            }
        }
    }
    out.sort();
    out
}

pub fn build_buffer_list(
    project_root: &Path,
    open_buffers: &[String],
) -> anyhow::Result<Vec<BufferDescriptor>> {
    let mut out = Vec::new();
    for rel in discover_project_xr_rel_paths(project_root) {
        let title = Path::new(&rel)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&rel)
            .to_string();
        out.push(BufferDescriptor {
            id: rel.clone(),
            title,
            kind: BufferKind::ProjectFile,
            rel_path: rel,
        });
    }
    let sdir = scratchpad_dir(project_root);
    if sdir.is_dir() {
        let mut scratches: Vec<String> = fs::read_dir(&sdir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("xr"))
            .filter_map(|p| p.file_name().and_then(|s| s.to_str()).map(str::to_string))
            .collect();
        scratches.sort();
        for fname in scratches {
            let id = format!("scratch:{fname}");
            if open_buffers.is_empty() || open_buffers.contains(&id) {
                out.push(BufferDescriptor {
                    id,
                    title: fname.clone(),
                    kind: BufferKind::Scratchpad,
                    rel_path: format!(".xr-harness/scratchpad/{fname}"),
                });
            }
        }
    }
    Ok(out)
}

pub fn buffer_disk_path(project_root: &Path, buffer_id: &str) -> anyhow::Result<PathBuf> {
    if let Some(fname) = buffer_id.strip_prefix("scratch:") {
        validate_safe_rel_name(fname)?;
        let dir = scratchpad_dir(project_root);
        let _ = fs::create_dir_all(&dir);
        ensure_contained_within(project_root, &dir)?;
        let leaf = dir.join(fname);
        if fs::symlink_metadata(&leaf).is_ok() {
            ensure_contained_within(project_root, &leaf)?;
        }
        return Ok(leaf);
    }
    validate_safe_rel_r_path(buffer_id)?;
    let target = project_root.join(buffer_id);
    if let Some(parent) = target.parent()
        && parent.exists()
    {
        ensure_contained_within(project_root, parent)?;
    }
    if fs::symlink_metadata(&target).is_ok() {
        ensure_contained_within(project_root, &target)?;
    }
    Ok(target)
}

fn ensure_contained_within(root: &Path, candidate: &Path) -> anyhow::Result<()> {
    let canon_root = root.canonicalize()?;
    let canon_cand = candidate.canonicalize()?;
    if !canon_cand.starts_with(&canon_root) {
        anyhow::bail!(
            "path '{}' escapes project root via symlink",
            candidate.display()
        );
    }
    Ok(())
}

pub fn promote_scratchpad_to_r(
    project_root: &Path,
    scratch_id: &str,
    target_rel_path: &str,
    source_override: Option<&str>,
) -> anyhow::Result<BufferDescriptor> {
    let normalized_target = if target_rel_path.starts_with("R/") {
        target_rel_path.to_string()
    } else {
        format!("R/{target_rel_path}")
    };
    let normalized_target = if normalized_target.ends_with(".xr") {
        normalized_target
    } else {
        format!("{normalized_target}.xr")
    };
    validate_safe_rel_r_path(&normalized_target)?;

    let raw = match source_override {
        Some(s) => s.to_string(),
        None => {
            let src_path = buffer_disk_path(project_root, scratch_id)?;
            fs::read_to_string(&src_path)?
        }
    };

    let mut clean = raw;
    if let Ok(fmt) = format_xr_source(&clean) {
        clean = fmt;
    }

    let dest = project_root.join(&normalized_target);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
        ensure_contained_within(project_root, parent)?;
    }
    if fs::symlink_metadata(&dest).is_ok() {
        ensure_contained_within(project_root, &dest)?;
    }
    fs::write(&dest, &clean)?;

    let title = Path::new(&normalized_target)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&normalized_target)
        .to_string();
    Ok(BufferDescriptor {
        id: normalized_target.clone(),
        title,
        kind: BufferKind::ProjectFile,
        rel_path: normalized_target,
    })
}

fn validate_safe_rel_name(name: &str) -> anyhow::Result<()> {
    let p = Path::new(name);
    if name.is_empty()
        || p.components().count() != 1
        || !matches!(p.components().next(), Some(Component::Normal(_)))
    {
        bail!("invalid scratchpad filename '{name}'");
    }
    Ok(())
}

fn validate_safe_rel_r_path(rel: &str) -> anyhow::Result<()> {
    let p = Path::new(rel);
    let valid_ext = matches!(
        p.extension().and_then(|s| s.to_str()),
        Some("xr" | "R" | "r")
    );
    let comps = p.components().count();
    let in_r_or_top = (comps == 2 && rel.starts_with("R/")) || comps == 1;
    if p.is_absolute()
        || rel.contains('\\')
        || p.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
        || !in_r_or_top
        || !valid_ext
    {
        bail!(
            "project source path must stay inside R/*.{{xr,R}} or top-level *.{{xr,R}} without '..': '{rel}'"
        );
    }
    Ok(())
}
