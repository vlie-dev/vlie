// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_def::KotlinValueParam;
use vlie_hir::{ExprId, HirNode, each_child};
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

use super::candidate::{Candidate, OwnTypeParams, Receiver, Site, TypeArgFit};
use super::resolve::member_type_from_index;

// ── Overload resolution (JLS §15.12.2 / G1) ──────────────────────────────

/// Overload selection (JLS §15.12.2): the most specific candidate of the first
/// phase that has an applicable one — see [`CallSelection`]. `None` when no
/// phase has any: recovery is the caller's choice, since only the caller
/// knows whether it is typing an expression (recover) or deciding a
/// diagnostic (do not). `type_args` are the call's explicit type arguments,
/// from [`explicit_type_arg_types`]; see [`with_explicit_type_args`].
pub(super) fn select_best_candidate<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
    arg_tys: &[InferTy<'db>],
    args: &[ExprId<'db>],
    is_implicit_self: bool,
    receiver: Option<Type<'db>>,
    type_args: &[Type<'db>],
) -> Option<ResolvedName<'db>> {
    if let Some(meaning) = sole_meaning(candidates) {
        return Some(meaning.clone());
    }
    CallSelection::of_call(
        ctx,
        candidates,
        arg_tys,
        args,
        is_implicit_self,
        receiver,
        type_args,
    )
    .best()
    .map(|c| c.name.clone())
}

/// The candidate that isn't a function, a local, a type or a package: the
/// name's one meaning, which needs no overload choice. A top-level function
/// is chosen among its overloads as a member is.
pub(super) fn sole_meaning<'a, 'db>(
    candidates: &'a [ResolvedName<'db>],
) -> Option<&'a ResolvedName<'db>> {
    candidates.iter().find(|candidate| {
        matches!(
            candidate,
            ResolvedName::Local(_)
                | ResolvedName::Captured { .. }
                | ResolvedName::Type(_)
                | ResolvedName::Package(_)
        )
    })
}

/// One overload selection at a call site (JLS 15.12.2): the candidates, the
/// ones selection chose among, which arguments are pertinent, the first
/// phase with an applicable candidate and the most specific of those. The
/// call's typing and its diagnosis both read it, so the selection runs once
/// per call site: a bare call's and a constructor call's in place, and a
/// Java call through a receiver's over the methods of the name its type has,
/// a local or anonymous class's read from its body ([`ReceiverSelection`]).
/// A call no method applies to is typed through the candidate
/// [`CallSelection::typed_candidate`] takes from the same selection. A
/// diamond creation's is made among its constructors read as generic
/// methods ([`super::call::DiamondSelection`]), which its inference and its
/// diagnosis read. A Kotlin call through a receiver selects once among the
/// members of the name its receiver's type has
/// ([`super::kotlin_call::receiver_members`]).
pub(crate) struct CallSelection<'db> {
    /// Every candidate, as the call's explicit type arguments make it.
    lists: Vec<Candidate<'db>>,
    /// The accessible candidates, when only some are accessible and one of
    /// them applies; selection then chose among these alone.
    accessible: Option<Vec<Candidate<'db>>>,
    /// The call's explicit type arguments the candidates were read with.
    type_args: Vec<Type<'db>>,
    /// Each argument's type as selection reads it (15.12.2.2).
    pertinent: Vec<Type<'db>>,
    /// The first phase in which a candidate of the pool applies, and the
    /// indices into the pool of those that apply in it.
    applicable: Option<(Phase, Vec<usize>)>,
    /// The index into the pool of the most specific applicable candidate.
    best: Option<usize>,
}

impl<'db> CallSelection<'db> {
    /// The selection at a call among `candidates`, through `receiver` or the
    /// implicit `this`, with the explicit type arguments `type_args`.
    pub(super) fn of_call(
        ctx: &InferenceContext<'db>,
        candidates: &[ResolvedName<'db>],
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        is_implicit_self: bool,
        receiver: Option<Type<'db>>,
        type_args: &[Type<'db>],
    ) -> Self {
        let lists = candidate_param_lists(ctx, candidates, is_implicit_self, receiver);
        Self::of_candidates(ctx, lists, arg_tys, args, type_args)
    }

    /// The selection at a call among `lists`, each read where the call
    /// reaches it, with the explicit type arguments `type_args`.
    pub(super) fn of_candidates(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        type_args: &[Type<'db>],
    ) -> Self {
        // Each language reads a candidate the call's explicit type arguments
        // don't fit by its own rule.
        let lists = if super::flow::is_java(ctx) {
            super::java_call::with_explicit_type_args(ctx, lists, type_args)
        } else {
            super::kotlin_call::with_explicit_type_args(ctx, lists, type_args)
        };
        // Each arg's own natural type for applicability checks — a literal
        // (`1`, `1d`) takes its default type (`int`, `double`), not `Error`:
        // an unresolved *variable* (`InferTy::Var`) is genuinely unknown, but
        // a literal's type is never in doubt. Without this, every
        // literal-typed argument to an overload set made *every* same-arity
        // vararg sibling vacuously strict-applicable via `Error`'s absorption
        // rule (`1d, 2d, 3d` against `ofAll(boolean...)` / `ofAll(byte...)` /
        // … / `ofAll(double...)` all "matched" equally), and `most_specific`
        // then just kept the first one in declaration order.
        let arg_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
        Self {
            type_args: type_args.to_vec(),
            ..Self::among(ctx, lists, &arg_types, args)
        }
    }

    /// The selection among `lists`, read with no explicit type arguments,
    /// for arguments of the types `arg_types`. `args` are the argument
    /// expressions; empty when there are none to hand.
    pub(super) fn among(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_types: &[Type<'db>],
        args: &[ExprId<'db>],
    ) -> Self {
        let pertinent = pertinent_arg_types(ctx, arg_types, args);
        // JLS 15.12.2.1: only the accessible members are candidates, so a
        // private `m(String)` doesn't take a `String` argument from another
        // class's call while a public `m(Object)` can (javac's
        // `Resolve.selectBest` passes over an inaccessible method whenever
        // an accessible one applies). An inaccessible member is chosen only
        // when no accessible one applies, where the caller reports it.
        if let Some(accessible) = accessible_sigs(ctx, &lists) {
            let potential = potentially_applicable(ctx, &accessible, args);
            if let Some((phase, applicable)) =
                applicable_indices(ctx, &accessible, &pertinent, args, &potential)
                && let Some(best) = most_specific_index(ctx, &accessible, phase, &applicable, args)
            {
                return Self {
                    lists,
                    accessible: Some(accessible),
                    type_args: Vec::new(),
                    pertinent,
                    applicable: Some((phase, applicable)),
                    best: Some(best),
                };
            }
        }
        let potential = potentially_applicable(ctx, &lists, args);
        let applicable = applicable_indices(ctx, &lists, &pertinent, args, &potential);
        let best = applicable.as_ref().and_then(|(phase, applicable)| {
            most_specific_index(ctx, &lists, *phase, applicable, args)
        });
        Self {
            lists,
            accessible: None,
            type_args: Vec::new(),
            pertinent,
            applicable,
            best,
        }
    }

    /// Every candidate of the call.
    pub(super) fn candidates(&self) -> &[Candidate<'db>] {
        &self.lists
    }

    /// The candidates selection chose among.
    fn pool(&self) -> &[Candidate<'db>] {
        self.accessible.as_deref().unwrap_or(&self.lists)
    }

    /// Retain the overload pool for navigation when selection has no winner.
    pub(super) fn record_navigation_candidates(
        &self,
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        names: impl Iterator<Item = ResolvedName<'db>>,
        args: &[ExprId<'db>],
    ) {
        let (phase, applicable) = self.applicable();
        if applicable.is_empty()
            || (applicable.len() > 1 && !has_unique_most_specific(ctx, phase, &applicable, args))
        {
            let names: Vec<_> = names.collect();
            if !names.is_empty() {
                ctx.in_progress.call_candidates.insert(expr, names);
            }
        } else {
            ctx.in_progress.call_candidates.remove(&expr);
        }
    }

    /// The selected candidate: `None` when no phase has an applicable one.
    pub(super) fn best(&self) -> Option<&Candidate<'db>> {
        self.best.map(|i| &self.pool()[i])
    }

    /// The candidate a call with `arg_count` arguments is typed through: the
    /// selected one, else the first applicable one when none is most
    /// specific, which the diagnosis reports as ambiguous, else the one
    /// [`recovery_candidate`] takes, so a call selection rejected is typed
    /// from the same selection its diagnosis reads.
    pub(super) fn typed_candidate(&self, arg_count: usize) -> Option<&Candidate<'db>> {
        self.applicable_candidate()
            .or_else(|| recovery_candidate(&self.lists, arg_count))
    }

    /// The selected candidate, else the first applicable one when none is
    /// most specific: `None` when no candidate applies.
    pub(super) fn applicable_candidate(&self) -> Option<&Candidate<'db>> {
        self.best().or_else(|| self.applicable().1.first().copied())
    }

    /// The first phase with an applicable candidate and the candidates
    /// applicable in it; no candidate in the loose phase when none applies.
    fn applicable(&self) -> (Phase, Vec<&Candidate<'db>>) {
        let pool = self.pool();
        match &self.applicable {
            Some((phase, applicable)) => (*phase, applicable.iter().map(|&i| &pool[i]).collect()),
            None => (Phase::Loose, Vec::new()),
        }
    }
}

/// The selection a Java call through a receiver made among `candidates`,
/// the methods of its name the receiver's class type `site` has, its own and
/// inherited ones together (JLS 15.12.2.1): the call's typing makes it once
/// and types the method it selects, and the call's diagnosis through the
/// same `site` reads it rather than select again.
pub(crate) struct ReceiverSelection<'db> {
    pub(super) site: Type<'db>,
    pub(super) candidates: Vec<ResolvedName<'db>>,
    pub(super) selection: CallSelection<'db>,
}

/// [`most_specific`] among the candidates of `lists` at `applicable`, as an
/// index into `lists`.
fn most_specific_index<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    phase: Phase,
    applicable: &[usize],
    args: &[ExprId<'db>],
) -> Option<usize> {
    let candidates: Vec<&Candidate<'db>> = applicable.iter().map(|&i| &lists[i]).collect();
    most_specific(ctx, phase, &candidates, args).map(|best| applicable[best])
}

/// Whether a search among `candidates` with the argument types `arg_tys`,
/// through the Java receiver `receiver`, finds two or more maximally
/// specific methods and no rule of JLS 15.12.2.5 picks one: the search a
/// method reference's compile-time declaration comes from then finds none,
/// javac's `ref.ambiguous` (JLS 15.13.1).
pub(super) fn search_is_ambiguous<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
    arg_tys: &[InferTy<'db>],
    receiver: Option<Type<'db>>,
) -> bool {
    let lists = candidate_param_lists(ctx, candidates, false, receiver);
    let concrete: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    let Some((phase, applicable)) = applicable_by_phase(ctx, &lists, &concrete, &[], &[]) else {
        return false;
    };
    applicable.len() >= 2
        && !concrete
            .iter()
            .chain(applicable.iter().flat_map(|sig| sig.params.iter()))
            .any(|t| matches!(t.kind(ctx.db), TypeKind::Error))
        && !has_unique_most_specific(ctx, phase, &applicable, &[])
}

/// JLS §15.27.2/§15.27.3: a lambda argument's own body shape — not its
/// already-resolved `Type`, which by this point is some concrete `Function`
/// regardless of which target it was pushed against — structurally rules out
/// a candidate whose declared SAM method returns `void` when the lambda is
/// value-compatible only, or vice versa. Shared between
/// [`select_best_candidate`]'s own phased resolution and
/// [`diagnose_call_application`]'s independent ambiguity check, so a
/// SAM-shape-incompatible candidate is filtered out of both consistently.
/// `args` is empty for a caller that doesn't have the raw argument
/// expressions on hand — the returned `Vec` is then empty and every
/// candidate matches trivially.
fn lambda_compat_shapes<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<Option<LambdaShape<'db>>> {
    args.iter().map(|&a| functional_shape(ctx, a)).collect()
}

/// The shapes of the lambda and method-reference results of each Java
/// conditional or `switch` argument in `args` (JLS 15.12.2.1: a conditional
/// is potentially compatible when each of its results is, and javac checks a
/// switch expression's results one by one). Empty for any other argument.
fn result_shapes<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<Vec<LambdaShape<'db>>> {
    args.iter()
        .map(|&a| {
            if !super::flow::is_java(ctx)
                || !matches!(
                    ctx.bwsm.body.exprs[a],
                    vlie_hir::Expr::If { .. } | vlie_hir::Expr::Match { .. }
                )
            {
                return Vec::new();
            }
            result_leaves(ctx, a)
                .into_iter()
                .filter_map(|leaf| functional_shape(ctx, leaf))
                .collect()
        })
        .collect()
}

/// The shape of the lambda or method reference `a`, `None` for any other
/// expression.
fn functional_shape<'db>(ctx: &InferenceContext<'db>, a: ExprId<'db>) -> Option<LambdaShape<'db>> {
    {
        match &ctx.bwsm.body.exprs[a] {
            vlie_hir::Expr::Lambda {
                params,
                param_types,
                body,
                ..
            } => {
                let (value_ok, void_ok) = lambda_body_compatibility(ctx, *body);
                // An explicitly typed lambda is pertinent to applicability
                // (JLS 15.12.2.2), so its expression body is typed: one of type
                // `void`, a call of a `void` method, is compatible with no
                // value result (JLS 15.27.3). jenkins's
                // `withLock(() -> match.set(..))` takes `withLock(Runnable)`,
                // not `withLock(Callable<V>)`.
                let value_ok = value_ok
                    && !(super::flow::is_java(ctx)
                        && explicitly_typed(params, param_types)
                        && !matches!(ctx.bwsm.body.exprs[*body], vlie_hir::Expr::Block { .. })
                        && matches!(
                            ctx.expr_ty(*body),
                            InferTy::Resolved(t) if crate::kotlin_view::is_unit(ctx.db, t)
                        ));
                Some(LambdaShape {
                    value_ok,
                    void_ok,
                    result: lambda_result_independent_of_target(ctx, params, param_types, *body),
                    arity: FunctionArity::Exactly(params.len()),
                    literal: Some(a),
                    exact: None,
                })
            }
            // A method reference is potentially compatible only with a
            // functional interface type whose arity one of its methods can
            // take (JLS 15.12.2.1), and takes whatever its target returns,
            // void included.
            // An exact one's declared result is its result whatever the
            // target, so a value-returning target must accept it.
            vlie_hir::Expr::MethodRef { .. } if super::flow::is_java(ctx) => {
                let exact_res = super::func::exact_method_ref_result(ctx, a);
                // JLS §15.12.2.1: an exact method reference whose compile-time
                // declaration returns `void` is not potentially compatible with
                // a value-returning functional interface.
                let is_exact_void =
                    exact_res.is_some_and(|t| crate::kotlin_view::is_unit(ctx.db, t));
                Some(LambdaShape {
                    value_ok: !is_exact_void,
                    void_ok: true,
                    result: exact_res.and_then(|t| match t.kind(ctx.db) {
                        TypeKind::Unit => None,
                        TypeKind::Primitive(p) => Some(
                            crate::subtype_checker::primitives::boxed_type(*p, ctx.db, ctx.view),
                        ),
                        _ => Some(t),
                    }),
                    arity: FunctionArity::OfMethodRef(a),
                    literal: None,
                    exact: super::func::exact_method_ref_params(ctx, a),
                })
            }
            _ => None,
        }
    }
}

/// What a lambda or method-reference argument's own syntax says about the
/// targets it can meet. Either needs a functional interface target.
#[derive(Clone, Debug)]
struct LambdaShape<'db> {
    /// The function literal the argument is.
    literal: Option<ExprId<'db>>,
    value_ok: bool,
    void_ok: bool,
    /// The type of the expression a lambda with no parameters returns, which
    /// no target can change, so a candidate whose function type returns an
    /// unrelated class can't take it.
    result: Option<Type<'db>>,
    /// The function type arities the argument can meet.
    arity: FunctionArity<'db>,
    /// The method an exact method reference names, whose parameters the
    /// function type's must meet (JLS 15.12.2.2, 18.2.1).
    exact: Option<super::func::ExactMethodRef<'db>>,
}

/// The function type arities a functional argument can meet.
#[derive(Copy, Clone, Debug)]
enum FunctionArity<'db> {
    /// A lambda meets only its own number of parameters.
    Exactly(usize),
    /// A method reference meets the arities its methods take, which
    /// [`super::func::method_ref_admits_arity`] decides.
    OfMethodRef(ExprId<'db>),
}

impl<'db> FunctionArity<'db> {
    fn admits(self, ctx: &InferenceContext<'db>, arity: usize) -> bool {
        match self {
            FunctionArity::Exactly(n) => n == arity,
            FunctionArity::OfMethodRef(expr) => {
                super::func::method_ref_admits_arity(ctx, expr, arity).unwrap_or(true)
            }
        }
    }
}

/// Whether a lambda with `params` declared as `param_types` is explicitly
/// typed (JLS 15.27.1): it has no parameters, or each declares a type other
/// than `var`.
fn explicitly_typed(
    params: &[vlie_hir::PatId<'_>],
    param_types: &[Option<vlie_def::TypeRef>],
) -> bool {
    params.is_empty()
        || param_types
            .iter()
            .all(|t| t.as_ref().is_some_and(|t| !t.is_var()))
}

/// The result type of a lambda with no parameters and an expression body. A
/// lambda with no parameters is explicitly typed, so it is pertinent to
/// applicability (JLS 15.12.2.2), and its body's type names a class whatever
/// target it meets.
fn lambda_result_independent_of_target<'db>(
    ctx: &InferenceContext<'db>,
    params: &[vlie_hir::PatId<'db>],
    param_types: &[Option<vlie_def::TypeRef>],
    body: ExprId<'db>,
) -> Option<Type<'db>> {
    if !super::flow::is_java(ctx) {
        return None;
    }
    if params.is_empty() && !matches!(ctx.bwsm.body.exprs[body], vlie_hir::Expr::Block { .. }) {
        let InferTy::Resolved(ty) = ctx.expr_ty(body) else {
            return None;
        };
        return matches!(ty.kind(ctx.db), TypeKind::Applied { .. }).then_some(ty);
    }
    // An explicitly typed lambda is pertinent to applicability too (JLS
    // 15.12.2.2). Its result names a class whatever the target unless it is a
    // poly expression (JLS 15.2): a call, which a generic method makes take
    // its class from the target the lambda was first typed against, a
    // conditional, a `switch`, a lambda or a method reference.
    // A `var` parameter is implicitly typed (JLS 15.27.1).
    if params.is_empty()
        || param_types
            .iter()
            .any(|t| t.as_ref().is_none_or(vlie_def::TypeRef::is_var))
    {
        return None;
    }
    let values: Vec<ExprId<'db>> = match ctx.bwsm.body.exprs[body] {
        vlie_hir::Expr::Block { .. } => {
            let mut values = Vec::new();
            collect_returned_values(ctx, body, &mut values);
            values
        }
        _ => vec![body],
    };
    values.into_iter().find_map(|value| {
        if matches!(
            ctx.bwsm.body.exprs[value],
            vlie_hir::Expr::Call { .. }
                | vlie_hir::Expr::SafeCall { .. }
                | vlie_hir::Expr::If { .. }
                | vlie_hir::Expr::Match { .. }
                | vlie_hir::Expr::Lambda { .. }
                | vlie_hir::Expr::MethodRef { .. }
                | vlie_hir::Expr::Missing
        ) {
            return None;
        }
        match ctx.expr_ty(value) {
            InferTy::Resolved(ty) => match ty.kind(ctx.db) {
                TypeKind::Applied { .. } => Some(ty),
                TypeKind::Primitive(p) => Some(crate::subtype_checker::primitives::boxed_type(
                    *p, ctx.db, ctx.view,
                )),
                _ => None,
            },
            InferTy::IntLiteral => Some(crate::subtype_checker::primitives::boxed_type(
                vlie_types::PrimitiveType::Int,
                ctx.db,
                ctx.view,
            )),
            _ => None,
        }
    })
}

/// The values of the `return`s reachable from `root` without entering a
/// nested lambda.
fn collect_returned_values<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    out: &mut Vec<ExprId<'db>>,
) {
    use vlie_hir::{HirNode, each_child};
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        if let HirNode::Expr(id) = node {
            match &ctx.bwsm.body.exprs[id] {
                vlie_hir::Expr::Return { value, .. } => {
                    out.extend(*value);
                    continue;
                }
                vlie_hir::Expr::Lambda { .. } => continue,
                _ => {}
            }
        }
        each_child(&ctx.bwsm.body, node, |child| stack.push(child));
    }
}

/// Whether every lambda argument's own body shape (from
/// [`lambda_compat_shapes`]) is compatible with the corresponding parameter's
/// SAM return-voidness and, where its result's class is known, its return
/// type's class.
fn lambda_shapes_match<'db>(
    ctx: &InferenceContext<'db>,
    lambda_compat: &[Option<LambdaShape<'db>>],
    params: &[Type<'db>],
    own_owner: Option<TypeId<'db>>,
) -> bool {
    lambda_compat
        .iter()
        .zip(params.iter())
        .all(|(compat, param_ty)| {
            compat
                .as_ref()
                .is_none_or(|s| shape_matches(ctx, s, *param_ty, own_owner))
        })
}

/// Whether the results of each conditional or `switch` argument, by their
/// shapes in `results` ([`result_shapes`]), each meet the parameter at its
/// position.
fn result_shapes_match<'db>(
    ctx: &InferenceContext<'db>,
    results: &[Vec<LambdaShape<'db>>],
    params: &[Type<'db>],
    own_owner: Option<TypeId<'db>>,
) -> bool {
    results.iter().zip(params.iter()).all(|(shapes, param_ty)| {
        shapes
            .iter()
            .all(|s| shape_matches(ctx, s, *param_ty, own_owner))
    })
}

/// Whether a lambda or method reference of `shape` is potentially compatible
/// with `param_ty` (JLS 15.12.2.1).
fn shape_matches<'db>(
    ctx: &InferenceContext<'db>,
    shape: &LambdaShape<'db>,
    param_ty: Type<'db>,
    own_owner: Option<TypeId<'db>>,
) -> bool {
    if let (false, FunctionArity::Exactly(count), Some(literal)) =
        (super::flow::is_java(ctx), shape.arity, shape.literal)
        && super::func::literal_meets_function_type(ctx, literal, count, param_ty) == Some(false)
    {
        return false;
    }
    let Some((sam_params, sam_ret)) = super::func::extract_sam_signature(param_ty, ctx) else {
        // A class, an enum or a primitive is never a functional
        // interface. An interface whose single method can't be
        // read, from a classpath gap, is left alone.
        return !is_never_functional(ctx, param_ty, own_owner);
    };
    if super::flow::is_java(ctx) && !shape.arity.admits(ctx, sam_params.len()) {
        return false;
    }
    if let Some(exact) = &shape.exact
        && !exact_method_ref_meets(ctx, exact, &sam_params)
    {
        return false;
    }
    if crate::kotlin_view::is_unit(ctx.db, sam_ret) {
        return shape.void_ok;
    }
    shape.value_ok
        && shape
            .result
            .is_none_or(|result| classes_related(ctx, result, sam_ret))
}

/// Whether an exact method reference's method takes the function type's
/// parameters `sam_params` (JLS 18.2.1): each in a loose invocation context,
/// an unbound reference's first as an instance of its class. A parameter
/// that names a type variable or an inference variable, of a generic
/// candidate whose inference decides it, or one that doesn't resolve, is no
/// evidence, so the reference stays compatible.
fn exact_method_ref_meets<'db>(
    ctx: &InferenceContext<'db>,
    exact: &super::func::ExactMethodRef<'db>,
    sam_params: &[Type<'db>],
) -> bool {
    // `void` is no parameter type, so a function type that names it comes
    // from an inference that failed upstream and says nothing here.
    let proper = |t: Type<'db>| {
        !crate::kotlin_view::is_unit(ctx.db, t)
            && !t.has_error(ctx.db)
            && !super::call::type_contains_any_postponed(ctx, t)
            && !names_type_variable(ctx.db, t)
    };
    // An unbound reference's receiver is decided before its variables are,
    // when no instantiation of them reaches the class: `T[]` never reaches
    // `Foo` (JLS 4.10.3).
    if let (Some(receiver), Some(first)) = (exact.receiver, sam_params.first())
        && let TypeKind::Applied { base, .. } = receiver.kind(ctx.db)
        && !super::func::may_be_subclass_of(ctx, *first, *base)
    {
        return false;
    }
    if !sam_params.iter().all(|t| proper(*t)) {
        return true;
    }
    let (receiver, rest) = match exact.receiver {
        Some(receiver) => match sam_params.split_first() {
            Some((first, rest)) => (Some((*first, receiver)), rest),
            None => return false,
        },
        None => (None, sam_params),
    };
    if rest.len() != exact.params.len() {
        return false;
    }
    // A Java type has no nullness (JLS 4.1), whatever a declaration's
    // annotations or a class file's signature give it.
    let strip = |t: Type<'db>| t.with_nullability_stripped(ctx.db);
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    receiver.is_none_or(|(first, class)| checker.is_subtype(strip(first), strip(class)))
        && rest
            .iter()
            .zip(exact.params.iter())
            .all(|(from, to)| checker.is_assignable(strip(*from), strip(*to)))
}

