// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Per-body and file-level flow-analysis diagnostics for Java and Kotlin.
//!
//! [`flow_diagnostics`] drives the Java CFG, dataflow, capture, try-resource,
//! JLS 14.22 completion, switch-exhaustiveness, and liveness passes, and
//! delegates Kotlin bodies to [`crate::kotlin_flow`]. [`file_flow_diagnostics`]
//! aggregates every body in a file together with Java blank-`final` field and
//! class-initializer checks. See
//! `project/specs/SPC-0620-control-flow-and-dataflow.md`.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode,
    InferenceResult, each_child, each_pat_expr, file_functions, function_body,
};
use vlie_inference_bodies::inference;
use vlie_salsa::{Db, SourceFile};

use crate::effective_finality::{CapturedUse, Reassigned, inner_class_uses};
use vlie_cfg_model::definite_assignment::SolvedDefiniteAssignment;

/// The Java diagnostics flow analysis reports. Each one's check inspects the
/// whole body, so the flow query counts it once per body (REQ-3916).
const JAVA_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::AssignmentToFinal,
    DiagnosticKind::FallthroughToPattern,
    DiagnosticKind::FinalFieldNotInitializedInDefaultConstructor,
    DiagnosticKind::FinalParameterAssignment,
    DiagnosticKind::FinalVariableAssignedInLoop,
    DiagnosticKind::FinalVariableMightAlreadyBeAssigned,
    DiagnosticKind::MissingReturnStatement,
    DiagnosticKind::NonEffectivelyFinalCapture,
    DiagnosticKind::NonExhaustiveSwitchExpression,
    DiagnosticKind::NonExhaustiveSwitchStatement,
    DiagnosticKind::SwitchExpressionCompletesNormally,
    DiagnosticKind::SwitchExpressionNoResultExpressions,
    DiagnosticKind::TryResourceNotEffectivelyFinal,
    DiagnosticKind::UnreachableStatement,
    DiagnosticKind::VariableMightNotBeInitialized,
];

