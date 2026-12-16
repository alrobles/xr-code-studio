use std::fs;
use tempfile::tempdir;
use xrcs_core::StudioEngine;

#[test]
fn e9_native_xr0405_diagnostics_and_vector_svg_rendering() {
    let dir = tempdir().expect("tempdir");
    let proj = dir.path().join("e9_proj");
    let mut engine = StudioEngine::init_demo(&proj).expect("init_demo");

    // 1. Verify @native (XR0405) diagnostic for untyped parameter
    let bad_source = "@native\nbad_kernel <- function(x) {\n  x + 1.0\n}\n";
    let file_path = proj.join("main.xr");
    fs::write(&file_path, bad_source).expect("write bad_source");
    let mut engine_bad = StudioEngine::open_or_init(&file_path).expect("open bad_source");
    let (diags, _, _, _, _) = engine_bad.analyze();
    assert!(
        diags.iter().any(|d| d.code == "XR0405"),
        "expected XR0405 diagnostic for untyped @native parameter, got: {diags:?}"
    );

    // 2. Verify valid @native kernel produces no XR0405 diagnostic
    let good_source = "@native\ngood_kernel <- function(x: Double): Double {\n  x + 1.0\n}\n";
    fs::write(&file_path, good_source).expect("write good_source");
    let engine_good = StudioEngine::open_or_init(&file_path).expect("open good_source");
    let (good_diags, _, _, _, _) = engine_good.analyze();
    assert!(
        !good_diags.iter().any(|d| d.code == "XR0405"),
        "expected no XR0405 for typed @native kernel, got: {good_diags:?}"
    );

    // 3. Verify real vector SVG rendering through StudioEngine / xr-worker (no pdf-fallback)
    let repl_entry = engine
        .eval_repl("plot(1:5, (1:5)^2, type = 'b')")
        .expect("eval_repl plot");
    assert!(
        repl_entry.plots_created >= 1,
        "expected at least 1 plot created, got {}",
        repl_entry.plots_created
    );
    let state = engine.state_view();
    let plot = state.plots.last().expect("persisted plot artifact");
    assert!(
        std::path::Path::new(&plot.file_path).is_file(),
        "expected persisted SVG file"
    );
    let svg = &plot.svg;
    assert!(
        !svg.contains("pdf-fallback"),
        "expected real vector SVG without pdf-fallback, got: {}",
        &svg[..svg.len().min(300)]
    );
    assert!(
        svg.contains("<path") || svg.contains("<polyline") || svg.contains("<circle"),
        "expected vector SVG primitives (<path, <polyline, or <circle), got: {}",
        &svg[..svg.len().min(300)]
    );
    // Clean up engine_bad mut warning if any
    let _ = &mut engine_bad;
}
