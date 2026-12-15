//! Plot artifact storage (`.xr-harness/plots/plot_NNN.svg`) and interactive
//! `xr>` REPL turn records for `xr-code-studio`.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotArtifact {
    pub id: usize,
    pub source_label: String,
    pub file_path: String,
    pub svg: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplEntry {
    pub input: String,
    pub inferred_types: Vec<(String, String)>,
    pub stdout: String,
    pub stderr: String,
    pub plots_created: usize,
}

/// Persists a captured SVG plot into `<project_root>/.xr-harness/plots/plot_NNN.svg`
/// and returns a `PlotArtifact` ready for Web Studio & `PlotDeck`.
pub fn persist_plot_svg(
    project_root: &Path,
    id: usize,
    source_label: &str,
    svg: &str,
) -> anyhow::Result<PlotArtifact> {
    let dir = project_root.join(".xr-harness").join("plots");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("plot_{id:03}.svg"));
    fs::write(&path, svg)?;
    Ok(PlotArtifact {
        id,
        source_label: source_label.to_string(),
        file_path: path.to_string_lossy().to_string(),
        svg: svg.to_string(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalGraphicsProtocol {
    SvgWeb,
    Kitty,
    Sixel,
    AsciiGrid,
}

/// Renders a clean ASCII terminal preview of captured SVG plot geometry (`PlotDeck` fallback).
#[must_use]
pub fn svg_to_terminal_preview(svg: &str, width: usize, height: usize) -> String {
    let w = width.clamp(20, 80);
    let h = height.clamp(6, 20);
    let mut grid = vec![vec![' '; w]; h];
    for row in grid.iter_mut().take(h) {
        row[0] = '|';
        row[w - 1] = '|';
    }
    for c in 0..w {
        grid[0][c] = '-';
        grid[h - 1][c] = '-';
    }
    let mut points = 0usize;
    for seg in svg.split("<circle ").skip(1) {
        if let (Some(cx), Some(cy)) = (extract_attr(seg, "cx="), extract_attr(seg, "cy=")) {
            let col = ((cx / 504.0).clamp(0.05, 0.95) * (w as f64 - 2.0)) as usize + 1;
            let row = ((cy / 331.0).clamp(0.05, 0.95) * (h as f64 - 2.0)) as usize + 1;
            if row < h - 1 && col < w - 1 {
                grid[row][col] = '*';
                points += 1;
            }
        }
    }
    if points == 0 {
        let msg = " SVG Vector Plot Ready ";
        let start = w.saturating_sub(msg.len()) / 2;
        for (i, ch) in msg.chars().enumerate() {
            if start + i < w - 1 {
                grid[h / 2][start + i] = ch;
            }
        }
    }
    grid.into_iter()
        .map(|row| row.into_iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_attr(frag: &str, key: &str) -> Option<f64> {
    let idx = frag.find(key)?;
    let rest = &frag[idx + key.len()..];
    let q = rest.chars().next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let inner = &rest[1..];
    let end = inner.find(q)?;
    inner[..end].parse::<f64>().ok()
}