/// Compute the flow-analysis diagnostics for a single Java or Kotlin body.
///
/// Salsa query: depends on the body, its inference result, and the file's flow
/// graph and resolution facts.
#[salsa::tracked(returns(clone), lru = 128)]
pub fn flow_diagnostics<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[Diagnostic]> {
    let bwsm = function_body(db, func);
    let infer = inference(db, func);
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Flow);
    crate::counters::FLOW_BODIES.incr();
    let codes = if is_kotlin_file(db, func) {
        crate::kotlin_flow::CODES
    } else {
        JAVA_CODES
    };
    vlie_runtime::counters::record_stage(codes, 1);
    let mut out = Vec::new();
    if bwsm.body.roots().next().is_some() {
        let clean_parse = !bwsm
            .body
            .exprs
            .iter()
            .any(|(_, e)| matches!(e, Expr::Missing));
        // A broken parse leaves `Expr::Missing` nodes; error recovery around
        // them can make a diagnostic that depends on *which paths the CFG
        // takes* misleading (see the `clean_parse`-gated block below). Poison
        // lattice design decision (issue #205): rather than a per-fact
        // `Known`/`Unknown`/`Inconsistent` state threaded through every
        // `Analysis` impl, the CFG builder already lowers `Expr::Missing` as
        // an inert leaf (`CfgOp::Expr`, emitted like any other expression
        // statement — see `CfgBuilder::lower_expr`) that never desyncs a
        // binding's own read/write bits, and a malformed `Stmt::Let`
        // initializer (`int x = <missing>;`) still emits a normal
        // `CfgOp::Write` (see `CfgBuilder::lower_stmt`) exactly as a real
        // initializer would. So the four diagnostics below — purely
        // per-binding read/write-count checks, none of them CFG-topology- or
        // completion-sensitive — are sound to run unconditionally, even when
        // the body has a `Missing` node elsewhere. Only the
        // reachability/completion-sensitive diagnostics further down, and the
        // K19009 of the jump walk, need the blanket gate, `clean_parse`. See
        // "Poison Lattice for Malformed Bodies" in the book for the full
        // alternatives comparison.
        if is_java_file(db, func)
            && let Some(sf) = db.lookup_file(func.file(db))
        {
            // The pattern variables a statement doesn't introduce after it
            // are out of the tree the graph resolves locals against, as they
            // are out of name resolution's (JLS 6.3.2).
            let fim = vlie_name_resolution::file_import_map(db, sf);
            let expected_exhaustive: FxHashSet<ExprId<'db>> =
                infer.java_exhaustive_switches().iter().copied().collect();
            let scopes = vlie_name_resolution::completion::scopes_in_force(
                db,
                &fim,
                func,
                &bwsm,
                &|switch| expected_exhaustive.contains(&switch),
            );
            let Some(cfg) = ({
                let _stage = func.stage_span(db, "cfg", "flow_diagnostics");
                crate::body_flow_graph(db, func)
            }) else {
                return out.into();
            };
            let _stage = func.stage_span(db, "dataflow", "flow_diagnostics");

            // J21001: a local read where the variable is not definitely assigned
            // on every incoming path, a lambda body's reads included. Solve
            // once and reuse the results for inner-class creation checks below.
            let da =
                vlie_cfg_model::definite_assignment::solve_definite_assignment_with_lambdas(&cfg);
            let mut seen_uninit: FxHashSet<(BindingId<'db>, ExprId<'db>)> = FxHashSet::default();
            for &(err, _) in &da.errors_with_graph {
                if seen_uninit.insert((err.binding, err.use_expr))
                    && let Some(range) = expr_range(&bwsm.source_map, err.use_expr)
                {
                    let name = bwsm.body.bindings[err.binding].name.clone();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::VariableMightNotBeInitialized,
                        range,
                        [name],
                    ));
                }
            }

            // J21002 / J21003 / J21005 / J21006: writes that violate the
            // single-assignment rule for a `final` parameter or local.
            // Immutability is read from the HIR binding (`is_mutable == false`
            // for a `final` declaration). A try-with-resources resource is
            // final too, but assigning it is an attribution error of its own
            // (J21009), which type inference reports.
            // A local a processor plugin makes final, Lombok's `val`, is
            // final too (REQ-1496).
            // javac reports a write to a `catch` parameter declared `final`
            // as one to a final parameter. A multi-catch parameter is final
            // by itself and keeps J21006.
            let violation_rank = |v: crate::FinalViolation| -> u8 {
                match v {
                    crate::FinalViolation::Param => 3,
                    crate::FinalViolation::Initialized => 2,
                    crate::FinalViolation::MightAlreadyBeAssigned => 1,
                    crate::FinalViolation::AssignedInLoop => 0,
                }
            };
            let mut final_writes: Vec<crate::FinalWrite<'db>> = Vec::new();
            let mut final_write_index: FxHashMap<(BindingId<'db>, ExprId<'db>), usize> =
                FxHashMap::default();
            for g in crate::graphs_with_lambdas(&cfg) {
                for err in crate::final_write_violations(g, |b| {
                    (!bwsm.body.bindings[b].is_mutable || infer.is_final_binding(b))
                        && !bwsm.scopes.is_try_resource(b)
                }) {
                    let key = (err.binding, err.write_expr);
                    if let Some(&idx) = final_write_index.get(&key) {
                        if violation_rank(err.violation)
                            > violation_rank(final_writes[idx].violation)
                        {
                            final_writes[idx].violation = err.violation;
                        }
                    } else {
                        final_write_index.insert(key, final_writes.len());
                        final_writes.push(err);
                    }
                }
            }
            let mut single_catch_params: Option<FxHashSet<BindingId<'db>>> = None;
            let mut is_single_catch_param = |binding: BindingId<'db>| {
                single_catch_params
                    .get_or_insert_with(|| {
                        bwsm.body
                            .exprs
                            .iter()
                            .filter_map(|(_, e)| match e {
                                Expr::Try { catches, .. } => Some(catches.iter()),
                                _ => None,
                            })
                            .flatten()
                            .filter(|c| c.exception_types.len() == 1)
                            .map(|c| c.binding)
                            .collect()
                    })
                    .contains(&binding)
            };
            for err in final_writes {
                if let Some(range) = expr_range(&bwsm.source_map, err.write_expr) {
                    let name = bwsm.body.bindings[err.binding].name.clone();
                    let kind = match err.violation {
                        crate::FinalViolation::Param => DiagnosticKind::FinalParameterAssignment,
                        crate::FinalViolation::Initialized
                            if is_single_catch_param(err.binding) =>
                        {
                            DiagnosticKind::FinalParameterAssignment
                        }
                        crate::FinalViolation::Initialized => DiagnosticKind::AssignmentToFinal,
                        crate::FinalViolation::MightAlreadyBeAssigned => {
                            DiagnosticKind::FinalVariableMightAlreadyBeAssigned
                        }
                        crate::FinalViolation::AssignedInLoop => {
                            DiagnosticKind::FinalVariableAssignedInLoop
                        }
                    };
                    out.push(Diagnostic::with_args(kind, range, [name]));
                }
            }

            // J21007: a local captured by a lambda must be effectively final
            // (JLS 4.12.4). A capture is a read, inside a lambda body, of a
            // binding declared in the enclosing method.
            let uses = inner_class_uses(db, func, &bwsm);
            let reassigned = Reassigned::new(&cfg, &uses);
            collect_effectively_final_captures(
                &bwsm,
                &scopes,
                &infer,
                &cfg,
                &reassigned.in_body,
                &mut out,
            );
            collect_inner_class_captures(
                &bwsm,
                &infer,
                &cfg,
                &da,
                uses,
                &reassigned.anywhere,
                &mut out,
            );
            crate::try_resources::collect_resource_variables(
                db,
                func,
                &bwsm,
                &infer,
                &reassigned.in_body,
                &mut out,
            );
            crate::try_resources::collect_explicit_close_of_try_resources(
                db, &fim, func, &bwsm, &scopes, &infer, &mut out,
            );
            crate::try_resources::collect_unreferenced_resources(
                db, func, &bwsm, &scopes, &infer, &mut out,
            );

            // J19007, J22009 and J20008 read whether a switch group or a
            // `finally` completes normally. javac reports them past a syntax
            // error too, and an erroneous expression statement completes
            // normally in both judgements, so no parse gate holds them back.
            // One 14.22 walk of the block and of each lambda body and switch
            // expression arm serves every judgement below.
            let walks = vlie_name_resolution::completion::body_walks(
                db,
                &fim,
                func,
                &bwsm,
                &expected_exhaustive,
            );
            collect_completion_diagnostics(db, func, &bwsm, &walks, &mut out);

            // J50002 / J50003: error recovery around a `Missing` node can
            // drop a read, which would leave a used local looking unused, so
            // liveness reads a clean body only.
            if clean_parse {
                crate::unused_locals::collect(db, func, &bwsm, &cfg, &mut out);
            }

            // The remaining Java CFG diagnostics all depend on which paths the
            // CFG considers taken or completing — a malformed trailing
            // statement's `Missing` node risks a false report there (J20001's
            // own contract explicitly suppresses "follows an error node"), so
            // these stay behind the blanket `clean_parse` gate.
            if clean_parse {
                // J20001: each statement javac's liveness finds dead
                // (REQ-4950).
                for range in unreachable_statements(&bwsm, &walks) {
                    out.push(Diagnostic::new(DiagnosticKind::UnreachableStatement, range));
                }

                // J20003: a value-returning method whose body can complete
                // normally (JLS 8.4.7, 14.22) is missing a return on some path.
                if function_returns_value(db, func) && walks.body.reaches_end {
                    // Mark the body's closing brace, where control falls off
                    // the end, as javac does (ADR-0384).
                    let range = bwsm
                        .body
                        .body_expr
                        .and_then(|e| expr_range(&bwsm.source_map, e))
                        .filter(|r| !r.is_empty())
                        .map(|r| rowan::TextRange::new(r.end() - rowan::TextSize::from(1), r.end()))
                        .unwrap_or_default();
                    out.push(Diagnostic::new(
                        DiagnosticKind::MissingReturnStatement,
                        range,
                    ));
                }

                // J20006: a switch-expression arm that can complete normally
                // without yielding a value. A rule reports at its block, and
                // colon-form groups, which fall into one another and so out
                // of the switch only past its last group, report once at the
                // switch's closing brace, as javac does.
                let mut closing_braces: FxHashSet<rowan::TextRange> = FxHashSet::default();
                for &(switch, arm) in cfg.switch_arm_blocks.iter() {
                    // Every switch expression arm is a root of its own.
                    if !walks.of_root(arm).is_some_and(|walk| walk.reaches_end) {
                        continue;
                    }
                    let range = match expr_range(&bwsm.source_map, arm).filter(|r| !r.is_empty()) {
                        Some(range) => range,
                        None => match expr_range(&bwsm.source_map, switch) {
                            Some(r) if !r.is_empty() => {
                                let brace = rowan::TextRange::new(
                                    r.end() - rowan::TextSize::from(1),
                                    r.end(),
                                );
                                if !closing_braces.insert(brace) {
                                    continue;
                                }
                                brace
                            }
                            _ => continue,
                        },
                    };
                    // javac reports both at a closing brace.
                    out.push(
                        Diagnostic::new(DiagnosticKind::SwitchExpressionCompletesNormally, range)
                            .with_reported_at(range.end() - rowan::TextSize::from(1)),
                    );
                }

                // J20007: a switch expression with no result expression. javac
                // decides this while attributing, so it holds beside J20006
                // for an arm that completes normally.
                for &sw in cfg.switch_no_result.iter() {
                    if let Some(range) = expr_range(&bwsm.source_map, sw) {
                        out.push(Diagnostic::new(
                            DiagnosticKind::SwitchExpressionNoResultExpressions,
                            range,
                        ));
                    }
                }

                // J22001/J22002: a switch that must be exhaustive leaves a
                // known selector value uncovered.
                crate::exhaustiveness::collect_exhaustiveness(
                    db,
                    func,
                    &bwsm,
                    &infer,
                    &expected_exhaustive,
                    &mut out,
                );
            }
        }

        if is_kotlin_file(db, func) {
            crate::kotlin_flow::collect(db, func, &bwsm, &infer, clean_parse, &mut out);
        }
    }
    crate::counters::flush_state_work();
    let base = vlie_hir_queries::body_base_offset(db, func);
    out.into_iter()
        .map(|d| vlie_hir_queries::diagnostic_at(d, base))
        .collect()
}

