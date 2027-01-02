// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Agreement of the structural, typed, and materialized flow stages on every
//! Java and Kotlin diagnostics fixture. Structural edges survive attribution
//! or become dead; contract bounds add precisely the permitted invocation
//! edges. The diagnostic graph must realize those typed exit decisions.
//!
//! The Java completion projection additionally follows JLS 14.22. `catch`
//! bodies, which the graph can leave without an exceptional predecessor, loop
//! tests and `for` updates are left out of the Java statement comparison. A
//! malformed jump or missing HIR expression cannot establish agreement on
//! completion.

use rustc_hash::FxHashSet;
use vlie_binary_declarations::InvocationKind;
use vlie_cfg_queries::{Cfg, CfgOp, Terminator};
use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind;
use vlie_gold::GoldWriter;
use vlie_gold::diag::FileText;
use vlie_hir_queries::flow::{FlowControl, FlowEdgeKind, FlowPoint, FlowSkeleton, WhenCoverage};
use vlie_hir_queries::{
    BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InferenceResult, Stmt, StmtId,
};
use vlie_name_resolution::completion::body_walks;

/// Check the stages using the database already attributed by the fixture.
/// The result names every disagreement in a deterministic order.
pub(super) fn stage_disagreement(writer: &GoldWriter, java_completion: bool) -> Option<String> {
    let db = writer.test_db().db();
    let mut failures = Vec::new();
    for (index, file) in writer.files().iter().enumerate() {
        if !matches!(
            file.language,
            Language::Java | Language::Kotlin | Language::KotlinScript
        ) {
            continue;
        }
        let sf = writer.source_file(index);
        let misplaced_jump = file.language == Language::Java
            && vlie_parse_queries::queries::syntax_check_diagnostics(db, sf)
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
        let place = Place {
            label: writer.label(index),
            text: FileText {
                content: &file.content,
                first_line: file.first_line,
            },
        };
        for func in vlie_hir_queries::file_functions(db, sf) {
            let skeleton = vlie_hir_queries::flow::flow_skeleton(db, func);
            let infer = vlie_inference_bodies::inference(db, func);
            check_typed_edges(&skeleton, &infer, &mut failures);
            let source = vlie_hir_queries::function_body(db, func);
            if misplaced_jump
                || source.body.body_expr.is_none()
                || source
                    .body
                    .exprs
                    .iter()
                    .any(|(_, expr)| matches!(expr, Expr::Missing))
            {
                continue;
            }
            let Some(graph) = vlie_cfg_queries::body_flow_graph(db, func) else {
                failures.push(format!(
                    "{func:?}: attributed body has no materialized flow graph"
                ));
                continue;
            };
            let base = vlie_hir_queries::body_base_offset(db, func);
            let check = BodyCheck {
                source: &source,
                skeleton: &skeleton,
                infer: &infer,
                graph: &graph,
                place: &place,
                base,
                language: file.language,
            };
            check_materialized(&check, &mut failures);
            if java_completion && file.language == Language::Java {
                let fim = vlie_name_resolution::file_import_map(db, sf);
                check_java_completion(db, &fim, func, &check, &mut failures);
            }
        }
    }
    failures.sort();
    failures.dedup();
    (!failures.is_empty()).then(|| {
        format!(
            "control-flow stage disagreement:\n    {}",
            failures.join("\n    ")
        )
    })
}

fn exhaustive_match<'db>(
    skeleton: &FlowSkeleton<'db>,
    infer: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> bool {
    let empty_java_statement = matches!(
        skeleton.control(HirNode::Expr(expr)),
        Some(FlowControl::Match {
            arms,
            is_expression: false,
            ..
        }) if arms.is_empty()
    );
    (infer.java_exhaustive_switches().contains(&expr) && !empty_java_statement)
        || infer
            .when_coverage()
            .iter()
            .any(|&(id, coverage)| id == expr && coverage == WhenCoverage::Exhaustive)
}