/// Whether `t` names a type parameter, a capture or an inference variable at
/// any depth.
fn names_type_variable<'db>(db: &'db dyn vlie_salsa::Db, t: Type<'db>) -> bool {
    match t.kind(db) {
        TypeKind::TypeParam { .. } | TypeKind::Captured { .. } | TypeKind::InferVar { .. } => true,
        TypeKind::Applied { args, outer, .. } => {
            outer.is_some_and(|o| names_type_variable(db, o))
                || args
                    .iter()
                    .filter_map(super::call::type_arg_inner)
                    .any(|a| names_type_variable(db, a))
        }
        TypeKind::Array(elem) => names_type_variable(db, *elem),
        TypeKind::Intersection(parts) => parts.iter().any(|p| names_type_variable(db, *p)),
        _ => false,
    }
}

/// Whether `ty` is a class, enum or record type, an array or a primitive,
/// none of which is a functional interface, so no lambda or method
/// reference is potentially compatible with it (JLS 15.12.2.1): `coldest(int)`
/// is no candidate for `coldest(stream -> ...)`. Java only, apart from an
/// interface the body's language never converts a lambda to: Kotlin's
/// `value(p: Handler)` is no candidate for `value { v -> v.length }` when
/// `Handler` is a Kotlin interface declared without `fun`, which leaves its
/// `value(p: (String) -> Int)` overload, as kotlinc picks.
fn is_never_functional<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    own_owner: Option<TypeId<'db>>,
) -> bool {
    if super::functional::takes_no_lambda(ty, ctx) {
        return true;
    }
    if !super::flow::is_java(ctx) {
        return false;
    }
    match ty.kind(ctx.db) {
        // An interface whose abstract methods, declared and inherited, are
        // known not to be exactly one is no functional interface either
        // (JLS 9.8): Hamcrest's `Matcher`. One whose hierarchy can't be read
        // is left alone.
        TypeKind::Applied { base, .. } => {
            matches!(
                ctx.type_decl(*base).kind(ctx.db),
                vlie_def::DeclKind::Class
                    | vlie_def::DeclKind::ValueClass
                    | vlie_def::DeclKind::Enum
                    | vlie_def::DeclKind::Record
            ) || crate::subtype_checker::is_functional_interface(ctx.db, ctx.view, *base)
                == Some(false)
        }
        // JLS 15.12.2.1: a rigid enclosing type variable (not an inference
        // variable of the invoked candidate) is never a functional interface.
        TypeKind::TypeParam { owner, .. } => {
            own_owner != Some(*owner)
                && super::resolve::rigid_type_param_owners(ctx).contains(owner)
        }
        TypeKind::Array(_) | TypeKind::Primitive(_) => true,
        _ => false,
    }
}

/// Whether `result`'s class is a subclass of `target`'s, as raw types. Only a
/// class target decides: a type variable or wildcard target can take any
/// class, so it never rules a candidate out.
fn classes_related<'db>(ctx: &InferenceContext<'db>, result: Type<'db>, target: Type<'db>) -> bool {
    let db = ctx.db;
    match (result.kind(db), target.kind(db)) {
        // JLS 4.10.3: no class/interface or primitive is compatible with an
        // array return, and an array is only compatible with Object,
        // Cloneable, Serializable, or a compatible array type (BUG-1014).
        (TypeKind::Applied { .. } | TypeKind::Primitive(_), TypeKind::Array(_))
        | (TypeKind::Array(_), TypeKind::Primitive(_)) => false,
        (TypeKind::Array(_), TypeKind::Applied { base, .. }) => {
            crate::castability::is_array_supertype(db, *base)
        }
        (TypeKind::Array(a), TypeKind::Array(b)) => match (a.kind(db), b.kind(db)) {
            (TypeKind::Primitive(pa), TypeKind::Primitive(pb)) => pa == pb,
            (TypeKind::Primitive(_), _) | (_, TypeKind::Primitive(_)) => false,
            _ => classes_related(ctx, *a, *b),
        },
        (TypeKind::Applied { base: rb, .. }, TypeKind::Applied { base: tb, .. }) => {
            let raw = |base: TypeId<'db>| {
                Type::new(
                    db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    vlie_types::Nullability::Unknown,
                )
            };
            SubtypeChecker::new(db, ctx.view).is_subtype(raw(*rb), raw(*tb))
        }
        _ => true,
    }
}

/// A lambda body's own void/value-compatibility (JLS §15.27.2/§15.27.3),
/// determined purely structurally from its shape — independent of, and
/// computed before, any type resolution. Returns `(value_compatible,
/// void_compatible)`; JLS allows both to hold at once (a body with no
/// `return` at all inside a block, or a single expression), and — for a
/// genuinely malformed lambda with both value- and void-returning `return`s
/// mixed — neither, which the filter treats as "don't reject", leaving that
/// case to whatever downstream diagnostic already covers it.
///
/// - **Block body**: value-compatible if it has at least one reachable
///   `return` with a value and none without; void-compatible if it has at
///   least one without a value and none with — or no `return` at all (a
///   block that falls off the end supplies no value the way an expression
///   body implicitly does, so it is never value-compatible on its own).
/// - **Expression body**: always value-compatible (the expression itself is
///   the returned value); additionally void-compatible only when that
///   expression is itself a "statement expression" (JLS §14.8) —
///   approximated here as a bare method call, the overwhelming majority
///   shape in practice. The rarer assignment/increment/`new`-as-sole-body
///   cases are left unclassified (not void-compatible) — this only risks
///   under-, never over-, filtering a candidate for those.
fn lambda_body_compatibility<'db>(ctx: &InferenceContext<'db>, body: ExprId<'db>) -> (bool, bool) {
    match &ctx.bwsm.body.exprs[body] {
        vlie_hir::Expr::Block { .. } => {
            let mut has_value = false;
            let mut has_void = false;
            collect_reachable_returns(ctx, body, &mut has_value, &mut has_void);
            if !has_value && !has_void {
                // JLS 15.27.2: a body with no `return` that cannot complete
                // normally, `{ throw ...; }`, is value-compatible as well.
                (block_cannot_complete_normally(ctx, body), true)
            } else {
                (has_value && !has_void, has_void && !has_value)
            }
        }
        // JLS 15.27.2: an expression body is void-compatible when it is a
        // statement expression (JLS 14.8), so `(e, s) -> e.value = s` takes a
        // `void` function type as well as a value-returning one.
        vlie_hir::Expr::Call { .. }
        | vlie_hir::Expr::Assign { .. }
        | vlie_hir::Expr::CompoundAssign { .. }
        | vlie_hir::Expr::PreIncrement { .. }
        | vlie_hir::Expr::PreDecrement { .. }
        | vlie_hir::Expr::PostIncrement { .. }
        | vlie_hir::Expr::PostDecrement { .. }
        | vlie_hir::Expr::New { .. }
        | vlie_hir::Expr::NewAnonymous { .. } => (true, true),
        _ => (true, false),
    }
}

/// JLS 15.27.2 uses the same normal completion rules as statement
/// reachability, including switch fall-through and reachable breaks.
pub(super) fn block_cannot_complete_normally<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> bool {
    !vlie_resolve::completion::can_complete_normally(ctx.db, ctx.fim(), ctx.func, &ctx.bwsm, body)
}

/// Every `return` reachable from `root` without crossing into a nested
/// lambda's own body (its `return`s belong to *that* lambda, not the one
/// being classified here) — records whether any has a value, and whether
/// any doesn't, into `has_value`/`has_void`.
fn collect_reachable_returns<'db>(
    ctx: &InferenceContext<'db>,
    root: ExprId<'db>,
    has_value: &mut bool,
    has_void: &mut bool,
) {
    use vlie_hir::{HirNode, each_child};
    let mut stack = vec![HirNode::Expr(root)];
    while let Some(node) = stack.pop() {
        if let HirNode::Expr(id) = node {
            match &ctx.bwsm.body.exprs[id] {
                vlie_hir::Expr::Return { value, .. } => {
                    if value.is_some() {
                        *has_value = true;
                    } else {
                        *has_void = true;
                    }
                    continue;
                }
                vlie_hir::Expr::Lambda { .. } => continue,
                _ => {}
            }
        }
        each_child(&ctx.bwsm.body, node, |child| stack.push(child));
    }
}

/// The [`Candidate`] of each of `candidates` that names a method, a
/// constructor or a top-level function whose declaration can be read, as the
/// call reaches it: unqualified, through the Java receiver `receiver`, or as
/// declared. Shared by overload selection and call-application diagnosis.
pub(super) fn candidate_param_lists<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
    is_implicit_self: bool,
    receiver: Option<Type<'db>>,
) -> Vec<Candidate<'db>> {
    let site = match receiver {
        _ if is_implicit_self => Site::ImplicitSelf,
        Some(receiver) if super::flow::is_java(ctx) => Site::Receiver(Receiver::written(receiver)),
        _ => Site::Declared,
    };
    candidates
        .iter()
        .filter_map(|c| Candidate::of(ctx, c, site))
        .collect()
}

/// Whether the candidate is a static member, whose type a raw type leaves as
/// declared (JLS 4.8): `HashMap.ofEntries(entries)` names no raw type.
fn is_static_member<'db>(ctx: &InferenceContext<'db>, candidate: &ResolvedName<'db>) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return false;
    };
    ctx.type_decl(*owner)
        .member(ctx.db, *member_index)
        .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC))
}

/// Whether the Java instance member `candidate` is reached through a raw
/// type, so that it has the erasure of its declared type (JLS 4.8),
/// constructors included: `N... nodes` of a raw `NodeList<N extends Node>`
/// takes any `Node`, and a generic method `<U extends T> void put(U u)` of
/// a raw `Box<T extends CharSequence>` is the non-generic `put(CharSequence)`.
/// The type the member is reached from is `receiver`, or for an unqualified
/// call the enclosing class's view of the owner, and a raw supertype on the
/// way erases the member as a raw receiver does.
pub(super) fn is_erased_by_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
    is_implicit_self: bool,
    receiver: Option<Type<'db>>,
) -> bool {
    let (ResolvedName::Member { owner, .. }
    | ResolvedName::Extension {
        receiver: owner, ..
    }) = candidate
    else {
        return false;
    };
    if !super::flow::is_java(ctx) || is_static_member(ctx, candidate) {
        return false;
    }
    let site = if is_implicit_self {
        Some(super::resolve::implicit_receiver_for_owner(ctx, *owner))
    } else {
        receiver
    };
    site.is_some_and(|site| member_of_raw_type(ctx, *owner, site))
}

/// The erasure of `ty` (JLS 4.6): a class type loses its arguments and its
/// enclosing type, an array erases its element, and a type variable becomes
/// the erasure of its leftmost bound, or `Object`, so `<U extends T>` under
/// `T extends CharSequence` erases to `CharSequence`; a capture erases
/// through its upper bound and an intersection to its leftmost component.
/// Each type keeps its
/// own nullability: an erased `T[]` is the same type as a declared
/// `CharSequence[]`, whose element a `String[]`'s element converts to. A
/// member reached through a raw type has this type (JLS 4.8), a generic
/// method's own type parameters erased too, so the erased method is not
/// generic and its call infers no type arguments.
pub(super) fn erasure<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    erasure_within(ctx, ty, 0)
}

/// [`erasure`], with `depth` type-variable bounds already followed: a
/// cyclic bound (`<A extends B, B extends A>`, an error javac reports
/// itself) erases to `Object` once the chain outgrows every declared type
/// variable.
fn erasure_within<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, depth: u8) -> Type<'db> {
    const MAX_BOUND_CHAIN: u8 = 32;
    match ty.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            crate::supertypes::erased_class_type(ctx.db, ctx.view, *base, ty.nullability(ctx.db))
        }
        TypeKind::Array(elem) => Type::new(
            ctx.db,
            TypeKind::Array(erasure_within(ctx, *elem, depth)),
            ty.nullability(ctx.db),
        ),
        TypeKind::TypeParam { owner, index } => {
            let bound =
                crate::declared_bounds::leftmost_declared_bound(ctx.db, ctx.view, *owner, *index)
                    .or_else(|| {
                        super::call::resolve_type_param_bound_types(ctx, *owner, *index)
                            .first()
                            .copied()
                    })
                    .filter(|_| depth < MAX_BOUND_CHAIN);
            let erased = match bound {
                Some(bound) => erasure_within(ctx, bound, depth + 1),
                None => super::entry::object_type(ctx.db, ctx.view),
            };
            // A bound that didn't resolve erases to `Error`, which stays
            // not-null whatever the variable's own nullability.
            erased.with_top_nullability(ctx.db, ty.nullability(ctx.db))
        }
        // A capture erases as the type variable it stands for, through its
        // upper bound, and an intersection to its leftmost component.
        TypeKind::Captured { upper, .. } if depth < MAX_BOUND_CHAIN => {
            erasure_within(ctx, *upper, depth + 1)
        }
        TypeKind::Intersection(parts) if depth < MAX_BOUND_CHAIN => match parts.first() {
            Some(first) => erasure_within(ctx, *first, depth + 1),
            None => super::entry::object_type(ctx.db, ctx.view),
        },
        _ => ty,
    }
}

/// Resolve an `InferTy` to a concrete `Type` for applicability checks and
/// display — literals take their default type, unsolved variables become
/// `Error`.
pub(super) fn arg_type<'db>(ctx: &InferenceContext<'db>, t: &InferTy<'db>) -> Type<'db> {
    let ty = match t {
        InferTy::Resolved(ty) => *ty,
        InferTy::IntLiteral => ctx.value_type(vlie_types::PrimitiveType::Int),
        InferTy::LongLiteral => ctx.value_type(vlie_types::PrimitiveType::Long),
        InferTy::FloatLiteral => ctx.value_type(vlie_types::PrimitiveType::Float),
        InferTy::DoubleLiteral => ctx.value_type(vlie_types::PrimitiveType::Double),
        InferTy::Var(_) => return Type::new_error(ctx.db),
    };
    // A bare argument that is itself the *calling* method's own (bounded)
    // type parameter (`static <M extends Map<K, V>> M put(M map, ...) {
    // return put(map, entry); }`, vavr's `Maps` utility-method shape) needs
    // its own declared bound substituted in before applicability checks can
    // see it as anything but an *unbounded* type variable: `SubtypeChecker`
    // resolves a `TypeParam`'s upper bound via `vlie_def::type_decl`, which
    // has no real declaration to read from for `resolve_generic_method`'s
    // synthetic (`DeclOrigin::Error`) per-call type-param owner — so the
    // argument looked unconstrained and failed every candidate whose own
    // parameter type is a concrete class the *real* bound would have
    // satisfied (`Map<K, V>`), even a candidate the call resolves to
    // uneventfully once actually selected. A candidate's own parameter
    // types read their type parameters under their real owner, which closes
    // the *target* side of this same gap.
    if let TypeKind::TypeParam { owner, index } = ty.kind(ctx.db)
        && matches!(owner.origin(ctx.db), DeclOrigin::Error)
        && let Some(&bound_id) = super::call::resolve_type_param_bounds(ctx, *owner, *index).first()
    {
        return Type::new(
            ctx.db,
            TypeKind::Applied {
                base: bound_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
    }
    ty
}

/// The `InexactVarargsArgument` warning: a variable-arity method applied by
/// fixed arity (JLS 15.12.2.2, 15.12.2.3), whose last argument is `null` or
/// an array other than the varargs parameter's own array type that is also a
/// subtype of the parameter's element type, so the reader can't tell whether
/// it is the array or one element of it (JLS 15.12.4.2). javac reports it
/// with no lint category.
///
/// Only an element type of `Object`, `Cloneable` or `Serializable` takes an
/// array as one element, and `null` is one of any class element type,
/// `Class<?>` included; a parameter whose element type is a type variable is
/// left alone, because its instantiation isn't known here.
fn check_inexact_varargs<'db>(
    ctx: &mut InferenceContext<'db>,
    sig: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) {
    let db = ctx.db;
    let params = &sig.params;
    if !sig.varargs || params.len() != args.len() {
        return;
    }
    let (Some(&last_param), Some(&last_arg), Some(&last_expr)) =
        (params.last(), arg_types.last(), args.last())
    else {
        return;
    };
    let TypeKind::Array(elem) = last_param.kind(db) else {
        return;
    };
    // The class the element type names, and whether it has no type
    // arguments; `null` is an element of a parameterized element type too,
    // as javac's `Check.checkMethod` reads `isSubtypeUnchecked`.
    let elem_base = match elem.kind(db) {
        TypeKind::Applied { base, args, .. } => Some((*base, args.is_empty())),
        _ => None,
    };
    let inexact = match last_arg.kind(db) {
        TypeKind::Never => last_arg.nullability(db) != Nullability::NotNull && elem_base.is_some(),
        TypeKind::Array(arg_elem) => {
            let Some((elem_base, true)) = elem_base else {
                return;
            };
            let takes_an_array = crate::castability::is_array_supertype(db, elem_base);
            // The arrays' erasures must differ; an element that is a type
            // variable erases to its bound, which may be the parameter's
            // own element type, so only a class element is compared.
            let other_class = match arg_elem.kind(db) {
                TypeKind::Applied { base, .. } => *base != elem_base,
                TypeKind::Array(_) => true,
                _ => false,
            };
            takes_an_array && other_class
        }
        _ => false,
    };
    if !inexact {
        return;
    }
    let kind = vlie_common::DiagnosticKind::InexactVarargsArgument;
    if !ctx.check_enabled(kind) {
        return;
    }
    vlie_common::counters::record_check(kind);
    let Some((elem_base, _)) = elem_base else {
        return;
    };
    let elem_name = elem_base
        .fqn(db)
        .class_path
        .last()
        .map(|n| smol_str::SmolStr::new(n.as_str()))
        .unwrap_or_default();
    let range = ctx.expr_diagnostic_range(last_expr);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            kind,
            range,
            [
                elem_name.clone(),
                smol_str::SmolStr::from(format!("{elem_name}[]")),
            ],
        ));
}

/// The candidate `sig` of a call's selection as the call invokes it: the
/// candidate itself, or for a diamond creation of the class type `created`,
/// whose selection reads its constructors as generic methods over the
/// class's type parameters (JLS 15.9.3), the constructor it names as a
/// member of the class type the diamond's inference made. `None` for a
/// diamond's default constructor, which no member declares.
fn as_created<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    created: Option<Type<'db>>,
) -> Option<Candidate<'db>> {
    match created {
        Some(class_type) => Candidate::of(
            ctx,
            &sig.name,
            Site::Receiver(Receiver::written(class_type)),
        ),
        None => Some(sig.clone()),
    }
}

/// The invocation record of a diamond creation whose selection chose
/// `sig`, recorded as a member of the class type `created` its inference
/// made: the generic method a diamond invokes declares the class's type
/// parameters as its own (JLS 15.9.3), so whether it applies only by an
/// unchecked conversion (JLS 15.12.2.6) is judged with them open, and an
/// unchecked invocation keeps that reading of the constructor, which the
/// creation's typing then erases. A raw `Set` passed to
/// `ArrayList(Collection<? extends E>)` with `E` inferred as `Object` meets
/// the reifiable `Collection<? extends Object>`, though javac meets
/// `Collection<? extends E>` and warns.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn record_diamond_invocation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    sig: &Candidate<'db>,
    created: Type<'db>,
    phase: Phase,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    witnesses: &[Type<'db>],
) {
    let open_type = super::call::with_own_type_params(ctx, created);
    let Some(open) = Candidate::of(ctx, &sig.name, Site::Receiver(Receiver::written(open_type)))
    else {
        return;
    };
    let unchecked = |ctx: &InferenceContext<'db>| {
        ctx.in_progress
            .invocations
            .get(&expr_id)
            .is_some_and(|i| i.is_unchecked())
    };
    let as_inferred_unchecked = unchecked(ctx);
    let as_inferred = ctx.in_progress.invocations.remove(&expr_id);
    record_invocation(ctx, expr_id, &open, phase, args, arg_types, witnesses);
    if !as_inferred_unchecked && !unchecked(ctx) {
        match as_inferred {
            Some(record) => {
                ctx.in_progress.invocations.insert(expr_id, record);
            }
            None => {
                ctx.in_progress.invocations.remove(&expr_id);
            }
        }
    }
}

/// Records what selection decided about the member a Java invocation
/// invokes, for the `unchecked` lints of the post-pass: the varargs array's
/// element type when the member applied only by variable arity (JLS
/// 15.12.2.4), and whether an argument, or a type argument against its
/// bound, applied only by an unchecked conversion (JLS 5.1.9, 15.12.2.6).
/// `witnesses` are the call's explicit type arguments, empty for none.
fn record_invocation<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    sig: &Candidate<'db>,
    phase: Phase,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    witnesses: &[Type<'db>],
) {
    let db = ctx.db;
    let ResolvedName::Member {
        owner,
        member_index,
    } = sig.name
    else {
        return;
    };
    let vararg_element = match (phase, sig.params.last().map(|p| p.kind(db))) {
        (Phase::Variable, Some(TypeKind::Array(elem))) => Some(*elem),
        _ => None,
    };
    let mut unchecked_args: Vec<(ExprId<'db>, Type<'db>)> =
        invocation_pairs(db, &sig.params, sig.varargs, arg_types, phase)
            .map(|pairs| {
                pairs
                    .iter()
                    .zip(args)
                    .filter(|&(&(param, arg), &expr)| {
                        // A diamond creation takes its arguments from this
                        // parameter (JLS 15.9.3), so its own type here says
                        // nothing yet.
                        !matches!(
                            ctx.bwsm.body.exprs[expr],
                            vlie_hir::Expr::New { diamond: true, .. }
                        ) && unchecked_conversion(ctx, arg, param)
                    })
                    .map(|(&(param, _), &expr)| (expr, param))
                    .collect()
            })
            .unwrap_or_default();
    let generics = candidate_generics(ctx, sig);
    let unchecked_bound = generics.as_ref().is_some_and(|(owner, bounds)| {
        invocation_pairs(db, &sig.params, sig.varargs, arg_types, phase)
            .is_some_and(|pairs| super::call::bound_met_only_unchecked(ctx, *owner, pairs, bounds))
    }) || witness_meets_bound_only_unchecked(ctx, sig, witnesses);
    let method_type_params = generics.map(|(owner, _)| owner);
    // A lambda result or poly argument the invocation's check phase found
    // unchecked makes it unchecked as an argument does (JLS 15.12.2.6).
    if let Some(results) = ctx.unchecked_checked_args.get(&expr_id) {
        for &(expr, target) in results {
            if !unchecked_args.iter().any(|(e, _)| *e == expr) {
                unchecked_args.push((expr, target));
            }
        }
    }
    ctx.in_progress.invocations.insert(
        expr_id,
        crate::context::Invocation {
            polymorphic_signature: sig.polymorphic_signature,
            member: (owner, member_index),
            vararg_element,
            method_type_params,
            unchecked_args,
            unchecked_bound,
        },
    );
}

/// Whether an explicit type argument of the generic method `sig` meets its
/// type parameter's declared bound only by an unchecked conversion, which
/// makes the invocation unchecked as an inferred one does (JLS 15.12.2.6):
/// `op.<CtBinaryOperator>setKind(k)` for `<C extends CtBinaryOperator<T>>`
/// meets the bound only through the raw `CtBinaryOperator`. javac checks
/// the witnesses against their bounds with `Types.isSubtypeUnchecked` and the
/// invocation's `Warner` (`Resolve.rawInstantiate`). Each bound reads the
/// receiver's type arguments and the witnesses in place of the variables it
/// names.
fn witness_meets_bound_only_unchecked<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    witnesses: &[Type<'db>],
) -> bool {
    if witnesses.is_empty() {
        return false;
    }
    let Some(own) = &sig.type_params else {
        return false;
    };
    if own.names.len() != witnesses.len() {
        return false;
    }
    let owner = own.owner;
    witnesses.iter().zip(&own.bounds).any(|(&witness, bounds)| {
        bounds.iter().any(|&bound| {
            let bound = super::call::substitute_type_params(ctx, owner, bound, witnesses);
            !bound.has_error(ctx.db)
                && !witness.has_error(ctx.db)
                && unchecked_conversion(ctx, witness, bound)
        })
    })
}