/// Whether `func`'s source file is Kotlin (or a Kotlin script).
pub(crate) fn is_kotlin_file<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    db.lookup_file(func.file(db))
        .map(|sf| {
            matches!(
                sf.language(db),
                vlie_core::Language::Kotlin | vlie_core::Language::KotlinScript
            )
        })
        .unwrap_or(false)
}

/// The source range of `expr` via the body source map, if it maps to a CST node.
pub(crate) fn expr_range(
    source_map: &BodySourceMap<'_>,
    expr: ExprId<'_>,
) -> Option<rowan::TextRange> {
    source_map
        .expr_source(expr)
        .and_then(|p| p.as_ref())
        .map(|ptr| ptr.range_in_body())
}

/// Whether `func`'s source file is Java (`UnreachableStatement` is an error in
/// Java; Kotlin treats it as a warning handled elsewhere).
fn is_java_file<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    db.lookup_file(func.file(db))
        .map(|sf| matches!(sf.language(db), vlie_core::Language::Java))
        .unwrap_or(false)
}

/// Whether `func` is a value-returning function or method (has a declared
/// return type). Void methods and constructors carry no return-type node, so
/// their `FunctionItem::return_type` is `None`. A member of a class declared
/// inside a body reads its own declaration.
fn function_returns_value<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    use vlie_item_tree::queries::item_tree;
    // An anonymous class's method is declared inside its creating method's
    // body, so its own declaration is read, not the creating method's.
    if func.inner_class(db).is_some() {
        return vlie_hir_queries::anonymous_method_item(db, func)
            .is_some_and(|f| f.return_type.is_some());
    }
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let tree = item_tree(db, sf);
    func.function_item(db, tree)
        .is_some_and(|f| f.return_type.is_some())
}