/// The attributed stage can close structural paths, attach an exceptional
/// continuation to a Nothing value, and add an in-place invocation repeat.
fn check_typed_edges<'db>(
    skeleton: &FlowSkeleton<'db>,
    infer: &InferenceResult<'db>,
    failures: &mut Vec<String>,
) {
    let points: FxHashSet<_> = skeleton
        .edges()
        .flat_map(|(from, edge)| [from, edge.target])
        .chain(
            infer
                .dead_normal_exits()
                .iter()
                .map(|&expr| FlowPoint::Exit(HirNode::Expr(expr))),
        )
        .collect();
    for point in points {
        let typed = infer.typed_successors(skeleton, point);
        let structural = skeleton.successors(point);
        for edge in structural {
            if !typed.iter().any(|next| {
                next.target == edge.target
                    && (next.kind == edge.kind || next.kind == FlowEdgeKind::Dead)
            }) {
                failures.push(format!("{point:?}: structural edge {edge:?} is missing"));
            }
        }
        let repeated_entry = match point {
            FlowPoint::LambdaReturn(lambda)
                if infer.lambda_completes_normally(lambda) != Some(false)
                    && matches!(
                        infer.lambda_invocation(lambda),
                        Some(None | Some(InvocationKind::AtLeastOnce))
                    ) =>
            {
                skeleton.lambda_entry(lambda)
            }
            _ => None,
        };
        let exception = match point {
            FlowPoint::Exit(HirNode::Expr(expr)) if infer.dead_normal_exits().contains(&expr) => {
                Some(skeleton.exception_exit(expr))
            }
            _ => None,
        };
        let mut repeated = false;
        for edge in &typed {
            if structural.iter().any(|old| {
                old.target == edge.target
                    && (old.kind == edge.kind || edge.kind == FlowEdgeKind::Dead)
            }) {
                continue;
            }
            if edge.kind == FlowEdgeKind::Back && repeated_entry == Some(edge.target) {
                repeated = true;
            } else if edge.kind != FlowEdgeKind::Throw || exception != Some(edge.target) {
                failures.push(format!("{point:?}: unexpected typed edge {edge:?}"));
            }
        }
        if repeated_entry.is_some() && !repeated {
            failures.push(format!("{point:?}: repeated invocation has no back edge"));
        }
        if let Some(exception) = exception
            && !typed
                .iter()
                .any(|edge| edge.kind == FlowEdgeKind::Throw && edge.target == exception)
        {
            failures.push(format!("{point:?}: Nothing value has no exceptional exit"));
        }
        match point {
            FlowPoint::MatchMiss(expr) => {
                let should_be_dead = exhaustive_match(skeleton, infer, expr);
                if typed
                    .iter()
                    .any(|edge| (edge.kind == FlowEdgeKind::Dead) != should_be_dead)
                {
                    failures.push(format!(
                        "{point:?}: missed-label continuation disagrees with match coverage"
                    ));
                }
            }
            FlowPoint::Enter(HirNode::Expr(lambda)) if skeleton.lambda_body(lambda).is_some() => {
                // Creation of the literal never executes its body or cuts
                // off a following argument, regardless of invocation kind.
                let creation_exit = FlowPoint::Exit(HirNode::Expr(lambda));
                if !typed
                    .iter()
                    .any(|edge| edge.target == creation_exit && edge.kind == FlowEdgeKind::Normal)
                {
                    failures.push(format!("{point:?}: lambda creation has no normal exit"));
                }
            }
            FlowPoint::InvokeLambda(lambda) => {
                let bypass_dead = infer.is_called_in_place(lambda);
                let entry_dead = infer.lambda_invocation(lambda).is_none();
                for edge in structural {
                    let should_be_dead = match edge.kind {
                        FlowEdgeKind::Normal => bypass_dead,
                        FlowEdgeKind::LambdaEntry => entry_dead,
                        _ => continue,
                    };
                    if !typed.iter().any(|next| {
                        next.target == edge.target
                            && (next.kind == FlowEdgeKind::Dead) == should_be_dead
                    }) {
                        failures.push(format!(
                            "{point:?}: invocation edge {edge:?} disagrees with its bound"
                        ));
                    }
                }
            }
            FlowPoint::LambdaReturn(lambda) => {
                let should_be_dead = infer.lambda_invocation(lambda).is_none()
                    || infer.lambda_completes_normally(lambda) == Some(false);
                for edge in structural
                    .iter()
                    .filter(|edge| edge.kind == FlowEdgeKind::LambdaExit)
                {
                    if !typed.iter().any(|next| {
                        next.target == edge.target
                            && (next.kind == FlowEdgeKind::Dead) == should_be_dead
                    }) {
                        failures.push(format!(
                            "{point:?}: invocation continuation disagrees with typed completion"
                        ));
                    }
                }
            }
            _ if exception.is_some()
                && typed.iter().any(|edge| {
                    edge.kind != FlowEdgeKind::Dead
                        && !(edge.kind == FlowEdgeKind::Throw && exception == Some(edge.target))
                }) =>
            {
                failures.push(format!(
                    "{point:?}: Nothing value has a live non-exceptional exit"
                ));
            }
            _ => {}
        }
    }
}

