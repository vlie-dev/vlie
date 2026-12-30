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
//!
//! The check runs in the diagnostics trial of the fixture, on the database
//! that holds its parse and its types.

use rustc_hash::FxHashSet;
use vlie_common::{DiagnosticKind, Language};
use vlie_gold::GoldWriter;
use vlie_gold::diag::FileText;
use vlie_hir::{BodyWithSourceMap, Expr, ExprId, FunctionLoc, Stmt, StmtId};
use vlie_resolve::completion::body_walks;

/// Why the two judgements disagree over the Java files `writer` holds, as one
/// problem that names each place, or `None` when they agree.
pub(super) fn disagreement(writer: &GoldWriter) -> Option<String> {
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
        let place = Place {
            label: writer.label(index),
            text: FileText {
                content: &file.content,
                first_line: file.first_line,
            },
        };
        let fim = vlie_resolve::file_import_map(db, sf);
        for func in vlie_hir::file_functions(db, sf) {
            check_function(db, &fim, func, &place, &mut disagreements);
        }
    }
    (!disagreements.is_empty()).then(|| {
        format!(
            "the two judgements of reachability (JLS 14.22) disagree:\n    {}",
            disagreements.join("\n    ")
        )
    })
}

/// Every structural edge must remain present in the typed stage. Type
/// inference can mark an edge dead or add a repeated invocation back edge.
/// Both languages use the same stage check on their diagnostics fixtures.
pub(super) fn stage_disagreement(writer: &GoldWriter) -> Option<String> {
    use vlie_hir::{HirNode, flow::{FlowEdgeKind, FlowPoint}};
    let db = writer.test_db().db();
    let mut failures = Vec::new();
    for (index, file) in writer.files().iter().enumerate() {
        if !matches!(file.language, Language::Java | Language::Kotlin | Language::KotlinScript) {
            continue;
        }
        let sf = writer.source_file(index);
        for func in vlie_hir::file_functions(db, sf) {
            let skeleton = vlie_hir::flow::flow_skeleton(db, func);
            let infer = vlie_infer::inference(db, func);
            let points: FxHashSet<_> = skeleton.edges().map(|(from, _)| from).collect();
            for point in points {
                let typed = infer.typed_successors(&skeleton, point);
                let structural = skeleton.successors(point);
                for edge in structural {
                    if !typed.iter().any(|next| next.target == edge.target && (next.kind == edge.kind || next.kind == FlowEdgeKind::Dead)) {
                        failures.push(format!("{point:?}: structural edge {edge:?} is missing"));
                    }
                }
                for edge in typed {
                    if structural.iter().any(|old| old.target == edge.target) {
                        continue;
                    }
                    if !matches!((point, edge.target), (FlowPoint::Exit(HirNode::Expr(body)), FlowPoint::Enter(HirNode::Expr(entry))) if body == entry)
                        || edge.kind != FlowEdgeKind::Back
                    {
                        failures.push(format!("{point:?}: unexpected typed edge {edge:?}"));
                    }
                }
            }
        }
    }
    (!failures.is_empty()).then(|| format!("control-flow stage disagreement:\n{}", failures.join("\n")))
}

/// The embedded file a disagreement lies in.
struct Place<'a> {
    /// The file's name in a fixture of several files.
    label: Option<&'a str>,
    text: FileText<'a>,
}

fn check_function<'db>(
    db: &'db dyn vlie_salsa::Db,
    fim: &vlie_resolve::FileImportMap<'db>,
    func: FunctionLoc<'db>,
    place: &Place<'_>,
    out: &mut Vec<String>,
) {
    let bwsm = vlie_hir::function_body(db, func);
    let body_base = vlie_hir::body_base_offset(db, func);
    let body = &bwsm.body;
    if body.body_expr.is_none() || body.exprs.iter().any(|(_, e)| matches!(e, Expr::Missing)) {
        return;
    }
    let infer = vlie_infer::inference(db, func);
    let switches = vlie_cfg::SwitchCoverage::of_body(db, func, &bwsm, &infer);
    let exhaustive = &switches.expected_exhaustive;
    let is_enhanced = |switch| exhaustive.contains(&switch);
    let facts = vlie_resolve::SwitchFacts::new(func, &is_enhanced);
    let constants = vlie_resolve::constant::body_constants_with(db, func, &bwsm, &facts);
    let scopes = vlie_resolve::completion::scopes_in_force(db, fim, func, &bwsm, &is_enhanced);
    let graph = vlie_cfg::cfg(body, &scopes, &constants, &switches);

    let mut mapped: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut dead: FxHashSet<ExprId<'db>> = FxHashSet::default();
    for g in vlie_cfg::graphs_with_lambdas(&graph) {
        mapped.extend(g.expr_block_map.keys().copied());
        dead.extend(vlie_cfg::unreachable_code(g).exprs);
    }

    let walks = body_walks(db, fim, func, &bwsm, exhaustive);
    let reach = &walks.body;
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
    for walk in walks.all() {
        for &stmt in &walk.reachable {
            if let Some(e) = judged(stmt)
                && dead.contains(&e)
            {
                out.push(place.describe(
                    &bwsm,
                    body_base,
                    e,
                    "reached by 14.22, dead in the graph",
                ));
            }
        }
        for &stmt in &walk.unreachable {
            if let Some(e) = judged(stmt)
                && !dead.contains(&e)
            {
                out.push(place.describe(
                    &bwsm,
                    body_base,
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
        out.push(place.describe(
            &bwsm,
            body_base,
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
        .expr_source(expr)
        .and_then(|p| p.as_ref())
        .map(|p| p.range_in_body())
}

impl Place<'_> {
    /// `what` with the position of `expr` in the whole fixture.
    fn describe(
        &self,
        bwsm: &BodyWithSourceMap<'_>,
        body_base: rowan::TextSize,
        expr: ExprId<'_>,
        what: &str,
    ) -> String {
        let file = self.label.map_or(String::new(), |name| format!("{name}: "));
        let range = bwsm
            .source_map
            .expr_source(expr)
            .and_then(Option::as_ref)
            .map(|ptr| ptr.file_range(body_base));
        match range {
            Some(range) => format!(
                "{file}{what} at {}..{}",
                self.text.line_col(range.start().into()),
                self.text.line_col(range.end().into())
            ),
            None => format!("{file}{what} at a synthetic statement {expr:?}"),
        }
    }
}