/// File-level flow-analysis diagnostics, surfaced for aggregation by
/// `all_diagnostics`.
///
/// [`flow_diagnostics`] runs per function and field-initializer body; this
/// query enumerates the file's bodies (see [`vlie_hir_queries::file_functions`] and
/// [`vlie_hir_queries::file_field_initializers`]) and appends Java field-initialization
/// and class-initializer diagnostics.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn file_flow_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let _span = vlie_runtime::phase_spans::enter(vlie_runtime::counters::AnalysisPhase::Flow);
    let mut out = Vec::new();
    // javac's `Flow` analyzes a class's every body, its methods and
    // constructors, its initializer blocks, and its field initializers and
    // enum constants' creations, lambdas in them included
    // (`AliveAnalyzer.visitClassDef`).
    for func in file_functions(db, file)
        .into_iter()
        .chain(vlie_hir_queries::file_field_initializers(db, file))
    {
        out.extend(flow_diagnostics(db, func).iter().cloned());
    }
    if file.language(db) == vlie_core::Language::Java {
        out.extend(crate::field_init::java_field_init_diagnostics(db, file));
        out.extend(crate::initializers::java_initializer_diagnostics(db, file));
    }
    Arc::from(out)
}

/// J21007 — flag a use, inside a lambda body or a switch guard, of a local
/// declared outside it that is not effectively final, and an assignment inside
/// a lambda body to such a local (JLS 6.3.2, 15.27.2).
///
/// Effective finality (JLS 4.12.4) is `reassigned`, the body's
/// [`Reassigned::in_body`], which reads the same possibly-assigned state the
/// `final`-violation checks do. A lambda's own locals, read
/// from its graph's declarations, are not captures. One diagnostic is
/// emitted per captured binding read, and one per assignment.
pub(crate) fn collect_effectively_final_captures<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    scopes: &vlie_hir_queries::BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    cfg: &crate::Cfg<'db>,
    reassigned: &FxHashSet<BindingId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let mut declared_by_graph = vlie_cfg_model::definite_assignment::declared_in_all(cfg);
    let mut lambda_locals: FxHashMap<ExprId<'db>, FxHashSet<BindingId<'db>>> = FxHashMap::default();
    for g in crate::graphs_with_lambdas(cfg) {
        for nested in g.nested.iter() {
            if let Some(locals) = declared_by_graph.remove(&std::ptr::from_ref(&nested.graph)) {
                lambda_locals.entry(nested.lambda).or_insert(locals);
            }
        }
    }

    let Some(root) = bwsm.body.body_expr else {
        return;
    };
    let mut collector = CaptureCollector {
        body: &bwsm.body,
        scopes,
        source_map: &bwsm.source_map,
        infer,
        reassigned,
        lambda_locals,
        frames: Vec::new(),
        reported: FxHashSet::default(),
        out,
    };
    collector.walk(root);
}

