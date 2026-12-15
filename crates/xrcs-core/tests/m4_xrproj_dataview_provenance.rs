use tempfile::tempdir;
use xrcs_core::StudioEngine;

#[test]
fn xrproj_scratchpad_view_df_and_deterministic_provenance_replay() {
    let dir = tempdir().unwrap();
    let engine = StudioEngine::open_or_init(dir.path()).expect("init project");
    assert!(engine.xrproj_path.is_file(), "expected .xrproj manifest");
    assert!(
        engine
            .buffers
            .iter()
            .any(|b| b.id == "scratch:Scratch-1.xr"),
        "expected implicit Scratch-1.xr buffer"
    );

    // Re-open directly via .xrproj file path
    let xrproj_path = engine.xrproj_path.clone();
    drop(engine);
    let mut engine = StudioEngine::open_or_init(&xrproj_path).expect("open via .xrproj");

    // Create a second scratchpad, write code, reject '..' traversal, and promote to R/helpers.xr
    let s2 = engine.new_scratchpad().expect("new scratchpad");
    assert_eq!(s2.title, "Scratch-2.xr");
    engine
        .update_source("double_val <- function(x = 1) {\n  x * 2\n}\n".to_string())
        .expect("edit scratchpad");
    assert!(
        engine.promote_scratchpad(&s2.id, "../escape.xr").is_err(),
        "path traversal must be rejected"
    );
    let promoted = engine
        .promote_scratchpad(&s2.id, "R/helpers.xr")
        .expect("promote scratchpad");
    assert_eq!(promoted.id, "R/helpers.xr");
    assert!(dir.path().join("R/helpers.xr").is_file());

    // View(mtcars) in REPL & paginated slice
    let repl_view = engine.eval_repl("View(mtcars)").expect("View(mtcars)");
    assert!(repl_view.stdout.contains("32 filas"));
    let page = engine
        .view_dataframe_page("mtcars", 0, 10)
        .expect("slice mtcars");
    assert_eq!(page.total_rows, 32);
    assert_eq!(page.rows.len(), 10);

    // Deterministic RNG replay + .xr-provenance.json v1
    let r1 = engine
        .eval_repl("set.seed(42); paste(round(rnorm(4), 6), collapse = ',')")
        .expect("run 1");
    let prov1 = engine
        .export_provenance("audit-head-1")
        .expect("export provenance 1");
    let verify = engine
        .verify_provenance(Some("audit-head-1"))
        .expect("verify provenance");
    assert!(verify.valid);

    let mut engine2 = StudioEngine::open_or_init(&xrproj_path).expect("reopen for replay");
    let r2 = engine2
        .eval_repl("set.seed(42); paste(round(rnorm(4), 6), collapse = ',')")
        .expect("run 2");
    assert_eq!(r1.stdout, r2.stdout);
    let prov2 = engine2
        .export_provenance("audit-head-1")
        .expect("export provenance 2");
    assert_eq!(prov1.rng_state.seed_sha256, prov2.rng_state.seed_sha256);
}