/// Whether the conversion triggers an unchecked warning and invocation
/// erasure. JLS 5.1.9 exempts all-wildcard parameterizations from warnings.
pub(super) fn unchecked_conversion<'db>(
    ctx: &InferenceContext<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    !to.is_reifiable(ctx.db) && permits_unchecked_conversion(ctx, from, to)
}

/// JLS 5.1.9 permits a raw type to convert to any parameterization of
/// that declaration, including a reifiable one such as Comparable<?>.
pub(super) fn permits_unchecked_conversion<'db>(
    ctx: &InferenceContext<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let db = ctx.db;
    match (from.kind(db), to.kind(db)) {
        (TypeKind::Array(from), TypeKind::Array(to)) => {
            permits_unchecked_conversion(ctx, *from, *to)
        }
        (TypeKind::Applied { .. }, TypeKind::Applied { base, .. }) if parameterized(db, to) => {
            reaches_through_raw_type(ctx, from, *base)
        }
        (TypeKind::TypeParam { .. }, TypeKind::Applied { .. }) => {
            !SubtypeChecker::new(db, ctx.view)
                .strict()
                .is_subtype(from, to)
                && variable_bound_permits_unchecked_conversion(ctx, from, to)
        }
        (TypeKind::Captured { upper, .. }, TypeKind::Applied { .. }) => {
            !SubtypeChecker::new(db, ctx.view)
                .strict()
                .is_subtype(from, to)
                && permits_unchecked_conversion(ctx, *upper, to)
        }
        _ => false,
    }
}

/// Whether a class or interface bound of the type variable `var`, or of a
/// type variable its bounds name in turn, converts to `to` unchecked: a
/// `D` for `<C extends Comparable, D extends C>` reaches `Comparable<?>`
/// through `C`'s raw bound (JLS 4.4, 5.1.9). Each variable is read once, so
/// a cyclic declaration ends the walk.
fn variable_bound_permits_unchecked_conversion<'db>(
    ctx: &InferenceContext<'db>,
    var: Type<'db>,
    to: Type<'db>,
) -> bool {
    let db = ctx.db;
    let mut seen = rustc_hash::FxHashSet::default();
    let mut work = vec![var];
    while let Some(bound) = work.pop() {
        match bound.kind(db) {
            TypeKind::TypeParam { owner, index } => {
                if seen.insert((*owner, *index))
                    && let Some(bounds) = crate::declared_bounds::declared_bounds_as_written(
                        db, ctx.view, *owner, *index,
                    )
                {
                    work.extend(bounds);
                }
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Applied { .. } if permits_unchecked_conversion(ctx, bound, to) => {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// A member of a parameterized enclosing class is itself parameterized (JLS 4.5).
fn parameterized<'db>(db: &'db dyn vlie_salsa::Db, mut ty: Type<'db>) -> bool {
    while let TypeKind::Applied { args, outer, .. } = ty.kind(db) {
        if !args.is_empty() {
            return true;
        }
        let Some(enclosing) = outer else { break };
        ty = *enclosing;
    }
    false
}

/// Whether a member of the class `owner`, reached from a value of type
/// `site`, has the erasure of its declared type (JLS 4.8): `owner` is
/// generic, its own type parameters or an enclosing instance class's
/// counted, and `site` is raw or reaches `owner` through a supertype some
/// class on the way names raw, as `class RawList extends ArrayList` names
/// `ArrayList`.
pub(super) fn member_of_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    site: Type<'db>,
) -> bool {
    crate::supertypes::is_generic_class(ctx.db, ctx.view, owner)
        && reaches_through_raw_type(ctx, site, owner)
}

/// Whether the class type `ty` reaches the class `target` only through a raw
/// type: `ty` itself is raw, or one of the supertypes on its way to
/// `target` is named raw in an `extends` or `implements` clause (JLS 4.8).
fn reaches_through_raw_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    target: TypeId<'db>,
) -> bool {
    let db = ctx.db;
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return false;
    };
    if crate::supertypes::is_raw_class_type(db, ctx.view, ty) {
        let erased = |id: TypeId<'db>| {
            crate::supertypes::erased_class_type(db, ctx.view, id, Nullability::NotNull)
        };
        return *base == target
            || SubtypeChecker::new(db, ctx.view).is_subtype(erased(*base), erased(target));
    }
    *base != target
        && crate::supertypes::supertype_view(db, ctx.view, *base, args, target)
            == Some(crate::supertypes::SupertypeView::Raw)
}

/// Whether the diagnosis of a Java call reported that no method applies to
/// it (JLS 15.12.2), which the call's typing reads.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Applicability {
    /// A method applies, or the call is diagnosed only after it is typed:
    /// its inference reports its own failure. A warning, such as J11008,
    /// or an ambiguity, J11006, leaves a method that applies, whose
    /// inference javac checks.
    Applies,
    /// The diagnosis reported that no method applies, as javac reports one
    /// error for the call: typing it infers the method it recovers through
    /// and reports no inference failure of it.
    NoneApplies,
}

/// What the diagnosis of a Java call concluded of its selection, which the
/// call's typing reads.
pub(super) struct CallDiagnosis<'db> {
    /// The candidate the call invokes: `None` when none applies, or when
    /// several do and none is most specific.
    pub(super) selected: Option<Candidate<'db>>,
    /// Whether the diagnosis reported that no method applies.
    pub(super) applicability: Applicability,
    /// The method the call selects by fixed arity, with the argument types
    /// the diagnosis read, whose last argument J11008 checks once the
    /// invocation is typed ([`CallDiagnosis::check_typed`]).
    fixed_arity_varargs: Option<(Candidate<'db>, Vec<Type<'db>>)>,
}

impl<'db> CallDiagnosis<'db> {
    /// A call the diagnosis reports nothing of, or reports only what
    /// leaves a method that applies.
    fn applies(selected: Option<Candidate<'db>>) -> Self {
        Self {
            selected,
            applicability: Applicability::Applies,
            fixed_arity_varargs: None,
        }
    }

    /// A call the diagnosis reported no method applies to.
    fn none_applies() -> Self {
        Self {
            selected: None,
            applicability: Applicability::NoneApplies,
            fixed_arity_varargs: None,
        }
    }

    /// The checks javac makes of the method once the invocation `args` is
    /// typed `typed` (`Check.checkMethod`), J11008 for an inexact argument
    /// of a variable-arity method applied by fixed arity. An invocation of a
    /// generic method whose inference failed has an erroneous type and javac
    /// checks nothing of it,
    /// so `static <T> T m(T t, Object... xs)` reports only the inference
    /// failure of `Integer i = m("s", null)`. `typed` is `None` for an
    /// invocation that has no inference of its own to fail.
    pub(super) fn check_typed(
        &self,
        ctx: &mut InferenceContext<'db>,
        args: &[ExprId<'db>],
        typed: Option<&InferTy<'db>>,
    ) {
        let failed = typed.is_some_and(
            |t| matches!(t, InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Error)),
        );
        if let Some((sig, judged)) = &self.fixed_arity_varargs
            && !(failed && sig.is_generic())
        {
            check_inexact_varargs(ctx, sig, args, judged);
        }
    }
}

/// Diagnose a resolved call that overload selection could not satisfy, emitting
/// exactly one of:
/// - **J11001** `InvalidArgumentCount` — no candidate has a compatible arity.
/// - **J11003** `ArgumentTypeMismatch` — a single non-vararg candidate matches
///   on arity but one argument's type is not convertible.
/// - **J11002** `NoApplicableOverload` — several candidates match on arity but
///   none is applicable.
///
/// Silent when a candidate is applicable, except for J11006 when it applies
/// ambiguously and J11014 for its varargs element's access. Java-only. The
/// [`CallDiagnosis`] it returns says whether it reported that no method
/// applies, and the caller checks the selected method again once the call is
/// typed ([`CallDiagnosis::check_typed`]).
///
/// `selection` is the call's overload selection among `candidates`, from
/// [`CallSelection::of_call`], which the call's typing read too.
///
/// `created` is the class type of a diamond creation of a generic class,
/// `new Box<>(…)`, as its inference made it: its constructors are generic
/// methods over the class's type parameters (JLS 15.9.3), and `selection`
/// is the diamond's one selection among them, which its inference read
/// ([`super::call::DiamondSelection`]); see [`diagnose_diamond_selection`].
/// The constructor it selects is recorded as a member of that class type.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
pub(super) fn diagnose_call_application<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    candidates: &[ResolvedName<'db>],
    selection: &CallSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
    created: Option<Type<'db>>,
) -> CallDiagnosis<'db> {
    if !super::flow::is_java(ctx) {
        return CallDiagnosis::applies(None);
    }
    let diamond = created.is_some();
    // A `void` method invocation has no value to pass (JLS 15.12.2.2): javac
    // reports the argument, and no method is then looked for.
    let mut void_argument = false;
    for (arg, ty) in args.iter().zip(arg_tys) {
        void_argument |= super::flow::reports_void_value(ctx, *arg, ty);
    }
    if void_argument {
        return CallDiagnosis::none_applies();
    }
    let standalone_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    if !diamond
        && report_inaccessible_beside_inapplicable(
            ctx,
            expr_id,
            method_name,
            selection.candidates(),
            args,
            arg_tys,
        )
    {
        return CallDiagnosis::none_applies();
    }
    // The accessible members are the candidates when one of them applies
    // (JLS 15.12.2.1), as selection chose among them.
    let lists = selection.pool();
    if lists.is_empty() {
        return CallDiagnosis::applies(None);
    }
    if candidates.len() == 1 {
        for &arg in args {
            if matches!(ctx.bwsm.body.exprs[arg], vlie_hir::Expr::Lambda { .. }) {
                ctx.lone_candidate_lambdas.insert(arg);
            }
        }
    }
    let arg_len = arg_tys.len();
    if !diamond
        && report_no_potentially_applicable(
            ctx,
            expr_id,
            method_name,
            lists,
            args,
            &standalone_types,
        )
    {
        return CallDiagnosis::none_applies();
    }

    // Any applicable candidate → the call resolves, but it may resolve
    // *ambiguously*: two or more candidates applicable in the first phase that
    // has any (§15.12.2), none of them uniquely most specific (§15.12.2.5), is
    // J11006. A nested generic invocation is checked against each candidate
    // with its inference open (§18.5.1), so it decides with the rest.
    let arg_types = &selection.pertinent;
    let (phase, applicable) = selection.applicable();
    // What the diagnosis reads of each argument: a nested generic invocation
    // by its standalone type, not by the `Error` its open inference gives it
    // for selection, and a lambda or method reference by `Error`.
    let functional = |arg| functional_result(ctx, arg).is_some();
    let judged: Vec<Type<'db>> = standalone_types
        .iter()
        .zip(arg_types)
        .enumerate()
        .map(|(i, (standalone, pertinent))| match args.get(i) {
            Some(&arg) if !functional(arg) => *standalone,
            _ => *pertinent,
        })
        .collect();
    if !applicable.is_empty() {
        // §15.12.2.5's most-specific comparison is only meaningful once every
        // type it compares is known. `Error` is vacuously applicable in *both*
        // directions — an `Error` argument can't be ruled out against any
        // candidate, and an `Error` parameter can't rule out any argument — so
        // either one makes unrelated candidates read as "N all match equally":
        //
        // - an `assertThat(expr)` call whose `expr` itself failed to resolve,
        //   reported ambiguous against every sibling overload
        //   (`assertThat(Boolean)`, `assertThat(Integer)`, …);
        // - lombok's `isRecord(node)`, where the sibling `isRecord(TypeDeclaration)`
        //   names an `org.eclipse.jdt` type that is off the classpath, so it ties with
        //   the one candidate that really matches.
        //
        // Skip rather than pile a second, unreliable diagnostic onto inputs
        // that already have (or will have) their own root-cause diagnostic.
        // A lambda or method reference argument has no type of its own here
        // but is no unknown input either: its form decided which candidates
        // apply, and 15.12.2.5 compares them for it by subtyping, so it
        // never silences the ambiguity (REQ-5841). A genuinely erroneous
        // argument or parameter still does (REQ-4657).
        let unknown_input = judged
            .iter()
            .enumerate()
            .filter(|&(i, _)| args.get(i).is_none_or(|&arg| !functional(arg)))
            .map(|(_, t)| t)
            .chain(applicable.iter().flat_map(|sig| sig.params.iter()))
            .any(|t| matches!(t.kind(ctx.db), TypeKind::Error));
        if !unknown_input
            && applicable.len() >= 2
            && !has_unique_most_specific(ctx, phase, &applicable, args)
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::AmbiguousMethodInvocation,
                    ctx.invocation_range(expr_id),
                    [smol_str::SmolStr::new(method_name)],
                ));
        }
        // javac checks the method it selects (`Check.checkMethod`) once the
        // invocation is typed: the one candidate, or the most specific of
        // several, as mockito's `varargs(null)` selects `varargs(String...)`
        // over `varargs(Object...)`.
        let fixed_arity_varargs = if !unknown_input && phase != Phase::Variable {
            let selected = match applicable.as_slice() {
                [sig] => Some(*sig),
                _ if has_unique_most_specific(ctx, phase, &applicable, args) => selection.best(),
                _ => None,
            };
            selected
                .filter(|sig| !sig.polymorphic_signature)
                .and_then(|sig| as_created(ctx, sig, created))
                .map(|sig| (sig, judged.clone()))
        } else {
            None
        };
        // A lambda or method reference argument is no input selection reads
        // (JLS 15.12.2.2), so its placeholder type leaves what selection
        // decided known when one candidate alone applies.
        let not_pertinent = |i: usize| {
            args.get(i).is_some_and(|&a| {
                matches!(
                    ctx.bwsm.body.exprs[a],
                    vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
                )
            })
        };
        let unknown_selection = judged
            .iter()
            .enumerate()
            .filter(|&(i, _)| !not_pertinent(i))
            .map(|(_, t)| t)
            .chain(applicable.iter().flat_map(|sig| sig.params.iter()))
            .any(|t| matches!(t.kind(ctx.db), TypeKind::Error));
        let selected = if unknown_input {
            !unknown_selection && applicable.len() == 1
        } else {
            applicable.len() < 2 || has_unique_most_specific(ctx, phase, &applicable, args)
        };
        let chosen = selection
            .best()
            .and_then(|sig| as_created(ctx, sig, created));
        if selected && let Some(sig) = &chosen {
            if sig.is_generic()
                && report_constructor_bound_failure(ctx, expr_id, sig, args, &judged)
            {
                return CallDiagnosis::none_applies();
            }
            record_invocation(
                ctx,
                expr_id,
                sig,
                phase,
                args,
                &judged,
                &selection.type_args,
            );
            if let Some(class_type) = created {
                record_diamond_invocation(
                    ctx,
                    expr_id,
                    sig,
                    class_type,
                    phase,
                    args,
                    &judged,
                    &selection.type_args,
                );
            }
            if phase == Phase::Variable {
                check_varargs_element_accessible(ctx, expr_id, method_name, sig);
            }
        }
        return CallDiagnosis {
            fixed_arity_varargs,
            ..CallDiagnosis::applies(chosen.filter(|_| selected || applicable.len() == 1))
        };
    }
    let arg_types = judged;

    if diamond {
        diagnose_diamond_selection(ctx, expr_id, method_name, lists, args, &arg_types);
        return CallDiagnosis::none_applies();
    }

    // javac checks a generic candidate's explicit type arguments, their
    // number and then their bounds, before its arguments and their number
    // (`Infer.rawInstantiate`), so a candidate they don't fit fails by that
    // reason alone: it is never set aside for its arity, and the lone one,
    // or the lone one beside candidates of another arity, is reported by it,
    // J11007 for `wrong.number.type.args` and J11011 for
    // `explicit.param.do.not.conform.to.bounds`, both `cant.apply.symbol`.
    // Beside other candidates it is one of J11002's.
    //
    // javac's compact form sets aside only the candidates that fail the
    // plain count check, `arg.length.mismatch`: a generic one whose type
    // arguments the call leaves to inference fails its inference by the
    // count instead, `infer.arg.length.mismatch`, and stays, so beside
    // non-generic candidates of other arities it is reported alone, J11005.
    let explicit_type_args = call_has_explicit_type_args(ctx, expr_id);
    let infers_by_count =
        |sig: &Candidate<'db>| sig.is_generic() && !explicit_type_args && !sig.takes_arity(arg_len);
    let arity_matching: Vec<_> = lists
        .iter()
        .filter(|sig| sig.takes_arity(arg_len) || !sig.type_args_fit() || infers_by_count(sig))
        .collect();
    let single = match (lists.len(), arity_matching.as_slice()) {
        (1, _) => Some(&lists[0]),
        (_, [only]) => Some(*only),
        _ => None,
    };
    match single.map(|sig| (sig.type_arg_fit, sig.own_type_params())) {
        Some((TypeArgFit::OutsideBounds, _)) => {
            super::call::report_inference_failure(ctx, expr_id, true);
            return CallDiagnosis::none_applies();
        }
        Some((TypeArgFit::WrongCount, Some((_, declared)))) => {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::WrongNumberOfMethodTypeArguments,
                    ctx.expr_diagnostic_range(expr_id),
                    [
                        smol_str::SmolStr::new(method_name),
                        smol_str::SmolStr::new(declared.to_string()),
                        smol_str::SmolStr::new(written_type_args(ctx, expr_id).len().to_string()),
                    ],
                ));
            return CallDiagnosis::none_applies();
        }
        _ => {}
    }

    // No candidate has a compatible arity → count mismatch. javac reports
    // one inapplicable candidate by its reason and several as one
    // `cant.apply.symbols`, whatever each one's reason, so a count mismatch
    // across an overload set falls through to J11002 below. A lone generic
    // candidate whose type arguments the call leaves to inference fails its
    // inference by the count, J11005 as javac's `infer.arg.length.mismatch`;
    // any other, a method that declares no type parameters, one reached
    // through a raw type or one the call gives explicit type arguments,
    // fails the plain count check, J11001 as javac's `arg.length.mismatch`.
    // Constructors, `this(..)` and `super(..)` read the same way.
    if let Some(sig) = single
        && !sig.takes_arity(arg_len)
    {
        if infers_by_count(sig) {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::InferenceArgLengthMismatch,
                    ctx.expr_diagnostic_range(expr_id),
                ));
            return CallDiagnosis::none_applies();
        }
        let expected = sig.fixed_arity();
        let plural = if expected == 1 { "" } else { "s" };
        let expected_phrase = format!("{expected} argument{plural}");
        let was_were = if arg_len == 1 { "was" } else { "were" };
        let actual_phrase = format!("{arg_len} {was_were}");
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::InvalidArgumentCount,
                ctx.expr_diagnostic_range(expr_id),
                [
                    smol_str::SmolStr::new(method_name),
                    smol_str::SmolStr::new(&expected_phrase),
                    smol_str::SmolStr::new(&actual_phrase),
                ],
            ));
        return CallDiagnosis::none_applies();
    }

    // A single generic candidate is diagnosed here only by an argument whose
    // parameter mentions none of its type parameters, because only that
    // argument fails whatever is inferred
    // (`diagnose_generic_candidate_argument`). A parameter that mentions one
    // reads the type parameter's declared bound in the checks below, so an
    // argument that fails it is a bound problem `resolve_generic_method`'s
    // own solve reports (J10002, J10003), and reporting it here too would
    // give one fault two diagnostics.
    // javac sets aside the candidates that fail only by their number of
    // parameters when another one takes this many, and reports a lone
    // survivor by its own reason, as it reports a lone candidate:
    // `Integer.parseInt(1)` has one one-parameter overload, so the argument
    // is the mismatch (J11003), not the overload set (J11002); `single`
    // above is that survivor.
    // A generic method reached through a raw type is erased whole (JLS 4.8):
    // it infers nothing, so its arguments meet the erased parameters here.
    if let Some(single) = single
        && single.is_generic()
    {
        let db = ctx.db;
        let own = candidate_generics(ctx, single).map(|(owner, _)| owner);
        let reported =
            diagnose_inferred_candidate_argument(
                ctx,
                expr_id,
                method_name,
                single,
                args,
                &arg_types,
                |p| own.is_none_or(|owner| !p.mentions_type_param_of(db, owner)),
            ) || report_constructor_bound_failure(ctx, expr_id, single, args, &arg_types);
        // An argument that fails only what is inferred is the inference's
        // failure, which the call's typing reports.
        return if reported {
            CallDiagnosis::none_applies()
        } else {
            CallDiagnosis::applies(None)
        };
    }

    // Arity matches for some candidate but none is applicable → type mismatch.
    // A single non-vararg candidate lets us point at the exact offending
    // argument (J11003); otherwise report the overload set as a whole (J11002).
    if let Some(single) = single
        && !single.varargs
    {
        let params = &single.params;
        if params.len() != arg_len {
            return CallDiagnosis::applies(None);
        }
        let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
        let uncaptured = arguments_stay_uncaptured(ctx, &single.name);
        for (i, (arg, param)) in arg_types.iter().zip(params.iter()).enumerate() {
            let checked = if uncaptured {
                super::resolve::upward_projection(ctx.db, *arg)
            } else {
                captured_argument(ctx, *arg, *param, i)
            };
            if !checker.is_assignable(checked, *param) {
                report_rejected_argument(ctx, expr_id, method_name, args, &arg_types, i, *param);
                return CallDiagnosis::none_applies();
            }
        }
        return CallDiagnosis::applies(None);
    }

    // A single varargs candidate whose fixed parameters all match but whose
    // `T...` tail contains an element that is not convertible to the element
    // type → pinpoint that element (J11004) instead of folding into the
    // whole-overload NoApplicableOverload report. Guarded so it is sound: fixed
    // params must all be applicable (else the fault is a fixed argument, not an
    // element), and a lone trailing argument that is assignable to the array
    // parameter directly is a non-varargs (array) invocation, not an element.
    if lists.len() == 1 && lists[0].varargs {
        let params = &lists[0].params;
        let fixed = params.len().saturating_sub(1);
        if arg_len >= fixed
            && let Some(&array_param) = params.last()
            && let TypeKind::Array(elem) = array_param.kind(ctx.db)
        {
            // A signature-polymorphic call never packs an array. A bare
            // callback still needs a functional target, which Object cannot
            // supply (javac's varargs.argument.mismatch, JLS 15.12.3).
            let mismatch = if lists[0].polymorphic_signature {
                args.iter()
                    .zip(&arg_types)
                    .enumerate()
                    .find_map(|(i, (&arg, &ty))| {
                        functional_result(ctx, arg)
                            .map(|leaf| (i, shown_arguments(ctx, &[leaf], &[ty])))
                    })
            } else {
                let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
                let fixed_ok = (0..fixed).all(|i| checker.is_assignable(arg_types[i], params[i]));
                let direct_array =
                    arg_len == fixed + 1 && checker.is_assignable(arg_types[fixed], array_param);
                if fixed_ok && !direct_array {
                    arg_types
                        .iter()
                        .enumerate()
                        .skip(fixed)
                        .find(|&(_, &arg)| !checker.is_assignable(arg, *elem))
                        .map(|(i, &arg)| (i, ctx.type_printer().display_type(arg)))
                } else {
                    None
                }
            };
            if let Some((i, got)) = mismatch {
                report_varargs_mismatch(ctx, expr_id, method_name, i, *elem, got);
                return CallDiagnosis::none_applies();
            }
        }
    }

    let printer = ctx.type_printer();
    let arg_list = arg_types
        .iter()
        .map(|t| printer.display_type(*t))
        .collect::<Vec<_>>()
        .join(", ");
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::NoApplicableOverload,
            ctx.expr_diagnostic_range(expr_id),
            [
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(&arg_list),
            ],
        ));
    CallDiagnosis::none_applies()
}