/// The source range of each statement javac reports as unreachable (JLS
/// 14.22) in the Java body `bwsm`, whose walks are `walks`, in source order.
/// The walk over statements
/// doesn't enter expressions, so each lambda body and switch expression arm
/// is walked from a root of its own. A basic `for` loop's update is a
/// statement expression list, not a statement, so 14.22 never makes it
/// unreachable.
fn unreachable_statements<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    walks: &vlie_name_resolution::completion::BodyWalks<'db>,
) -> Vec<rowan::TextRange> {
    let body = &bwsm.body;
    let mut ranges: Vec<rowan::TextRange> = walks
        .all()
        .flat_map(|walk| walk.reported_unreachable.iter().copied())
        .filter_map(|stmt| {
            let expr = match &body.stmts[stmt] {
                vlie_hir_queries::Stmt::Expr(e) => Some(*e),
                vlie_hir_queries::Stmt::Let { .. } => None,
            };
            if expr.is_some_and(|e| body.for_update_exprs.contains(&e)) {
                return None;
            }
            bwsm.source_map
                .stmt_source(stmt)
                .and_then(|p| p.as_ref())
                .map(|p| p.range_in_body())
                .or_else(|| expr.and_then(|e| expr_range(&bwsm.source_map, e)))
        })
        .collect();
    ranges.sort_by_key(|r| r.start());
    ranges
}

