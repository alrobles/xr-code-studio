//! M3 E2E tests: conservative `# %%` DAG (`Fresh` -> `Stale` invalidation),
//! persistent `xr-worker` `PROMSXP`-safe inspection, and SHA-256 ledger sealing.

use std::sync::{Arc, Mutex};

use serde_json::json;
use xr_worker::find_rscript_bin;
use xrcs_core::StudioEngine;
use xrcs_core::dag::CellStatus;
use xrcs_harness::StudioHarness;

#[tokio::test]
async fn m3_reactive_dag_invalidation_and_live_worker_audit() {
    if find_rscript_bin().is_none() {
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let engine = Arc::new(Mutex::new(
        StudioEngine::init_demo(tmp.path()).expect("init demo"),
    ));
    let harness = StudioHarness::new(Arc::clone(&engine), "m3-dag-session");
    harness
        .hitl
        .set_mode(xrcs_harness::hitl::HitlMode::Disabled);

    // 1. Run all `# %%` cells via harness tool -> both `ingest` and `model` become Fresh
    harness
        .invoke_human_tool("worker_run_cell", json!({ "cell_id": "all" }), "cli")
        .await
        .expect("run all cells");

    {
        let guard = engine.lock().unwrap();
        let view = guard.state_view();
        assert_eq!(view.worker_generation, 1);
        assert!(
            view.dag_cells.iter().all(|c| c.status == CellStatus::Fresh),
            "expected all cells Fresh: {:#?}",
            view.dag_cells
        );
    }

    // 2. Edit upstream `# %% ingest` -> both `ingest` and downstream `model` become Stale
    let updated = concat!(
        "# %% ingest\n",
        "df <: DataFrame<{ mpg: Numeric!na, wt: Numeric!na }> <- mtcars\n",
        "extra <- 123\n",
        "\n",
        "# %% model\n",
        "clean_mpg <- function(x: Numeric!na = 1): Numeric!na {\n",
        "  acc <: Numeric!na <- x * 2\n",
        "  acc\n",
        "}\n",
        "fit <- df |> lm(mpg ~ wt, data = _)\n",
    );
    harness
        .invoke_human_tool(
            "editor_update_source",
            json!({ "source": updated }),
            "web-ui",
        )
        .await
        .expect("update upstream cell");

    {
        let guard = engine.lock().unwrap();
        let view = guard.state_view();
        assert!(
            view.dag_cells.iter().all(|c| c.status == CellStatus::Stale),
            "expected upstream + downstream Stale after edit: {:#?}",
            view.dag_cells
        );
    }

    // 2b. Re-run ONLY upstream `ingest`: downstream `model` MUST stay Stale (transitive DAG invalidation)
    harness
        .invoke_human_tool("worker_run_cell", json!({ "cell_id": "ingest" }), "cli")
        .await
        .expect("re-run upstream ingest only");
    {
        let guard = engine.lock().unwrap();
        let view = guard.state_view();
        let ingest = view.dag_cells.iter().find(|c| c.id == "ingest").unwrap();
        let model = view.dag_cells.iter().find(|c| c.id == "model").unwrap();
        assert_eq!(ingest.status, CellStatus::Fresh);
        assert_eq!(
            model.status,
            CellStatus::Stale,
            "downstream model must stay Stale after only upstream ingest re-ran!"
        );
    }

    // 3. Inspect live env (PROMSXP-safe) + verify SHA-256 ledger chain
    harness
        .invoke_human_tool("worker_inspect_live_env", json!({}), "cli")
        .await
        .expect("inspect live env");

    let verify = harness.ledger.verify_chain().unwrap();
    assert!(verify.valid);
    assert_eq!(verify.entries_checked, 4);
}

#[test]
fn dag_preserves_read_modify_write_edges_column_writes_and_buffer_keys() {
    let src = concat!(
        "# %% c1\n",
        "x <- 10\n",
        "df <- data.frame(a = 1:3)\n",
        "# %% c2\n",
        "x <- x + 5\n",
        "df$b <- c(4, 5, 6)\n",
        "# %% c3\n",
        "y <- x * 2 + sum(df$b)\n",
    );
    let dag = xrcs_core::dag::compute_cell_dag(src, 1, &std::collections::BTreeMap::new());
    assert_eq!(dag.len(), 3);
    assert!(
        dag[1].uses.contains(&"x".to_string()) && dag[1].uses.contains(&"df".to_string()),
        "c2 must record read-modify-write uses on x and df: {:?}",
        dag[1]
    );
    assert_eq!(dag[1].depends_on, vec!["c1".to_string()]);
    assert_eq!(dag[2].depends_on, vec!["c2".to_string()]);
}

#[test]
fn dag_preserves_conditional_may_definitions_and_formula_uses() {
    let src = concat!(
        "# %% c1\n",
        "x <- 1\n",
        "flag <- TRUE\n",
        "# %% c2\n",
        "if (flag) {\n",
        "  x <- 2\n",
        "}\n",
        "# %% c3\n",
        "y <- x + 1\n",
        "f <- y ~ x + z_env\n",
    );
    let dag = xrcs_core::dag::compute_cell_dag(src, 1, &std::collections::BTreeMap::new());
    assert_eq!(dag.len(), 3);
    assert_eq!(
        dag[2].depends_on,
        vec!["c1".to_string(), "c2".to_string()],
        "conditional may_defined in c2 must preserve c1 as reachable producer: {:?}",
        dag[2]
    );
    assert!(
        dag[2].uses.contains(&"z_env".to_string()),
        "FormulaLit RHS symbol z_env must appear in uses: {:?}",
        dag[2]
    );
}

#[tokio::test]
async fn multibuffer_composite_keys_cross_buffer_invalidation_and_repl_mutation() {
    if find_rscript_bin().is_none() {
        return;
    }
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut engine = StudioEngine::init_demo(tmp.path()).expect("init demo");
    engine
        .update_source(concat!("# %% c1\n", "x <- 10\n", "# %% c2\n", "indep <- 99\n",).to_string())
        .expect("update R/analysis.xr");
    engine
        .run_cell("all")
        .expect("run all cells in analysis.xr");
    assert!(
        engine
            .state_view()
            .dag_cells
            .iter()
            .all(|c| c.status == CellStatus::Fresh)
    );

    let scratch = engine.new_scratchpad().expect("new scratchpad");
    engine
        .update_source("# %% c1\nx <- 20\n".to_string())
        .expect("write scratchpad c1");
    engine.run_cell("c1").expect("run c1 in scratchpad");
    assert_ne!(scratch.id, "R/analysis.xr");

    engine.switch_buffer("R/analysis.xr").expect("switch back");
    let view_after_scratch = engine.state_view();
    assert_eq!(view_after_scratch.dag_cells[0].status, CellStatus::Stale);
    assert_eq!(view_after_scratch.dag_cells[1].status, CellStatus::Fresh);

    engine.eval_repl("indep <- 100").expect("REPL mutation");
    let view_after_repl = engine.state_view();
    assert_eq!(view_after_repl.dag_cells[1].status, CellStatus::Stale);
}
