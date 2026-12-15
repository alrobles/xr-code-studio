//! Conservative `# %% [id]` reactive cell def-use DAG over `xr-hir` (`M3`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use xr_hir::{ExprId, HirExprKind, HirProgram, HirStmt, lower_program};
use xr_syntax::{RParserOptions, parse};

const DYNAMIC_BARRIERS: &[&str] = &[
    "eval", "assign", "source", "attach", "detach", "library", "require", "rm",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellStatus {
    Fresh,
    Stale,
    Tainted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutedCellRecord {
    pub worker_generation: u64,
    pub effective_sha256: String,
    pub exec_seq: u64,
    #[serde(default)]
    pub symbols: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DagCellNode {
    pub id: String,
    pub start_line: usize,
    pub end_line: usize,
    pub source: String,
    pub source_sha256: String,
    pub effective_sha256: String,
    pub defines: Vec<String>,
    pub uses: Vec<String>,
    pub depends_on: Vec<String>,
    pub has_dynamic_barrier: bool,
    pub status: CellStatus,
}

/// Parses `# %% [id]` cells, extracts conservative HIR `def-use` edges and dynamic
/// NSE/search-path barriers, and computes `Fresh | Stale | Tainted` statuses using
/// Merkle `effective_sha256` and monotonic `exec_seq` (eliminating transitive false-`Fresh`).
#[must_use]
pub fn compute_cell_dag(
    full_source: &str,
    worker_generation: u64,
    executed_cells: &BTreeMap<String, ExecutedCellRecord>,
) -> Vec<DagCellNode> {
    let raw_cells = split_raw_cells(full_source);
    let mut def_to_cell: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut status_by_id: BTreeMap<String, CellStatus> = BTreeMap::new();
    let mut effective_by_id: BTreeMap<String, String> = BTreeMap::new();
    let mut nodes = Vec::with_capacity(raw_cells.len());

    for (id, start_line, end_line, cell_src) in raw_cells {
        let mut hasher = Sha256::new();
        hasher.update(cell_src.as_bytes());
        let source_sha256 = hex::encode(hasher.finalize());

        let parsed = parse(&cell_src, RParserOptions::default());
        let prog = lower_program(&parsed.syntax());
        let (must_defined, may_defined, uses, mut has_barrier) = analyze_hir_def_use(&prog);
        if cell_src.contains("<<-") {
            has_barrier = true;
        }

        let mut deps = BTreeSet::new();
        for used in &uses {
            if let Some(producers) = def_to_cell.get(used) {
                for producer in producers {
                    if producer != &id {
                        deps.insert(producer.clone());
                    }
                }
            }
        }

        let mut eff_hasher = Sha256::new();
        eff_hasher.update(source_sha256.as_bytes());
        for dep in &deps {
            eff_hasher.update(b"\n");
            eff_hasher.update(dep.as_bytes());
            eff_hasher.update(b"=");
            if let Some(dep_eff) = effective_by_id.get(dep) {
                eff_hasher.update(dep_eff.as_bytes());
            }
        }
        let effective_sha256 = hex::encode(eff_hasher.finalize());

        let rec_opt = executed_cells.get(&id);
        let is_hash_fresh = worker_generation > 0
            && rec_opt.is_some_and(|rec| {
                rec.worker_generation == worker_generation
                    && rec.effective_sha256 == effective_sha256
                    && deps.iter().all(|d| {
                        executed_cells
                            .get(d)
                            .is_some_and(|dep_rec| rec.exec_seq > dep_rec.exec_seq)
                    })
            });

        let any_dep_stale = deps
            .iter()
            .any(|d| status_by_id.get(d).copied() != Some(CellStatus::Fresh));

        let status = if has_barrier {
            CellStatus::Tainted
        } else if is_hash_fresh && !any_dep_stale {
            CellStatus::Fresh
        } else {
            CellStatus::Stale
        };

        for def in &must_defined {
            def_to_cell.insert(def.clone(), BTreeSet::from([id.clone()]));
        }
        for def in &may_defined {
            if !must_defined.contains(def) {
                def_to_cell
                    .entry(def.clone())
                    .or_default()
                    .insert(id.clone());
            }
        }
        status_by_id.insert(id.clone(), status);
        effective_by_id.insert(id.clone(), effective_sha256.clone());

        nodes.push(DagCellNode {
            id,
            start_line,
            end_line,
            source: cell_src,
            source_sha256,
            effective_sha256,
            defines: may_defined.into_iter().collect(),
            uses: uses.into_iter().collect(),
            depends_on: deps.into_iter().collect(),
            has_dynamic_barrier: has_barrier,
            status,
        });
    }

    nodes
}

fn split_raw_cells(source: &str) -> Vec<(String, usize, usize, String)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut headers: Vec<(String, usize)> = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("# %%") {
            let id = if rest.trim().is_empty() {
                format!("cell_{}", headers.len() + 1)
            } else {
                rest.trim().to_string()
            };
            headers.push((id, idx + 1));
        }
    }

    if headers.is_empty() {
        return vec![(
            "main".to_string(),
            1,
            lines.len().max(1),
            source.to_string(),
        )];
    }

    let mut out = Vec::with_capacity(headers.len());
    for i in 0..headers.len() {
        let (id, start_line) = &headers[i];
        let end_line = if i + 1 < headers.len() {
            headers[i + 1].1.saturating_sub(1)
        } else {
            lines.len()
        };
        let slice = if *start_line <= end_line && *start_line >= 1 {
            lines[start_line - 1..end_line].join("\n")
        } else {
            String::new()
        };
        out.push((id.clone(), *start_line, end_line, slice));
    }
    out
}

fn analyze_hir_def_use(
    prog: &HirProgram,
) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>, bool) {
    let mut must_defined = BTreeSet::new();
    let mut may_defined = BTreeSet::new();
    let mut uses = BTreeSet::new();
    let mut has_barrier = false;

    for stmt in &prog.stmts {
        if let HirStmt::Expr(expr_id) = stmt {
            walk_expr(
                prog,
                *expr_id,
                &mut must_defined,
                &mut may_defined,
                &mut uses,
                &mut has_barrier,
            );
        }
    }
    (must_defined, may_defined, uses, has_barrier)
}