/// J11003 for the argument at `index`, which the lone candidate of the call
/// `expr_id` rejects against its parameter `param`, reported where javac's
/// form of method diagnostics puts it (ADR-0586): the compact form at the
/// argument, because `Resolve.MethodResolutionDiagHelper` rewrites the
/// `cant.apply.symbol` of an `ARG_MISMATCH` to `prob.found.req` at the
/// argument's position, and the verbose form at the invocation, where
/// `cant.apply.symbol` stays.
fn report_rejected_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    index: usize,
    param: Type<'db>,
) {
    let printer = ctx.type_printer();
    let want = printer.display_type(param);
    let got = arg_types
        .get(index)
        .map(|t| printer.display_type(*t))
        .unwrap_or_default();
    let compact = compact_method_diags(ctx);
    let range = match args.get(index) {
        Some(arg) if compact => ctx.expr_diagnostic_range(*arg),
        _ => match &ctx.bwsm.body.exprs[expr_id] {
            vlie_hir::Expr::New { .. } | vlie_hir::Expr::NewAnonymous { .. } => {
                ctx.creation_head_range(expr_id)
            }
            _ => ctx.invocation_range(expr_id),
        },
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::ArgumentTypeMismatch,
            range,
            [
                smol_str::SmolStr::new((index + 1).to_string()),
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(&want),
                smol_str::SmolStr::new(&got),
            ],
        ));
    if compact {
        report_anonymous_constructor_echo(ctx, expr_id, method_name, args, arg_types);
    }
}

/// Whether the compilation of the body gives method diagnostics in javac's
/// compact form (`vlie_salsa::JavacOptions::compact_method_diags`).
fn compact_method_diags(ctx: &InferenceContext<'_>) -> bool {
    vlie_salsa::javac_options_of(ctx.db, ctx.func.file(ctx.db)).compact_method_diags()
}

/// J11015 at the creation `expr_id` of an anonymous class whose superclass
/// constructor rejected an argument, called only when javac gives method
/// diagnostics in their compact form (ADR-0586).
///
/// javac then gives the anonymous class no constructor
/// (`TypeEnter.getDefaultConstructorHelper` skips one whose superclass
/// constructor is erroneous), so `Attr.visitAnonymousClassDefinition`'s
/// resolution of the anonymous class's own constructor fails as
/// `cant.resolve.args` at the creation. `Log.shouldReport` keeps one error
/// per position: the verbose form's `cant.apply.symbol` already holds the
/// creation's position and drops the second error, while the compact form
/// has moved the first error to the argument and lets it through. A diamond
/// creation whose constructor fails leaves the class type erroneous
/// (`Attr.visitNewClass`), and `Resolve` logs no error for a lookup on an
/// erroneous type (`resolveDiagnosticNeeded`), so javac reports it once in
/// either form.
fn report_anonymous_constructor_echo<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    class_name: &str,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) {
    let db = ctx.db;
    let vlie_hir::Expr::NewAnonymous {
        anonymous_type_id, ..
    } = &ctx.bwsm.body.exprs[expr_id]
    else {
        return;
    };
    if crate::supertypes::is_diamond_anonymous(db, *anonymous_type_id) {
        return;
    }
    let shown = shown_arguments(ctx, args, arg_types);
    let range = ctx.creation_head_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::AnonymousClassConstructorNotFound,
            range,
            [
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(class_name),
            ],
        ));
}

/// J11014 for the member `sig` a call selected by variable arity when the
/// class of its varargs element type, erased, isn't accessible where the
/// call is, so the call can't create the array it passes (JLS 15.12.4.2).
/// javac checks it once the member is chosen, so it never sways the choice
/// (`Resolve.varargsAccessible`, reporting `inaccessible.varargs.type`).
fn check_varargs_element_accessible<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    sig: &Candidate<'db>,
) {
    let db = ctx.db;
    let Some(TypeKind::Array(elem)) = sig.params.last().map(|p| p.kind(db)) else {
        return;
    };
    let mut elem = *elem;
    while let TypeKind::Array(inner) = elem.kind(db) {
        elem = *inner;
    }
    let TypeKind::Applied { base, .. } = elem.kind(db) else {
        return;
    };
    let base = *base;
    if super::resolve::inaccessible_type_visibility(ctx, base).is_none() {
        return;
    }
    let shown = base.fqn(db).class_path.join(".");
    let range = ctx.invocation_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::InaccessibleVarargsType,
            range,
            [
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(method_name),
            ],
        ));
}

/// The constructor selection of a diamond creation, `new Box<>(…)`, that
/// found no applicable constructor.
///
/// A diamond's constructors are generic methods over the class's type
/// parameters (JLS 15.9.3), so javac reports their failure as the diamond's,
/// J10001: `cant.apply.diamond` for several constructors, with no arity
/// filter, and `cant.apply.diamond.1` for the only one. The exception is the
/// only constructor rejecting an argument whose parameter mentions no type
/// parameter at all, which javac's compact form reports as that argument,
/// as it does a generic method's (J11003, J11004).
fn diagnose_diamond_selection<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) {
    let db = ctx.db;
    // The constructor as declared: the class's type arguments the creation
    // was typed with are inferred, so a parameter they reach decides nothing.
    let declared = match lists {
        [
            Candidate {
                name: name @ ResolvedName::Member { .. },
                ..
            },
        ] => Candidate::of(ctx, name, Site::Declared),
        _ => None,
    };
    let reported = declared.is_some_and(|sig| {
        sig.takes_arity(arg_types.len())
            && diagnose_inferred_candidate_argument(
                ctx,
                expr_id,
                method_name,
                &sig,
                args,
                arg_types,
                |p| !p.has_type_param(db),
            )
    });
    if !reported {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::new(
                vlie_common::DiagnosticKind::DiamondInferenceFailure,
                ctx.expr_diagnostic_range(expr_id),
            ));
    }
}

/// Report the first argument of a call to the lone candidate `single`,
/// whose type parameters are inferred, that no inference can make
/// applicable: one whose parameter `concrete` says mentions none of them
/// and that the argument's type can't be assigned to. Returns whether it
/// reported one.
///
/// Such a parameter gives the constraint ‹eᵢ → Fᵢ› with no inference
/// variable in it, which reduces to plain compatibility (JLS 18.2.1), so a
/// false one makes the candidate inapplicable whatever is inferred (JLS
/// 18.5.1). javac reports it as `infer.no.conforming.assignment.exists`, or
/// as `infer.varargs.argument.mismatch` for a variable-arity element; Vlie
/// reports it as it reports the same argument of a non-generic candidate,
/// J11003 at the argument or J11004 at the invocation. A parameter that
/// mentions a type parameter is left to the candidate's inference.
fn diagnose_inferred_candidate_argument<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    single: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    concrete: impl Fn(Type<'db>) -> bool,
) -> bool {
    let db = ctx.db;
    let params = &single.params;
    let is_vararg = single.varargs;
    let mut checker = SubtypeChecker::new(db, ctx.view);
    let fixed = single.fixed_arity();
    if arg_types.len() < fixed || (!is_vararg && arg_types.len() != fixed) {
        return false;
    }
    for (i, (&arg, &param)) in arg_types.iter().zip(&params[..fixed]).enumerate() {
        if concrete(param) && !checker.is_assignable(arg, param) {
            report_rejected_argument(ctx, expr_id, method_name, args, arg_types, i, param);
            return true;
        }
    }
    if !is_vararg {
        return false;
    }
    let Some(&array) = params.last() else {
        return false;
    };
    let TypeKind::Array(elem) = array.kind(db) else {
        return false;
    };
    let elem = *elem;
    // A lone trailing argument assignable to the array itself invokes the
    // method by fixed arity, with no element to check.
    if (arg_types.len() == fixed + 1 && checker.is_assignable(arg_types[fixed], array))
        || !concrete(elem)
    {
        return false;
    }
    let Some((i, &arg)) = arg_types
        .iter()
        .enumerate()
        .skip(fixed)
        .find(|&(_, &arg)| !checker.is_assignable(arg, elem))
    else {
        return false;
    };
    let got = ctx.type_printer().display_type(arg);
    report_varargs_mismatch(ctx, expr_id, method_name, i, elem, got);
    true
}

fn report_varargs_mismatch<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    i: usize,
    elem: Type<'db>,
    got: String,
) {
    let want = ctx.type_printer().display_type(elem);
    let range = ctx.invocation_range(expr_id);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::VarargsArgumentMismatch,
            range,
            [
                SmolStr::new((i + 1).to_string()),
                SmolStr::new(method_name),
                SmolStr::new(want),
                SmolStr::new(got),
            ],
        ));
}

/// J10003 for a creation whose generic constructor `sig` takes an argument
/// whose type isn't within the declared bound of the type parameter its
/// parameter is, as `new N("one")` against `<T extends Number> N(T t)`.
/// Returns whether it reported one.
///
/// The argument gives ‹A → T›, which reduces to the bound `A <: T` (JLS
/// 18.2.2, 18.2.3), and the declared bound gives `T <: B` (JLS 18.1.3);
/// incorporation then requires `A <: B` (JLS 18.3.1), so no instantiation of
/// `T` exists when it fails. javac reports `cant.apply.symbol` with
/// `incompatible.bounds` at the creation (`Infer.instantiateMethod`). Only a
/// parameter that is the type parameter itself, a bound that names no type
/// parameter and an argument that is no poly expression are read, because
/// each other case needs the whole inference: generic constructors take no
/// part in `resolve_generic_method`.
fn report_constructor_bound_failure<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    sig: &Candidate<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> bool {
    if !matches!(
        ctx.bwsm.body.exprs[expr_id],
        vlie_hir::Expr::New { .. } | vlie_hir::Expr::NewAnonymous { .. }
    ) {
        return false;
    }
    let Some((owner, bounds)) = candidate_generics(ctx, sig) else {
        return false;
    };
    let db = ctx.db;
    let mut checker = SubtypeChecker::new(db, ctx.view);
    for ((&arg, &arg_type), &param) in args.iter().zip(arg_types).zip(&sig.params) {
        let TypeKind::TypeParam {
            owner: o, index, ..
        } = param.kind(db)
        else {
            continue;
        };
        let functional = matches!(
            ctx.bwsm.body.exprs[arg],
            vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
        );
        if *o != owner || functional || super::call::is_poly_argument(ctx, arg) {
            continue;
        }
        let lower = match arg_type.kind(db) {
            TypeKind::Primitive(p) => {
                crate::subtype_checker::primitives::boxed_type(*p, db, ctx.view)
            }
            TypeKind::Applied { .. } | TypeKind::Array(_) => arg_type,
            _ => continue,
        };
        let Some(declared) = bounds.get(usize::from(*index)) else {
            continue;
        };
        let violated = declared.iter().any(|&bound| {
            !bound.has_error(db) && !bound.has_type_param(db) && !checker.is_subtype(lower, bound)
        });
        if violated {
            super::call::report_inference_failure(ctx, expr_id, true);
            return true;
        }
    }
    false
}

/// Whether the invocation `expr_id` carries explicit (witness) type
/// arguments, `this.<String>m(...)` or `new <String>C(...)`.
pub(super) fn call_has_explicit_type_args<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> bool {
    !written_type_args(ctx, expr_id).is_empty()
}

/// The explicit type arguments written at the invocation `expr_id`: a
/// method call's, `this(..)` and `super(..)` included, `C.<String>m(..)`,
/// and a class instance creation's constructor type arguments,
/// `new <String>C(..)` and `new <String>C(..) { }` (JLS 15.9). Empty for
/// any other expression.
fn written_type_args<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> &'a [vlie_def::TypeRef] {
    match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir::Expr::Call { type_args, .. }
        | vlie_hir::Expr::New { type_args, .. }
        | vlie_hir::Expr::NewAnonymous { type_args, .. } => type_args,
        _ => &[],
    }
}

/// The types of the explicit type arguments written at the invocation
/// `expr_id` ([`written_type_args`]), as [`explicit_type_arg_types`] reads
/// them.
pub(super) fn explicit_type_args_at<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
) -> Vec<Type<'db>> {
    explicit_type_arg_types(
        ctx,
        written_type_args(ctx, expr_id),
        ctx.expr_position(expr_id),
    )
}

/// The types of a call's explicit type arguments, `C.<String>m(...)` or
/// `m<String>(...)`. They are written at the call, which stands at `at`, so
/// they resolve in the body's scope there.
pub(super) fn explicit_type_arg_types<'db>(
    ctx: &InferenceContext<'db>,
    type_args: &[vlie_def::TypeRef],
    at: Option<rowan::TextSize>,
) -> Vec<Type<'db>> {
    type_args
        .iter()
        .map(|tr| super::resolve::resolve_type_ref_in_body_scope(ctx, tr, at))
        .collect()
}

/// The candidate `sig` as the call's explicit type arguments `witnesses`
/// make it (JLS 15.12.2.1), when its own type parameters `own` are as many:
/// the arguments take the type parameters' place before applicability is
/// tested, so `C.<Class<?>>is(Void.class)` meets `is(T)` as `is(Class<?>)`
/// and `is(Class<T>)` as `is(Class<Class<?>>)`. Each language's rule for a
/// candidate the arguments don't fit is its own
/// (`java_call::with_explicit_type_args`,
/// `kotlin_call::with_explicit_type_args`).
pub(super) fn with_type_args_applied<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    own: &OwnTypeParams<'db>,
    witnesses: &[Type<'db>],
) -> Candidate<'db> {
    let mut applied = sig.clone();
    for p in &mut applied.params {
        *p = super::call::substitute_type_params(ctx, own.owner, *p, witnesses);
    }
    applied.result = applied
        .result
        .map(|t| super::call::substitute_type_params(ctx, own.owner, t, witnesses));
    applied
}

/// The candidate a call no candidate applies to is typed through, among
/// `candidates` as the call's explicit type arguments make them
/// ([`with_type_args_applied`]): the first that takes `arg_count`
/// arguments, an accessible one preferred and then one those type
/// arguments fit, so the call is typed through neither a method it can't
/// access nor one its type arguments put outside its bounds while another
/// stands, either of which would report what the call's diagnosis already
/// does. Its arity is the one fact about the call selection already knows,
/// so a candidate of another arity never solves the call's arguments
/// against parameters they don't meet (JLS 15.12.2.1).
pub(super) fn recovery_candidate<'a, 'db>(
    candidates: &'a [Candidate<'db>],
    arg_count: usize,
) -> Option<&'a Candidate<'db>> {
    candidates
        .iter()
        .filter(|c| c.takes_arity(arg_count))
        .min_by_key(|c| (!c.accessible, !c.type_args_fit()))
}

/// The owner of a member candidate's own type parameters and how many it
/// declares, from its source or class-file declaration alike.
pub(super) fn method_type_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<(TypeId<'db>, usize)> {
    let (owner, member_index) = match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (*owner, *member_index),
        _ => return None,
    };
    if !matches!(
        owner.origin(ctx.db),
        DeclOrigin::Source(_) | DeclOrigin::Bytecode
    ) {
        return None;
    }
    let member = ctx.type_decl(owner).member(ctx.db, member_index)?;
    let method_owner = vlie_def::method_type_param_owner(
        ctx.db,
        ctx.file,
        owner,
        member_index,
        member.name.as_str(),
    );
    let count = ctx.type_decl(method_owner).type_params(ctx.db).len();
    Some((method_owner, count))
}

/// K06008 uses the same applicable signatures that supplied the call's type.
/// An argument whose type a builder's body still decides fits every overload
/// until it does.
///
/// A candidate whose type parameter is bounded by another one, `S : T?`, is
/// left unjudged. kotlinc rejects it when what `S` is given has no value in
/// common with what `T` is, and the solver doesn't weigh whether an
/// intersection is empty.
pub(super) fn kotlin_overload_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &CallSelection<'db>,
    arg_tys: &[InferTy<'db>],
    receiver: Option<Type<'db>>,
) {
    let (phase, applicable) = selection.applicable();
    // Error types match every parameter for recovery. They give no evidence
    // that two candidates would both accept the actual receiver and arguments.
    if applicable.len() < 2
        || receiver.is_some_and(|ty| ty.has_error(ctx.db))
        || arg_tys.iter().any(|ty| {
            let ty = arg_type(ctx, ty);
            ty.has_error(ctx.db) || super::call::type_contains_any_postponed(ctx, ty)
        })
    {
        return;
    }
    let bounded_by_sibling = |candidate: &&Candidate<'db>| {
        candidate.type_params.as_ref().is_some_and(|own| {
            own.bounds.iter().flatten().any(|bound| {
                matches!(bound.kind(ctx.db),
                    TypeKind::TypeParam { owner, .. } if *owner == own.owner)
            })
        })
    };
    if applicable.iter().any(bounded_by_sibling) {
        return;
    }
    if !has_unique_most_specific(ctx, phase, &applicable, &[]) {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KOverloadResolutionAmbiguity,
                ctx.expr_diagnostic_range(expr_id),
                [smol_str::SmolStr::new(method_name)],
            ));
    }
}

/// The return type of the method `member_index` of the source or classpath
/// class `owner` for a call through a raw type (JLS 4.8): the erasure of the
/// declared return type, `void` staying `void`, so `T get()` of a raw
/// `Box<T extends CharSequence>` returns `CharSequence` and `E get(int)` of a
/// raw `List` returns `Object`. A generic method is erased whole and infers
/// nothing. `None` when the declaration can't be read or doesn't state its
/// return type.
pub(super) fn erased_member_return<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
) -> Option<Type<'db>> {
    let name = ResolvedName::Member {
        owner,
        member_index,
    };
    let declared = Candidate::of(ctx, &name, Site::Declared)?.result.read(ctx);
    (!matches!(declared.kind(ctx.db), TypeKind::Error)).then(|| erasure(ctx, declared))
}

/// Arity information for a Kotlin call candidate: its declared parameter count,
/// whether any parameter is `vararg`, which Kotlin allows in every position, and
/// whether any parameter has a default value. `None` as for [`kt_parameters`].
fn kt_candidate_arity_info<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<(usize, bool, bool)> {
    let params = kt_parameters(ctx, candidate)?;
    let is_vararg = params
        .iter()
        .any(|p| p.modifiers.contains(vlie_def::Modifiers::VARARG));
    let has_default = params.iter().any(|p| p.has_default());
    Some((params.len(), is_vararg, has_default))
}

/// The parameters a source file declares for a call candidate, a class member
/// or a top-level function; `None` for any other declaration.
fn kt_parameters<'a, 'db>(
    ctx: &'a InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<&'a [vlie_def::ParamItem]> {
    use vlie_def::{Item, MemberItem};

    let (owner, member_index) = match candidate {
        // A top-level function is identified directly by (file, item index).
        ResolvedName::TopLevelFn { file, item_index } => {
            let tree = ctx.declarations(ctx.db.lookup_file(*file)?);
            let Item::Function(f) = tree.items.get(*item_index as usize)? else {
                return None;
            };
            return Some(&f.params);
        }
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => (*owner, *member_index),
        _ => return None,
    };
    let DeclOrigin::Source(file) = owner.origin(ctx.db) else {
        return None;
    };
    let tree = ctx.declarations(ctx.db.lookup_file(file)?);
    let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(ctx.db))?;
    match class.members.get(member_index as usize)? {
        MemberItem::Method(m) => Some(&m.params),
        MemberItem::Constructor(c) => Some(&c.params),
        _ => None,
    }
}

/// The types the declaration of the function `name` writes for its value
/// parameters, an extension's receiver left out.
pub(super) fn declared_param_refs<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<Vec<vlie_def::TypeRef>> {
    if let Some(params) = kt_parameters(ctx, name) {
        return Some(params.iter().map(|p| p.type_ref.clone()).collect());
    }
    let ResolvedName::Member {
        owner,
        member_index,
    } = *name
    else {
        return None;
    };
    let decl = ctx.type_decl(owner);
    let params = decl.member_param_type_refs(ctx.db, member_index);
    let receiver = usize::from(decl.kotlin_receiver_type(member_index).is_some());
    Some(params.iter().skip(receiver).cloned().collect())
}

/// How many arguments a call must give the function `name` of a source file,
/// those its parameters with default values and its `vararg` leave out.
/// `None` for a declaration whose parameters no source file writes.
pub(super) fn required_parameters<'db>(
    ctx: &InferenceContext<'db>,
    name: &ResolvedName<'db>,
) -> Option<usize> {
    let params = kt_parameters(ctx, name)?;
    Some(
        params
            .iter()
            .filter(|p| !p.has_default() && !p.modifiers.contains(vlie_def::Modifiers::VARARG))
            .count(),
    )
}

/// K11002: a Kotlin call whose fixed-arity, positional shape does not match its
/// callee's parameter count. Deliberately conservative — the check is **skipped**
/// whenever any candidate has a `vararg` or a defaulted parameter (both make
/// `arg_count != param_count` legal), and when no candidate exposes a parameter list
/// (e.g. a top-level function). Named arguments and trailing lambdas do not affect
/// the count, so they stay silent. Type mismatches are not diagnosed here. Kotlin-only.
pub(super) fn diagnose_kt_arity<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    candidates: &[ResolvedName<'db>],
    arg_len: usize,
) -> bool {
    if super::flow::is_java(ctx) {
        return false;
    }
    let infos: Vec<(usize, bool, bool)> = candidates
        .iter()
        .filter_map(|c| kt_candidate_arity_info(ctx, c))
        .collect();
    // No parameter list resolved (e.g. a top-level function) → do not guess.
    if infos.is_empty() {
        return false;
    }
    // A default or vararg parameter makes a differing argument count legal — skip the
    // whole call rather than risk a false positive.
    if infos
        .iter()
        .any(|(_, is_vararg, has_default)| *is_vararg || *has_default)
    {
        return false;
    }
    // Every candidate is fixed-arity; flag only when none matches the argument count.
    if infos.iter().any(|(params, _, _)| *params == arg_len) {
        return false;
    }
    let expected = infos[0].0;
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KInvalidArgumentCount,
            ctx.expr_diagnostic_range(expr_id),
            [
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(expected.to_string()),
                smol_str::SmolStr::new(arg_len.to_string()),
            ],
        ));
    true
}

/// Whether some function of `candidates` can take the arguments of the Kotlin
/// call `call`, by their count, names and position alone
/// ([`vlie_def::map_kotlin_call_args`]). One whose parameters can't be read
/// counts, because nothing rules it out.
pub(super) fn kt_function_takes<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidates: &[ResolvedName<'db>],
    arg_names: &[Option<SmolStr>],
    arg_len: usize,
) -> bool {
    candidates.iter().any(|candidate| {
        kt_argument_mapping(ctx, call, candidate, arg_names, arg_len)
            .is_none_or(|mapping| mapping.is_some())
    })
}

/// The parameter of `candidate` that each argument of the Kotlin call `call`
/// goes to by its name and position ([`vlie_def::map_kotlin_call_args`]),
/// `Some(None)` when they don't fit its parameters. `None` when those can't
/// be read.
pub(super) fn kt_argument_mapping<'db>(
    ctx: &InferenceContext<'db>,
    call: ExprId<'db>,
    candidate: &ResolvedName<'db>,
    arg_names: &[Option<SmolStr>],
    arg_len: usize,
) -> Option<Option<Vec<Option<usize>>>> {
    let params = kt_candidate_params(ctx, candidate)?;
    let trailing_lambda = super::call::trailing_lambda_of(ctx, call);
    Some(vlie_def::map_kotlin_call_args(
        &params,
        arg_len,
        arg_names,
        trailing_lambda,
    ))
}

/// The language of the source file that declares `candidate`; `None` for one
/// no source file does.
fn kt_candidate_language<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<vlie_common::Language> {
    let file = match candidate {
        ResolvedName::TopLevelFn { file, .. } => *file,
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } => match owner.origin(ctx.db) {
            DeclOrigin::Source(file) => file,
            _ => return None,
        },
        _ => return None,
    };
    ctx.db.lookup_file(file).map(|sf| sf.language(ctx.db))
}

/// The value parameters of a Kotlin source function.
pub(super) fn kt_candidate_params<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> Option<Vec<KotlinValueParam>> {
    if !kt_candidate_language(ctx, candidate)?.is_kotlin() {
        return None;
    }
    let params = kt_parameters(ctx, candidate)?;
    Some(
        params
            .iter()
            .map(|param| KotlinValueParam {
                name: SmolStr::new(param.name.as_str()),
                has_default: param.has_default(),
                is_vararg: param.modifiers.contains(vlie_def::Modifiers::VARARG),
            })
            .collect(),
    )
}

/// Whether `candidate` is declared in a Java source file — the case Kotlin
/// disallows named arguments against (no reliably-preserved Kotlin parameter
/// names).
fn kt_candidate_is_java_source<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    kt_candidate_language(ctx, candidate) == Some(vlie_common::Language::Java)
}

