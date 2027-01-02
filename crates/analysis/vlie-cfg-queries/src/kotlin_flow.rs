// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The flow diagnostics of a Kotlin body, for `flow_diagnostics`.

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{
    BindingId, Body, BodyWithSourceMap, Expr, ExprId, FunctionLoc, InferenceResult, Pat, Stmt,
};
use vlie_item_tree::{Modifiers, Name, TypeParam, TypeRef, queries::item_tree};
use vlie_salsa::Db;

use crate::Cfg;
use crate::flow::expr_range;
use crate::kotlin_jumps::{getter_type, is_block};

/// Maximum nesting depth formatted by [`written_type`] before falling back to
/// `"value"`.
const MAX_WRITTEN_TYPE_DEPTH: usize = 32;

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

/// K22006: a `when` with a subject and a value no branch covers. kotlinc
/// requires every `when` whose value is used to cover its subject, and every
/// `when` over a `Boolean`, an enum or a sealed type.
fn missing_when_branches<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let mut missing_cases = infer
        .when_coverage()
        .iter()
        .filter_map(|&(when, coverage)| match coverage {
            vlie_hir_queries::flow::WhenCoverage::Missing { finite } => Some((when, finite)),
            _ => None,
        })
        .peekable();
    if missing_cases.peek().is_none() {
        return;
    }
    let lambda_results = lambda_results(bwsm);
    for (when, finite) in missing_cases {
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
        if let Some(&keyword) = bwsm.source_map.statement_keyword_in_body(&when) {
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
            Expr::Lambda { body, .. } if !bwsm.source_map.is_local_fun(&id) => Some(*body),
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

/// The reads of a local that isn't assigned where they run. The body of a
/// lambda or local function starts from what is assigned where it appears, so
/// it may not read a local its surroundings assign later. A property is
/// checked only where its own body reads it, because other code runs once the
/// instance exists, and a local function may call itself. A parameter's
/// default value can't read that parameter or a later one. Calling a local
/// reads it where `called_local_is_read`, which depends on the compiler.
fn uninitialized_reads<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    cfg: &Cfg<'db>,
    called_local_is_read: bool,
) -> Vec<crate::UseBeforeAssignment<'db>> {
    let has_nested = !cfg.nested.is_empty();
    let functions: FxHashSet<BindingId<'db>> = if has_nested {
        bwsm.body
            .stmts
            .iter()
            .filter_map(|(_, stmt)| match stmt {
                Stmt::Let {
                    pat,
                    initializer: Some(value),
                    ..
                } if bwsm.is_function_expression(*value) => match bwsm.body.pats[*pat] {
                    Pat::Bind { binding, .. } => Some(binding),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    } else {
        FxHashSet::default()
    };
    let declared = if has_nested {
        vlie_cfg_model::definite_assignment::declared_in_all(cfg)
    } else {
        FxHashMap::default()
    };
    let root_ptr = std::ptr::from_ref(cfg);
    let mut seen = FxHashSet::default();
    let mut reads: Vec<_> =
        vlie_cfg_model::definite_assignment::definite_assignment_with_lambdas_by_graph(cfg)
            .into_iter()
            // A read whose expression is a call is that of the called local.
            .filter(|(e, _)| {
                called_local_is_read || !matches!(bwsm.body.exprs[e.use_expr], Expr::Call { .. })
            })
            .filter(|(e, graph_ptr)| {
                let is_own = *graph_ptr == root_ptr
                    || declared
                        .get(graph_ptr)
                        .is_some_and(|own| own.contains(&e.binding));
                is_own || !(bwsm.body.is_property(e.binding) || functions.contains(&e.binding))
            })
            .filter_map(|(e, _)| seen.insert(e.use_expr).then_some(e))
            .collect();

    if !bwsm.body.param_defaults.is_empty() {
        let params = &bwsm.body.params;
        let default_checks: Vec<(rowan::TextRange, FxHashSet<BindingId<'db>>)> = bwsm
            .body
            .param_defaults
            .iter()
            .filter_map(|&(pat, default)| {
                let position = params.iter().position(|&p| p == pat)?;
                let range = expr_range(&bwsm.source_map, default)?;
                let later = params[position..]
                    .iter()
                    .filter_map(|&p| match bwsm.body.pats[p] {
                        Pat::Bind { binding, .. } => Some(binding),
                        _ => None,
                    })
                    .collect();
                Some((range, later))
            })
            .collect();
        if !default_checks.is_empty() {
            let any_later: FxHashSet<BindingId<'db>> = default_checks
                .iter()
                .flat_map(|(_, later)| later.iter().copied())
                .collect();
            for graph in crate::graphs_with_lambdas(cfg) {
                for (_, block) in graph.blocks.iter() {
                    for op in &block.ops {
                        if let crate::CfgOp::Read(binding, use_expr) = *op
                            && any_later.contains(&binding)
                            && let Some(read) = expr_range(&bwsm.source_map, use_expr)
                            && default_checks.iter().any(|(range, later)| {
                                range.contains_range(read) && later.contains(&binding)
                            })
                            && seen.insert(use_expr)
                        {
                            reads.push(crate::UseBeforeAssignment { binding, use_expr });
                        }
                    }
                }
            }
        }
    }
    reads
}

/// The writes a lambda or local function makes to a `val` or a parameter
/// around it that already holds a value: one declared with it, or a parameter.
fn captured_reassignments<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    cfg: &Cfg<'db>,
) -> Vec<(BindingId<'db>, ExprId<'db>)> {
    let graphs = crate::graphs_with_lambdas(cfg);
    if graphs.len() <= 1 {
        return Vec::new();
    }
    // `declared_with_value` is shared across the body's graph and every nested
    // lambda graph, so seed `holding` from it once.
    let mut holding: FxHashSet<BindingId<'db>> = cfg.declared_with_value.iter().copied().collect();
    for g in &graphs {
        holding.extend(g.params.iter().filter_map(|&i| g.locals.get(i).copied()));
    }
    let declared = vlie_cfg_model::definite_assignment::declared_in_all(cfg);
    let mut seen = FxHashSet::default();
    let mut writes = Vec::new();
    for graph in graphs.into_iter().skip(1) {
        let Some(own) = declared.get(&std::ptr::from_ref(graph)) else {
            continue;
        };
        for (_, block) in graph.blocks.iter() {
            for op in &block.ops {
                if let crate::CfgOp::Write(binding, write_expr) = *op
                    && !own.contains(&binding)
                    && holding.contains(&binding)
                    && !bwsm.body.bindings[binding].is_mutable
                    && seen.insert(write_expr)
                {
                    writes.push((binding, write_expr));
                }
            }
        }
    }
    writes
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

    if clean_parse {
        missing_when_branches(bwsm, infer, out);
    }
    let Some(cfg) = ({
        let _stage = func.stage_span(db, "cfg", "flow_diagnostics");
        crate::body_flow_graph(db, func)
    }) else {
        return;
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
    let called_local_is_read = vlie_salsa::resolve_target_versions(db, func.file(db))
        .kotlinc_has(vlie_core::KotlincChange::CalledLocalIsRead);
    for err in uninitialized_reads(bwsm, &cfg, called_local_is_read) {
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
                    || vlie_name_resolution::captured_local(db, func, &name).is_some()
                    || infer
                        .implicit_return_read(err.use_expr)
                        .is_some_and(|read| {
                            vlie_inference_bodies::implicit_read_reports_cycle(
                                db, func, range, read,
                            )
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
    // assigned already, or to a parameter, including a write from a nested
    // lambda or local function to an enclosing immutable binding that
    // already holds a value.
    let written = vlie_cfg_model::definite_assignment::kotlin_reassignments(&cfg, |b| {
        !bwsm.body.bindings[b].is_mutable
    })
    .into_iter()
    .chain(captured_reassignments(bwsm, &cfg));
    let mut seen = FxHashSet::default();
    for (binding, write_expr) in written {
        if seen.insert((binding, write_expr))
            && let Some(range) = expr_range(&bwsm.source_map, write_expr)
        {
            let name = bwsm.body.bindings[binding].name.clone();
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
        vlie_runtime::counters::record_check(DiagnosticKind::KTailRecursionInTry);
    }
    if tailrec_check && enclosing_is_tailrec(db, func) {
        let mut reported_tailrec: FxHashSet<ExprId<'db>> = FxHashSet::default();
        for (_, block) in cfg.blocks.iter() {
            if block.exception.is_none() {
                continue;
            }
            for op in &block.ops {
                if let crate::CfgOp::Expr(call_expr) = op
                    && infer.is_self_recursive_call(*call_expr)
                    && reported_tailrec.insert(*call_expr)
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
            vlie_runtime::counters::record_check(DiagnosticKind::KUnreachableCode);
            if let Some(range) = crate::graphs_with_lambdas(&cfg)
                .into_iter()
                .flat_map(|graph| crate::unreachable_code(graph).exprs)
                .filter_map(|e| expr_range(&bwsm.source_map, e))
                .min_by_key(|r| r.start())
            {
                out.push(Diagnostic::new(DiagnosticKind::KUnreachableCode, range));
            }
        }

        // K20001: a non-`Unit` block-body function that can fall off the
        // end. This is the reachability twin of Java's J20003: the CFG
        // fall-through fact, where a call returning `kotlin.Nothing`,
        // ends its path as a `throw` does.
        missing_returns(db, func, bwsm, &cfg, out);
    }
}

/// Report each function of the body that returns a value and whose block can
/// complete normally: the body's own function or getter, and the local and
/// anonymous functions in it.
fn missing_returns<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    cfg: &Cfg<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let mut report = |block: ExprId<'db>, name: &str, ty: &TypeRef| {
        if let Some(range) = expr_range(&bwsm.source_map, block) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KNoReturnInFunctionWithBlockBody,
                closing_brace_range(range),
                [
                    smol_str::SmolStr::new(name),
                    smol_str::SmolStr::new(written_type(ty)),
                ],
            ));
        }
    };

    let Some(sf) = db.lookup_file(func.file(db)) else {
        return;
    };
    let tree = item_tree(db, sf);
    let class_path = func
        .item_loc(db)
        .map(|loc| vlie_declarations_kotlin::item_loc_class_path(tree, loc))
        .unwrap_or_default();
    let declaration = func.declaration(db, tree);
    let type_params = declaration.as_deref().map_or(&[][..], |f| &f.type_params);
    // A fall-through is no missing `return` for a type that expands to `Unit`
    // or `Nothing` through typealiases, which kotlinc sees through. A type
    // parameter with one of these names is another type: one of the function,
    // or one of `own`, those of a local function.
    let returns_value = |ty: &TypeRef, lexical: &[&TypeParam]| {
        let hides = |name: &Name| {
            type_params
                .iter()
                .chain(lexical.iter().copied())
                .any(|p| p.name == *name)
        };
        simple_name(ty).is_some_and(hides)
            || matches!(
                vlie_declarations_kotlin::expand_kotlin_type(db, func.file(db), &class_path, ty),
                vlie_declarations_kotlin::ExpandedType::Other
            )
    };

    let declared = match declaration.as_deref() {
        Some(f) if f.has_body && !f.has_expression_body => f
            .return_type
            .as_ref()
            .map(|ty| (f.name.clone(), ty.clone())),
        Some(_) => None,
        None => getter_type(db, func, tree).and_then(|(name, ty)| Some((name, ty?))),
    };
    if let Some((name, ty)) = declared
        && returns_value(&ty, &[])
        && let Some(body) = bwsm.body.body_expr
        && is_block(bwsm, body)
        && cfg.reaches_body_end()
    {
        report(body, name.as_str(), &ty);
    }

    // A `finally` copies the code it holds, lambdas included.
    let mut seen = FxHashSet::default();
    let mut local_fun_names: Option<FxHashMap<ExprId<'db>, smol_str::SmolStr>> = None;
    let mut pending = vec![(cfg, Vec::new())];
    while let Some((graph, enclosing)) = pending.pop() {
        for nested in &graph.nested {
            let mut lexical = enclosing.clone();
            if let Expr::Lambda { signature, .. } = &bwsm.body.exprs[nested.lambda]
                && let Some(signature) = signature
            {
                lexical.extend(signature.type_params.iter());
            }
            if let Expr::Lambda {
                return_type: Some(ty),
                body,
                ..
            } = &bwsm.body.exprs[nested.lambda]
                && bwsm.is_function_expression(nested.lambda)
                && is_block(bwsm, *body)
                && returns_value(ty, &lexical)
                && seen.insert(nested.lambda)
                && nested.graph.reaches_body_end()
            {
                let names = local_fun_names.get_or_insert_with(|| function_names(&bwsm.body));
                let name = names
                    .get(&nested.lambda)
                    .map(smol_str::SmolStr::as_str)
                    .unwrap_or("<anonymous>");
                report(*body, name, ty);
            }
            pending.push((&nested.graph, lexical));
        }
    }
}

/// The name of a type that is written without a qualifier.
fn simple_name(ty: &TypeRef) -> Option<&Name> {
    match ty {
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() => Some(name),
        TypeRef::Annotated { inner, .. } | TypeRef::DefinitelyNonNull(inner) => simple_name(inner),
        _ => None,
    }
}

/// Map each local function literal expression in `body` to its bound name.
fn function_names<'db>(body: &Body<'db>) -> FxHashMap<ExprId<'db>, smol_str::SmolStr> {
    let mut names = FxHashMap::default();
    for (_, stmt) in body.stmts.iter() {
        if let Stmt::Let {
            pat,
            initializer: Some(value),
            ..
        } = stmt
            && let Pat::Bind { binding, .. } = &body.pats[*pat]
        {
            names
                .entry(*value)
                .or_insert_with(|| body.bindings[*binding].name.clone());
        }
    }
    names
}

/// A return type as its declaration writes it, for the message.
fn written_type(ty: &TypeRef) -> String {
    written_type_bounded(ty, 0)
}

fn written_type_bounded(ty: &TypeRef, depth: usize) -> String {
    if depth >= MAX_WRITTEN_TYPE_DEPTH {
        return "value".to_owned();
    }
    match ty.unannotated() {
        TypeRef::Named { name, .. } | TypeRef::TypeVariable { name, .. } => name.to_string(),
        TypeRef::Function { params, ret, .. } => {
            let params: Vec<String> = params
                .iter()
                .map(|p| written_type_bounded(p, depth + 1))
                .collect();
            format!(
                "({}) -> {}",
                params.join(", "),
                written_type_bounded(ret, depth + 1)
            )
        }
        TypeRef::DefinitelyNonNull(inner) => {
            format!("{} & Any", written_type_bounded(inner, depth + 1))
        }
        _ => "value".to_owned(),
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
/// (mirrors `vlie-inference-bodies`'s `enclosing_is_inline`).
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

/// Whether a Kotlin destructuring declaration binds `binding`. Its value comes
/// from the declaration, never from an assignment, so one with no value is
/// the declaration's missing initializer.
fn is_destructuring_component<'db>(
    source_map: &vlie_hir_queries::BodySourceMap<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
) -> bool {
    source_map
        .binding_source(binding)
        .and_then(|ptr| ptr.as_ref())
        .is_some_and(|ptr| ptr.kind() == vlie_syntax_kind::SyntaxKind::KT_DESTRUCTURING_COMPONENT)
}