/// The diagnostics flow analysis reads off the 14.22 walk of the Java body
/// `bwsm` and of each lambda body and switch expression arm in it, which
/// judges whether a statement completes normally with constant expressions
/// evaluated, as javac's `Flow.AliveAnalyzer` does:
///
/// - J19007 for every switch statement group the group before it falls into
///   (JLS 14.11.3), at the group's first `case` or `default`, when the
///   `fallthrough` lint is on;
/// - J22009 for every colon-form group whose first label is a pattern
///   declaring a variable and that a group able to complete normally falls
///   into, at that pattern (JLS 14.11.1), as javac's
///   `Check.checkSwitchCaseStructure` reads each case's `completesNormally`;
/// - J20008 for every `finally` block that can't complete normally, at its
///   closing brace (JLS 14.20.2), when the `finally` lint is on.
fn collect_completion_diagnostics<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    walks: &vlie_name_resolution::completion::BodyWalks<'db>,
    out: &mut Vec<Diagnostic>,
) {
    // A switch expression arm is a root of its own, so its completion is its
    // walk's.
    let mut completing: rustc_hash::FxHashSet<ExprId<'db>> = walks
        .roots
        .iter()
        .filter(|(_, walk)| walk.can_complete_normally)
        .map(|(root, _)| *root)
        .collect();
    for walk in walks.all() {
        completing.extend(walk.completing_groups.iter().copied());
    }
    let ordered = |ranges: Vec<rowan::TextRange>| {
        let mut ranges = ranges;
        ranges.sort_by_key(|r| r.start());
        ranges.dedup();
        ranges
    };

    if vlie_salsa::check_enabled(db, func.file(db), DiagnosticKind::CaseFallThrough) {
        vlie_runtime::counters::record_check(DiagnosticKind::CaseFallThrough);
        let ranges = walks
            .all()
            .flat_map(|w| w.fall_throughs.iter())
            .filter_map(|group| bwsm.source_map.statement_keyword_in_body(group).copied())
            .collect();
        out.extend(
            ordered(ranges)
                .into_iter()
                .map(|range| Diagnostic::new(DiagnosticKind::CaseFallThrough, range)),
        );
    }

    let mut pattern_fall_ins = Vec::new();
    for (_, expr) in bwsm.body.exprs.iter() {
        let Expr::Match { arms, .. } = expr else {
            continue;
        };
        for (i, arm) in arms.iter().enumerate() {
            let Some(&(head, after_empty_case)) =
                bwsm.source_map.binding_pattern_head_in_body(&arm.body)
            else {
                continue;
            };
            let previous_completes = i
                .checked_sub(1)
                .map(|p| &arms[p])
                .is_some_and(|p| p.falls_through && completing.contains(&p.body));
            if after_empty_case || previous_completes {
                pattern_fall_ins.push(head);
            }
        }
    }
    out.extend(
        ordered(pattern_fall_ins)
            .into_iter()
            .map(|range| Diagnostic::new(DiagnosticKind::FallthroughToPattern, range)),
    );

    if vlie_salsa::check_enabled(db, func.file(db), DiagnosticKind::FinallyCannotComplete) {
        vlie_runtime::counters::record_check(DiagnosticKind::FinallyCannotComplete);
        let braces = walks
            .all()
            .flat_map(|w| w.abrupt_finallies.iter())
            .filter_map(|&block| expr_range(&bwsm.source_map, block))
            .filter(|r| !r.is_empty())
            .map(|r| rowan::TextRange::new(r.end() - rowan::TextSize::from(1), r.end()))
            .collect();
        out.extend(
            ordered(braces)
                .into_iter()
                .map(|range| Diagnostic::new(DiagnosticKind::FinallyCannotComplete, range)),
        );
    }
}

/// J21001 and J21007 for the locals `func`'s anonymous and local classes
/// capture: a body inside one, a member's or that of a class nested in it at
/// any depth, may read a local of `func` only when it is effectively final
/// and definitely assigned where the class is created (JLS 8.1.3, 16), and may
/// never assign one.
fn collect_inner_class_captures<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    cfg: &crate::Cfg<'db>,
    da: &SolvedDefiniteAssignment<'_, 'db>,
    uses: Vec<CapturedUse<'db>>,
    reassigned: &FxHashSet<BindingId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    let mut reported: FxHashSet<BindingId<'db>> = FxHashSet::default();
    let mut pre_creation: FxHashMap<ExprId<'db>, Option<crate::BitSet>> = FxHashMap::default();
    for CapturedUse {
        binding,
        is_write,
        is_try_resource,
        range,
        creation,
    } in uses
    {
        let Some(range) = range else { continue };
        let name = bwsm.body.bindings[binding].name.clone();
        if !is_write
            && let Some(creation) = creation
            && let Some(assigned) = pre_creation
                .entry(creation)
                .or_insert_with(|| da.definitely_assigned_before(creation))
            && let Some(i) = cfg.local_idx(binding)
            && !assigned.contains(i)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::VariableMightNotBeInitialized,
                range,
                [name],
            ));
            continue;
        }
        let is_final = !bwsm.body.bindings[binding].is_mutable || infer.is_final_binding(binding);
        if is_write && is_final {
            // A `final` local is never assignable outside its own body, as
            // javac's attribution reports it.
            out.push(Diagnostic::with_args(
                DiagnosticKind::AssignmentToFinal,
                range,
                [name],
            ));
            continue;
        }
        if is_write {
            reported.insert(binding);
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonEffectivelyFinalCapture,
                range,
                [name, smol_str::SmolStr::new("an inner class")],
            ));
        } else if !is_try_resource
            && !is_final
            && reassigned.contains(&binding)
            && reported.insert(binding)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonEffectivelyFinalCapture,
                range,
                [name, smol_str::SmolStr::new("an inner class")],
            ));
        }
    }
}

/// A body whose uses of outer locals are captures.
struct CaptureFrame<'db> {
    /// How javac names the body in the message.
    context: &'static str,
    /// Whether an assignment inside it to an outer local is an error too.
    forbids_assignment: bool,
    /// The locals declared inside it, which it doesn't capture.
    locals: FxHashSet<BindingId<'db>>,
}