fn walk_expr(
    prog: &HirProgram,
    expr_id: ExprId,
    must_defined: &mut BTreeSet<String>,
    may_defined: &mut BTreeSet<String>,
    uses: &mut BTreeSet<String>,
    has_barrier: &mut bool,
) {
    let expr = prog.expr(expr_id);
    match &expr.kind {
        HirExprKind::Ident(name) => {
            if DYNAMIC_BARRIERS.contains(&name.as_str()) {
                *has_barrier = true;
            }
            if !must_defined.contains(name) {
                uses.insert(name.clone());
            }
        }
        HirExprKind::Assign { target, value, .. } => {
            walk_expr(prog, *value, must_defined, may_defined, uses, has_barrier);
            must_defined.insert(target.clone());
            may_defined.insert(target.clone());
        }
        HirExprKind::Function { params, body, .. } => {
            let mut fn_must = BTreeSet::new();
            for p in params {
                fn_must.insert(p.name.clone());
            }
            let mut fn_may = BTreeSet::new();
            let mut fn_uses = BTreeSet::new();
            walk_expr(
                prog,
                *body,
                &mut fn_must,
                &mut fn_may,
                &mut fn_uses,
                has_barrier,
            );
            for u in fn_uses {
                if !must_defined.contains(&u) {
                    uses.insert(u);
                }
            }
        }
        HirExprKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            walk_expr(prog, *cond, must_defined, may_defined, uses, has_barrier);
            let mut then_must = must_defined.clone();
            walk_expr(
                prog,
                *then_branch,
                &mut then_must,
                may_defined,
                uses,
                has_barrier,
            );
            if let Some(eb) = else_branch {
                let mut else_must = must_defined.clone();
                walk_expr(prog, *eb, &mut else_must, may_defined, uses, has_barrier);
                *must_defined = then_must.intersection(&else_must).cloned().collect();
            }
        }
        HirExprKind::For { var, seq, body, .. } => {
            walk_expr(prog, *seq, must_defined, may_defined, uses, has_barrier);
            let mut loop_must = must_defined.clone();
            loop_must.insert(var.clone());
            may_defined.insert(var.clone());
            walk_expr(prog, *body, &mut loop_must, may_defined, uses, has_barrier);
        }
        HirExprKind::SuperAssign { target, value, .. } => {
            walk_expr(prog, *value, must_defined, may_defined, uses, has_barrier);
            may_defined.insert(target.clone());
            *has_barrier = true;
        }
        HirExprKind::While { cond, body } => {
            walk_expr(prog, *cond, must_defined, may_defined, uses, has_barrier);
            let mut loop_must = must_defined.clone();
            walk_expr(prog, *body, &mut loop_must, may_defined, uses, has_barrier);
        }
        HirExprKind::Repeat { body } => {
            let mut loop_must = must_defined.clone();
            walk_expr(prog, *body, &mut loop_must, may_defined, uses, has_barrier);
        }
        HirExprKind::Return(opt) => {
            if let Some(inner) = opt {
                walk_expr(prog, *inner, must_defined, may_defined, uses, has_barrier);
            }
        }
        HirExprKind::Break | HirExprKind::Next => {}
        HirExprKind::Unary { expr: inner, .. } => {
            walk_expr(prog, *inner, must_defined, may_defined, uses, has_barrier);
        }
        HirExprKind::Binary { lhs, rhs, .. } => {
            walk_expr(prog, *lhs, must_defined, may_defined, uses, has_barrier);
            walk_expr(prog, *rhs, must_defined, may_defined, uses, has_barrier);
        }
        HirExprKind::Call { callee, args, .. } => {
            if let HirExprKind::Ident(fn_name) = &prog.expr(*callee).kind
                && DYNAMIC_BARRIERS.contains(&fn_name.as_str())
            {
                *has_barrier = true;
            }
            walk_expr(prog, *callee, must_defined, may_defined, uses, has_barrier);
            for arg in args {
                if let Some(val) = arg.value {
                    walk_expr(prog, val, must_defined, may_defined, uses, has_barrier);
                }
            }
        }
        HirExprKind::Pipe { lhs, rhs, .. } => {
            walk_expr(prog, *lhs, must_defined, may_defined, uses, has_barrier);
            walk_expr(prog, *rhs, must_defined, may_defined, uses, has_barrier);
        }
        HirExprKind::ExtractDollar { base, .. } => {
            walk_expr(prog, *base, must_defined, may_defined, uses, has_barrier);
        }
        HirExprKind::AssignColumn { base, value, .. } => {
            walk_expr(prog, *base, must_defined, may_defined, uses, has_barrier);
            walk_expr(prog, *value, must_defined, may_defined, uses, has_barrier);
            if let HirExprKind::Ident(name) = &prog.expr(*base).kind {
                must_defined.insert(name.clone());
                may_defined.insert(name.clone());
            }
        }
        HirExprKind::NamespaceRef { .. } => {}
        HirExprKind::Subset { base, args, .. } => {
            walk_expr(prog, *base, must_defined, may_defined, uses, has_barrier);
            for arg in args {
                walk_expr(prog, *arg, must_defined, may_defined, uses, has_barrier);
            }
        }
        HirExprKind::Block(stmts) => {
            for s in stmts {
                if let HirStmt::Expr(e) = s {
                    walk_expr(prog, *e, must_defined, may_defined, uses, has_barrier);
                }
            }
        }
        HirExprKind::FormulaLit { lhs, rhs } => {
            if let Some(l) = lhs {
                walk_expr(prog, *l, must_defined, may_defined, uses, has_barrier);
            }
            walk_expr(prog, *rhs, must_defined, may_defined, uses, has_barrier);
        }
        HirExprKind::Literal(_) | HirExprKind::Placeholder | HirExprKind::Dynamic => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dag_handles_while_repeat_return_and_super_assign_barrier() {
        let src = "\
# %% c1
k <- 0L
while (k < 3L) {
  acc <- k
  k <- k + 1L
}
# %% c2
repeat {
  if (acc > 0L) { break }
  next
}
f <- function(z) { return(z + acc) }
# %% c3
g <- function() { acc <<- 10L }
";
        let nodes = compute_cell_dag(src, 0, &BTreeMap::new());
        assert_eq!(nodes.len(), 3);
        assert!(nodes[0].defines.contains(&"acc".to_string()));
        assert!(!nodes[0].has_dynamic_barrier);
        assert!(nodes[1].depends_on.contains(&"c1".to_string()));
        assert!(!nodes[1].has_dynamic_barrier);
        assert!(nodes[2].has_dynamic_barrier);
        assert_eq!(nodes[2].status, CellStatus::Tainted);
    }
}
