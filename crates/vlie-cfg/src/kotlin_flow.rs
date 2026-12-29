// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The flow diagnostics of a Kotlin body, for `flow_diagnostics`.

use rustc_hash::FxHashSet;
use vlie_common::{Diagnostic, DiagnosticKind};
use vlie_def::{Modifiers, queries::item_tree};
use vlie_hir::{
    BindingId, Body, BodyWithSourceMap, Expr, ExprId, FunctionLoc, InferenceResult, Stmt,
};
use vlie_salsa::Db;

use crate::Cfg;
use crate::flow::expr_range;

/// The Kotlin diagnostics flow analysis reports, each counted once per
/// body. `KUnreachableCode` and `KTailRecursionInTry` are configurable and
/// count themselves.
pub(crate) const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion,
    DiagnosticKind::KNonLocalBreakInNonInlineLambda,
    DiagnosticKind::KNonLocalContinueInNonInlineLambda,
    DiagnosticKind::KNoElseInWhen,
    DiagnosticKind::KNoReturnInFunctionWithBlockBody,
    DiagnosticKind::KReturnNotAllowed,
    DiagnosticKind::KUninitializedVariable,
    DiagnosticKind::KValReassignment,
];

/// What `find` reports for the body's graph, and for the graph of each lambda
/// and local function in it what it reports about a local declared there. A
/// local such a graph captures depends on when the code around it runs, so
/// nothing is reported about it.
fn own_locals<'db, T>(
    cfg: &Cfg<'db>,
    find: impl Fn(&Cfg<'db>) -> Vec<T>,
    binding: impl Fn(&T) -> BindingId<'db>,
) -> Vec<T> {
    let mut found = find(cfg);
    for graph in crate::graphs_with_lambdas(cfg).into_iter().skip(1) {
        let own = crate::declared_in(graph);
        found.extend(
            find(graph)
                .into_iter()
                .filter(|t| own.contains(&binding(t))),
        );
    }
    found
}

/// K22006: a `when` with a subject and a value no branch covers. kotlinc
/// requires every `when` whose value is used to cover its subject, and every
/// `when` over a `Boolean`, an enum or a sealed type.
fn missing_when_branches<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    missing_cases: &[(ExprId<'db>, bool)],
    out: &mut Vec<Diagnostic>,
) {
    if missing_cases.is_empty() {
        return;
    }
    let lambda_results = lambda_results(bwsm);
    for &(when, finite) in missing_cases {
        let Expr::Match {
            arms,
            is_expression,
            ..
        } = &bwsm.body.exprs[when]
        else {
            continue;
        };
        // A lambda's last expression gives no value where the lambda
        // returns `Unit`, which a `when` that isn't exhaustive makes it do.
        let used = *is_expression && !lambda_results.contains(&when);
        // An empty `when` whose value is used is K22004.
        if (!used && !finite) || (used && arms.is_empty()) {
            continue;
        }
        if let Some(&keyword) = bwsm.source_map.statement_keywords.get(&when) {
            out.push(Diagnostic::new(DiagnosticKind::KNoElseInWhen, keyword));
        }
    }
}

/// The expressions whose value is a lambda literal's result: its last
/// expression, and that of each branch of one.
fn lambda_results<'db>(bwsm: &BodyWithSourceMap<'db>) -> FxHashSet<ExprId<'db>> {
    let body = &bwsm.body;
    let mut pending: Vec<ExprId<'db>> = body
        .exprs
        .iter()
        .filter_map(|(id, expr)| match expr {
            Expr::Lambda { body, .. } if !bwsm.source_map.local_funs.contains(&id) => Some(*body),
            _ => None,
        })
        .collect();
    let mut results = FxHashSet::default();
    while let Some(expr) = pending.pop() {
        if !results.insert(expr) {
            continue;
        }
        match &body.exprs[expr] {
            Expr::Block { stmts, tail, .. } => match tail {
                Some(tail) => pending.push(*tail),
                None => {
                    if let Some(Stmt::Expr(last)) = stmts.last().map(|&s| &body.stmts[s]) {
                        pending.push(*last);
                    }
                }
            },
            Expr::If {
                then_branch,
                else_branch,
                ..
            } => {
                pending.push(*then_branch);
                pending.extend(*else_branch);
            }
            Expr::Match { arms, .. } => pending.extend(arms.iter().map(|arm| arm.body)),
            Expr::Try { body, catches, .. } => {
                pending.push(*body);
                pending.extend(catches.iter().map(|catch| catch.body));
            }
            Expr::Annotated { expr, .. } => pending.push(*expr),
            _ => {}
        }
    }
    results
}

