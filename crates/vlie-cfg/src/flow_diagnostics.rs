// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Flow-analysis diagnostics: resolved-call-aware non-local Kotlin
//! `break`/`continue` validity (`K19010`/`K19011`, #233).
//!
//! The syntax-only analysis (`K19001`/`K19002` in `vlie-parser`) cannot tell
//! whether a `break`/`continue` inside a lambda or anonymous-function argument
//! is legal, because that depends on whether the *callee* is `inline` and the
//! bound parameter lacks `noinline`/`crossinline` — resolved-call information.
//! This phase walks the typed HIR with a worklist, tracking enclosing loops
//! and lambda boundaries, and flags a non-local jump only when it must cross a lambda
//! boundary that is **not** inline-transparent. Kotlin-only: Java has no
//! `inline` lambda concept, so a Java lambda boundary is always opaque and
//! this check is gated off (`check_jump`) — Java's structural "outside
//! switch or loop" check already covers it. See
//! `project/specs/SPC-0620-control-flow-and-dataflow.md`
//! § "Non-local jumps (Kotlin)".

use std::sync::Arc;

use rustc_hash::FxHashMap;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_hir::{
    BindingId, Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode,
    each_child, each_pat_expr, file_functions, function_body,
};
use vlie_infer::inference;
use vlie_salsa::{Db, SourceFile};

use crate::effective_finality::{CapturedUse, Reassigned, inner_class_uses};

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

