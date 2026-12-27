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
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{Item, MemberItem, Modifiers, queries::item_tree};
use vlie_hir::{
    BindingId, Body, BodySourceMap, BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode,
    InferenceResult, LabelId, StmtId, each_child, each_pat_expr, file_functions, function_body,
};
use vlie_infer::inference;
use vlie_salsa::{Db, DeclOrigin, FqName, SourceFile, TypeId, resolve_target_versions};

use crate::effective_finality::{CapturedUse, Reassigned, inner_class_uses};

/// A frame on the jump-resolution stack: an enclosing loop, or a lambda /
/// anonymous-function boundary.
enum Frame {
    Loop(Option<LabelId>),
    /// A lambda-literal boundary. `true` when the lambda is passed to an
    /// inline-transparent parameter, so jumps may cross it.
    Lambda {
        transparent: bool,
    },
    /// A local named function (`fun a() { ... }` as a block statement) or an
    /// anonymous function-expression (`fun() { ... }`) boundary — both lower
    /// to the same `Expr::Lambda` shape (see [`Walker::is_local_function_literal`]).
    /// Kotlin never inlines either literal form regardless of the parameter
    /// or scope it sits in, so this frame is never transparent: an unlabeled
    /// `return` inside it always targets that function itself (see
    /// [`DiagnosticKind::KReturnNotAllowed`]), and a `break`/`continue` can
    /// never cross it to reach a loop outside.
    LocalFunction,
}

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