/// K11004-K11007: Kotlin named-argument misuse — an unknown parameter name
/// (K11004), a parameter bound twice (K11005), named arguments used against a
/// target with no accessible Kotlin parameter names, e.g. a Java declaration
/// (K11006), or a positional argument following a named one that is out of its
/// parameter's position (K11007). Sound subset: the unknown-name/double-bind
/// checks only run when exactly one candidate exposes Kotlin-declared,
/// non-vararg parameter names — an ambiguous or vararg candidate set is left
/// silent rather than risk a false positive — and the ordering check when every
/// candidate whose names are known rejects the order. Kotlin-only. Returns
/// whether a diagnostic fired.
pub(super) fn diagnose_kt_named_arguments<'db>(
    ctx: &mut InferenceContext<'db>,
    call: ExprId<'db>,
    method_name: &str,
    candidates: &[ResolvedName<'db>],
    args: &[ExprId<'db>],
    arg_names: &[Option<SmolStr>],
) -> bool {
    if super::flow::is_java(ctx) {
        return false;
    }
    let Some(first_named) = arg_names.iter().position(Option::is_some) else {
        return false;
    };

    // A lambda after the parentheses goes to the last parameter, whatever
    // the arguments before it are.
    let trailing = ctx.bwsm.source_map.trailing_lambda_calls.contains(&call);
    let in_parentheses = args.len() - usize::from(trailing);

    let named_candidates: Vec<Vec<KotlinValueParam>> = candidates
        .iter()
        .filter_map(|c| {
            kt_candidate_params(ctx, c)
                .or_else(|| super::extension::library_value_parameters(ctx, c))
        })
        .collect();

    // A positional argument may follow named ones only while each of them
    // stands in its own parameter's position.
    let misplaced = |params: &Vec<KotlinValueParam>| {
        let first_out_of_place =
            arg_names[..in_parentheses]
                .iter()
                .enumerate()
                .position(|(i, name)| {
                    name.as_ref()
                        .is_some_and(|n| params.get(i).map(|p| &p.name) != Some(n))
                })?;
        arg_names[first_out_of_place..in_parentheses]
            .iter()
            .position(Option::is_none)
            .map(|after| first_out_of_place + after)
    };
    let first_misplaced = named_candidates
        .iter()
        .map(misplaced)
        .collect::<Option<Vec<_>>>()
        .and_then(|found| found.into_iter().min());
    if let Some(idx) = first_misplaced {
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KMixingNamedAndPositionalArguments,
                ctx.expr_diagnostic_range(args[idx]),
                [SmolStr::new(method_name)],
            ));
        return true;
    }

    if named_candidates.is_empty() {
        if candidates
            .iter()
            .any(|c| kt_candidate_is_java_source(ctx, c))
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::KNamedArgumentsNotAllowed,
                    ctx.expr_diagnostic_range(args[first_named]),
                    [SmolStr::new(method_name)],
                ));
            return true;
        }
        return false;
    }
    if named_candidates.len() != 1 {
        return false;
    }
    let params = &named_candidates[0];
    if params.iter().any(|param| param.is_vararg) {
        return false;
    }

    let mut bound = vec![false; params.len()];
    for (i, name) in arg_names.iter().enumerate() {
        match name {
            None => {
                let slot = if i < in_parentheses {
                    bound.get_mut(i)
                } else {
                    bound.last_mut()
                };
                if let Some(slot) = slot {
                    *slot = true;
                }
            }
            Some(n) => {
                let Some(param_idx) = params.iter().position(|p| p.name == *n) else {
                    ctx.in_progress
                        .diagnostics
                        .push(vlie_common::Diagnostic::with_args(
                            vlie_common::DiagnosticKind::KUnknownNamedArgument,
                            ctx.expr_diagnostic_range(args[i]),
                            [SmolStr::new(n.as_str()), SmolStr::new(method_name)],
                        ));
                    return true;
                };
                match bound.get_mut(param_idx) {
                    Some(slot) if !*slot => *slot = true,
                    Some(_) => {
                        ctx.in_progress
                            .diagnostics
                            .push(vlie_common::Diagnostic::with_args(
                                vlie_common::DiagnosticKind::KArgumentPassedTwice,
                                ctx.expr_diagnostic_range(args[i]),
                                [SmolStr::new(n.as_str()), SmolStr::new(method_name)],
                            ));
                        return true;
                    }
                    None => {}
                }
            }
        }
    }
    false
}

/// K11008/K11009: Kotlin spread-argument shape errors — a `*`-spread targeting a
/// non-vararg parameter slot (K11008), or a `*`-spread of a nullable array
/// (K11009). Sound subset: only diagnosed against a single resolvable candidate —
/// with several candidates, which parameter a spread targets can't be soundly
/// determined. Kotlin-only. Returns whether a diagnostic fired.
pub(super) fn diagnose_kt_spread_errors<'db>(
    ctx: &mut InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
    args: &[ExprId<'db>],
    is_implicit_self: bool,
) -> bool {
    if super::flow::is_java(ctx) {
        return false;
    }
    let spread_positions: Vec<usize> = args
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(&ctx.bwsm.body.exprs[**a], vlie_hir::Expr::Spread(_)))
        .map(|(i, _)| i)
        .collect();
    if spread_positions.is_empty() {
        return false;
    }

    let lists = candidate_param_lists(ctx, candidates, is_implicit_self, None);
    if lists.len() != 1 {
        return false;
    }
    let is_vararg = lists[0].varargs;
    let fixed = lists[0].fixed_arity();

    for i in spread_positions {
        let vlie_hir::Expr::Spread(inner) = &ctx.bwsm.body.exprs[args[i]] else {
            unreachable!("filtered to Expr::Spread above");
        };
        let inner = *inner;
        if !is_vararg || i < fixed {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::KNonVarargSpread,
                    ctx.expr_diagnostic_range(args[i]),
                ));
            return true;
        }
        let inner_ty = ctx.expr_ty(inner);
        if let InferTy::Resolved(t) = inner_ty
            && t.nullability(ctx.db) == Nullability::Nullable
        {
            ctx.in_progress
                .diagnostics
                .push(vlie_common::Diagnostic::new(
                    vlie_common::DiagnosticKind::KSpreadOfNullableArray,
                    ctx.expr_diagnostic_range(inner),
                ));
            return true;
        }
    }
    false
}

/// K11003: a Kotlin call with arity-compatible candidates but no applicable
/// candidate. A single generic arity match belongs to generic inference.
/// Arity mismatches are diagnosed first by K11002. Returns whether a
/// diagnostic fired.
pub(super) fn diagnose_kt_inapplicable_candidate<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    selection: &CallSelection<'db>,
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if super::flow::is_java(ctx) || selection.applicable_candidate().is_some() {
        return false;
    }
    let mut arity_matches = selection
        .candidates()
        .iter()
        .filter(|candidate| candidate.takes_arity(arg_tys.len()));
    let Some(first) = arity_matches.next() else {
        return false;
    };
    // Generic inference owns the failure when one generic candidate takes
    // the argument count. Siblings of other arities cannot take part in
    // this check, even when explicit type arguments specialize them all.
    if first.is_generic() && arity_matches.next().is_none() {
        return false;
    }
    // An argument expression that is a callable reference (`::f`) is out of
    // scope: method-reference values are not yet modeled as `TypeKind::Function`
    // during inference, so any applicability check against one would be
    // structurally unsound.
    if args
        .iter()
        .any(|a| matches!(&ctx.bwsm.body.exprs[*a], vlie_hir::Expr::MethodRef { .. }))
    {
        return false;
    }
    // An argument that denotes a static type reference (a bare classifier name
    // used where a value is expected, e.g. `take(Widget)`) has its own diagnostic
    // (`KNoCompanionObject`) when it is proven to have no companion object, and
    // then types as `Error` below. The guard still covers a classifier whose
    // companion is unknown (no metadata), which reports nothing and has no real
    // value type to check applicability against.
    if args.iter().any(|a| ctx.in_progress.is_type_name(*a)) {
        return false;
    }
    let arg_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    // An argument that is already `Error` can never soundly be judged
    // inapplicable — its "true" type is unknowable, so applicability against it
    // can't be decided. Skip rather than pile a second diagnostic onto an
    // already-erroneous argument.
    if arg_types
        .iter()
        .any(|t| matches!(t.kind(ctx.db), TypeKind::Error))
    {
        return false;
    }
    // A function-typed argument (a lambda or anonymous function), or one
    // with a function type inside, such as a `Pair` of a callable reference,
    // is out of scope: structural function-type applicability against a *declared*
    // parameter type still has representation gaps this card cannot soundly
    // resolve on its own (mirrors the theme's documented reservation rationale —
    // see the Kotlin call application theme specification's status note,
    // `project/specs/SPC-1620-kotlin-call-application-diagnostics.md`). Skip
    // rather than risk a false positive on a genuinely applicable lambda
    // argument.
    if arg_types.iter().any(|t| mentions_function_type(ctx.db, *t)) {
        return false;
    }
    // An argument whose *subtree* contains an already-`Error`-typed
    // subexpression (e.g. `net.tool` where `net` alone fails to resolve to a
    // value) carries a poisoned display type (often a generic `Object`
    // fallback) that is not a sound basis for applicability either. Skip to
    // avoid a redundant cascade on top of whatever diagnosed the failure —
    // possibly in a later pipeline stage this pass can't see directly.
    if args.iter().any(|a| arg_subtree_has_error_expr(ctx, *a)) {
        return false;
    }
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::KInapplicableCandidate,
            ctx.expr_diagnostic_range(expr_id),
            [SmolStr::new(method_name)],
        ));
    true
}

/// Whether `ty` is a function type or a class type with one among its type
/// arguments.
fn mentions_function_type<'db>(db: &'db dyn vlie_salsa::Db, ty: Type<'db>) -> bool {
    match ty.kind(db) {
        TypeKind::Function { .. } => true,
        TypeKind::Applied { args, .. } => args
            .iter()
            .filter_map(TypeArg::inner)
            .any(|arg| mentions_function_type(db, arg)),
        _ => false,
    }
}

/// Whether `arg`'s type depends on an expression containing `Error`: one
/// typed in the subtree and the source range of `arg`, or in those of the
/// initializer of an inferred immutable local read there, whose recovery type
/// can reach the argument. It visits the argument and each such initializer
/// once, never the body around them.
fn arg_subtree_has_error_expr<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    let body = &ctx.bwsm.body;
    let mut roots = vec![arg];
    let mut visited = rustc_hash::FxHashSet::default();
    while let Some(root) = roots.pop() {
        ctx.db.unwind_if_revision_cancelled();
        if !visited.insert(root) {
            continue;
        }
        let range = ctx.expr_diagnostic_range(root);
        let mut pending = vec![HirNode::Expr(root)];
        while let Some(node) = pending.pop() {
            each_child(body, node, |child| pending.push(child));
            let HirNode::Expr(id) = node else {
                continue;
            };
            let Some(Some(ptr)) = ctx.bwsm.source_map.expr_map_back.get(id) else {
                continue;
            };
            let Some(ty) = ctx.in_progress.expr_tys.get(id) else {
                continue;
            };
            if !range.contains_range(ptr.range) {
                continue;
            }
            if matches!(ty, InferTy::Resolved(t) if t.has_error(ctx.db)) {
                return true;
            }
            if let Some(binding) = crate::refinements::resolve_local(id, body, ctx.scopes())
                && let Some(initializer) = inferred_val_initializer(body, binding)
            {
                roots.push(initializer);
            }
        }
    }
    false
}

/// The expression that gives an immutable Kotlin local its inferred type.
fn inferred_val_initializer<'db>(
    body: &vlie_hir::Body<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> Option<ExprId<'db>> {
    let &stmt = body.local_declarations.get(binding)?;
    match body.stmts[stmt] {
        vlie_hir::Stmt::Let {
            type_ref: None,
            initializer,
            is_mutable: false,
            ..
        } => initializer,
        _ => None,
    }
}

// ── Applicability and specificity (JLS §15.12.2, §18.5.1, §18.5.4) ──────
//
// One implementation for every caller, reading only [`Candidate`]: overload
// selection, the ambiguity and inapplicability diagnostics, the receiver
// member lookup of every origin, and method-reference resolution (`SPC-0580`,
// "One overload implementation").

/// A candidate's declaring class and the type arguments its type variables
/// took at the call's site, per candidate because two candidates of one call
/// can be declared by different classes.
pub(super) type ClsSubst<'db> = (TypeId<'db>, Vec<Type<'db>>);

/// The three phases of §15.12.2, told apart by how a candidate is invoked.
/// Ordered: the first phase with an applicable candidate ends the search.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Phase {
    /// §15.12.2.2: fixed-arity invocation, no boxing.
    Strict,
    /// §15.12.2.3: fixed-arity invocation, boxing allowed.
    Loose,
    /// §15.12.2.4: variable-arity invocation, the tail expanded.
    Variable,
}

const PHASES: [Phase; 3] = [Phase::Strict, Phase::Loose, Phase::Variable];

/// The `(parameter, argument)` pairs of invoking a candidate with `args` in
/// `phase`, or `None` when its arity rules it out.
///
/// By fixed arity a `T...` parameter is taken whole, as `T[]`: `of(arr)` is a
/// phase-1 invocation of `of(T...)` as much as of `of(T)`. A Kotlin `vararg`
/// parameter stores its element type rather than an array type; it takes an
/// array only through a spread, so it has no fixed-arity invocation, and its
/// expanded tail is left to the Kotlin argument-mapping diagnostics rather
/// than checked element-wise here.
fn invocation_pairs<'db>(
    db: &'db dyn vlie_salsa::Db,
    params: &[Type<'db>],
    is_vararg: bool,
    args: &[Type<'db>],
    phase: Phase,
) -> Option<Vec<(Type<'db>, Type<'db>)>> {
    let array_tail = params
        .last()
        .is_some_and(|p| matches!(p.kind(db), TypeKind::Array(_)));
    match phase {
        Phase::Strict | Phase::Loose => {
            if args.len() != params.len() || (is_vararg && !array_tail) {
                return None;
            }
            Some(params.iter().copied().zip(args.iter().copied()).collect())
        }
        Phase::Variable => {
            let (last, fixed) = params.split_last()?;
            if !is_vararg || args.len() < fixed.len() {
                return None;
            }
            let mut pairs: Vec<(Type<'db>, Type<'db>)> =
                fixed.iter().copied().zip(args.iter().copied()).collect();
            if let TypeKind::Array(elem) = last.kind(db) {
                pairs.extend(args[fixed.len()..].iter().map(|a| (*elem, *a)));
            }
            Some(pairs)
        }
    }
}

/// Whether exactly one of `param` and `arg` is primitive — a boxing or
/// unboxing conversion, which strict invocation does not allow
/// (§15.12.2.2). An unknown type decides nothing.
fn needs_boxing<'db>(db: &'db dyn vlie_salsa::Db, param: Type<'db>, arg: Type<'db>) -> bool {
    let primitive = |t: Type<'db>| matches!(t.kind(db), TypeKind::Primitive(_));
    let unknown = |t: Type<'db>| matches!(t.kind(db), TypeKind::Error);
    !unknown(param) && !unknown(arg) && primitive(param) != primitive(arg)
}

/// §15.12.2.1: a lambda is potentially compatible with a functional interface
/// only when its arity matches the interface's function type. A typed lambda
/// (`TypeKind::Function`) against a parameter whose single abstract method
/// takes a different number of arguments rules the candidate out — without
/// this, a constraint the engine cannot decompose says nothing, and
/// `map(BiFunction)` and `map(Function)` both looked applicable to `(k, v) ->`.
fn lambda_arity_fits<'db>(ctx: &InferenceContext<'db>, param: Type<'db>, arg: Type<'db>) -> bool {
    let TypeKind::Function { params: arity, .. } = arg.kind(ctx.db) else {
        return true;
    };
    let TypeKind::Applied { base, .. } = param.kind(ctx.db) else {
        return true;
    };
    match super::func::extract_sam_signature(param, ctx) {
        Some((sam, _)) => sam.len() == arity.len(),
        // Not a functional interface: a lambda is not potentially compatible
        // with it — `ofAll(() -> …)` names `ofAll(Iterable)`, never the
        // `ofAll(Stream)` sibling. Unless its declaration could not be read at
        // all, which decides nothing (invariant 1).
        None => matches!(ctx.type_decl(*base).kind(ctx.db), vlie_def::DeclKind::Error),
    }
}

/// Whether `ty` is known to be no function where the Kotlin parameter type
/// `param` is a function type, which only a function's value meets. A
/// library class counts only when it is a Kotlin builtin, since another one
/// may implement a function type the walk can't read.
fn is_no_function_for<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>, param: Type<'db>) -> bool {
    if super::flow::is_java(ctx) || !matches!(param.kind(ctx.db), TypeKind::Function { .. }) {
        return false;
    }
    match ty.kind(ctx.db) {
        TypeKind::Applied { .. }
            if crate::kotlin_view::primitive_of(ctx.db, ty).is_some()
                || crate::kotlin_view::is_unit(ctx.db, ty)
                || crate::kotlin_view::array_element(ctx.db, ctx.view, ty).is_some() =>
        {
            true
        }
        TypeKind::IntegerLiteral(_) => true,
        TypeKind::TypeParam { .. } => super::receivers::member_classes(ctx, ty)
            .into_iter()
            .all(|bound| is_no_function_for(ctx, bound, param)),
        TypeKind::Applied { .. } => super::resolve::member_closure_complete(ctx, ty),
        _ => false,
    }
}

/// A candidate's own type parameters as they stand in its parameter types —
/// their owner and declared bounds, the declaring class's type variables in
/// a bound taking the site's arguments as the parameters' do — or `None`
/// when no parameter names one, as after explicit type arguments took their
/// place.
fn candidate_generics<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
) -> Option<(TypeId<'db>, Vec<Vec<Type<'db>>>)> {
    let own = sig.type_params.as_ref()?;
    sig.params
        .iter()
        .any(|p| p.mentions_type_param_of(ctx.db, own.owner))
        .then(|| (own.owner, own.bounds.clone()))
}

/// A Java argument's type as an invocation's applicability check reads it:
/// capture-converted with the site of its position (JLS 6.5.6.1, 15.12.2.2),
/// as javac's `Attr` types each argument expression with `Types.capture`,
/// so `any.addAll(any)` on a `List<?>` meets the receiver's capture with
/// the argument's own one and fails (ADR-0541). An argument that is itself
/// a capture is checked as its upper bound unless the parameter is that
/// capture (javac's `Resolve.MethodResultInfo.U`, `Types.cvarUpperBound`),
/// so `box(numbers.get(0))` on a `List<? extends Number>` infers
/// `Box<Number>` (ADR-0610). Kotlin has no capture here.
pub(super) fn captured_argument<'db>(
    ctx: &InferenceContext<'db>,
    arg: Type<'db>,
    param: Type<'db>,
    index: usize,
) -> Type<'db> {
    if !super::flow::is_java(ctx) || arg == param {
        return arg;
    }
    let site = vlie_types::CaptureSite::Argument(u16::try_from(index).unwrap_or(u16::MAX));
    super::resolve::capture_java_type(ctx, arg.capture_upper_bound(ctx.db), site)
}

/// Whether the arguments of `candidate` are met uncaptured: a constructor
/// of a generic class, whose parameters a diamond's selection reads with
/// each class type parameter replaced by its bound where javac's
/// applicability inference solves it (ADR-0537). A capture compared with
/// such a stand-in fails where the variable it replaces would take the
/// capture, so `new AsyncExpiry<>(expiry)` with an `Expiry<? super K, ?
/// super V>` argument stays applicable; an explicitly parameterized
/// creation is left uncaptured with it, which can miss a mismatch but never
/// reports one javac doesn't.
fn arguments_stay_uncaptured<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return false;
    };
    !vlie_hir::class_type_params(ctx.db, ctx.view, *owner).is_empty()
        && ctx
            .type_decl(*owner)
            .member(ctx.db, *member_index)
            .is_some_and(|m| matches!(m.kind, vlie_def::MemberDeclKind::Constructor { .. }))
}

/// Whether `args` apply to a candidate in `phase` (§15.12.2.2–4).
///
/// A parameter that mentions none of the candidate's own type parameters is
/// checked directly: subtyping and primitive widening in phase 1 — the
/// widening half is what lets `f(long, long)` beat a boxing-only
/// `f(Object, Object)` for `int` arguments — and assignability after. The rest
/// form one constraint problem over those type parameters, with their
/// declared bounds, and apply when it is consistent (§18.5.1): a bare
/// `T extends Node` parameter meeting a `Box` argument is a contradiction with
/// the bound, found by incorporation.
///
/// `exprs`, the argument expressions when the caller has them, let a Java
/// argument meet the formal by its form (JLS 15.12.2.2, 18.5.1): a nested
/// generic invocation or diamond adds its open inference context and `‹R θ
/// → F›`, an explicitly typed lambda its declared parameters and its result
/// expressions, a conditional or `switch` expression each of its results,
/// and an implicitly typed lambda or inexact method reference nothing beyond
/// its shape, which [`potentially_applicable`] has read. The fresh bound set
/// is the candidate's own, so nothing one candidate decides reaches another.
pub(super) fn is_applicable<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    phase: Phase,
) -> bool {
    let db = ctx.db;
    if !sig.type_args_fit() {
        return false;
    }
    // JLS 15.12.3: each standalone argument supplies one parameter, with
    // neither boxing nor a synthetic varargs array. A callback needs a target.
    // Non-varargs methods that still satisfy javac's `Types.isSignaturePolymorphic`
    // fall through to normal `Object[]` parameter matching, while retaining
    // signature-polymorphic return adaptation once selected.
    if sig.polymorphic_signature && sig.varargs {
        return phase == Phase::Strict
            && !args.iter().any(|ty| crate::kotlin_view::is_unit(db, *ty))
            && !exprs
                .iter()
                .any(|&arg| functional_result(ctx, arg).is_some());
    }
    let Some(pairs) = invocation_pairs(db, &sig.params, sig.varargs, args, phase) else {
        return false;
    };
    if phase == Phase::Strict && pairs.iter().any(|(p, a)| needs_boxing(db, *p, *a)) {
        return false;
    }
    if pairs
        .iter()
        .any(|(p, a)| !lambda_arity_fits(ctx, *p, *a) || is_no_function_for(ctx, *a, *p))
    {
        return false;
    }
    let generics = candidate_generics(ctx, sig);
    // Each pair's argument expression: `invocation_pairs` pairs one argument
    // with one parameter in every phase.
    let java = super::flow::is_java(ctx);
    let paired = exprs.len() == pairs.len();
    let expr_at = |index: usize| {
        (java && paired)
            .then(|| exprs.get(index).copied())
            .flatten()
    };
    let mut joined: Vec<super::solve::Joined<'db>> = Vec::new();
    // The caller's own type variables are fixed types here, not variables to
    // solve (JLS 4.10.2): `int` is no argument for an `E...` of the class
    // the call is made in, though it would be for the candidate's own `<T>`,
    // which goes to the constraint problem below instead.
    // An argument that is itself a type variable is still checked through the
    // variables' bounds alone: several paths can give one variable two owners
    // yet, which a rigid check would read as two unrelated types.
    let rigid = super::resolve::rigid_type_param_owners(ctx);
    let mut rigid_checker = SubtypeChecker::with_rigid(db, ctx.view, rigid.clone());
    let uncaptured = arguments_stay_uncaptured(ctx, &sig.name);
    let mut lenient_checker = SubtypeChecker::new(db, ctx.view);
    let mut open: Vec<(Type<'db>, Type<'db>)> = Vec::new();
    for (index, (param, arg)) in pairs.into_iter().enumerate() {
        let generic_param = generics
            .as_ref()
            .is_some_and(|(owner, _)| param.mentions_type_param_of(db, *owner));
        if let Some(expr) = expr_at(index)
            && met_by_form(ctx, expr)
        {
            for leaf in result_leaves(ctx, expr) {
                match leaf_meets_formal(ctx, leaf, param, generic_param, phase) {
                    Meets::Yes => {}
                    Meets::No => return false,
                    Meets::Jointly(kind, standalone) => {
                        joined.push(super::solve::Joined {
                            pair: open.len(),
                            kind,
                        });
                        open.push((param, standalone));
                    }
                    Meets::ByType(leaf_ty) if generic_param => open.push((param, leaf_ty)),
                    Meets::ByType(leaf_ty) => {
                        let leaf_ty = captured_argument(ctx, leaf_ty, param, index)
                            .with_nullability_stripped(db);
                        let param = param.with_nullability_stripped(db);
                        let mut checker = SubtypeChecker::with_rigid(db, ctx.view, rigid.clone());
                        let ok = match phase {
                            Phase::Strict => {
                                checker.is_subtype_or_primitive_widening(leaf_ty, param)
                            }
                            Phase::Loose | Phase::Variable => checker.is_assignable(leaf_ty, param),
                        };
                        if !ok {
                            return false;
                        }
                    }
                }
            }
            continue;
        }
        if generic_param {
            open.push((param, arg));
            continue;
        }
        let arg = if uncaptured {
            super::resolve::upward_projection(db, arg)
        } else {
            captured_argument(ctx, arg, param, index)
        };
        let checker = if matches!(arg.kind(db), TypeKind::TypeParam { .. }) {
            &mut lenient_checker
        } else {
            &mut rigid_checker
        };
        // A Java type has no nullness (JLS 4.1), whatever a declaration's
        // annotations give it.
        let (arg, param) = if java {
            (
                arg.with_nullability_stripped(db),
                param.with_nullability_stripped(db),
            )
        } else {
            (arg, param)
        };
        let ok = match phase {
            Phase::Strict => checker.is_subtype_or_primitive_widening(arg, param),
            Phase::Loose | Phase::Variable => checker.is_assignable(arg, param),
        };
        if !ok {
            return false;
        }
    }
    match generics {
        Some((owner, declared_bounds)) if !open.is_empty() => {
            !super::solve::solve_for_applicability(
                ctx,
                &super::solve::Problem {
                    owner,
                    declared_bounds,
                    pairs: open,
                    return_target: None,
                    lower: Vec::new(),
                    exact: Vec::new(),
                    mode: crate::infer::CompletionMode::Applicability,
                    exceptions: Default::default(),
                },
                &joined,
            )
            .inconsistent
        }
        _ => true,
    }
}