/// Compute the flow-analysis diagnostics for a function body.
///
/// Salsa query: depends on the body, the inference result (for resolved call
/// targets), and the callees' item trees (for `inline` modifiers).
#[salsa::tracked(returns(clone), lru = 128)]
pub fn flow_diagnostics<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[Diagnostic]> {
    let bwsm = function_body(db, func);
    let infer = inference(db, func);
    let _span = vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Flow);
    crate::counters::FLOW_BODIES.incr();
    let codes = if is_kotlin_file(db, func) {
        crate::kotlin_flow::CODES
    } else {
        JAVA_CODES
    };
    vlie_common::counters::record_stage(codes, 1);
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
            let inputs = crate::flow_body::JavaInputs::gather(db, func, sf, &bwsm, &infer);
            let fim = &inputs.fim;
            let scopes = &inputs.scopes;
            let expected_exhaustive = &inputs.expected_exhaustive;
            let cfg = {
                let _stage = func.stage_span(db, "cfg", "flow_diagnostics");
                inputs.graph(&bwsm.body)
            };
            let _stage = func.stage_span(db, "dataflow", "flow_diagnostics");

            // J21001: a local read where the variable is not definitely assigned
            // on every incoming path, a lambda body's reads included.
            for err in crate::definite_assignment_with_lambdas(&cfg).errors {
                if let Some(range) = expr_range(&bwsm.source_map, err.use_expr) {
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
            let catch_parameter = |binding| {
                bwsm.body.exprs.iter().any(|(_, e)| {
                    matches!(e, Expr::Try { catches, .. } if catches
                        .iter()
                        .any(|c| c.binding == binding && c.exception_types.len() == 1))
                })
            };
            let violations = crate::graphs_with_lambdas(&cfg).into_iter().flat_map(|g| {
                crate::final_write_violations(g, |b| {
                    (!bwsm.body.bindings[b].is_mutable || infer.is_final_binding(b))
                        && !bwsm.scopes.is_try_resource(b)
                })
            });
            for err in violations {
                if let Some(range) = expr_range(&bwsm.source_map, err.write_expr) {
                    let name = bwsm.body.bindings[err.binding].name.clone();
                    let kind = match err.violation {
                        crate::FinalViolation::Param => DiagnosticKind::FinalParameterAssignment,
                        crate::FinalViolation::Initialized if catch_parameter(err.binding) => {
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
            collect_effectively_final_captures(&bwsm, scopes, &cfg, &reassigned.in_body, &mut out);
            collect_inner_class_captures(&bwsm, &cfg, uses, &reassigned.anywhere, &mut out);
            crate::try_resources::collect_resource_variables(
                &bwsm,
                &infer,
                &reassigned.in_body,
                &mut out,
            );
            crate::try_resources::collect_explicit_close_of_try_resources(
                db, fim, func, &bwsm, scopes, &infer, &mut out,
            );
            crate::try_resources::collect_unreferenced_resources(
                db, func, &bwsm, scopes, &infer, &mut out,
            );

            // J19007, J22009 and J20008 read whether a switch group or a
            // `finally` completes normally. javac reports them past a syntax
            // error too, and an erroneous expression statement completes
            // normally in both judgements, so no parse gate holds them back.
            // One 14.22 walk of the block and of each lambda body and switch
            // expression arm serves every judgement below.
            let walks =
                vlie_resolve::completion::body_walks(db, fim, func, &bwsm, expected_exhaustive);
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
                // J20001: a statement JLS 14.22 makes unreachable. The
                // method's body and every lambda body in it are each a body
                // of their own (REQ-9781), and javac stops at the first
                // unreachable statement of each, so each reports its earliest
                // by source position.
                let mut earliest: FxHashMap<Option<ExprId<'db>>, rowan::TextRange> =
                    FxHashMap::default();
                for (owner, range) in unreachable_statements(&bwsm, &walks) {
                    let slot = earliest.entry(owner).or_insert(range);
                    if range.start() < slot.start() {
                        *slot = range;
                    }
                }
                let mut ranges: Vec<rowan::TextRange> = earliest.into_values().collect();
                ranges.sort_by_key(|r| r.start());
                for range in ranges {
                    out.push(Diagnostic::new(DiagnosticKind::UnreachableStatement, range));
                }

                // J20003: a value-returning method whose body can complete
                // normally (JLS 8.4.7, 14.22) is missing a return on some path.
                if function_returns_value(db, func) && walks.body.can_complete_normally {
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
                let mut closing_braces = Vec::new();
                for &(switch, arm) in cfg.switch_arm_blocks.iter() {
                    // Every switch expression arm is a root of its own.
                    if !walks
                        .of_root(arm)
                        .is_some_and(|walk| walk.can_complete_normally)
                    {
                        continue;
                    }
                    let range = match expr_range(&bwsm.source_map, arm) {
                        Some(range) => range,
                        None => match expr_range(&bwsm.source_map, switch) {
                            Some(r) if !r.is_empty() => {
                                let brace = rowan::TextRange::new(
                                    r.end() - rowan::TextSize::from(1),
                                    r.end(),
                                );
                                if closing_braces.contains(&brace) {
                                    continue;
                                }
                                closing_braces.push(brace);
                                brace
                            }
                            _ => continue,
                        },
                    };
                    out.push(Diagnostic::new(
                        DiagnosticKind::SwitchExpressionCompletesNormally,
                        range,
                    ));
                }

                // J20007: a switch expression where no arm yields a value.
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
                    &bwsm.body,
                    &bwsm.source_map,
                    &infer,
                    expected_exhaustive,
                    &mut out,
                );
            }
        }

        if is_kotlin_file(db, func) {
            crate::kotlin_flow::collect(db, func, &bwsm, &infer, clean_parse, &mut out);
        }
    }
    crate::counters::flush_state_work();
    let base = vlie_hir::body_base_offset(db, func);
    out.into_iter()
        .map(|d| vlie_hir::diagnostic_at(d, base))
        .collect()
}

/// Whether `func`'s source file is Kotlin (or a Kotlin script).
pub(crate) fn is_kotlin_file<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    db.lookup_file(func.file(db))
        .map(|sf| {
            matches!(
                sf.language(db),
                vlie_common::Language::Kotlin | vlie_common::Language::KotlinScript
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
        .map(|sf| matches!(sf.language(db), vlie_common::Language::Java))
        .unwrap_or(false)
}

/// Whether `func` is a value-returning function or method (has a declared
/// return type). Void methods and constructors carry no return-type node, so
/// their `FunctionItem::return_type` is `None`. A member of a class declared
/// inside a body reads its own declaration.
fn function_returns_value<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    use vlie_def::queries::item_tree;
    // An anonymous class's method is declared inside its creating method's
    // body, so its own declaration is read, not the creating method's.
    if func.inner_class(db).is_some() {
        return vlie_hir::anonymous_method_item(db, func).is_some_and(|f| f.return_type.is_some());
    }
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let tree = item_tree(db, sf);
    func.function_item(db, tree)
        .is_some_and(|f| f.return_type.is_some())
}

/// File-level flow-analysis diagnostics (`E5xxx`), surfaced for aggregation by
/// `all_diagnostics`.
///
/// [`flow_diagnostics`] runs per function body; this query enumerates the file's
/// functions (see [`vlie_hir::file_functions`]) and concatenates their flow
/// diagnostics into one file-level stream.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn file_flow_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    let _span = vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::Flow);
    let mut out = Vec::new();
    // javac's `Flow` analyzes a class's every body, its methods and
    // constructors, its initializer blocks, and its field initializers and
    // enum constants' creations, lambdas in them included
    // (`AliveAnalyzer.visitClassDef`).
    for func in file_functions(db, file)
        .into_iter()
        .chain(vlie_hir::file_field_initializers(db, file))
    {
        out.extend(flow_diagnostics(db, func).iter().cloned());
    }
    if file.language(db) == vlie_common::Language::Java {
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
    scopes: &vlie_hir::BodyScopes<'db>,
    cfg: &crate::Cfg<'db>,
    reassigned: &rustc_hash::FxHashSet<BindingId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    use rustc_hash::{FxHashMap, FxHashSet};

    let mut lambda_locals: FxHashMap<ExprId<'db>, FxHashSet<BindingId<'db>>> = FxHashMap::default();
    for g in crate::graphs_with_lambdas(cfg) {
        for nested in g.nested.iter() {
            lambda_locals.insert(nested.lambda, crate::declared_in(&nested.graph));
        }
    }

    let Some(root) = bwsm.body.body_expr else {
        return;
    };
    let mut collector = CaptureCollector {
        body: &bwsm.body,
        scopes,
        source_map: &bwsm.source_map,
        reassigned,
        lambda_locals,
        frames: Vec::new(),
        reported: FxHashSet::default(),
        out,
    };
    collector.walk(root);
}

/// Each statement JLS 14.22 makes unreachable in the Java body `bwsm`,
/// whose walks are `walks`, with its source range and the lambda whose body
/// holds it, `None` for the body's own block. The walk over statements
/// doesn't enter expressions, so each lambda body and switch expression arm
/// is walked from a root of its own. A basic `for` loop's update is a
/// statement expression list, not a statement, so 14.22 never makes it
/// unreachable.
pub(crate) fn unreachable_statements<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    walks: &vlie_resolve::completion::BodyWalks<'db>,
) -> Vec<(Option<ExprId<'db>>, rowan::TextRange)> {
    let body = &bwsm.body;
    let lambdas: Vec<(ExprId<'db>, rowan::TextRange)> = body
        .exprs
        .iter()
        .filter(|(_, e)| matches!(e, Expr::Lambda { .. }))
        .filter_map(|(id, _)| expr_range(&bwsm.source_map, id).map(|r| (id, r)))
        .collect();
    walks
        .all()
        .flat_map(|walk| walk.unreachable.iter().copied())
        .filter_map(|stmt| {
            let expr = match &body.stmts[stmt] {
                vlie_hir::Stmt::Expr(e) => Some(*e),
                vlie_hir::Stmt::Let { .. } => None,
            };
            if expr.is_some_and(|e| body.for_update_exprs.contains(&e)) {
                return None;
            }
            let range = bwsm
                .source_map
                .stmt_source(stmt)
                .and_then(|p| p.as_ref())
                .map(|p| p.range_in_body())
                .or_else(|| expr.and_then(|e| expr_range(&bwsm.source_map, e)))?;
            let owner = lambdas
                .iter()
                .filter(|(_, r)| r.contains_range(range))
                .min_by_key(|(_, r)| r.len())
                .map(|(id, _)| *id);
            Some((owner, range))
        })
        .collect()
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
    walks: &vlie_resolve::completion::BodyWalks<'db>,
    out: &mut Vec<Diagnostic>,
) {
    // A switch expression arm is a root of its own, so its completion is its
    // walk's.
    let mut completing: rustc_hash::FxHashSet<ExprId<'db>> = walks
        .roots
        .iter()
        .filter(|(_, walk)| walk.can_complete_normally)
        .map(|(root, _)| root.body())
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
        vlie_common::counters::record_check(DiagnosticKind::CaseFallThrough);
        let ranges = walks
            .all()
            .flat_map(|w| w.fall_throughs.iter())
            .filter_map(|group| bwsm.source_map.statement_keyword(group).copied())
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
            let Some(&(head, after_empty_case)) = bwsm.source_map.binding_pattern_head(&arm.body)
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
        vlie_common::counters::record_check(DiagnosticKind::FinallyCannotComplete);
        let braces = walks
            .all()
            .flat_map(|w| w.abrupt_finallies.iter())
            .filter_map(|&block| expr_range(&bwsm.source_map, block))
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
    cfg: &crate::Cfg<'db>,
    uses: Vec<CapturedUse<'db>>,
    reassigned: &rustc_hash::FxHashSet<BindingId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    use rustc_hash::FxHashSet;
    let mut reported: FxHashSet<BindingId<'db>> = FxHashSet::default();
    for CapturedUse {
        binding,
        is_write,
        range,
        creation,
    } in uses
    {
        let Some(range) = range else { continue };
        let name = bwsm.body.bindings[binding].name.clone();
        if !is_write
            && let Some(creation) = creation
            && let Some(assigned) = crate::definitely_assigned_before(cfg, creation)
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
        if is_write && !bwsm.body.bindings[binding].is_mutable {
            // A `final` local is never assignable outside its own body, as
            // javac's attribution reports it.
            out.push(Diagnostic::with_args(
                DiagnosticKind::AssignmentToFinal,
                range,
                [name],
            ));
            continue;
        }
        if is_write || (reassigned.contains(&binding) && reported.insert(binding)) {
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
    locals: rustc_hash::FxHashSet<BindingId<'db>>,
}

enum CaptureTask<'db> {
    Visit(ExprId<'db>),
    VisitGuard(ExprId<'db>),
    PushFrame(CaptureFrame<'db>),
    PopFrame,
}

struct CaptureCollector<'a, 'db> {
    body: &'a Body<'db>,
    scopes: &'a vlie_hir::BodyScopes<'db>,
    source_map: &'a BodySourceMap<'db>,
    reassigned: &'a rustc_hash::FxHashSet<BindingId<'db>>,
    lambda_locals: rustc_hash::FxHashMap<ExprId<'db>, rustc_hash::FxHashSet<BindingId<'db>>>,
    frames: Vec<CaptureFrame<'db>>,
    reported: rustc_hash::FxHashSet<BindingId<'db>>,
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
    /// isn't effectively final, once per binding.
    fn maybe_capture(&mut self, b: BindingId<'db>, read: ExprId<'db>) {
        let Some(frame) = self.capturing_frame(b) else {
            return;
        };
        if self.reported.contains(&b) || !self.reassigned.contains(&b) {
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
        let Some(frame) = self.capturing_frame(b) else {
            return;
        };
        if !frame.forbids_assignment || !self.body.bindings[b].is_mutable {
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

    fn type_test_bindings(&self, guard: ExprId<'db>) -> rustc_hash::FxHashSet<BindingId<'db>> {
        let mut bindings = rustc_hash::FxHashSet::default();
        let mut operands = vec![guard];
        while let Some(expr) = operands.pop() {
            match &self.body.exprs[expr] {
                Expr::TypeCheck {
                    expr: inner,
                    binding,
                    ..
                } => {
                    bindings.extend(*binding);
                    operands.push(*inner);
                }
                Expr::BinaryOp { lhs, rhs, .. } => operands.extend([*rhs, *lhs]),
                Expr::UnaryOp { expr: inner, .. } => operands.push(*inner),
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
pub fn set_memo_capacity(db: &mut dyn Db, budget: vlie_common::MemoBudget) {
    let Some(cap) = budget.capacity(128, 8) else {
        return;
    };
    file_flow_diagnostics::set_lru_capacity(db, cap);
    flow_diagnostics::set_lru_capacity(db, cap);
    crate::effective_finality::set_lru_capacity(db, cap);
    crate::single_write::set_lru_capacity(db, cap);
    crate::collection_mutation::set_lru_capacity(db, cap);
    crate::nullability::set_lru_capacity(db, cap);
}