/// The Kotlin diagnostics flow analysis reports, counted as [`JAVA_CODES`]
/// are. `KUnreachableCode` and `KTailRecursionInTry` are configurable and
/// count themselves.
const KOTLIN_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion,
    DiagnosticKind::KNonLocalBreakInNonInlineLambda,
    DiagnosticKind::KNonLocalContinueInNonInlineLambda,
    DiagnosticKind::KNoReturnInFunctionWithBlockBody,
    DiagnosticKind::KReturnNotAllowed,
    DiagnosticKind::KUninitializedVariable,
    DiagnosticKind::KValReassignment,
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
        KOTLIN_CODES
    } else {
        JAVA_CODES
    };
    vlie_common::counters::record_stage(codes, 1);
    let mut out = Vec::new();
    if bwsm.body.roots().next().is_some() {
        Walker {
            db,
            func,
            body: &bwsm.body,
            source_map: &bwsm.source_map,
            infer: &infer,
            is_kotlin: is_kotlin_file(db, func),
            out: &mut out,
        }
        .walk();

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
        // reachability/completion-sensitive diagnostics further down need
        // the blanket gate. See "Poison Lattice for Malformed Bodies" in the
        // book for the full alternatives comparison.
        let clean_parse = !bwsm
            .body
            .exprs
            .iter()
            .any(|(_, e)| matches!(e, Expr::Missing));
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
            collect_resource_variables(&bwsm, &infer, &reassigned.in_body, &mut out);
            collect_explicit_close_of_try_resources(db, func, &bwsm, scopes, &infer, &mut out);
            collect_unreferenced_resources(db, func, &bwsm, scopes, &infer, &mut out);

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

                // J22001: a switch expression over an enum that does not cover all
                // constants and has no `default`.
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
            // Kotlin bodies have no evaluator results; the graph folds a bare
            // boolean literal on its own. A `when` keeps its edge past the
            // arms unless an arm is irrefutable. A compound assignment writes
            // its local unless it selects an assignment operator; when
            // inference leaves the choice open, only a `var` can take the
            // value operator, which reassigns it.
            let cfg = {
                let _stage = func.stage_span(db, "cfg", "flow_diagnostics");
                crate::flow_body::kotlin_body_cfg(&bwsm, &infer)
            };
            let _stage = func.stage_span(db, "dataflow", "flow_diagnostics");

            // K21001: a local read where the variable is not definitely assigned
            // on every incoming path. The definite-assignment dataflow is
            // type-free (it consumes only `CfgOp::Decl`/`Read`/`Write`), so it is
            // sound for Kotlin without inference — and, per the poison-lattice
            // note above, unaffected by a `Missing` node elsewhere in the body.
            // The arguments of a superclass's constructor run before the
            // instance exists, so a property of it that one reads is K24005,
            // not an unassigned variable.
            let before_instance: Vec<rowan::TextRange> = bwsm
                .body
                .constructor_delegations
                .iter()
                .filter_map(|(call, _)| expr_range(&bwsm.source_map, *call))
                .collect();
            for err in crate::definite_assignment(&cfg).errors {
                if let Some(range) = expr_range(&bwsm.source_map, err.use_expr) {
                    let name = bwsm.body.bindings[err.binding].name.clone();
                    // A local around the class hides its property. A read
                    // involved in recursive property typing reports K10001.
                    if bwsm.body.is_property(err.binding)
                        && (before_instance
                            .iter()
                            .any(|call| call.contains_range(range))
                            || vlie_resolve::captured_local(db, func, &name).is_some()
                            || infer
                                .implicit_return_read(err.use_expr)
                                .is_some_and(|read| {
                                    vlie_infer::implicit_read_reports_cycle(db, func, range, read)
                                }))
                    {
                        continue;
                    }
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KUninitializedVariable,
                        range,
                        [name],
                    ));
                }
            }

            // K21002: a write to a `val` (immutable binding) that is possibly
            // assigned already, or to a parameter. Kotlin parameters and `val`
            // locals are both immutable, so every `FinalViolation` variant maps
            // to the one `VAL_REASSIGNMENT` card.
            for err in crate::final_write_violations(&cfg, |b| !bwsm.body.bindings[b].is_mutable) {
                if let Some(range) = expr_range(&bwsm.source_map, err.write_expr) {
                    let name = bwsm.body.bindings[err.binding].name.clone();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KValReassignment,
                        range,
                        [name],
                    ));
                }
            }

            // K11010: a `tailrec` self-call inside a `try` block cannot occupy a
            // tail position. A block inside a `try` region has an exception
            // edge, so a self-recursive call (`infer.self_recursive_calls`,
            // computed structurally during inference — see K11001) in such a
            // block is this shape. A purely structural walk, so also
            // unaffected by `Missing`. A warning, matching kotlinc
            // `TAIL_RECURSION_IN_TRY_IS_NOT_SUPPORTED`, so configuration can
            // turn it off, and then the walk doesn't run (REQ-3915).
            let tailrec_check =
                vlie_salsa::check_enabled(db, func.file(db), DiagnosticKind::KTailRecursionInTry);
            if tailrec_check {
                vlie_common::counters::record_check(DiagnosticKind::KTailRecursionInTry);
            }
            if tailrec_check && enclosing_is_tailrec(db, func) {
                for (_, block) in cfg.blocks.iter() {
                    if block.exception.is_none() {
                        continue;
                    }
                    for op in &block.ops {
                        if let crate::CfgOp::Expr(call_expr) = op
                            && infer.is_self_recursive_call(*call_expr)
                            && let Some(range) = expr_range(&bwsm.source_map, *call_expr)
                        {
                            out.push(Diagnostic::new(DiagnosticKind::KTailRecursionInTry, range));
                        }
                    }
                }
            }

            // The remaining Kotlin CFG diagnostics depend on which paths the
            // CFG considers taken or completing, or, as K29001–K29004 do, on
            // every read being lowered, the same risk as the Java block
            // above, so they stay behind `clean_parse`.
            if clean_parse {
                crate::unused_locals::collect(db, func, &bwsm, &cfg, &mut out);

                // K20003: code the CFG proves unreachable (the statements after
                // a `return`/`throw`/`break`/`continue` and the rest of the
                // expression that holds it). No control-flow edge enters the
                // block such a jump continues in, so `unreachable_code` is sound — it
                // never reports live code — while conservatively under-reporting
                // regions made dead only by a `Nothing`-returning call (which the
                // CFG still models as a normal return). Reported once, at the
                // first unreachable expression. A warning, matching kotlinc
                // `UNREACHABLE_CODE`, so configuration can turn it off, and
                // then the reachability pass doesn't run (REQ-3915).
                if vlie_salsa::check_enabled(db, func.file(db), DiagnosticKind::KUnreachableCode) {
                    vlie_common::counters::record_check(DiagnosticKind::KUnreachableCode);
                    if let Some(range) = crate::unreachable_code(&cfg)
                        .exprs
                        .iter()
                        .filter_map(|e| expr_range(&bwsm.source_map, *e))
                        .min_by_key(|r| r.start())
                    {
                        out.push(Diagnostic::new(DiagnosticKind::KUnreachableCode, range));
                    }
                }

                // K20001: a non-`Unit` block-body function that can fall off the
                // end. This is the reachability twin of Java's J20003: the CFG
                // fall-through fact, where a call of type `Nothing`, `TODO()`,
                // ends its path as a `throw` does.
                if let Some((name, ty)) = kotlin_function_returns_value(db, func)
                    && falls_through(db, &cfg, &infer)
                {
                    let range = bwsm
                        .body
                        .body_expr
                        .and_then(|e| expr_range(&bwsm.source_map, e))
                        .map(closing_brace_range)
                        .unwrap_or_default();
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KNoReturnInFunctionWithBlockBody,
                        range,
                        [smol_str::SmolStr::new(name), smol_str::SmolStr::new(ty)],
                    ));
                }
            }
        }
    }
    crate::counters::flush_state_work();
    Arc::from(out)
}

/// Narrow a block's full source range down to its closing brace (the last
/// character), the missing-return site K20001 points at.
fn closing_brace_range(r: rowan::TextRange) -> rowan::TextRange {
    let one = rowan::TextSize::from(1);
    if r.len() > one {
        rowan::TextRange::new(r.end() - one, r.end())
    } else {
        r
    }
}