/// How one argument, or one result of a conditional or `switch` argument,
/// meets a candidate's formal parameter while applicability is decided.
enum Meets<'db> {
    /// It meets the formal, or isn't pertinent to applicability and adds
    /// nothing beyond its shape (JLS 15.12.2.2).
    Yes,
    /// It can't meet the formal.
    No,
    /// It adds constraints over the candidate's own type parameters, which
    /// the candidate's bound set solves with the rest: what it brings, and
    /// the type its pair carries beside it.
    Jointly(super::solve::JoinedKind<'db>, Type<'db>),
    /// It is a standalone expression of this type.
    ByType(Type<'db>),
}

/// A bare callback needs a target even inside a conditional or switch argument.
fn functional_result<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> Option<ExprId<'db>> {
    result_leaves(ctx, arg).into_iter().find(|&leaf| {
        matches!(
            ctx.bwsm.body.exprs[leaf],
            vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
        )
    })
}

/// Whether the Java argument `arg` meets a formal parameter by its form
/// rather than by a type of its own alone: a lambda, a method reference, a
/// generic invocation or diamond whose inference stays open for the
/// enclosing call, or a conditional or `switch` expression one of whose
/// results is one of those (JLS 15.12.2.2, 18.2.1).
pub(super) fn met_by_form<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    super::flow::is_java(ctx)
        && result_leaves(ctx, arg).into_iter().any(|leaf| {
            matches!(
                ctx.bwsm.body.exprs[leaf],
                vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
            ) || ctx.nested_calls.contains_key(&leaf)
        })
}

/// The result expressions `arg` stands for in an invocation context: each
/// leaf operand of a conditional expression (JLS 15.25.3), each result of a
/// `switch` expression (JLS 15.28.1), or `arg` itself, as javac's
/// `ArgumentAttr` checks a conditional's and a switch's results one by one.
pub(super) fn result_leaves<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
) -> Vec<ExprId<'db>> {
    let mut leaves = Vec::new();
    let mut work = vec![arg];
    while let Some(e) = work.pop() {
        match &ctx.bwsm.body.exprs[e] {
            vlie_hir::Expr::If {
                then_branch,
                else_branch: Some(else_branch),
                ..
            } => {
                // JLS 15.25.2: a numeric conditional expression (both operands
                // primitive numeric or unboxable numeric wrappers) is a
                // standalone expression whose type is binary numeric promotion
                // of its branches, never a poly conditional split per branch.
                // A Kotlin `if` promotes nothing, so each branch stays a result.
                let numeric_branch = |b: ExprId<'db>| match ctx.expr_ty(b) {
                    InferTy::Resolved(t) => super::flow::unboxed_primitive(ctx.db, t)
                        .is_some_and(|p| p != vlie_types::PrimitiveType::Boolean),
                    _ => false,
                };
                if super::flow::is_java(ctx)
                    && numeric_branch(*then_branch)
                    && numeric_branch(*else_branch)
                {
                    leaves.push(e);
                } else {
                    work.push(*else_branch);
                    work.push(*then_branch);
                }
            }
            vlie_hir::Expr::Match {
                arms,
                is_expression: true,
                ..
            } => {
                let results = crate::context::switch_results(&ctx.bwsm.body, arms);
                work.extend(results.into_iter().rev());
            }
            _ => leaves.push(e),
        }
    }
    leaves
}

/// How the argument expression `leaf` meets `param`, a formal of the
/// candidate under test, `generic_param` when it names the candidate's own
/// type parameters (JLS 15.12.2.2, 18.5.1).
fn leaf_meets_formal<'db>(
    ctx: &InferenceContext<'db>,
    leaf: ExprId<'db>,
    param: Type<'db>,
    generic_param: bool,
    phase: Phase,
) -> Meets<'db> {
    let db = ctx.db;
    let standalone = match ctx.expr_ty(leaf) {
        InferTy::Resolved(t) => t,
        other => arg_type(ctx, &other),
    };
    if let Some(call) = ctx.nested_calls.get(&leaf)
        && !super::solve::resolves_eagerly(ctx, call, param)
    {
        // JLS 15.12.2.2: Phase 1 strict invocation forbids boxing/unboxing even
        // when meeting a generic formal (BUG-1014).
        if phase == Phase::Strict && needs_boxing(db, param, call.ret) {
            return Meets::No;
        }
        if generic_param {
            return Meets::Jointly(
                super::solve::JoinedKind::Call(Box::new(call.clone())),
                standalone,
            );
        }
        return if nested_call_fits(ctx, leaf, call, param, phase) {
            Meets::Yes
        } else {
            Meets::No
        };
    }
    match &ctx.bwsm.body.exprs[leaf] {
        vlie_hir::Expr::Lambda {
            params,
            param_types,
            ..
        } if explicitly_typed(params, param_types) => {
            let Some(lambda) = explicit_lambda(ctx, leaf) else {
                return Meets::Yes;
            };
            if generic_param {
                return Meets::Jointly(
                    super::solve::JoinedKind::Lambda(lambda),
                    Type::new_error(db),
                );
            }
            if explicit_lambda_fits(ctx, &lambda, param, phase) {
                Meets::Yes
            } else {
                Meets::No
            }
        }
        // An exact reference's own parameter and result types meet the
        // function type's (JLS 18.2.1); against a formal naming no variable
        // of the candidate the shape has checked them.
        vlie_hir::Expr::MethodRef { .. } if generic_param => {
            match super::func::exact_method_ref_function_type(ctx, leaf) {
                Some(own) => Meets::ByType(own),
                None => Meets::Yes,
            }
        }
        vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. } => Meets::Yes,
        _ => Meets::ByType(standalone),
    }
}

/// The explicitly typed Java lambda `lambda` as an attributed argument: its
/// declared parameter types and the type, or open inference context, of
/// each result expression. `None` when it hasn't been attributed, or a
/// result's type isn't known, which decides nothing.
pub(super) fn explicit_lambda<'db>(
    ctx: &InferenceContext<'db>,
    lambda: ExprId<'db>,
) -> Option<super::solve::JoinedLambda<'db>> {
    let vlie_hir::Expr::Lambda { body, .. } = ctx.bwsm.body.exprs[lambda] else {
        return None;
    };
    let InferTy::Resolved(own) = ctx.expr_ty(lambda) else {
        return None;
    };
    let TypeKind::Function { params, .. } = own.kind(ctx.db) else {
        return None;
    };
    Some(super::solve::JoinedLambda {
        params: Some(params.to_vec()),
        results: lambda_results(ctx, body)?,
    })
}

/// The constraint each result expression of the lambda body `body` adds
/// (JLS 18.2.1): a generic invocation or diamond whose inference stays open
/// adds its context, a lambda or method reference result nothing here, a
/// `null` nothing (JLS 4.1), and any other its type. `None` when a result's
/// type isn't known. A body with no result expression adds none.
pub(super) fn lambda_results<'db>(
    ctx: &InferenceContext<'db>,
    body: ExprId<'db>,
) -> Option<Vec<super::solve::LambdaResult<'db>>> {
    let results = super::func::lambda_result_expressions(ctx, body).unwrap_or_default();
    let mut out = Vec::new();
    for result in results {
        for leaf in result_leaves(ctx, result) {
            if let Some(call) = ctx.nested_calls.get(&leaf) {
                out.push(super::solve::LambdaResult::Call(Box::new(call.clone())));
                continue;
            }
            if matches!(
                ctx.bwsm.body.exprs[leaf],
                vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
            ) {
                continue;
            }
            match ctx.expr_ty(leaf) {
                InferTy::Resolved(t) if matches!(t.kind(ctx.db), TypeKind::Never) => {}
                InferTy::Resolved(t) if !t.has_error(ctx.db) => {
                    out.push(super::solve::LambdaResult::Type(t));
                }
                InferTy::Resolved(_) | InferTy::Var(_) => return None,
                literal => out.push(super::solve::LambdaResult::Type(arg_type(ctx, &literal))),
            }
        }
    }
    Some(out)
}

/// Whether the explicitly typed lambda `lambda` is compatible with `param`, a
/// formal naming no type parameter of the candidate (JLS 18.2.1, 15.27.3):
/// its declared parameter types are the function type's, and each result
/// expression is compatible with the function type's result. A formal whose
/// function type can't be read decides nothing.
fn explicit_lambda_fits<'db>(
    ctx: &InferenceContext<'db>,
    lambda: &super::solve::JoinedLambda<'db>,
    param: Type<'db>,
    phase: Phase,
) -> bool {
    let db = ctx.db;
    let declared = lambda.params.as_deref().unwrap_or_default();
    let (target, inferred) = super::functional::explicit_lambda_target(ctx, param, declared);
    let Some(function) = super::func::function_type(target, ctx) else {
        return !is_never_functional(ctx, param, None);
    };
    if declared.len() != function.params.len() {
        return false;
    }
    if let Some(inferred) = inferred
        && !SubtypeChecker::new(db, ctx.view).is_subtype(inferred, param)
    {
        return false;
    }
    let same = |a: Type<'db>, b: Type<'db>| {
        a.has_error(ctx.db)
            || b.has_error(ctx.db)
            || a.with_nullability_stripped(db) == b.with_nullability_stripped(db)
    };
    if !declared
        .iter()
        .zip(&function.params)
        .all(|(d, g)| same(*d, *g))
    {
        return false;
    }
    if crate::kotlin_view::is_unit(db, function.ret) || function.ret.has_error(ctx.db) {
        return true;
    }
    let mut checker = SubtypeChecker::new(db, ctx.view);
    lambda.results.iter().all(|result| match result {
        super::solve::LambdaResult::Type(t) => checker.is_assignable(*t, function.ret),
        super::solve::LambdaResult::Call(call) => {
            nested_problem_fits(ctx, call, function.ret, phase)
        }
    })
}

/// Whether the nested generic invocation or diamond `arg`, whose inference
/// stays open as `call`, is compatible with `formal`, a type naming no
/// variable of the enclosing candidate (JLS 18.5.1, 18.5.2.1): its context,
/// minimized to what its return type reaches, solved with `‹R θ → formal›`.
/// Memoized per argument, formal and phase for the body's inference, as
/// javac caches a deferred argument's speculative type per candidate.
fn nested_call_fits<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    call: &super::solve::NestedCall<'db>,
    formal: Type<'db>,
    phase: Phase,
) -> bool {
    let key = (arg, formal, phase as u8);
    if let Some(&fits) = ctx.formal_fits.borrow().get(&key) {
        return fits;
    }
    let fits = nested_problem_fits(ctx, call, formal, phase);
    ctx.formal_fits.borrow_mut().insert(key, fits);
    fits
}

/// [`nested_call_fits`] without the memo.
fn nested_problem_fits<'db>(
    ctx: &InferenceContext<'db>,
    call: &super::solve::NestedCall<'db>,
    formal: Type<'db>,
    phase: Phase,
) -> bool {
    // Only a top-level `Error` formal is genuinely unknown. A parameterized
    // formal such as `Map<? extends K, ? extends Error>` still has a known
    // outer class (`Map`) that must reject unrelated arguments like
    // `Comparator`; nested `Error` arguments stay permissive inside the solver.
    if matches!(formal.kind(ctx.db), TypeKind::Error) {
        return true;
    }
    // A strict invocation context allows no boxing (JLS 5.3, 15.12.2.2), so
    // an invocation whose result is a reference meets a primitive formal
    // only from the loose phase on.
    if phase == Phase::Strict && needs_boxing(ctx.db, formal, call.ret) {
        return false;
    }
    let owner = TypeId::new(
        ctx.db,
        DeclOrigin::Error,
        vlie_salsa::FqName::from_segments("<proper-formal>", &[]),
    );
    !super::solve::solve_for_applicability(
        ctx,
        &super::solve::Problem {
            owner,
            declared_bounds: Vec::new(),
            pairs: vec![(formal, Type::new_error(ctx.db))],
            return_target: None,
            lower: Vec::new(),
            exact: Vec::new(),
            mode: crate::infer::CompletionMode::Applicability,
            exceptions: Default::default(),
        },
        &[super::solve::Joined {
            pair: 0,
            kind: super::solve::JoinedKind::Call(Box::new(call.clone())),
        }],
    )
    .inconsistent
}

/// Both candidates' parameter types as §15.12.2.5 / javac's
/// `Resolve.mostSpecific` compares them in `phase`: as declared in the
/// fixed-arity phases, where both take the call's `k` arguments; in the
/// variable-arity phase, both candidates expanded symmetrically to
/// `max(k, a.params.len(), b.params.len())` with each tail unwrapped to its
/// element type — so two tails of the same declared length compare element to
/// element (`byte` widens to `short` even though `byte[]` is not a `short[]`),
/// and asymmetric declared lengths (`combine(Collection<? extends T>...)` vs
/// `combine(Collection<? extends T>, T...)` for `k = 1`, or `m(int...)` vs
/// `m(long, long, int...)` for `k = 2`) compare the same length in both
/// directions.
fn compared_params<'db>(
    db: &'db dyn vlie_salsa::Db,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
    phase: Phase,
    arity: Option<usize>,
) -> Option<(Vec<Type<'db>>, Vec<Type<'db>>)> {
    if phase != Phase::Variable {
        return (a.params.len() == b.params.len()).then(|| (a.params.clone(), b.params.clone()));
    }
    let target_len = match arity {
        Some(k) if a.varargs && b.varargs => k.max(a.params.len()).max(b.params.len()),
        Some(k) => k,
        None => a.params.len().max(b.params.len()),
    };
    let expand = |sig: &Candidate<'db>| -> Option<Vec<Type<'db>>> {
        if !sig.varargs {
            return (sig.params.len() == target_len).then(|| sig.params.clone());
        }
        let (last, fixed) = sig.params.split_last()?;
        let elem = match last.kind(db) {
            TypeKind::Array(elem) => *elem,
            _ => *last,
        };
        if target_len < fixed.len() {
            return None;
        }
        let mut expanded = fixed.to_vec();
        expanded.resize(target_len, elem);
        Some(expanded)
    };
    Some((expand(a)?, expand(b)?))
}

/// §15.12.2.5: whether `a` is more specific than `b` for this call in `phase`.
///
/// When `b` is generic this is §18.5.4: `b`'s type parameters are the
/// variables of a problem in which each of `a`'s parameter types must be a
/// subtype of `b`'s. `a`'s own type parameters are type variables there, not
/// variables of the problem — which is what keeps `of(T[])` and `of(T)` from
/// each counting as more specific than the other: `of(T)` accepts a `T[]`,
/// but `of(T[])` cannot accept a bare type variable.
fn more_specific<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
    phase: Phase,
    args: &[ExprId<'db>],
) -> bool {
    let db = ctx.db;
    if !super::flow::is_java(ctx) {
        let receiver =
            |candidate: &Candidate<'db>| super::extension::receiver_class(ctx, &candidate.name);
        if let Some(other) = receiver(b)
            && !receiver(a)
                .is_some_and(|ty| SubtypeChecker::new(db, ctx.view).is_subtype(ty, other))
        {
            return false;
        }
    }
    // `args` is empty where the caller has no argument expressions to hand,
    // and the call's arity is then unknown here.
    let arity = (!args.is_empty()).then_some(args.len());
    let Some((mut params_a, params_b)) = compared_params(db, a, b, phase, arity) else {
        return false;
    };
    if let Some(own_a) = a.type_params.as_ref()
        && let Some(rigid) = own_a.rigid_params.as_deref()
    {
        for sa in &mut params_a {
            *sa = super::call::substitute_type_params(ctx, own_a.owner, *sa, rigid);
        }
    }
    let generics = candidate_generics(ctx, b);
    let mut rigid = rustc_hash::FxHashSet::clone(super::resolve::rigid_type_param_owners(ctx));
    if let Some(own_a) = a.type_params.as_ref() {
        rigid.insert(own_a.owner);
    }
    let mut checker = SubtypeChecker::with_rigid(db, ctx.view, rigid);
    let mut open: Vec<(Type<'db>, Type<'db>)> = Vec::new();
    for (i, (sa, sb)) in params_a.into_iter().zip(params_b).enumerate() {
        if is_no_function_for(ctx, sa, sb) {
            return false;
        }
        if generics
            .as_ref()
            .is_some_and(|(owner, _)| sb.mentions_type_param_of(db, *owner))
        {
            // §18.5.4: for an explicitly typed lambda or an exact method
            // reference meeting two unrelated functional interfaces, `sa` is
            // more specific when its function type's parameters are `sb`'s
            // and its result is a subtype of `sb`'s, a void result of `sb`
            // admitting any. `AsyncFunction<X, V>` beats `Function<I, O>`
            // for `(Throwable t) -> immediateFuture(20)`.
            if let Some(&arg) = args.get(i)
                && pertinent_functional_arg(ctx, arg)
                && !related_interfaces(db, ctx.view, sa, sb)
                && let (Some((params_a, ret_a)), Some((params_b, ret_b))) = (
                    super::func::extract_sam_signature(sa, ctx),
                    super::func::extract_sam_signature(sb, ctx),
                )
                && params_a.len() == params_b.len()
            {
                open.extend(params_b.iter().copied().zip(params_a.iter().copied()));
                match (ret_a.kind(db), ret_b.kind(db)) {
                    (_, TypeKind::Unit) => {}
                    (TypeKind::Unit, _) => return false,
                    _ => match mixed_result_more_specific(ctx, arg, ret_a, ret_b) {
                        Some(true) => {}
                        Some(false) => return false,
                        None => open.push((ret_b, ret_a)),
                    },
                }
                continue;
            }
            open.push((sb, sa));
            continue;
        }
        if !checker.is_subtype_or_primitive_widening(sa, sb)
            && !(crate::kotlin_view::is_kotlin(ctx.view)
                && crate::kotlin_view::is_preferred_number(db, sa, sb))
            && !args
                .get(i)
                .is_some_and(|&arg| functional_more_specific(ctx, arg, sa, sb))
        {
            return false;
        }
    }
    match generics {
        Some((owner, declared_bounds)) if !open.is_empty() => {
            !super::solve::solve_as_subtyping(
                ctx,
                &super::solve::Problem {
                    owner,
                    declared_bounds,
                    pairs: open,
                    return_target: None,
                    lower: Vec::new(),
                    exact: Vec::new(),
                    mode: crate::infer::CompletionMode::Full,
                    exceptions: Default::default(),
                },
            )
            .inconsistent
        }
        _ => true,
    }
}

/// §15.12.2: the first phase in which any candidate is applicable, with the
/// candidates applicable in it. `potential` marks the candidates that are
/// potentially applicable (§15.12.2.1), from [`potentially_applicable`]; an
/// empty mask admits every candidate.
pub(super) fn applicable_by_phase<'a, 'db>(
    ctx: &InferenceContext<'db>,
    lists: &'a [Candidate<'db>],
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    potential: &[Potential],
) -> Option<(Phase, Vec<&'a Candidate<'db>>)> {
    let (phase, applicable) = applicable_indices(ctx, lists, args, exprs, potential)?;
    Some((phase, applicable.into_iter().map(|i| &lists[i]).collect()))
}

/// [`applicable_by_phase`] as indices into `lists`.
fn applicable_indices<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    potential: &[Potential],
) -> Option<(Phase, Vec<usize>)> {
    let applies = |phase: Phase, i: usize| {
        // Each candidate's check is speculative work a newer revision makes
        // moot, so a stale request stops between candidates.
        ctx.db.unwind_if_revision_cancelled();
        potential.get(i).is_none_or(|p| p.in_phase(phase))
            && is_applicable(ctx, &lists[i], args, exprs, phase)
    };
    let (phase, applicable) = PHASES.into_iter().find_map(|phase| {
        let applicable: Vec<usize> = (0..lists.len()).filter(|&i| applies(phase, i)).collect();
        (!applicable.is_empty()).then_some((phase, applicable))
    })?;
    if super::flow::is_java(ctx) || phase == Phase::Variable {
        return Some((phase, applicable));
    }
    // Kotlin has no phases: a `vararg` function competes with the others by
    // the types its elements take.
    let competing: Vec<usize> = (0..lists.len())
        .filter(|&i| {
            applicable.contains(&i)
                || (takes_elements(ctx, &lists[i], args) && applies(Phase::Variable, i))
        })
        .collect();
    if competing.len() == applicable.len() {
        return Some((phase, applicable));
    }
    Some((Phase::Variable, competing))
}

/// Whether the Kotlin `vararg` function `candidate` takes each argument past
/// its other parameters as an element. An element type the call infers is
/// left out: a function that isn't generic is chosen before it.
fn takes_elements<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &Candidate<'db>,
    args: &[Type<'db>],
) -> bool {
    let Some((element, fixed)) = candidate.params.split_last() else {
        return false;
    };
    candidate.varargs
        && args.len() > fixed.len()
        && !element.has_type_param(ctx.db)
        && !matches!(element.kind(ctx.db), TypeKind::Array(_))
        && args[fixed.len()..]
            .iter()
            .all(|arg| SubtypeChecker::new(ctx.db, ctx.view).is_subtype(*arg, *element))
}

/// Whether a candidate's functional arguments can meet its parameters, by
/// how it is invoked (§15.12.2.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) struct Potential {
    /// With its parameters as declared: the strict and loose phases.
    fixed: bool,
    /// With a variable-arity candidate's parameters expanded to the
    /// arguments' number: the variable-arity phase.
    variable: bool,
}

impl Potential {
    /// Whether the candidate is potentially applicable in `phase`.
    fn in_phase(self, phase: Phase) -> bool {
        if phase == Phase::Variable {
            self.variable
        } else {
            self.fixed
        }
    }
}