/// Report what the control flow of the Kotlin body `bwsm` shows.
///
/// `clean_parse` says that the body holds no `Expr::Missing`. The checks of
/// one binding's reads and writes don't need it, and the checks of which
/// paths are taken, which reads exist or what a call resolves to do.
pub(crate) fn collect<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    clean_parse: bool,
    out: &mut Vec<Diagnostic>,
) {
    crate::kotlin_jumps::collect(db, func, bwsm, infer, clean_parse, out);

    // Kotlin bodies have no evaluator results; the graph folds a bare
    // boolean literal on its own and reads proven exhaustive when expressions.
    // A compound assignment writes
    // its local unless it selects an assignment operator; when
    // inference leaves the choice open, only a `var` can take the
    // value operator, which reassigns it.
    let inputs = crate::builder::KotlinInputs::gather(db, func, bwsm, infer);
    if clean_parse {
        missing_when_branches(bwsm, &inputs.missing_cases, out);
    }
    let cfg = {
        let _stage = func.stage_span(db, "cfg", "flow_diagnostics");
        crate::flow_body::kotlin_body_cfg(bwsm, infer, &inputs)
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
    for err in own_locals(
        &cfg,
        |graph| crate::definite_assignment(graph).errors,
        |e| e.binding,
    ) {
        if is_destructuring_component(&bwsm.source_map, err.binding)
            || bwsm.body.lateinit_locals.contains(&err.binding)
        {
            continue;
        }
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
    let writes = |graph: &Cfg<'db>| {
        crate::final_write_violations(graph, |b| !bwsm.body.bindings[b].is_mutable)
    };
    for err in own_locals(&cfg, writes, |w| w.binding) {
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
        crate::unused_locals::collect(db, func, bwsm, &cfg, out);

        // K20003: code the CFG proves unreachable (the statements after
        // a `return`/`throw`/`break`/`continue` and the rest of the
        // expression that holds it). No control-flow edge enters the
        // block such a jump or Nothing-returning call continues in.
        // Reported once, at the first unreachable expression. A
        // warning, matching kotlinc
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
            && falls_through(db, &cfg, &bwsm.body, infer)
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

/// Whether a Kotlin destructuring declaration binds `binding`. Its value comes
/// from the declaration, never from an assignment, so one with no value is
/// the declaration's missing initializer.
fn is_destructuring_component<'db>(
    source_map: &vlie_hir::BodySourceMap<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> bool {
    source_map
        .binding_map_back
        .get(binding)
        .and_then(|ptr| ptr.as_ref())
        .is_some_and(|ptr| ptr.kind == vlie_common::SyntaxKind::KT_DESTRUCTURING_COMPONENT)
}

/// Whether a Kotlin body's end is reachable from its entry along a path that
/// meets no non-completing expression or in-place lambda, such as
/// `with(b) { return build(b) }`. Non-returning calls already have abrupt
/// CFG edges, including any exceptional continuation to a handler.
/// The builder wires the sole normal fall-through as a `Goto(exit)`;
/// returns and throws use dedicated
/// terminators.
fn falls_through<'db>(
    db: &'db dyn Db,
    cfg: &Cfg<'db>,
    body: &Body<'db>,
    infer: &InferenceResult<'db>,
) -> bool {
    use crate::Terminator;
    let diverges = |block: crate::BasicBlockId<'db>| {
        let block = &cfg.blocks[block];
        block.ops.iter().any(|op| match op {
            // An abrupt edge already models a Nothing call, including its
            // exceptional continuation. Preserve divergence of other values.
            crate::CfgOp::Expr(e)
                if !matches!(body.exprs[*e], Expr::Call { .. })
                    && !matches!(block.terminator, Terminator::Throw { .. }) =>
            {
                infer.expr_types.get(*e).is_some_and(|ty| ty.is_nothing(db))
            }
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