/// Whether `func` carries the Kotlin `tailrec` modifier — a top-level function or
/// a direct method of a top-level class; anonymous-class members never match
/// (mirrors `vlie-infer`'s `enclosing_is_inline`).
fn enclosing_is_tailrec<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> bool {
    if func.inner_class(db).is_some() {
        return false;
    }
    let Some(sf) = db.lookup_file(func.file(db)) else {
        return false;
    };
    let tree = item_tree(db, sf);
    func.function_item(db, tree)
        .is_some_and(|f| f.modifiers.contains(Modifiers::TAILREC))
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

/// For a Kotlin top-level or member function, or a function of a class declared
/// inside a body, with a **block** body and a declared return type that doesn't
/// expand to `Unit` or `Nothing`, returns `(function name, return type name)`.
/// Returns `None` otherwise: an expression body (`= expr`), a missing or
/// `Unit`/`Nothing` return type, or a non-function item. A missing return type on
/// a block-body function defaults to `Unit`, so it is correctly excluded.
fn kotlin_function_returns_value<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
) -> Option<(String, String)> {
    let sf = db.lookup_file(func.file(db))?;
    let tree = item_tree(db, sf);
    let f = func.declaration(db, tree)?;
    if f.has_expression_body || !f.has_body {
        return None;
    }
    let return_type = f.return_type.as_ref()?;
    let vlie_def::TypeRef::Named { name, .. } = return_type.unannotated() else {
        return None;
    };
    let class_path = func
        .item_loc(db)
        .map(|loc| vlie_def::item_loc_class_path(tree, loc))
        .unwrap_or_default();
    // A fall-through is no missing `return` for a type that expands to `Unit`
    // or `Nothing` through typealiases, which kotlinc sees through.
    match vlie_def::expand_kotlin_type(db, func.file(db), &class_path, return_type) {
        vlie_def::ExpandedType::Other => {
            Some((f.name.as_str().to_string(), name.as_str().to_string()))
        }
        vlie_def::ExpandedType::Unit | vlie_def::ExpandedType::Nothing => None,
    }
}

/// The source range of `expr` via the body source map, if it maps to a CST node.
pub(crate) fn expr_range(
    source_map: &BodySourceMap<'_>,
    expr: ExprId<'_>,
) -> Option<rowan::TextRange> {
    source_map
        .expr_map_back
        .get(expr)
        .and_then(|p| p.as_ref())
        .map(|ptr| ptr.range)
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

/// Whether a Kotlin body's end is reachable from its entry along a path that
/// meets no expression of type `Nothing`: kotlinc's data flow ends a path at
/// a call that never returns, `TODO()` or `error(..)`, as at a `throw`. A
/// block holding such an expression passes control on to no successor, nor
/// does one holding a lambda the call runs in place that cannot complete,
/// `with(b) { return build(b) }`. The builder wires the sole normal
/// fall-through as a `Goto(exit)`; returns and throws use dedicated
/// terminators.
fn falls_through<'db>(
    db: &'db dyn Db,
    cfg: &crate::Cfg<'db>,
    infer: &vlie_hir::InferenceResult<'db>,
) -> bool {
    use crate::Terminator;
    let diverges = |block: crate::BasicBlockId<'db>| {
        cfg.blocks[block].ops.iter().any(|op| match op {
            crate::CfgOp::Expr(e) => infer.expr_types.get(*e).is_some_and(|ty| ty.is_nothing(db)),
            crate::CfgOp::Nested(index) => {
                let nested = &cfg.nested[*index as usize];
                nested.called_in_place && !nested.graph.completes_normally()
            }
            _ => false,
        })
    };
    let mut seen = rustc_hash::FxHashSet::default();
    let mut stack = vec![cfg.entry];
    seen.insert(cfg.entry);
    while let Some(block) = stack.pop() {
        if diverges(block) {
            continue;
        }
        if matches!(cfg.blocks[block].terminator, Terminator::Goto(t) if t == cfg.exit) {
            return true;
        }
        for next in cfg.successors(block) {
            if seen.insert(next) {
                stack.push(next);
            }
        }
    }
    false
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
    }
    Arc::from(out)
}