fn normal_operation(op: CfgOp<'_>) -> bool {
    matches!(
        op,
        CfgOp::Expr(_)
            | CfgOp::Read(..)
            | CfgOp::Write(..)
            | CfgOp::Store(_)
            | CfgOp::Nested(_)
            | CfgOp::Declare(_)
            | CfgOp::Unassign(_)
    )
}

struct BodyCheck<'a, 'db> {
    source: &'a BodyWithSourceMap<'db>,
    skeleton: &'a FlowSkeleton<'db>,
    infer: &'a InferenceResult<'db>,
    graph: &'a Cfg<'db>,
    place: &'a Place<'a>,
    base: rowan::TextSize,
    language: Language,
}

fn check_materialized(check: &BodyCheck<'_, '_>, failures: &mut Vec<String>) {
    let BodyCheck {
        source,
        infer,
        graph,
        place,
        base,
        ..
    } = *check;
    let typed_dead: FxHashSet<_> = infer.dead_normal_exits().iter().copied().collect();
    for graph in vlie_cfg_queries::graphs_with_lambdas(graph) {
        let reached = vlie_cfg_queries::reachable_blocks(graph);
        for (index, nested) in graph.nested.iter().enumerate() {
            let lambda = nested.lambda;
            if !infer.is_called_in_place(lambda) {
                continue;
            }
            let Some(completes) = infer.lambda_completes_normally(lambda) else {
                continue;
            };
            if nested.graph.completes_normally() != completes {
                failures.push(place.describe(
                    source,
                    base,
                    lambda,
                    "typed and materialized lambda normal completion disagree",
                ));
            }
            if !completes {
                for (id, block) in graph.blocks.iter().filter(|(id, _)| reached.contains(id)) {
                    for (position, op) in block.ops.iter().enumerate() {
                        if !matches!(op, CfgOp::Nested(i) if usize::try_from(*i).ok() == Some(index))
                        {
                            continue;
                        }
                        if !matches!(
                            block.terminator,
                            Terminator::Throw { .. } | Terminator::Unreachable
                        ) || block.ops[position + 1..]
                            .iter()
                            .copied()
                            .any(normal_operation)
                        {
                            failures.push(place.describe(
                                source,
                                base,
                                lambda,
                                &format!(
                                    "required non-completing lambda leaves a normal path in {id:?}"
                                ),
                            ));
                        }
                    }
                }
            }
        }
        for (id, block) in graph.blocks.iter().filter(|(id, _)| reached.contains(id)) {
            for (position, op) in block.ops.iter().enumerate() {
                let expr = match *op {
                    CfgOp::Expr(expr) => expr,
                    CfgOp::Read(_, expr)
                        if matches!(source.body.exprs[expr], Expr::Path(_) | Expr::LocalRef(_)) =>
                    {
                        expr
                    }
                    // An implicit value invocation reads its callee at the
                    // call's ExprId before evaluating args; its result is
                    // the later Expr operation, not that preliminary read.
                    _ => continue,
                };
                if !typed_dead.contains(&expr) {
                    continue;
                }
                // The emitted value is in the actual reachable graph. A
                // dead lexical successor is distinct from its live exception
                // or finally continuation, and no normal op evaluates after it.
                let dead = block.dead_successor;
                if dead.is_none_or(|next| block.successors().contains(&next))
                    || block.ops[position + 1..]
                        .iter()
                        .copied()
                        .any(normal_operation)
                {
                    failures.push(place.describe(
                        source,
                        base,
                        expr,
                        &format!("typed dead value has a normal continuation in {id:?}"),
                    ));
                }
            }
        }
        check_match_miss(check, graph, failures);
    }
}