enum CaptureTask<'db> {
    Visit(ExprId<'db>),
    VisitGuard(ExprId<'db>),
    PushFrame(CaptureFrame<'db>),
    PopFrame,
}

struct CaptureCollector<'a, 'db> {
    body: &'a Body<'db>,
    scopes: &'a vlie_hir_queries::BodyScopes<'db>,
    source_map: &'a BodySourceMap<'db>,
    infer: &'a InferenceResult<'db>,
    reassigned: &'a FxHashSet<BindingId<'db>>,
    lambda_locals: FxHashMap<ExprId<'db>, FxHashSet<BindingId<'db>>>,
    frames: Vec<CaptureFrame<'db>>,
    reported: FxHashSet<BindingId<'db>>,
    out: &'a mut Vec<Diagnostic>,
}

impl<'a, 'db> CaptureCollector<'a, 'db> {
    /// The local an expression names, if any.
    fn local_at(&self, expr: ExprId<'db>) -> Option<BindingId<'db>> {
        match &self.body.exprs[expr] {
            Expr::LocalRef(b) => Some(*b),
            Expr::Path(p) if p.segments.len() == 1 => self.scopes.local_named(expr, &p.segments[0]),
            _ => None,
        }
    }

    /// The innermost frame, when `b` is declared outside it.
    fn capturing_frame(&self, b: BindingId<'db>) -> Option<&CaptureFrame<'db>> {
        self.frames.last().filter(|f| !f.locals.contains(&b))
    }

    /// The innermost frame, when it forbids assigning `b` because `b` is
    /// declared outside it. Mirrors javac's `CaptureAnalyzer.letInit`, which
    /// switches on the innermost `currentTree` only (an assignment in a switch
    /// guard inside a lambda reports J21008 rather than J21007).
    fn assignment_forbidding_frame(&self, b: BindingId<'db>) -> Option<&CaptureFrame<'db>> {
        self.capturing_frame(b).filter(|f| f.forbids_assignment)
    }

    fn report(&mut self, b: BindingId<'db>, at: ExprId<'db>, context: &'static str) {
        let Some(range) = expr_range(self.source_map, at) else {
            return;
        };
        let name = self.body.bindings[b].name.clone();
        self.out.push(Diagnostic::with_args(
            DiagnosticKind::NonEffectivelyFinalCapture,
            range,
            [name, smol_str::SmolStr::new(context)],
        ));
    }

    /// A read of a local; flag it when the innermost frame captures it and it
    /// isn't effectively final, once per binding. A `final` local is left to
    /// the `final` write checks, as javac reports it.
    fn maybe_capture(&mut self, b: BindingId<'db>, read: ExprId<'db>) {
        let Some(frame) = self.capturing_frame(b) else {
            return;
        };
        if !self.body.bindings[b].is_mutable
            || self.infer.is_final_binding(b)
            || self.reported.contains(&b)
            || !self.reassigned.contains(&b)
        {
            return;
        }
        let context = frame.context;
        self.reported.insert(b);
        self.report(b, read, context);
    }

    /// An assignment to `target`; inside a lambda it may not assign a local
    /// declared outside the lambda. A `final` one is left to the `final`
    /// checks, as javac reports it.
    fn maybe_assignment(&mut self, target: ExprId<'db>) {
        let Some(b) = self.local_at(target) else {
            return;
        };
        let Some(frame) = self.assignment_forbidding_frame(b) else {
            return;
        };
        if !self.body.bindings[b].is_mutable || self.infer.is_final_binding(b) {
            return;
        }
        let context = frame.context;
        self.reported.insert(b);
        self.report(b, target, context);
    }

    fn walk(&mut self, root: ExprId<'db>) {
        use CaptureTask::{PopFrame, PushFrame, Visit, VisitGuard};

        let mut tasks = vec![Visit(root)];
        while let Some(task) = tasks.pop() {
            let start = tasks.len();
            match task {
                Visit(expr) => self.schedule_expr(expr, &mut tasks),
                VisitGuard(guard) => {
                    // A guard's use of an outer local requires effective finality
                    // (JLS 6.3.2). Its own instanceof bindings are local to it.
                    let frame = CaptureFrame {
                        context: "a guard",
                        forbids_assignment: false,
                        locals: self.type_test_bindings(guard),
                    };
                    tasks.extend([PushFrame(frame), Visit(guard), PopFrame]);
                }
                PushFrame(frame) => self.frames.push(frame),
                PopFrame => {
                    self.frames.pop();
                }
            }
            // Only reverse the tasks just scheduled. Pending siblings keep
            // their order, and a frame encloses exactly its own visit.
            tasks[start..].reverse();
        }
    }

    fn schedule_expr(&mut self, expr: ExprId<'db>, tasks: &mut Vec<CaptureTask<'db>>) {
        use CaptureTask::{PopFrame, PushFrame, Visit, VisitGuard};

        match &self.body.exprs[expr] {
            Expr::LocalRef(_) | Expr::Path(_) => {
                if let Some(b) = self.local_at(expr) {
                    self.maybe_capture(b, expr);
                }
            }
            Expr::Lambda { body, .. } => {
                let frame = CaptureFrame {
                    context: "a lambda expression",
                    forbids_assignment: true,
                    locals: self.lambda_locals.get(&expr).cloned().unwrap_or_default(),
                };
                tasks.extend([PushFrame(frame), Visit(*body), PopFrame]);
            }
            Expr::Assign { target, value } => {
                let (target, value) = (*target, *value);
                self.maybe_assignment(target);
                tasks.push(Visit(value));
                if self.local_at(target).is_none() {
                    tasks.push(Visit(target));
                }
            }
            Expr::CompoundAssign { target, value, .. } => {
                let (target, value) = (*target, *value);
                self.maybe_assignment(target);
                tasks.extend([Visit(value), Visit(target)]);
            }
            Expr::PreIncrement { target }
            | Expr::PreDecrement { target }
            | Expr::PostIncrement { target }
            | Expr::PostDecrement { target } => {
                let target = *target;
                self.maybe_assignment(target);
                tasks.push(Visit(target));
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                tasks.push(Visit(*scrutinee));
                for arm in arms.iter() {
                    each_pat_expr(self.body, arm.pat, |condition| tasks.push(Visit(condition)));
                    tasks.extend(arm.guard.map(VisitGuard));
                    tasks.push(Visit(arm.body));
                }
            }
            _ => each_child(self.body, HirNode::Expr(expr), |child| match child {
                HirNode::Expr(child) => tasks.push(Visit(child)),
                HirNode::Stmt(_) => each_child(self.body, child, |inner| {
                    tasks.extend(inner.as_expr().map(Visit));
                }),
            }),
        }
    }

    fn type_test_bindings(&self, guard: ExprId<'db>) -> FxHashSet<BindingId<'db>> {
        let mut bindings = FxHashSet::default();
        let mut operands = vec![guard];
        let mut pats = Vec::new();
        while let Some(expr) = operands.pop() {
            match &self.body.exprs[expr] {
                Expr::TypeCheck {
                    expr: inner,
                    binding,
                    pattern,
                    ..
                } => {
                    bindings.extend(*binding);
                    pats.extend(*pattern);
                    operands.push(*inner);
                }
                Expr::BinaryOp { lhs, rhs, .. } => operands.extend([*rhs, *lhs]),
                Expr::UnaryOp { expr: inner, .. } | Expr::Annotated { expr: inner, .. } => {
                    operands.push(*inner);
                }
                Expr::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    operands.extend(*else_branch);
                    operands.push(*then_branch);
                    operands.push(*condition);
                }
                _ => {}
            }
        }
        while let Some(pat) = pats.pop() {
            match &self.body.pats[pat] {
                vlie_hir_queries::Pat::Bind { binding, subpat } => {
                    bindings.insert(*binding);
                    pats.extend(*subpat);
                }
                vlie_hir_queries::Pat::TypeTest { binding, .. } => {
                    bindings.extend(*binding);
                }
                vlie_hir_queries::Pat::Destructure { fields, .. } => {
                    pats.extend(fields.iter().copied());
                }
                vlie_hir_queries::Pat::Or(parts) => {
                    pats.extend(parts.iter().copied());
                }
                _ => {}
            }
        }
        bindings
    }
}

/// The expression `expr` annotates, itself when it has no annotation.
pub(crate) fn unannotated<'db>(body: &Body<'db>, mut expr: ExprId<'db>) -> ExprId<'db> {
    while let Expr::Annotated { expr: inner, .. } = &body.exprs[expr] {
        expr = *inner;
    }
    expr
}

/// Size this crate's memo capacities for `budget`.
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_core::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    file_flow_diagnostics::set_lru_capacity(db, cap);
    flow_diagnostics::set_lru_capacity(db, cap);
    crate::flow_body::set_lru_capacity(db, cap);
    crate::effective_finality::set_lru_capacity(db, cap);
    crate::single_write::set_lru_capacity(db, cap);
    crate::collection_mutation::set_lru_capacity(db, cap);
    crate::nullability::set_lru_capacity(db, cap);
}