enum Task<'db> {
    Visit(ExprId<'db>),
    VisitStmt(StmtId<'db>),
    VisitArgument {
        expr: ExprId<'db>,
        call: ExprId<'db>,
        index: usize,
    },
    PushFrame(Frame),
    PopFrame,
    CheckJump {
        expr: ExprId<'db>,
        label: Option<LabelId>,
        is_break: bool,
    },
    CheckReturn(ExprId<'db>),
}

struct Walker<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &'a Body<'db>,
    source_map: &'a BodySourceMap<'db>,
    infer: &'a InferenceResult<'db>,
    /// Whether the body under analysis is Kotlin. [`DiagnosticKind::KReturnNotAllowed`]
    /// and the non-local break/continue diagnostics apply only to Kotlin.
    is_kotlin: bool,
    out: &'a mut Vec<Diagnostic>,
}

impl<'a, 'db> Walker<'a, 'db> {
    fn walk(&mut self) {
        let mut tasks: Vec<_> = self.body.roots().map(Task::Visit).collect();
        tasks.reverse();
        let mut frames = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                Task::Visit(expr) => self.schedule_expr(expr, &mut tasks),
                Task::VisitStmt(stmt) => self.schedule_children(HirNode::Stmt(stmt), &mut tasks),
                Task::VisitArgument { expr, call, index } => {
                    let literal = unannotated(self.body, expr);
                    if let Expr::Lambda { body, .. } = &self.body.exprs[literal] {
                        tasks.push(Task::PopFrame);
                        tasks.push(Task::Visit(*body));
                        tasks.push(Task::PushFrame(self.lambda_frame(literal, call, index)));
                    } else {
                        tasks.push(Task::Visit(expr));
                    }
                }
                Task::PushFrame(frame) => frames.push(frame),
                Task::PopFrame => {
                    frames.pop();
                }
                Task::CheckJump {
                    expr,
                    label,
                    is_break,
                } => self.check_jump(expr, label, &frames, is_break),
                Task::CheckReturn(expr) => self.check_return(expr, &frames),
            }
        }
    }

    fn schedule_expr(&self, expr: ExprId<'db>, tasks: &mut Vec<Task<'db>>) {
        // Push tasks in reverse execution order so a frame encloses exactly
        // its own descendants and a jump's value is visited before its check.
        match &self.body.exprs[expr] {
            Expr::Loop { body, step, label } => {
                tasks.push(Task::PopFrame);
                tasks.extend(step.map(Task::Visit));
                tasks.push(Task::Visit(*body));
                tasks.push(Task::PushFrame(Frame::Loop(*label)));
            }
            Expr::Break { label, value } => {
                tasks.push(Task::CheckJump {
                    expr,
                    label: *label,
                    is_break: true,
                });
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Continue { label } => tasks.push(Task::CheckJump {
                expr,
                label: *label,
                is_break: false,
            }),
            Expr::Return { value, target } => {
                // A labeled return to a loop belongs to the structural
                // K19006 check. A return to a lambda's label is local to it.
                // Resolution handles other labels, including implicit call
                // labels that this frame-only walk cannot resolve.
                if target.is_none() && !self.source_map.unresolved_jump_labels.contains_key(&expr) {
                    tasks.push(Task::CheckReturn(expr));
                }
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                tasks.extend(args.iter().enumerate().rev().map(|(index, &arg)| {
                    Task::VisitArgument {
                        expr: arg,
                        call: expr,
                        index,
                    }
                }));
                tasks.extend(receiver.map(Task::Visit));
                tasks.extend(outer.map(Task::Visit));
            }
            Expr::Lambda { .. } => {
                let frame = if self.is_local_function_literal(expr) {
                    Frame::LocalFunction
                } else {
                    Frame::Lambda { transparent: false }
                };
                tasks.push(Task::PopFrame);
                // Standalone literals visit parameter defaults before the body.
                self.schedule_children(HirNode::Expr(expr), tasks);
                tasks.push(Task::PushFrame(frame));
            }
            _ => self.schedule_children(HirNode::Expr(expr), tasks),
        }
    }

    fn schedule_children(&self, node: HirNode<'db>, tasks: &mut Vec<Task<'db>>) {
        let start = tasks.len();
        each_child(self.body, node, |child| {
            tasks.push(match child {
                HirNode::Expr(expr) => Task::Visit(expr),
                HirNode::Stmt(stmt) => Task::VisitStmt(stmt),
            });
        });
        tasks[start..].reverse();
    }

    /// The frame to push for a lambda-literal argument (`arg`) at position
    /// `arg_index` of the call `call_expr`: [`Frame::LocalFunction`] for an
    /// anonymous function-expression literal (`fun() { ... }`), which is
    /// never inline-transparent regardless of the parameter it binds to,
    /// otherwise [`Frame::Lambda`] with transparency from the resolved
    /// callee's `inline`/`noinline`/`crossinline` modifiers.
    fn lambda_frame(&self, arg: ExprId<'db>, call_expr: ExprId<'db>, arg_index: usize) -> Frame {
        if self.is_local_function_literal(arg) {
            return Frame::LocalFunction;
        }
        let transparent = self
            .lambda_arg_is_inline_transparent(call_expr, arg_index)
            .unwrap_or(false);
        Frame::Lambda { transparent }
    }

    /// Whether `expr` (a HIR `Expr::Lambda`) was lowered from a Kotlin
    /// `KT_ANONYMOUS_FUN_EXPR` (`fun() { ... }`) or a local named function
    /// declaration (`KT_FUN_DECL` as a block statement, lowered as `let name =
    /// fun(...) { ... }`) rather than a lambda literal (`{ ... }`) — all three
    /// shapes lower to the same `Expr::Lambda` node, so the distinction is
    /// read back from the body source map's CST pointer.
    fn is_local_function_literal(&self, expr: ExprId<'db>) -> bool {
        self.source_map
            .expr_map_back
            .get(expr)
            .and_then(|p| p.as_ref())
            .is_some_and(|ptr| {
                matches!(
                    ptr.kind,
                    SyntaxKind::KT_ANONYMOUS_FUN_EXPR | SyntaxKind::KT_FUN_DECL
                )
            })
    }

    /// Flag a `break`/`continue` whose target loop can only be reached by
    /// crossing a non-inline-transparent lambda boundary.
    ///
    /// Kotlin-only: gated by `self.is_kotlin` since Java has no `inline`
    /// lambda concept — a Java lambda boundary is always opaque, so this
    /// check would fire on every Java break/continue that crosses one,
    /// duplicating the structural "outside switch or loop" check that
    /// already treats a lambda body as its own scope for Java.
    fn check_jump(
        &mut self,
        jump: ExprId<'db>,
        label: Option<LabelId>,
        frames: &[Frame],
        is_break: bool,
    ) {
        if !self.is_kotlin {
            return;
        }
        let mut crossed_opaque = false;
        let mut crossed_inline = false;
        let mut found_target = false;
        for frame in frames.iter().rev() {
            match frame {
                Frame::Lambda { transparent } => {
                    if *transparent {
                        crossed_inline = true;
                    } else {
                        crossed_opaque = true;
                    }
                }
                // A local named function or anonymous function-expression
                // boundary is never crossed by break/continue — a loop
                // outside it is unreachable, same as reaching no loop at all
                // (handled by the structural K19001/K19002 outside-loop
                // checks, not here).
                Frame::LocalFunction => break,
                Frame::Loop(loop_label) => {
                    // Unlabeled jump → nearest loop; labeled jump → the loop
                    // carrying that label.
                    if label.is_none() || label == *loop_label {
                        found_target = true;
                        break;
                    }
                }
            }
        }

        // No enclosing loop at all is a "jump outside loop" — reported by the
        // syntax analysis (K19001/K19002), not here.
        let gated = crossed_inline
            && !resolve_target_versions(self.db, self.func.file(self.db))
                .kotlin_feature_enabled("BreakContinueInInlineLambdas");
        let kind = match (crossed_opaque, is_break) {
            _ if !found_target => return,
            (true, true) => DiagnosticKind::KNonLocalBreakInNonInlineLambda,
            (true, false) => DiagnosticKind::KNonLocalContinueInNonInlineLambda,
            (false, _) if gated => DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion,
            (false, _) => return,
        };
        if let Some(range) = self.expr_range(jump) {
            self.out.push(Diagnostic::new(kind, range));
        }
    }

    /// Flag an unlabeled `return` (K19009 `KReturnNotAllowed`) that resolves
    /// to no targetable enclosing function frame: walking the frame stack
    /// from innermost outward, the walk stops as soon as it finds a legal
    /// target — a local named/anonymous function-expression boundary (a local
    /// return to that function itself) or the bottom of the stack (a
    /// non-local return to the enclosing named function, legal only because
    /// every lambda frame crossed to get there was inline-transparent) — or,
    /// first, a non-transparent lambda frame, which makes the return illegal.
    ///
    /// Kotlin-only: gated by `self.is_kotlin` since Java has no lambda/inline
    /// non-local-return distinction.
    fn check_return(&mut self, ret: ExprId<'db>, frames: &[Frame]) {
        if !self.is_kotlin {
            return;
        }
        for frame in frames.iter().rev() {
            match frame {
                // A local return to the enclosing named/anonymous function
                // itself: always legal.
                Frame::LocalFunction => return,
                Frame::Lambda { transparent: true } => continue,
                Frame::Lambda { transparent: false } => {
                    if let Some(range) = self.expr_range(ret) {
                        self.out
                            .push(Diagnostic::new(DiagnosticKind::KReturnNotAllowed, range));
                    }
                    return;
                }
                Frame::Loop(_) => {}
            }
        }
        // Every frame crossed (if any) was an inline-transparent lambda: a
        // legal non-local return to the enclosing function.
    }

    fn expr_range(&self, expr: ExprId<'db>) -> Option<rowan::TextRange> {
        self.source_map
            .expr_map_back
            .get(expr)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.range)
    }

    /// Whether the lambda passed as argument `arg_index` to the call at
    /// `call_expr` is inline-transparent: the callee is `inline` and the bound
    /// parameter is neither `noinline` nor `crossinline`. `None` when the callee
    /// cannot be resolved (in which case the caller defaults to transparent, to
    /// avoid regressing the syntax analysis's permissive lambda handling).
    ///
    /// Resolution is by the receiver's *type* plus the method *name* rather than
    /// the flattened call-resolution `DefId`, which both avoids reconstructing a
    /// `TypeId` from a raw interned id and works for the trailing-lambda
    /// `invoke` wrapper that HIR lowering produces.
    fn map_call_arg_to_param(
        &self,
        call_expr: ExprId<'db>,
        params: &[vlie_def::KotlinValueParam],
        arg_index: usize,
    ) -> Option<usize> {
        let Expr::Call {
            args, arg_names, ..
        } = &self.body.exprs[call_expr]
        else {
            return Some(arg_index);
        };
        let trailing = if self.source_map.trailing_lambda_calls.contains(&call_expr) {
            vlie_def::LastArgument::ToLastParameter
        } else {
            vlie_def::LastArgument::InOrder
        };
        vlie_def::map_kotlin_call_args(params, args.len(), arg_names, trailing)?
            .get(arg_index)
            .copied()
            .flatten()
    }

    fn lambda_arg_is_inline_transparent(
        &self,
        call_expr: ExprId<'db>,
        arg_index: usize,
    ) -> Option<bool> {
        if let Some(def) = self.infer.call_resolutions.get(call_expr)
            && let vlie_hir::DefKind::Function(member) = &def.kind
        {
            match member.owner.origin(self.db) {
                DeclOrigin::Bytecode => {
                    let decl = vlie_def::type_decl(self.db, member.owner);
                    let param_index = match decl.member_kotlin_value_params(self.db, member.index) {
                        Some(params) => {
                            self.map_call_arg_to_param(call_expr, &params, arg_index)?
                        }
                        None => arg_index,
                    };
                    if let Some(allowed) = decl.member_param_allows_non_local_return(
                        self.db,
                        member.index,
                        param_index,
                    ) {
                        return Some(allowed);
                    }
                }
                DeclOrigin::Source(file) => {
                    if let Some(allowed) = self.source_function_is_inline_transparent(
                        call_expr,
                        file,
                        member.owner,
                        member.index,
                        arg_index,
                    ) {
                        return Some(allowed);
                    }
                }
                _ => {}
            }
        }
        let (owner_obj, method_name) = self.callee_of(call_expr)?;
        let owner_ty = self.infer.expr_types.get(owner_obj)?;
        let owner_tid = base_type_id(self.db, owner_ty)?;
        self.method_is_inline_transparent(owner_tid, &method_name, arg_index)
    }

    /// Check whether a resolved source function (top-level or member method)
    /// allows non-local control flow out of its `arg_index`-th lambda argument.
    fn source_function_is_inline_transparent(
        &self,
        call_expr: ExprId<'db>,
        file: vlie_common::FileId,
        owner: TypeId<'db>,
        member_index: u32,
        arg_index: usize,
    ) -> Option<bool> {
        let sf = self.db.lookup_file(file)?;
        let tree = item_tree(self.db, sf);
        let f = if vlie_def::type_decl(self.db, owner).is_kotlin_file_facade(self.db) {
            match tree.items.get(member_index as usize)? {
                Item::Function(f) => f,
                _ => return None,
            }
        } else {
            let cls = vlie_def::class_item_for_fqn(tree, &owner.fqn(self.db))?;
            match cls.members.get(member_index as usize)? {
                MemberItem::Method(f) => f,
                _ => return None,
            }
        };
        if !f.modifiers.is_inline() {
            return Some(false);
        }
        let kt_params: Vec<vlie_def::KotlinValueParam> = f
            .params
            .iter()
            .map(|p| vlie_def::KotlinValueParam {
                name: smol_str::SmolStr::new(p.name.as_str()),
                has_default: p.has_default,
                is_vararg: p.modifiers.contains(Modifiers::VARARG),
            })
            .collect();
        let param_idx = self
            .map_call_arg_to_param(call_expr, &kt_params, arg_index)
            .unwrap_or(arg_index);
        Some(vlie_def::inline_param(f, param_idx).unwrap_or(true))
    }

    /// Extract the `(receiver object, method name)` actually invoked by a call,
    /// unwrapping the synthetic `invoke` wrapper HIR uses for a call with a
    /// trailing lambda (`r.foo { .. }` → `Call(invoke, recv = r.foo, [lambda])`).
    fn callee_of(&self, call_expr: ExprId<'db>) -> Option<(ExprId<'db>, smol_str::SmolStr)> {
        let Expr::Call {
            receiver,
            method_name,
            ..
        } = &self.body.exprs[call_expr]
        else {
            return None;
        };
        let receiver = (*receiver)?;
        if method_name == vlie_resolve::ConventionName::Invoke.as_str() {
            // The real callee is the receiver — a method/field reference.
            match &self.body.exprs[receiver] {
                Expr::FieldAccess {
                    receiver: obj,
                    name,
                } => Some((*obj, name.clone())),
                _ => None,
            }
        } else {
            Some((receiver, method_name.clone()))
        }
    }

    /// Look up `method_name` as a member of the class `owner` and report whether
    /// passing a lambda to its `arg_index`-th parameter is inline-transparent.
    fn method_is_inline_transparent(
        &self,
        owner: TypeId<'db>,
        method_name: &str,
        arg_index: usize,
    ) -> Option<bool> {
        let DeclOrigin::Source(file) = owner.origin(self.db) else {
            return None;
        };
        let sf = self.db.lookup_file(file)?;
        let tree = item_tree(self.db, sf);
        let owner_fqn = owner.fqn(self.db);
        for item in tree.items.iter() {
            let Item::Class(cls) = item else { continue };
            let Some(cls_name) = &cls.name else { continue };
            let cls_fqn = FqName::from_segments(owner_fqn.package.as_str(), &[cls_name.as_str()]);
            if cls_fqn != owner_fqn {
                continue;
            }
            for member in cls.members.iter() {
                let MemberItem::Method(f) = member else {
                    continue;
                };
                if f.name.as_str() != method_name {
                    continue;
                }
                if !f.modifiers.is_inline() {
                    return Some(false);
                }
                return Some(match f.params.get(arg_index) {
                    Some(p) => {
                        !p.modifiers.contains(Modifiers::NOINLINE)
                            && !p.modifiers.contains(Modifiers::CROSSINLINE)
                    }
                    // A trailing lambda beyond the declared positional params of
                    // an inline function is its inline lambda parameter.
                    None => true,
                });
            }
        }
        None
    }
}