fn check_match_miss<'db>(check: &BodyCheck<'_, 'db>, graph: &Cfg<'db>, failures: &mut Vec<String>) {
    let BodyCheck {
        source,
        skeleton,
        infer,
        place,
        base,
        language,
        ..
    } = *check;
    // The dispatches with a missed-label continuation, which most graphs lack.
    let missed: Vec<_> = graph
        .blocks
        .iter()
        .filter_map(|(_, block)| match &block.terminator {
            Terminator::Switch {
                scrutinee,
                arms,
                default: Some(miss),
            } => Some((scrutinee, arms, *miss)),
            _ => None,
        })
        // Javac's liveness projection can continue vacuously after a
        // switch expression whose arms all diverge. This dataflow edge
        // carries no runtime path selecting an unmatched label.
        .filter(|&(_, _, miss)| {
            language != Language::Java || !graph.blocks[miss].ops.contains(&CfgOp::Vacuous)
        })
        .collect();
    if missed.is_empty() {
        return;
    }
    for (node, control) in skeleton.controls() {
        let Some(expr) = node.as_expr() else { continue };
        let FlowControl::Match {
            scrutinee,
            arms,
            default,
            ..
        } = control
        else {
            continue;
        };
        if !*default && !exhaustive_match(skeleton, infer, expr) {
            continue;
        }
        let last = arms
            .last()
            .and_then(|arm| arm.alternatives().last())
            .map(|test| test.pattern());
        for &(_, dispatched, _) in missed.iter().filter(|(on, ..)| *on == scrutinee) {
            // Java dispatches all label alternatives at once. Kotlin checks
            // each alternative in order; only its final test can expose a
            // failed-label continuation out of the whole match.
            let is_final_dispatch = if language == Language::Java {
                dispatched.len() == arms.len()
                    && dispatched
                        .iter()
                        .zip(arms)
                        .all(|((pat, _), arm)| *pat == Some(arm.pat))
            } else {
                match last {
                    Some(last) => dispatched.iter().any(|(pat, _)| *pat == Some(last)),
                    None => dispatched.is_empty(),
                }
            };
            if is_final_dispatch {
                failures.push(place.describe(
                    source,
                    base,
                    expr,
                    "exhaustive typed match was materialized with a missed-label continuation",
                ));
            }
        }
    }
}

/// The embedded file a disagreement lies in.
struct Place<'a> {
    /// The file's name in a fixture of several files.
    label: Option<&'a str>,
    text: FileText<'a>,
}

fn check_java_completion<'db>(
    db: &'db dyn vlie_salsa::Db,
    fim: &vlie_name_resolution::FileImportMap<'db>,
    func: FunctionLoc<'db>,
    check: &BodyCheck<'_, 'db>,
    out: &mut Vec<String>,
) {
    let BodyCheck {
        source: bwsm,
        infer,
        graph,
        place,
        base: body_base,
        ..
    } = *check;
    let body = &bwsm.body;
    let exhaustive = infer.java_exhaustive_switches().iter().copied().collect();

    let mut mapped: FxHashSet<ExprId<'db>> = FxHashSet::default();
    let mut dead: FxHashSet<ExprId<'db>> = FxHashSet::default();
    for g in vlie_cfg_queries::graphs_with_lambdas(graph) {
        mapped.extend(g.expr_block_map.keys().copied());
        dead.extend(vlie_cfg_queries::unreachable_code(g).exprs);
    }

    let walks = body_walks(db, fim, func, bwsm, &exhaustive);
    let reach = &walks.body;
    let excluded = excluded_ranges(bwsm);
    let judged = |stmt: StmtId<'db>| -> Option<ExprId<'db>> {
        let Stmt::Expr(e) = &body.stmts[stmt] else {
            return None;
        };
        if body.loop_condition_tests.contains(e) || body.for_update_exprs.contains(e) {
            return None;
        }
        let range = range_of(bwsm, *e);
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
                out.push(place.describe(bwsm, body_base, e, "reached by 14.22, dead in the graph"));
            }
        }
        for &stmt in &walk.unreachable {
            if let Some(e) = judged(stmt)
                && !dead.contains(&e)
            {
                out.push(place.describe(
                    bwsm,
                    body_base,
                    e,
                    "unreachable by 14.22, live in the graph",
                ));
            }
        }
    }

    let reachable = vlie_cfg_queries::reachable_blocks(graph);
    let graph_completes = reachable.iter().any(
        |&b| matches!(graph.blocks[b].terminator, vlie_cfg_queries::Terminator::Goto(t) if t == graph.exit),
    );
    if graph_completes != reach.can_complete_normally {
        let root = body.body_expr.expect("checked above");
        out.push(place.describe(
            bwsm,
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
