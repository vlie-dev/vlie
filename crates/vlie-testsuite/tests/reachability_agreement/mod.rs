// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The two judgements of JLS 14.22 agree over every Java gold fixture:
//! `vlie_resolve::completion`, which the reachability diagnostics and name
//! resolution read, and the control-flow graph, which flow analysis reads.
//! Over every statement of every body, a statement the walk reaches is live
//! in the graph, a statement the walk finds unreachable is dead in it, and a
//! body completes normally in both or in neither.
//!
//! The graph models only some exceptions, so it can leave a `catch` block
//! with no edge into it, which 14.22 counts reachable by its own rule; a loop
//! condition and a `for` update aren't statements. Those are left out, as a
//! body with a parse error and a file with a misplaced jump are.

use std::path::Path;

use libtest_mimic::{Failed, Trial};
use rustc_hash::FxHashSet;
use vlie_common::{DiagnosticKind, Language};
use vlie_gold::GoldWriter;
use vlie_gold::layer::{collect_fixtures, trial_name, workspace_root};
use vlie_hir::{BodyWithSourceMap, Expr, ExprId, FunctionLoc, Stmt, StmtId};
use vlie_resolve::completion::{BodyReachability, body_reachability, reachability_from};

use vlie_gold::fixture_trial;

pub(super) fn trials() -> Vec<Trial> {
    let fixtures = collect_fixtures(&workspace_root().join("tests/diagnostics/java"));
    let trials: Vec<_> = fixtures
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "java"))
        .map(|fixture| fixture_trial(trial_name(&fixture), move || check_fixture(&fixture)))
        .collect();
    assert!(!trials.is_empty(), "no Java gold fixtures found");
    trials
}

fn check_fixture(fixture: &Path) -> Result<(), Failed> {
    // A fixture may hold bytes its encoding can't map, which decode as Vlie
    // decodes a source file (ADR-0546).
    let source = vlie_gold::read_fixture(fixture).map_err(|e| Failed::from(e.to_string()))?;
    let name = fixture
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Fixture.java");
    let Ok(writer) = GoldWriter::try_new(&source, name, Language::Java) else {
        return Ok(());
    };
    let db = writer.test_db().db();
    let mut disagreements = Vec::new();
    for (index, file) in writer.files().iter().enumerate() {
        if file.language != Language::Java {
            continue;
        }
        let sf = writer.source_file(index);
        // A jump with no target is an error 14.22 says nothing about: the
        // walk takes it as abrupt and the graph falls through it.
        let misplaced_jump = vlie_parser::queries::syntax_check_diagnostics(db, sf)
            .iter()
            .any(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::JBreakOutsideSwitchOrLoop
                        | DiagnosticKind::JBreakOutsideSwitchExpr
                        | DiagnosticKind::JContinueOutsideLoop
                        | DiagnosticKind::JContinueOutsideSwitchExpr
                        | DiagnosticKind::JYieldOutsideSwitchExpr
                        | DiagnosticKind::JReturnOutsideSwitchExpr
                        | DiagnosticKind::JNotLoopLabel
                        | DiagnosticKind::JUndefinedLabel
                )
            });
        if misplaced_jump {
            continue;
        }
        let fim = vlie_resolve::file_import_map(db, sf);
        for func in vlie_hir::file_functions(db, sf) {
            check_function(db, &fim, func, &mut disagreements);
        }
    }
    if disagreements.is_empty() {
        Ok(())
    } else {
        Err(Failed::from(disagreements.join("\n")))
    }
}

fn check_function<'db>(
    db: &'db dyn vlie_salsa::Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    func: FunctionLoc<'db>,
    out: &mut Vec<String>,
) {
    let bwsm = vlie_hir::function_body(db, func);
    let body = &bwsm.body;
    if body.body_expr.is_none() || body.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)) {
        return;
    }
    let infer = vlie_infer::inference(db, func);
    let view = vlie_def::ClassViewKey::of_file(db, func.file(db));
    let exhaustive = vlie_cfg::expected_exhaustive_switches(db, view, body, &infer);
    let constants = vlie_resolve::constant::body_constants(db, func);
    let scopes = vlie_resolve::completion::scopes_in_force(db, fim, func, &bwsm);
    let graph = vlie_cfg::cfg(body, &scopes, &constants, &exhaustive);

    let mut mapped: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut dead: FxHashSet<ExprId<'db>> = FxHashSet::default();
    for g in vlie_cfg::graphs_with_lambdas(&graph) {
        mapped.extend(g.expr_block_map.keys().copied());
        dead.extend(vlie_cfg::unreachable_code(g).exprs);
    }

    let reach = body_reachability(db, fim, func, &bwsm, &exhaustive);
    let mut walks: Vec<BodyReachability<'db>> = vec![reach.clone()];
    for root in vlie_resolve::completion::statement_roots(&bwsm) {
        walks.push(reachability_from(db, fim, func, &bwsm, root, &exhaustive));
    }
    let excluded = excluded_ranges(&bwsm);
    let judged = |stmt: StmtId<'db>| -> Option<ExprId<'db>> {
        let Stmt::Expr(e) = &body.stmts[stmt] else {
            return None;
        };
        if body.loop_condition_tests.contains(e) || body.for_update_exprs.contains(e) {
            return None;
        }
        let range = range_of(&bwsm, *e);
        if range.is_some_and(|r| excluded.iter().any(|x| x.contains_range(r))) {
            return None;
        }
        mapped.contains(e).then_some(*e)
    };
    for walk in &walks {
        for &stmt in &walk.reachable {
            if let Some(e) = judged(stmt)
                && dead.contains(&e)
            {
                out.push(describe(&bwsm, e, "reached by 14.22, dead in the graph"));
            }
        }
        for &stmt in &walk.unreachable {
            if let Some(e) = judged(stmt)
                && !dead.contains(&e)
            {
                out.push(describe(
                    &bwsm,
                    e,
                    "unreachable by 14.22, live in the graph",
                ));
            }
        }
    }

    let reachable = vlie_cfg::reachable_blocks(&graph);
    let graph_completes = reachable.iter().any(
        |&b| matches!(graph.blocks[b].terminator, vlie_cfg::Terminator::Goto(t) if t == graph.exit),
    );
    if graph_completes != reach.can_complete_normally {
        let root = body.body_expr.expect("checked above");
        out.push(describe(
            &bwsm,
            root,
            &format!(
                "body completes normally: 14.22 says {}, the graph says {graph_completes}",
                reach.can_complete_normally
            ),
        ));
    }
}

/// The `catch` bodies of the body, whose statements the comparison leaves
/// out (see the module comment).
fn excluded_ranges(bwsm: &BodyWithSourceMap<'_>) -> Vec<rowan::TextRange> {
    let body = &bwsm.body;
    let catches = body.exprs.iter().filter_map(|(_, e)| match e {
        Expr::Try { catches, .. } => Some(catches),
        _ => None,
    });
    catches
        .flat_map(|c| c.iter())
        .filter_map(|c| range_of(bwsm, c.body))
        .collect()
}

fn range_of(bwsm: &BodyWithSourceMap<'_>, expr: ExprId<'_>) -> Option<rowan::TextRange> {
    bwsm.source_map
        .expr_map_back
        .get(expr)
        .and_then(|p| p.as_ref())
        .map(|p| p.range)
}

fn describe(bwsm: &BodyWithSourceMap<'_>, expr: ExprId<'_>, what: &str) -> String {
    match range_of(bwsm, expr) {
        Some(r) => format!("{what} at {r:?}"),
        None => format!("{what} at a synthetic statement {expr:?}"),
    }
}