/// The base `TypeId` of an applied class type, if any.
fn base_type_id<'db>(db: &'db dyn Db, ty: vlie_types::Type<'db>) -> Option<TypeId<'db>> {
    match ty.kind(db) {
        vlie_types::TypeKind::Applied { base, .. } => Some(*base),
        _ => None,
    }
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

/// J32003, javac's `try` lint, off by default: a zero-argument `close()`
/// call whose receiver resolves to a resource declared by an enclosing
/// try-with-resources statement, as javac's `Attr.visitSelect` finds it
/// (`TryExplicitCloseCall`). Synthetic closes added by try-with-resources
/// lowering (`resource_closes`) are skipped, as are calls on shadowed
/// locals or fields, aliases, and expression resources (`try (outer)`).
fn collect_explicit_close_of_try_resources<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scopes: &vlie_hir::BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir::DefKind;
    let kind = DiagnosticKind::ExplicitCloseOfTryResource;
    if !vlie_salsa::check_enabled(db, func.file(db), kind) {
        return;
    }
    vlie_common::counters::record_check(kind);
    let mut sites: Vec<rowan::TextRange> = Vec::new();
    for (call_id, expr) in bwsm.body.exprs.iter() {
        let Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } = expr
        else {
            continue;
        };
        if method_name.as_str() != "close"
            || !args.is_empty()
            || bwsm.source_map.resource_closes.contains_key(&call_id)
        {
            continue;
        }
        let Some(&dot) = bwsm.source_map.method_selection_sites.get(&call_id) else {
            continue;
        };
        let is_resource = match &bwsm.body.exprs[*receiver] {
            Expr::LocalRef(binding) => scopes.is_try_resource(*binding),
            _ => match infer.path_resolutions.get(*receiver) {
                Some(vlie_hir::DefId {
                    kind:
                        DefKind::Local {
                            body_owner,
                            binding,
                        },
                }) => {
                    if *body_owner == func {
                        scopes.is_try_resource(*binding)
                    } else {
                        function_body(db, *body_owner)
                            .scopes
                            .is_try_resource(*binding)
                    }
                }
                Some(_) => false,
                None => match &bwsm.body.exprs[*receiver] {
                    Expr::Path(path) if path.segments.len() == 1 => scopes
                        .local_named(*receiver, &path.segments[0])
                        .is_some_and(|b| scopes.is_try_resource(b)),
                    _ => false,
                },
            },
        };
        if !is_resource {
            continue;
        }
        let range = bwsm
            .source_map
            .member_names
            .get(&call_id)
            .filter(|name| name.end() >= dot.start())
            .map_or(dot, |name| rowan::TextRange::new(dot.start(), name.end()));
        sites.push(range);
    }
    sites.sort_by_key(|r| r.start());
    for at in sites {
        out.push(Diagnostic::new(kind, at));
    }
}