/// §15.12.2.1: which candidates the lambda and method-reference arguments in
/// `args` leave potentially applicable, by phase. Phases are searched only
/// among these, so a candidate a functional argument can't meet never wins
/// an earlier phase. A variable-arity candidate is checked with its
/// parameters as declared for the strict and loose phases, which invoke it
/// with fixed arity, so a lambda against its trailing array leaves it out of
/// them, and expanded to the arguments' number for the variable-arity
/// phase: javac checks the lambda against the array in the first two
/// (`not.a.functional.intf`), and AssertJ's `extracting(Function<? super
/// ACTUAL, ?>...)` loses there to `extracting(Function<? super ACTUAL, T>)`.
/// When no candidate passes, which a classpath gap can cause, every
/// candidate is kept.
fn potentially_applicable<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
) -> Vec<Potential> {
    let shapes = lambda_compat_shapes(ctx, args);
    let results = result_shapes(ctx, args);
    if shapes.iter().all(Option::is_none) && results.iter().all(Vec::is_empty) {
        return Vec::new();
    }
    let matches = |params: &[Type<'db>], own_owner: Option<TypeId<'db>>| {
        lambda_shapes_match(ctx, &shapes, params, own_owner)
            && result_shapes_match(ctx, &results, params, own_owner)
    };
    let mask: Vec<Potential> = lists
        .iter()
        .map(|sig| {
            let own_owner = sig.type_params.as_ref().map(|tp| tp.owner);
            let params = &sig.params;
            let fixed = matches(params, own_owner);
            Potential {
                fixed,
                variable: if sig.varargs {
                    expanded_params(ctx, params, args.len())
                        .is_some_and(|expanded| matches(&expanded, own_owner))
                } else {
                    fixed
                },
            }
        })
        .collect();
    if mask.iter().any(|p| p.fixed || p.variable) {
        mask
    } else {
        Vec::new()
    }
}

/// JLS 15.12.2.1 for Java: a method-reference argument that leaves no
/// candidate of the argument count potentially applicable, because none of
/// its methods takes the parameters of the function type it is passed as,
/// makes the call find no method. javac reports several such candidates as
/// `cant.apply.symbols`, J11002, and a lone one by the reference
/// (`Resolve.MethodResolutionDiagHelper`'s compact form): an inexact one as
/// `incompatible.arg.types.in.mref`, J08034, from the arity check
/// `DeferredAttr` runs on it, and an exact one, pertinent to applicability,
/// as `invalid.mref`, J08010. A lambda argument's fault is the congruence
/// check's (ADR-0539), so a lambda alone reports nothing here. Returns
/// whether it reported.
fn report_no_potentially_applicable<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> bool {
    if !super::flow::is_java(ctx) {
        return false;
    }
    let shapes = lambda_compat_shapes(ctx, args);
    // The arity faults of method-reference arguments against `params`.
    let mref_faults = |params: &[Type<'db>]| -> Vec<(ExprId<'db>, usize)> {
        args.iter()
            .zip(params)
            .filter(|&(&arg, _)| {
                matches!(ctx.bwsm.body.exprs[arg], vlie_hir::Expr::MethodRef { .. })
            })
            .filter_map(|(&arg, &param)| {
                let (sam_params, _) = super::func::extract_sam_signature(param, ctx)?;
                (super::func::method_ref_admits_arity(ctx, arg, sam_params.len()) == Some(false))
                    .then_some((arg, sam_params.len()))
            })
            .collect()
    };
    let fitting: Vec<&Candidate<'db>> = lists
        .iter()
        .filter(|sig| sig.takes_arity(args.len()))
        .collect();
    let params_of = |sig: &Candidate<'db>| -> Vec<Type<'db>> {
        if sig.varargs {
            expanded_params(ctx, &sig.params, args.len()).unwrap_or_else(|| sig.params.clone())
        } else {
            sig.params.clone()
        }
    };
    // Every candidate of the argument count must fail by a functional
    // argument's own shape; one that doesn't is selection's to judge.
    let none_potentially_applicable = !fitting.is_empty()
        && fitting.iter().all(|sig| {
            !lambda_shapes_match(
                ctx,
                &shapes,
                &params_of(sig),
                sig.type_params.as_ref().map(|tp| tp.owner),
            )
        });
    if !none_potentially_applicable {
        return false;
    }
    // An implicitly typed lambda argument whose body is neither void- nor
    // value-compatible (JLS 15.27.2), with the function types it is checked
    // against, by the candidates' parameter at its position.
    let neither_compatible = |sig: &Candidate<'db>| -> Vec<(usize, Type<'db>)> {
        let params = params_of(sig);
        args.iter()
            .enumerate()
            .zip(&shapes)
            .filter(|(_, shape)| shape.as_ref().is_some_and(|s| !s.value_ok && !s.void_ok))
            .filter(|((_, arg), _)| super::func::lambda_is_implicitly_typed(ctx, **arg))
            .filter_map(|((i, _), _)| params.get(i).map(|p| (i, *p)))
            .filter(|(_, p)| {
                super::func::extract_sam_signature(*p, ctx)
                    .is_some_and(|(_, ret)| !crate::kotlin_view::is_unit(ctx.db, ret))
            })
            .collect()
    };
    let diagnostic = match fitting.as_slice() {
        [only] => {
            // javac reports the first argument that fails, a lambda or a
            // method reference.
            let first_mref = mref_faults(&params_of(only))
                .first()
                .and_then(|&(arg, _)| args.iter().position(|&a| a == arg));
            if let Some((index, param)) = lambda_arity_fault(ctx, args, &shapes, &params_of(only))
                && first_mref.is_none_or(|m| index < m)
            {
                report_lambda_arity_fault(
                    ctx,
                    expr_id,
                    method_name,
                    lists.len() == 1,
                    args,
                    arg_types,
                    index,
                    param,
                );
                return true;
            }
            // An exact method reference whose method doesn't take the
            // function type's parameters makes the lone candidate
            // inapplicable, which javac reports at the call as
            // `cant.apply.symbol` with the reference's `invalid.mref`
            // (`Resolve`, JLS 15.12.2.2).
            if first_mref.is_none()
                && let Some((index, param)) =
                    exact_method_ref_fault(ctx, args, &shapes, &params_of(only))
            {
                report_exact_method_ref_fault(
                    ctx,
                    expr_id,
                    method_name,
                    lists.len() == 1,
                    args,
                    arg_types,
                    (index, param),
                );
                return true;
            }
            let Some(&(arg, arity)) = mref_faults(&params_of(only)).first() else {
                // javac checks a lone candidate's neither-compatible lambda
                // against its function type (J10007 and, at the lambda,
                // J08009, from the congruence check); when the function
                // type's result names one of a generic candidate's own type
                // variables, the failure names an inference variable, so its
                // compact form keeps `cant.apply.symbol` at the call
                // (`Resolve`'s `inferArgMismatchTemplate` rewrites only
                // `no.conforming.assignment.exists`), and the lambda's fault
                // is that report, not one at the lambda.
                let names_variable = |param: Type<'db>| {
                    only.own_type_params().is_some_and(|(owner, _)| {
                        super::func::extract_sam_signature(param, ctx)
                            .is_some_and(|(_, ret)| ret.mentions_type_param_of(ctx.db, owner))
                    })
                };
                let Some(&(index, param)) = neither_compatible(only)
                    .first()
                    .filter(|(_, param)| names_variable(*param))
                else {
                    return false;
                };
                ctx.lone_candidate_lambdas.remove(&args[index]);
                let printer = ctx.type_printer();
                let diagnostic = vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::ArgumentTypeMismatch,
                    ctx.expr_diagnostic_range(expr_id),
                    [
                        smol_str::SmolStr::new((index + 1).to_string()),
                        smol_str::SmolStr::new(method_name),
                        smol_str::SmolStr::new(printer.display_type(param)),
                        smol_str::SmolStr::new("a lambda neither void- nor value-compatible"),
                    ],
                );
                ctx.in_progress.diagnostics.push(diagnostic);
                return true;
            };
            let name = match &ctx.bwsm.body.exprs[arg] {
                vlie_hir::Expr::MethodRef { method_name, .. } => method_name.to_string(),
                _ => return false,
            };
            let range = ctx.expr_diagnostic_range(arg);
            if super::func::method_ref_is_exact(ctx, arg)
                && let Some(owner) = super::func::method_ref_owner_name(ctx, arg)
            {
                vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::MethodReferenceNotApplicable,
                    range,
                    [smol_str::SmolStr::new(&name), smol_str::SmolStr::new(owner)],
                )
            } else {
                vlie_common::Diagnostic::with_args(
                    vlie_common::DiagnosticKind::MethodReferenceArityMismatch,
                    range,
                    [
                        smol_str::SmolStr::new(&name),
                        smol_str::SmolStr::new(arity.to_string()),
                    ],
                )
            }
        }
        _ => {
            // javac reports a neither-compatible lambda once, from the
            // structural check it runs against a candidate whose function
            // type returns a value (`DeferredAttr`), whichever candidate
            // selection then types it against.
            let mut reported: Vec<usize> = Vec::new();
            for sig in &fitting {
                for (index, _) in neither_compatible(sig) {
                    if !reported.contains(&index) {
                        reported.push(index);
                    }
                }
            }
            let bodies: Vec<rowan::TextRange> = reported
                .iter()
                .filter_map(|&index| match ctx.bwsm.body.exprs[args[index]] {
                    vlie_hir::Expr::Lambda { body, .. } => Some(ctx.expr_diagnostic_range(body)),
                    _ => None,
                })
                .collect();
            let call = no_applicable_overload(ctx, expr_id, method_name, args, arg_types);
            for range in bodies {
                ctx.in_progress
                    .diagnostics
                    .push(vlie_common::Diagnostic::new(
                        vlie_common::DiagnosticKind::LambdaBodyNeitherValueNorVoidCompatible,
                        range,
                    ));
            }
            call
        }
    };
    ctx.in_progress.diagnostics.push(diagnostic);
    true
}

/// Reports an exact method reference argument at `index` whose method
/// doesn't take the parameters of the function type of `param`, as javac
/// does: in the compact form, its `cant.apply.symbol` rewritten to the
/// reference's own `prob.found.req` with `invalid.mref` (J08010) at the
/// reference; in the verbose form, `cant.apply.symbol` (J11003) at the
/// invocation for a lone candidate and `cant.apply.symbols` (J11002) for an
/// overload set (`Resolve.MethodResolutionDiagHelper`, ADR-0586). The
/// argument comes as its index, its parameter and how it fails, from
/// [`exact_method_ref_fault`].
fn report_exact_method_ref_fault<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lone: bool,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    (index, param): (usize, Type<'db>),
) {
    let arg = args[index];
    let vlie_hir::Expr::MethodRef {
        method_name: referenced,
        ..
    } = &ctx.bwsm.body.exprs[arg]
    else {
        return;
    };
    let referenced = referenced.clone();
    if compact_method_diags(ctx) {
        let owner = super::func::method_ref_owner_name(ctx, arg).unwrap_or_default();
        let range = ctx.expr_diagnostic_range(arg);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::MethodReferenceNotApplicable,
                range,
                [
                    smol_str::SmolStr::new(&referenced),
                    smol_str::SmolStr::new(owner),
                ],
            ));
        report_anonymous_constructor_echo(ctx, expr_id, method_name, args, arg_types);
        return;
    }
    if !lone {
        let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, arg_types);
        ctx.in_progress.diagnostics.push(diagnostic);
        return;
    }
    let range = match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir::Expr::New { .. } | vlie_hir::Expr::NewAnonymous { .. } => {
            ctx.creation_head_range(expr_id)
        }
        _ => ctx.invocation_range(expr_id),
    };
    let shown = ctx.type_printer().display_type(param);
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::ArgumentTypeMismatch,
            range,
            [
                smol_str::SmolStr::new((index + 1).to_string()),
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(format!("'::{referenced}'")),
            ],
        ));
}

/// The first exact method reference argument whose method doesn't take the
/// parameters of the function type of its parameter in `params`, with its
/// index and that parameter (JLS 15.12.2.2, 18.2.1).
fn exact_method_ref_fault<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    shapes: &[Option<LambdaShape<'db>>],
    params: &[Type<'db>],
) -> Option<(usize, Type<'db>)> {
    args.iter()
        .zip(shapes)
        .zip(params)
        .enumerate()
        .find_map(|(index, ((_, shape), param))| {
            let exact = shape.as_ref()?.exact.as_ref()?;
            let (sam_params, _) = super::func::extract_sam_signature(*param, ctx)?;
            (!exact_method_ref_meets(ctx, exact, &sam_params)).then_some((index, *param))
        })
}

/// The first lambda argument whose number of parameters the function type of
/// its parameter in `params` doesn't take, with its index and that
/// parameter, which makes the candidate not potentially applicable (JLS
/// 15.12.2.1). A lambda with a parameter the parser couldn't read is never
/// judged, as javac leaves an erroneous lambda unchecked.
fn lambda_arity_fault<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    shapes: &[Option<LambdaShape<'db>>],
    params: &[Type<'db>],
) -> Option<(usize, Type<'db>)> {
    args.iter()
        .zip(shapes)
        .zip(params)
        .enumerate()
        .find_map(|(index, ((&arg, shape), &param))| {
            let vlie_hir::Expr::Lambda { params: lambda, .. } = &ctx.bwsm.body.exprs[arg] else {
                return None;
            };
            if lambda
                .iter()
                .any(|&p| matches!(ctx.bwsm.body.pats[p], vlie_hir::Pat::Missing))
            {
                return None;
            }
            let (sam_params, _) = super::func::extract_sam_signature(param, ctx)?;
            (!shape.as_ref()?.arity.admits(ctx, sam_params.len())).then_some((index, param))
        })
}

/// A lone candidate a lambda argument rules out by its number of
/// parameters. javac's `Resolve` reports `cant.apply.symbol` with
/// `no.conforming.assignment.exists: incompatible.arg.types.in.lambda` at the
/// invocation, which its compact form rewrites to `prob.found.req` at the
/// lambda (`MethodResolutionDiagHelper.rewrite`), J08026 here, and for an
/// anonymous class creation echoes at the creation (ADR-0586). In the
/// verbose and raw forms one candidate is J11003 at the invocation, and an
/// overload set of which only this candidate takes as many arguments is
/// `cant.apply.symbols`, J11002.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn report_lambda_arity_fault<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lone: bool,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
    index: usize,
    param: Type<'db>,
) {
    let shown = ctx.type_printer().display_type(param);
    if compact_method_diags(ctx) {
        let range = ctx.expr_diagnostic_range(args[index]);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::LambdaParameterTypesMismatch,
                range,
                [smol_str::SmolStr::new(shown)],
            ));
        report_anonymous_constructor_echo(ctx, expr_id, method_name, args, arg_types);
        return;
    }
    if !lone {
        let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, arg_types);
        ctx.in_progress.diagnostics.push(diagnostic);
        return;
    }
    let range = match &ctx.bwsm.body.exprs[expr_id] {
        vlie_hir::Expr::New { .. } | vlie_hir::Expr::NewAnonymous { .. } => {
            ctx.creation_head_range(expr_id)
        }
        _ => ctx.invocation_range(expr_id),
    };
    let arity = match &ctx.bwsm.body.exprs[args[index]] {
        vlie_hir::Expr::Lambda { params, .. } => params.len(),
        _ => 0,
    };
    ctx.in_progress
        .diagnostics
        .push(vlie_common::Diagnostic::with_args(
            vlie_common::DiagnosticKind::ArgumentTypeMismatch,
            range,
            [
                smol_str::SmolStr::new((index + 1).to_string()),
                smol_str::SmolStr::new(method_name),
                smol_str::SmolStr::new(shown),
                smol_str::SmolStr::new(format!("a lambda taking {arity} parameter(s)")),
            ],
        ));
}

/// J11002 for a call whose candidates functional arguments rule out.
fn no_applicable_overload<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> vlie_common::Diagnostic {
    vlie_common::Diagnostic::with_args(
        vlie_common::DiagnosticKind::NoApplicableOverload,
        ctx.expr_diagnostic_range(expr_id),
        [
            smol_str::SmolStr::new(method_name),
            smol_str::SmolStr::new(shown_arguments(ctx, args, arg_types)),
        ],
    )
}

/// The arguments of a call as its diagnostics show them, each by its type.
/// A functional argument has no type of its own here, so it reads as what
/// it is written as.
fn shown_arguments<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
    arg_types: &[Type<'db>],
) -> String {
    let printer = ctx.type_printer();
    args.iter()
        .zip(arg_types)
        .map(|(&a, t)| match &ctx.bwsm.body.exprs[a] {
            vlie_hir::Expr::MethodRef { method_name, .. } => format!("::{method_name}"),
            vlie_hir::Expr::Lambda { .. } => "lambda".to_string(),
            _ => printer.display_type(*t),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// A variable-arity candidate's parameters with the trailing array spread
/// into its element type until there are `arity` of them.
fn expanded_params<'db>(
    ctx: &InferenceContext<'db>,
    params: &[Type<'db>],
    arity: usize,
) -> Option<Vec<Type<'db>>> {
    let (last, fixed) = params.split_last()?;
    let TypeKind::Array(element) = last.kind(ctx.db) else {
        return None;
    };
    let mut expanded = fixed.to_vec();
    expanded.resize(arity.max(fixed.len()), *element);
    Some(expanded)
}

/// The candidates of `lists` a Java call may use, when some of them are
/// members it may not use and some are: `None` otherwise, as for Kotlin,
/// whose visibility rules are its own.
fn accessible_sigs<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
) -> Option<Vec<Candidate<'db>>> {
    if !super::flow::is_java(ctx) {
        return None;
    }
    let accessible: Vec<Candidate<'db>> =
        lists.iter().filter(|sig| sig.accessible).cloned().collect();
    (!accessible.is_empty() && accessible.len() < lists.len()).then_some(accessible)
}

/// J11002 at a call none of whose applicable candidates is accessible, when
/// an inaccessible applicable candidate stands beside an inapplicable one or
/// beside another inaccessible applicable one: javac's `Resolve.selectBest`
/// folds each access error into the set of inapplicable candidates it
/// reports as `cant.apply.symbols` (JDK-8255968), and reports
/// `report.access` (J04001) only for a lone inaccessible applicable
/// candidate. The access error already recorded for the call is withdrawn,
/// as javac's is replaced. Whether this reported.
fn report_inaccessible_beside_inapplicable<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    method_name: &str,
    lists: &[Candidate<'db>],
    args: &[ExprId<'db>],
    arg_tys: &[InferTy<'db>],
) -> bool {
    if !matches!(ctx.bwsm.body.exprs[expr_id], vlie_hir::Expr::Call { .. })
        || lists.iter().all(|sig| sig.accessible)
    {
        return false;
    }
    let arg_types: Vec<Type<'db>> = arg_tys.iter().map(|t| arg_type(ctx, t)).collect();
    if arg_types
        .iter()
        .chain(lists.iter().flat_map(|sig| sig.params.iter()))
        .any(|t| t.has_error(ctx.db))
    {
        return false;
    }
    let potential = potentially_applicable(ctx, lists, args);
    let arg_types = pertinent_arg_types(ctx, &arg_types, args);
    // javac's resolution moves on to the next phase while the best so far is
    // an error, an access error included (`Resolve.lookupMethod`), so an
    // accessible candidate applicable in any phase wins.
    let accessible_applies = PHASES.into_iter().any(|phase| {
        lists.iter().enumerate().any(|(i, sig)| {
            sig.accessible
                && potential.get(i).is_none_or(|p| p.in_phase(phase))
                && is_applicable(ctx, sig, &arg_types, args, phase)
        })
    });
    if accessible_applies {
        return false;
    }
    let applicable = applicable_by_phase(ctx, lists, &arg_types, args, &potential)
        .map(|(_, applicable)| applicable)
        .unwrap_or_default();
    let range = ctx.expr_diagnostic_range(expr_id);
    let withdraw_access_error = |ctx: &mut InferenceContext<'db>| {
        ctx.in_progress.diagnostics.retain(|d| {
            !(d.kind == vlie_common::DiagnosticKind::InaccessibleMember && d.range == range)
        });
    };
    // javac checks access only of an applicable method, so with none
    // applicable the call is reported by its arguments alone.
    if applicable.is_empty() {
        withdraw_access_error(ctx);
        return false;
    }
    // The compact form leaves out each candidate that takes another number
    // of arguments, so a lone inaccessible candidate of the call's arity
    // keeps its access error (`cant.apply.symbol` with `report.access`).
    let compared = if compact_method_diags(ctx) {
        lists
            .iter()
            .filter(|sig| sig.takes_arity(args.len()))
            .count()
    } else {
        lists.len()
    };
    if applicable.len() < 2 && applicable.len() == compared {
        return false;
    }
    withdraw_access_error(ctx);
    let diagnostic = no_applicable_overload(ctx, expr_id, method_name, args, &arg_types);
    ctx.in_progress.diagnostics.push(diagnostic);
    true
}

/// Whether the code under inference may use `candidate`, a member of some
/// class, by its declared access (JLS 6.6).
pub(super) fn member_accessible<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    match candidate {
        ResolvedName::Member {
            owner,
            member_index,
        } => ctx
            .type_decl(*owner)
            .member(ctx.db, *member_index)
            .is_none_or(|m| !super::resolve::member_access_denied(ctx, *owner, m.visibility)),
        _ => true,
    }
}

/// The argument types applicability tests: a Java argument that meets a
/// formal by its form ([`met_by_form`]), a lambda, a method reference, a
/// generic invocation whose inference stays open, or a conditional or
/// `switch` expression with one of those among its results, gives the
/// absorbing `Error` type here, because it has no type of its own before a
/// method is chosen (JLS 15.12.2.2); [`potentially_applicable`] and
/// [`is_applicable`] read its form instead.
fn pertinent_arg_types<'db>(
    ctx: &InferenceContext<'db>,
    arg_types: &[Type<'db>],
    args: &[ExprId<'db>],
) -> Vec<Type<'db>> {
    if !super::flow::is_java(ctx) || args.len() != arg_types.len() {
        return arg_types.to_vec();
    }
    arg_types
        .iter()
        .zip(args)
        .map(|(ty, &arg)| {
            if met_by_form(ctx, arg) {
                Type::new_error(ctx.db)
            } else {
                *ty
            }
        })
        .collect()
}

/// The most specific of `applicable` (§15.12.2.5). A Java invocation takes
/// the one choice [`java_most_specific`] finds where there is one. Otherwise
/// a later candidate replaces the current best only on a strict, asymmetric
/// win, so ties keep declaration order — two same-shaped zero-parameter
/// overloads are each "more specific" than the other — and of two mutually
/// more specific candidates the one that isn't abstract wins. The winner's
/// position in `applicable`.
fn most_specific<'db>(
    ctx: &InferenceContext<'db>,
    phase: Phase,
    applicable: &[&Candidate<'db>],
    args: &[ExprId<'db>],
) -> Option<usize> {
    if super::flow::is_java(ctx)
        && let Some(best) = java_most_specific(ctx, phase, applicable, args)
    {
        return Some(best);
    }
    let mut best = 0;
    for (i, &candidate) in applicable.iter().enumerate().skip(1) {
        let current = applicable[best];
        if !more_specific(ctx, candidate, current, phase, args) {
            continue;
        }
        if !more_specific(ctx, current, candidate, phase, args)
            || (current.is_abstract && !candidate.is_abstract)
            || kotlin_specificity_rank(candidate) < kotlin_specificity_rank(current)
        {
            best = i;
        }
    }
    (!applicable.is_empty()).then_some(best)
}

/// Whether the candidate is an abstract method: declared `abstract`, or an
/// interface method with no `default`, `static` or `private` body.
pub(super) fn is_abstract_member<'db>(
    ctx: &InferenceContext<'db>,
    candidate: &ResolvedName<'db>,
) -> bool {
    let ResolvedName::Member {
        owner,
        member_index,
    } = candidate
    else {
        return false;
    };
    let decl = ctx.type_decl(*owner);
    let Some(member) = decl.member(ctx.db, *member_index) else {
        return false;
    };
    let m = member.modifiers;
    m.contains(vlie_def::Modifiers::ABSTRACT)
        || (decl.kind(ctx.db).is_interface_like()
            && !m.contains(vlie_def::Modifiers::DEFAULT)
            && !m.contains(vlie_def::Modifiers::STATIC)
            && member.visibility != vlie_def::Visibility::Private)
}

/// §15.12.2.5: for an explicitly typed lambda or an exact method reference
/// `arg`, the functional interface `sa` is more specific than the unrelated
/// `sb` when their function types take as many parameters and `sb` returns
/// `void`, or both return values and `sa`'s is a subtype of `sb`'s. So
/// `() -> assertThrows(...)` takes the `ThrowingSupplier<T>` overload over the
/// `Executable` one. Java only.
fn functional_more_specific<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    sa: Type<'db>,
    sb: Type<'db>,
) -> bool {
    if !pertinent_functional_arg(ctx, arg) {
        return false;
    }
    // javac compares function types only for unrelated functional interfaces
    // (`Resolve.MostSpecificCheckContext.unrelatedFunctionalInterfaces`, JLS
    // 15.12.2.5): of a subinterface and its superinterface, subtyping alone
    // decides, so netty's `channelFactory(io.netty.channel.ChannelFactory)`
    // beats the deprecated `channelFactory(io.netty.bootstrap.ChannelFactory)`
    // its parameter extends.
    if related_interfaces(ctx.db, ctx.view, sa, sb) {
        return false;
    }
    let (Some((params_a, ret_a)), Some((params_b, ret_b))) = (
        super::func::extract_sam_signature(sa, ctx),
        super::func::extract_sam_signature(sb, ctx),
    ) else {
        return false;
    };
    if params_a.len() != params_b.len() {
        return false;
    }
    match (ret_a.kind(ctx.db), ret_b.kind(ctx.db)) {
        (_, TypeKind::Unit) => true,
        (TypeKind::Unit, _) => false,
        _ => mixed_result_more_specific(ctx, arg, ret_a, ret_b).unwrap_or_else(|| {
            SubtypeChecker::with_rigid(
                ctx.db,
                ctx.view,
                super::resolve::rigid_type_param_owners(ctx).clone(),
            )
            .is_subtype_or_primitive_widening(ret_a, ret_b)
        }),
    }
}