/// J32004, javac's `try` lint, off by default: a resource a
/// try-with-resources declares, other than `_`, that no expression refers
/// to, as javac's `Flow.AssignAnalyzer` finds it (`unrefdResources`). A
/// reference is a name that resolves to the resource's variable, in a later
/// resource's initializer or the block, a lambda's body or a class declared
/// there included; the statement's `catch` clauses and `finally` block are
/// outside the variable's scope (JLS 6.3), and the left side of a plain
/// `=`, which `visitAssign` doesn't scan, refers to nothing. The closes the
/// lowering adds have no source and count for nothing either (ADR-0534).
fn collect_unreferenced_resources<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    scopes: &vlie_hir::BodyScopes<'db>,
    infer: &InferenceResult<'db>,
    out: &mut Vec<Diagnostic>,
) {
    use rustc_hash::FxHashSet;
    use vlie_hir::DefKind;
    let kind = DiagnosticKind::UnusedTryResource;
    if !vlie_salsa::check_enabled(db, func.file(db), kind) {
        return;
    }
    vlie_common::counters::record_check(kind);
    let mut resources: Vec<BindingId<'db>> = bwsm
        .source_map
        .resource_closes
        .values()
        .filter_map(|close| match close {
            vlie_hir::ResourceClose::Declared(binding) => Some(*binding),
            vlie_hir::ResourceClose::Expression(_) => None,
        })
        .filter(|b| bwsm.body.bindings[*b].name.as_str() != "_")
        .collect();
    if resources.is_empty() {
        return;
    }
    // The references of one body to the locals of `func`, the body's own
    // or, for a class declared in it, captured ones.
    let referenced_in = |body: &BodyWithSourceMap<'db>,
                         infer: &InferenceResult<'db>,
                         referenced: &mut FxHashSet<BindingId<'db>>| {
        let assigned: FxHashSet<ExprId<'db>> = body
            .body
            .exprs
            .iter()
            .filter_map(|(_, e)| match e {
                Expr::Assign { target, .. } => Some(*target),
                _ => None,
            })
            .collect();
        let sourced = |e: ExprId<'db>| {
            !assigned.contains(&e)
                && body
                    .source_map
                    .expr_map_back
                    .get(e)
                    .is_some_and(Option::is_some)
        };
        for (e, def) in infer.path_resolutions.iter() {
            if let DefKind::Local {
                body_owner,
                binding,
            } = &def.kind
                && *body_owner == func
                && sourced(e)
            {
                referenced.insert(*binding);
            }
        }
        for (e, expr) in body.body.exprs.iter() {
            if let Expr::LocalRef(binding) = expr
                && sourced(e)
            {
                referenced.insert(*binding);
            }
        }
    };
    let mut referenced: FxHashSet<BindingId<'db>> = FxHashSet::default();
    referenced_in(bwsm, infer, &mut referenced);
    // A simple name resolves against the body's scopes whatever inference
    // made of the expression around it: a lambda passed to a generic call
    // that overload selection typed only speculatively keeps no resolution
    // of the names in its body. The scope index answers each name from its
    // own declarations, whatever the depth of the scope tree.
    let plain_targets: FxHashSet<ExprId<'db>> = bwsm
        .body
        .exprs
        .iter()
        .filter_map(|(_, e)| match e {
            Expr::Assign { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    for (e, expr) in bwsm.body.exprs.iter() {
        let Expr::Path(path) = expr else {
            continue;
        };
        if path.segments.len() != 1
            || plain_targets.contains(&e)
            || !bwsm
                .source_map
                .expr_map_back
                .get(e)
                .is_some_and(Option::is_some)
        {
            continue;
        }
        referenced.extend(scopes.local_named(e, &path.segments[0]));
    }
    let classes = (0..bwsm.body.anonymous_classes.len())
        .map(|i| vlie_hir::InnerClass::Anonymous(i as u32))
        .chain((0..bwsm.body.local_classes.len()).map(|i| vlie_hir::InnerClass::Local(i as u32)));
    for class in classes {
        for method in vlie_hir::inner_class_bodies(db, func, class) {
            referenced_in(
                &function_body(db, method),
                &inference(db, method),
                &mut referenced,
            );
        }
    }
    resources.retain(|b| !referenced.contains(b));
    resources.sort_by_key(|b| bwsm.source_map.binding_names.get(*b).map(|r| r.start()));
    for binding in resources {
        if let Some(&at) = bwsm.source_map.binding_names.get(binding) {
            out.push(Diagnostic::with_args(
                kind,
                at,
                [bwsm.body.bindings[binding].name.clone()],
            ));
        }
    }
}

/// J21010: a try-with-resources resource that names a local variable, as
/// Java 9 allows, needs the variable final or effectively final (JLS
/// 14.20.3), which javac's flow analysis checks as it checks a capture.
/// The body source map records each such resource's expression with its
/// implicit close (ADR-0534).
fn collect_resource_variables<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    infer: &vlie_hir::InferenceResult<'db>,
    reassigned: &rustc_hash::FxHashSet<BindingId<'db>>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_hir::DefKind;
    if reassigned.is_empty() {
        return;
    }
    let mut resources: Vec<ExprId<'db>> = bwsm
        .source_map
        .resource_closes
        .values()
        .filter_map(|close| match close {
            vlie_hir::ResourceClose::Expression(expr) => Some(*expr),
            vlie_hir::ResourceClose::Declared(_) => None,
        })
        .collect();
    // In source order, so the diagnostics come out in a stable order.
    resources.sort_by_key(|e| expr_range(&bwsm.source_map, *e).map(|r| r.start()));
    for expr in &resources {
        let binding = match &bwsm.body.exprs[*expr] {
            Expr::LocalRef(b) => *b,
            Expr::Path(_) => match infer.path_resolutions.get(*expr) {
                Some(vlie_hir::DefId {
                    kind: DefKind::Local { binding, .. },
                }) => *binding,
                _ => continue,
            },
            _ => continue,
        };
        if !reassigned.contains(&binding) {
            continue;
        }
        if let Some(range) = expr_range(&bwsm.source_map, *expr) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::TryResourceNotEffectivelyFinal,
                range,
                [bwsm.body.bindings[binding].name.clone()],
            ));
        }
    }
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
                .stmt_map_back
                .get(stmt)
                .and_then(|p| p.as_ref())
                .map(|p| p.range)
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
            .filter_map(|group| bwsm.source_map.statement_keywords.get(group).copied())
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
                bwsm.source_map.binding_pattern_heads.get(&arm.body)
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
fn unannotated<'db>(body: &Body<'db>, mut expr: ExprId<'db>) -> ExprId<'db> {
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
}