/// §15.12.2.5 for an explicitly typed lambda or an exact method reference
/// `arg` whose two function types return a primitive and a reference: the
/// one returning what `arg`'s results are, primitives or references, is the
/// more specific. An exact method reference's result is the referenced
/// method's declared one, so spring's `selectMethods(type,
/// this::isExchangeMethod)`, with a `boolean` method, takes the
/// `MethodFilter` overload over `MetadataLookup<T>`. A lambda's results are
/// its expression body or the values its `return`s give: the primitive
/// function type wins when each is a standalone expression of a primitive
/// type, the reference one when each is a standalone expression of a
/// reference type or a poly expression, so `(String s) -> 1` takes
/// `ToIntFunction<String>` over `Function<String, Integer>`; a lambda with
/// results of both kinds makes neither more specific. `None` when both
/// function types return primitives or both references, or a result's type
/// isn't known.
fn mixed_result_more_specific<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    ret_a: Type<'db>,
    ret_b: Type<'db>,
) -> Option<bool> {
    let primitive = |t: Type<'db>| matches!(t.kind(ctx.db), TypeKind::Primitive(_));
    if primitive(ret_a) == primitive(ret_b) {
        return None;
    }
    let results_primitive = match &ctx.bwsm.body.exprs[arg] {
        vlie_hir::Expr::MethodRef { .. } => {
            super::func::exact_method_ref_result(ctx, arg).is_some_and(primitive)
        }
        vlie_hir::Expr::Lambda { body, .. } => {
            let values = match ctx.bwsm.body.exprs[*body] {
                vlie_hir::Expr::Block { .. } => {
                    let mut values = Vec::new();
                    collect_returned_values(ctx, *body, &mut values);
                    values
                }
                _ => vec![*body],
            };
            let kinds = values
                .into_iter()
                .map(|value| standalone_primitive_result(ctx, value))
                .collect::<Option<Vec<bool>>>()?;
            match kinds.as_slice() {
                [] => return None,
                _ if kinds.iter().all(|k| *k) => true,
                _ if kinds.iter().all(|k| !*k) => false,
                _ => return Some(false),
            }
        }
        _ => return None,
    };
    Some(results_primitive == primitive(ret_a))
}

/// Whether the lambda result `value` is a standalone expression of a
/// primitive type (`Some(true)`) or a standalone expression of a reference
/// type or a poly expression (`Some(false)`), as JLS 15.12.2.5 reads a
/// lambda's results; `None` when its type isn't known. A poly expression's
/// type is never primitive: a generic method's result is a reference, and a
/// conditional of primitive operands is a standalone one (JLS 15.25).
fn standalone_primitive_result<'db>(
    ctx: &InferenceContext<'db>,
    value: ExprId<'db>,
) -> Option<bool> {
    if matches!(
        ctx.bwsm.body.exprs[value],
        vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
    ) {
        return Some(false);
    }
    match ctx.expr_ty(value) {
        InferTy::IntLiteral
        | InferTy::LongLiteral
        | InferTy::FloatLiteral
        | InferTy::DoubleLiteral => Some(true),
        InferTy::Var(_) => None,
        InferTy::Resolved(ty) => match ty.kind(ctx.db) {
            TypeKind::Primitive(_) => Some(true),
            TypeKind::Error | TypeKind::Unit => None,
            _ => Some(false),
        },
    }
}

/// Whether `arg` is a Java explicitly typed lambda or exact method reference,
/// the arguments §15.12.2.5 compares functional interfaces for.
fn pertinent_functional_arg<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    if !super::flow::is_java(ctx) {
        return false;
    }
    match &ctx.bwsm.body.exprs[arg] {
        // A `var` parameter is implicitly typed (JLS 15.27.1).
        vlie_hir::Expr::Lambda { param_types, .. } => param_types
            .iter()
            .all(|t| t.as_ref().is_some_and(|t| !t.is_var())),
        vlie_hir::Expr::MethodRef { .. } => super::func::method_ref_is_exact(ctx, arg),
        _ => false,
    }
}

/// Whether one of `a` and `b` names the other's class among its supertypes,
/// type arguments aside.
fn related_interfaces<'db>(
    db: &'db dyn vlie_salsa::Db,
    view: vlie_def::ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> bool {
    let (TypeKind::Applied { base: base_a, .. }, TypeKind::Applied { base: base_b, .. }) =
        (a.kind(db), b.kind(db))
    else {
        return true;
    };
    let reaches = |from: Type<'db>, to: TypeId<'db>| {
        crate::supertypes::parameterized_supertypes(db, view, from)
            .iter()
            .any(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if *base == to))
    };
    base_a == base_b || reaches(a, *base_b) || reaches(b, *base_a)
}

/// Kotlin overload resolution prefers fixed arity, then fewer omitted
/// default arguments, when the candidates are otherwise equally specific.
fn kotlin_specificity_rank(candidate: &Candidate<'_>) -> (bool, usize) {
    candidate
        .kotlin_mapping
        .map_or((candidate.varargs, 0), |mapping| {
            (mapping.varargs, mapping.omitted_defaults)
        })
}

/// Whether the applicable set has a single most specific member
/// (§15.12.2.5). A Java invocation asks [`java_most_specific`].
///
/// For Kotlin, candidates with identical parameter lists and variable arity
/// are collapsed first. Distinct overloads whose signatures become identical
/// through argument mapping still compete. Equivalent library extensions
/// can share a signature when receiver and parameter specificity tie.
fn has_unique_most_specific<'db>(
    ctx: &InferenceContext<'db>,
    phase: Phase,
    applicable: &[&Candidate<'db>],
    args: &[ExprId<'db>],
) -> bool {
    if super::flow::is_java(ctx) {
        return java_most_specific(ctx, phase, applicable, args).is_some();
    }
    let library_extension = |candidate: &Candidate<'db>| {
        super::extension::library_value_parameters(ctx, &candidate.name).is_some()
    };
    let mut distinct: Vec<&Candidate<'db>> = Vec::new();
    for cand in applicable {
        if !distinct.iter().any(|d| {
            kotlin_specificity_rank(d).0 == kotlin_specificity_rank(cand).0
                && d.params == cand.params
                && (d.name == cand.name
                    || (d.kotlin_mapping.is_none() && cand.kotlin_mapping.is_none())
                    || (kotlin_specificity_rank(d) == kotlin_specificity_rank(cand)
                        && library_extension(d)
                        && library_extension(cand)
                        && more_specific(ctx, d, cand, phase, args)
                        && more_specific(ctx, cand, d, phase, args)))
        }) {
            distinct.push(cand);
        }
    }
    let dominators = distinct
        .iter()
        .enumerate()
        .filter(|(i, sig)| {
            distinct.iter().enumerate().all(|(j, other)| {
                // Mutually specific overloads are ranked by vararg and
                // omitted defaults.
                *i == j
                    || (more_specific(ctx, sig, other, phase, args)
                        && !(kotlin_specificity_rank(sig) > kotlin_specificity_rank(other)
                            && more_specific(ctx, other, sig, phase, args)))
            })
        })
        .count();
    dominators == 1
}

/// The position in `applicable` of the one method a Java invocation selects
/// among them (JLS 15.12.2.5), `None` when the call is ambiguous.
///
/// Of the maximally specific candidates, each more specific than every
/// other, javac folds each into the choice so far ([`Tie`]): one that wins
/// against every method of an ambiguity replaces it, one that loses against
/// none joins it. An ambiguity of several abstract methods is still one
/// choice when [`merge_abstracts`] merges it. So `m(T)` and `m(String)` of a
/// `C<String>` are ambiguous, and `m(List)` and `<T> m(List<T>)` inherited
/// from two interfaces are one choice.
fn java_most_specific<'db>(
    ctx: &InferenceContext<'db>,
    phase: Phase,
    applicable: &[&Candidate<'db>],
    args: &[ExprId<'db>],
) -> Option<usize> {
    let maximal: Vec<usize> = (0..applicable.len())
        .filter(|&i| {
            applicable
                .iter()
                .enumerate()
                .all(|(j, other)| i == j || more_specific(ctx, applicable[i], other, phase, args))
        })
        .collect();
    let (&first, rest) = maximal.split_first()?;
    let mut chosen: Vec<usize> = vec![first];
    for &next in rest {
        let ties: Vec<Tie> = chosen
            .iter()
            .map(|&c| tie(ctx, applicable[next], applicable[c]))
            .collect();
        if ties.iter().all(|t| *t == Tie::First) {
            chosen = vec![next];
        } else if !ties.iter().all(|t| *t == Tie::Second) {
            chosen.push(next);
        }
    }
    match chosen.as_slice() {
        [only] => Some(*only),
        _ => merge_abstracts(ctx, applicable, &chosen),
    }
}

/// Which of two maximally specific Java candidates JLS 15.12.2.5 picks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Tie {
    /// The first.
    First,
    /// The second.
    Second,
    /// Neither: the call is ambiguous between them.
    Neither,
}

/// [`Tie`] for the maximally specific Java candidates `a` and `b`, as
/// javac's `Resolve.mostSpecific` decides it: the same method reached twice
/// is one choice, and of two whose signatures are override-equivalent (JLS
/// 8.4.2) the one that overrides or hides the other wins, else the one that
/// isn't abstract. Two methods whose signatures aren't override-equivalent,
/// two concrete ones and two abstract ones tie.
fn tie<'db>(ctx: &InferenceContext<'db>, a: &Candidate<'db>, b: &Candidate<'db>) -> Tie {
    if a.name == b.name {
        return Tie::First;
    }
    if !override_equivalent(ctx, a, b) {
        return Tie::Neither;
    }
    if overrides(ctx, a, b) {
        return Tie::First;
    }
    if overrides(ctx, b, a) {
        return Tie::Second;
    }
    match (a.is_abstract, b.is_abstract) {
        (true, false) => Tie::Second,
        (false, true) => Tie::First,
        _ => Tie::Neither,
    }
}

/// The position in `applicable` of the one of several tied abstract Java
/// methods, at `tied`, JLS 15.12.2.5 selects (javac's
/// `Types.mergeAbstracts`): every one abstract and of one declared
/// erasure, the one whose signature is a subsignature of every other's and
/// whose return type is more specific than each other's, first by
/// [`ReturnCheck::Subtype`], then by [`ReturnCheck::Substitutable`]. `None`
/// leaves the call ambiguous: `m(T)` of `I<String>` and `m(String)` of `J`,
/// both inherited by `K`, are erased to `m(Object)` and `m(String)`. The
/// selected method throws what each tied one allows, which the exception
/// check reads from the receiver's other abstract methods.
fn merge_abstracts<'db>(
    ctx: &InferenceContext<'db>,
    applicable: &[&Candidate<'db>],
    tied: &[usize],
) -> Option<usize> {
    if !tied.iter().all(|&c| applicable[c].is_abstract) {
        return None;
    }
    let declared_erasure = |c: &Candidate<'db>| -> Option<Vec<Type<'db>>> {
        let declared = Candidate::of(ctx, &c.name, Site::Declared)?;
        Some(
            declared
                .params
                .iter()
                .map(|p| erasure(ctx, *p).with_nullability_stripped(ctx.db))
                .collect(),
        )
    };
    let (&first, rest) = tied.split_first()?;
    let erased = declared_erasure(applicable[first])?;
    for &c in rest {
        if declared_erasure(applicable[c])? != erased {
            return None;
        }
    }
    [ReturnCheck::Subtype, ReturnCheck::Substitutable]
        .into_iter()
        .find_map(|check| {
            tied.iter().copied().find(|&s| {
                tied.iter().all(|&s2| {
                    let (a, b) = (applicable[s], applicable[s2]);
                    s == s2 || (subsignature(ctx, a, b) && return_more_specific(ctx, a, b, check))
                })
            })
        })
}

/// How [`merge_abstracts`] compares two return types, javac's
/// `Types.MostSpecificReturnCheck`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ReturnCheck {
    /// The same type, or two reference types of which the first is a
    /// subtype of the second.
    Subtype,
    /// Return-type-substitutable (JLS 8.4.5): the same type, or two
    /// reference types the first assignable to the second, against the
    /// second's erasure when the signatures differ.
    Substitutable,
}

/// Whether the return type of `s` is more specific than that of `s2` by
/// `check`, `s2`'s type parameters renamed to those of `s` by position.
fn return_more_specific<'db>(
    ctx: &InferenceContext<'db>,
    s: &Candidate<'db>,
    s2: &Candidate<'db>,
    check: ReturnCheck,
) -> bool {
    let strip = |t: Type<'db>| t.with_nullability_stripped(ctx.db);
    let t = strip(s.result.probe());
    let renamed = strip(rename_type_params(ctx, s2, s, s2.result.probe()));
    let other = match check {
        ReturnCheck::Subtype => renamed,
        ReturnCheck::Substitutable
            if same_args(
                ctx,
                &MethodSignature::of(ctx, s),
                &MethodSignature::of(ctx, s2),
            ) =>
        {
            renamed
        }
        ReturnCheck::Substitutable => strip(erasure(ctx, s2.result.probe())),
    };
    if t == other {
        return true;
    }
    let primitive =
        |t: Type<'db>| matches!(t.kind(ctx.db), TypeKind::Primitive(_) | TypeKind::Unit);
    if primitive(t) || primitive(other) {
        return false;
    }
    let mut checker = SubtypeChecker::new(ctx.db, ctx.view);
    match check {
        ReturnCheck::Subtype => checker.is_subtype(t, other),
        ReturnCheck::Substitutable => checker.is_assignable(t, other),
    }
}

/// `t`, a type of the candidate `from`, with `from`'s own type parameters
/// renamed to those of `to` by position; `t` itself unless both are generic
/// with as many type parameters.
fn rename_type_params<'db>(
    ctx: &InferenceContext<'db>,
    from: &Candidate<'db>,
    to: &Candidate<'db>,
    t: Type<'db>,
) -> Type<'db> {
    match (&from.type_params, &to.type_params) {
        (Some(f), Some(o)) if f.names.len() == o.names.len() => {
            let positional: Vec<Type<'db>> = (0..o.names.len() as u16)
                .map(|index| {
                    Type::new(
                        ctx.db,
                        TypeKind::TypeParam {
                            owner: o.owner,
                            index,
                        },
                        Nullability::NotNull,
                    )
                })
                .collect();
            super::call::substitute_type_params(ctx, f.owner, t, &positional)
        }
        _ => t,
    }
}

/// A Java candidate's signature as JLS 8.4.2 compares it: its own type
/// parameters with their bounds, and its parameter types, read with the
/// receiver's type arguments (javac's `Types.memberType`). A nullness
/// annotation is no part of a signature (JLS 4.10), so
/// `contains(@Nullable Object)` has `Collection.contains(Object)`'s, and nor
/// is variable arity, so `status(Class<?>[])` has `status(Class<?>...)`'s.
struct MethodSignature<'a, 'db> {
    /// The candidate whose type parameters the signature declares, `None`
    /// for a method that declares none or is erased.
    generic: Option<&'a Candidate<'db>>,
    /// Its type parameters' bounds, `Object` for one declared without.
    bounds: Vec<Vec<Type<'db>>>,
    /// Its parameter types.
    params: Vec<Type<'db>>,
}

impl<'a, 'db> MethodSignature<'a, 'db> {
    /// The signature of `c` as it is declared.
    fn of(ctx: &InferenceContext<'db>, c: &'a Candidate<'db>) -> Self {
        let strip = |t: Type<'db>| t.with_nullability_stripped(ctx.db);
        let bounds = c
            .type_params
            .iter()
            .flat_map(|own| own.bounds.iter())
            .map(|bounds| {
                if bounds.is_empty() {
                    vec![strip(super::entry::object_type(ctx.db, ctx.view))]
                } else {
                    bounds.iter().map(|b| strip(*b)).collect()
                }
            })
            .collect();
        MethodSignature {
            generic: c.type_params.is_some().then_some(c),
            bounds,
            params: c.params.iter().map(|p| strip(*p)).collect(),
        }
    }

    /// The erasure of the signature of `c` (JLS 4.6): no type parameters,
    /// and each parameter type erased.
    fn erased(ctx: &InferenceContext<'db>, c: &'a Candidate<'db>) -> Self {
        MethodSignature {
            generic: None,
            bounds: Vec::new(),
            params: c
                .params
                .iter()
                .map(|p| erasure(ctx, *p).with_nullability_stripped(ctx.db))
                .collect(),
        }
    }
}

/// Whether two signatures are the same (JLS 8.4.2, javac's
/// `Types.hasSameArgs`): neither generic and with the same parameter types,
/// or both generic with as many type parameters, the same bounds (JLS
/// 8.4.4) and the same parameter types once the second's type parameters
/// are renamed to the first's. So `<T extends Object & CharSequence> m(T)`
/// and `<T extends CharSequence> m(T)` are two signatures.
fn same_args<'db>(
    ctx: &InferenceContext<'db>,
    s: &MethodSignature<'_, 'db>,
    t: &MethodSignature<'_, 'db>,
) -> bool {
    if s.params.len() != t.params.len() {
        return false;
    }
    match (s.generic, t.generic) {
        (None, None) => s.params == t.params,
        (Some(sc), Some(tc)) => {
            let rename = |ty: Type<'db>| {
                rename_type_params(ctx, tc, sc, ty).with_nullability_stripped(ctx.db)
            };
            s.bounds.len() == t.bounds.len()
                && s.bounds.iter().zip(&t.bounds).all(|(sb, tb)| {
                    sb.len() == tb.len() && sb.iter().zip(tb).all(|(x, y)| *x == rename(*y))
                })
                && s.params
                    .iter()
                    .zip(&t.params)
                    .all(|(x, y)| *x == rename(*y))
        }
        _ => false,
    }
}

/// Whether the signature of the Java candidate `a` is a subsignature of
/// `b`'s (JLS 8.4.2): the same, or the same as its erasure.
fn subsignature<'db>(ctx: &InferenceContext<'db>, a: &Candidate<'db>, b: &Candidate<'db>) -> bool {
    let sa = MethodSignature::of(ctx, a);
    same_args(ctx, &sa, &MethodSignature::of(ctx, b))
        || same_args(ctx, &sa, &MethodSignature::erased(ctx, b))
}

/// Whether two Java candidates' signatures are override-equivalent (JLS
/// 8.4.2): either is a subsignature of the other.
fn override_equivalent<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
) -> bool {
    subsignature(ctx, a, b) || subsignature(ctx, b, a)
}

/// Whether the Java candidate `a` overrides or hides `b` (JLS 8.4.8.1,
/// 8.4.8.2, 9.4.1.1), as javac's `Resolve.mostSpecific` asks it: `a` is
/// declared in a proper subclass or subinterface of `b`'s class, `b` can be
/// overridden there, and `a`'s signature is a subsignature of `b`'s. A
/// method of an interface never overrides one of a class, so an interface's
/// abstract `toString()` leaves `Object`'s the concrete choice.
fn overrides<'db>(ctx: &InferenceContext<'db>, a: &Candidate<'db>, b: &Candidate<'db>) -> bool {
    let (
        ResolvedName::Member { owner: oa, .. },
        ResolvedName::Member {
            owner: ob,
            member_index: ib,
        },
    ) = (&a.name, &b.name)
    else {
        return false;
    };
    if oa == ob || (is_interface(ctx, *oa) && !is_interface(ctx, *ob)) {
        return false;
    }
    let class = |t: TypeId<'db>| {
        crate::supertypes::erased_class_type(ctx.db, ctx.view, t, Nullability::Unknown)
    };
    SubtypeChecker::new(ctx.db, ctx.view).is_subtype(class(*oa), class(*ob))
        && overridable_in(ctx, *ob, *ib, *oa)
        && subsignature(ctx, a, b)
}

/// Whether `owner` is an interface or an annotation interface.
fn is_interface<'db>(ctx: &InferenceContext<'db>, owner: TypeId<'db>) -> bool {
    matches!(
        ctx.type_decl(owner).kind(ctx.db),
        vlie_def::DeclKind::Interface
            | vlie_def::DeclKind::FunInterface
            | vlie_def::DeclKind::AnnotationDecl
    )
}

/// Whether the method `member_index` of `owner` can be overridden in the
/// class or interface `from` (JLS 8.4.8.1): never a private one or an
/// interface's static one, a protected or package-private one only in a
/// class, and a package-private one only in its own package. A member of
/// an interface without an access modifier is public (JLS 9.4).
fn overridable_in<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    from: TypeId<'db>,
) -> bool {
    let Some(member) = ctx.type_decl(owner).member(ctx.db, member_index) else {
        return false;
    };
    let owner_interface = is_interface(ctx, owner);
    match member.visibility {
        vlie_def::Visibility::Private => false,
        vlie_def::Visibility::Internal => {
            (match owner.origin(ctx.db) {
                vlie_salsa::DeclOrigin::Source(file) => {
                    vlie_salsa::can_read_internal(ctx.db, ctx.file, file)
                }
                vlie_salsa::DeclOrigin::Bytecode => {
                    vlie_def::is_friend_archive(ctx.db, ctx.view, owner)
                }
                _ => false,
            }) && !(owner_interface && member.modifiers.contains(vlie_def::Modifiers::STATIC))
        }
        _ if owner_interface => !member.modifiers.contains(vlie_def::Modifiers::STATIC),
        vlie_def::Visibility::Public => true,
        vlie_def::Visibility::Protected => !is_interface(ctx, from),
        vlie_def::Visibility::PackagePrivate => {
            !is_interface(ctx, from) && owner.fqn(ctx.db).package == from.fqn(ctx.db).package
        }
    }
}

pub(super) fn resolve_call_return_type<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
    _arg_tys: &[InferTy<'db>],
    receiver_ty: Option<Type<'db>>,
) -> InferTy<'db> {
    match resolved {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => match receiver_ty {
            Some(recv) => super::resolve::member_type_from_index_via_receiver(
                ctx,
                *owner,
                *member_index,
                recv,
            ),
            None => member_type_from_index(ctx, *owner, *member_index),
        },
        ResolvedName::Local(b) => {
            // Calling a local function / lambda — look up its type.
            ctx.binding_types
                .get(b)
                .cloned()
                .unwrap_or_else(|| ctx.error_ty())
        }
        ResolvedName::Captured { owner, binding } => {
            super::class_facts::captured_local_type(ctx, *owner, *binding)
                .unwrap_or_else(|| ctx.error_ty())
        }
        ResolvedName::TopLevelFn { file, item_index } => {
            super::resolve::top_level_fn_return_type(ctx, *file, *item_index)
        }
        _ => ctx.error_ty(),
    }
}

/// Emit `K46001` `KPlatformTypeCoercion` when a Kotlin call dispatches on a
/// receiver of a Java platform type (`T!`, `Nullability::Unknown`), because
/// dispatch requires a non-null receiver.
///
/// Java source reports nothing here: it has no non-null types, so nothing is
/// coerced (REQ-9743).
pub(super) fn maybe_emit_platform_coercion<'db>(
    ctx: &mut InferenceContext<'db>,
    expr: ExprId<'db>,
    ty: &InferTy<'db>,
) {
    use vlie_types::Nullability;
    if super::flow::is_java(ctx) {
        return;
    }
    // The iterator steps have no explicit receiver in source. Their shared
    // report site is for convention failures, not a second coercion on the
    // iterable that already receives the `iterator()` receiver check.
    if let vlie_hir::Expr::Call {
        method_name, args, ..
    } = &ctx.bwsm.body.exprs[expr]
        && [
            vlie_resolve::ConventionName::HasNext,
            vlie_resolve::ConventionName::Next,
        ]
        .into_iter()
        .any(|step| {
            super::call::is_synthetic_iterator_step_call(ctx, expr, method_name, args, step)
        })
    {
        return;
    }
    if let &InferTy::Resolved(t) = ty
        && t.nullability(ctx.db) == Nullability::Unknown
        && super::flow::platform_coercion_checked(ctx)
    {
        // A synthetic (compiler-desugared or error-recovery) expression
        // carries no real source range anywhere along its receiver chain —
        // skip rather than violate `Diagnostic`'s invariant that every
        // diagnostic points at real source text.
        let range = ctx.expr_diagnostic_range(expr);
        if range.is_empty() {
            return;
        }
        let label = ctx.type_printer().display_type(t);
        ctx.in_progress
            .diagnostics
            .push(vlie_common::Diagnostic::with_args(
                vlie_common::DiagnosticKind::KPlatformTypeCoercion,
                range,
                [smol_str::SmolStr::new(&label)],
            ));
    }
}
