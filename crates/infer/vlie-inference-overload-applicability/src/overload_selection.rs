// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Overload selection.

use crate::candidate_constraints::CandidateOps as _;
use vlie_hir_queries::ExprId;
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{InferTy, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_type_relations::SubtypeChecker;

use vlie_inference_context::state::{Candidate, Receiver, Site};

// ── Overload resolution (JLS §15.12.2 / G1) ──────────────────────────────

/// One overload selection at a call site (JLS 15.12.2): the candidates, the
/// ones selection chose among, which arguments are pertinent, the first
/// phase with an applicable candidate and the most specific of those. The
/// call's typing and its diagnosis both read it, so the selection runs once
/// per call site: a bare call's and a constructor call's in place, and a
/// Java call through a receiver's over the methods of the name its type has,
/// a local or anonymous class's read from its body (`ReceiverSelection`).
/// A call no method applies to is typed through the candidate
/// `CallSelection::typed_candidate` takes from the same selection. A
/// diamond creation's is made among its constructors read as generic
/// methods ([`vlie_inference_context::state::DiamondSelection`]), which its inference and its
/// diagnosis read.
use vlie_inference_context::state::CallSelection;
use vlie_inference_context::state::Phase;
use vlie_inference_functional::functional_applicability::MethodSignature;
use vlie_inference_functional::functional_applicability::exact_method_ref_meets;
use vlie_inference_functional::functional_applicability::pertinent_arg_types;
use vlie_inference_functional::functional_applicability::return_more_specific;
use vlie_inference_functional::functional_applicability::same_args;
use vlie_inference_functional::functional_applicability::unknown_types;
use vlie_inference_functional::functional_applicability::{AttributionMode, explicit_lambda};
use vlie_inference_invocation_checks::invocation_checks::tie;
use vlie_inference_receiver_lookup::overload_inputs::Meets;
use vlie_inference_receiver_lookup::overload_inputs::PHASES;
use vlie_inference_receiver_lookup::overload_inputs::Potential;
use vlie_inference_receiver_lookup::overload_inputs::ReturnCheck;
use vlie_inference_receiver_lookup::overload_inputs::Tie;
use vlie_inference_receiver_lookup::overload_inputs::accessible_sigs;
use vlie_inference_receiver_lookup::overload_inputs::arg_type;
use vlie_inference_receiver_lookup::overload_inputs::arguments_stay_uncaptured;
use vlie_inference_receiver_lookup::overload_inputs::candidate_generics;
use vlie_inference_receiver_lookup::overload_inputs::captured_argument;
use vlie_inference_receiver_lookup::overload_inputs::classes_related;
use vlie_inference_receiver_lookup::overload_inputs::collect_returned_values;
use vlie_inference_receiver_lookup::overload_inputs::compared_params;
use vlie_inference_receiver_lookup::overload_inputs::constrain_same_type;
use vlie_inference_receiver_lookup::overload_inputs::expanded_params;
use vlie_inference_receiver_lookup::overload_inputs::explicitly_typed;
use vlie_inference_receiver_lookup::overload_inputs::invocation_pairs;
use vlie_inference_receiver_lookup::overload_inputs::needs_boxing;
use vlie_inference_receiver_lookup::overload_inputs::read_by_form;
use vlie_inference_receiver_lookup::overload_inputs::recovery_candidate;
use vlie_inference_receiver_lookup::overload_inputs::related_interfaces;
use vlie_inference_receiver_lookup::overload_inputs::result_leaves;
use vlie_inference_receiver_lookup::overload_inputs::sole_meaning;
use vlie_inference_receiver_lookup::overload_inputs::standalone_primitive_result;
use vlie_inference_type_attribution::application_diagnostics::erasure;
use vlie_inference_type_attribution::application_diagnostics::functional_result;
use vlie_inference_type_attribution::application_diagnostics::lambda_arity_fits;
use vlie_inference_type_attribution::application_diagnostics::lambda_body_compatibility;
use vlie_inference_type_attribution::application_diagnostics::lambda_result_independent_of_target;
use vlie_inference_type_attribution::application_diagnostics::met_by_form;

/// Operations on [`vlie_inference_context::state::CallSelection`].
pub trait CallSelectionOps<'db>: Sized {
    /// The selection at a call among `candidates`, through `receiver` or the
    /// implicit `this`, with the explicit type arguments `type_args`.
    fn of_call(
        ctx: &InferenceContext<'db>,
        candidates: &[ResolvedName<'db>],
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        is_implicit_self: bool,
        receiver: Option<Type<'db>>,
        type_args: &[Type<'db>],
    ) -> Self;
    /// The selection at a call among `lists`, each read where the call
    /// reaches it, with the explicit type arguments `type_args`.
    fn of_candidates(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        type_args: &[Type<'db>],
    ) -> Self;
    /// The selection among `lists`, read with no explicit type arguments,
    /// for arguments of the types `arg_types`. `args` are the argument
    /// expressions; empty when there are none to hand.
    fn among(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_types: &[Type<'db>],
        args: &[ExprId<'db>],
    ) -> Self;
    /// Every candidate of the call.
    fn candidates(&self) -> &[Candidate<'db>];
    /// The candidates selection chose among.
    fn pool(&self) -> &[Candidate<'db>];
    /// Whether selection already chose among the accessible subset because an
    /// accessible candidate applied.
    fn chose_accessible(&self) -> bool;
    /// Whether JLS 15.12.2.5 identified a unique most specific applicable
    /// candidate in the winning phase.
    fn has_unique_most_specific(&self) -> bool;
    /// Retain the overload pool for navigation when selection has no winner.
    fn record_navigation_candidates(
        &self,
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        names: impl Iterator<Item = ResolvedName<'db>>,
    );
    /// The selected candidate: `None` when no phase has an applicable one.
    fn best(&self) -> Option<&Candidate<'db>>;
    /// Whether the call invokes the first of the candidates it was made
    /// among, and is not ambiguous.
    fn settles_on_first(&self) -> bool;
    /// The candidate a call with `arg_count` arguments is typed through: the
    /// selected one, else the first applicable one when none is most
    /// specific, which the diagnosis reports as ambiguous, else the one
    /// `recovery_candidate` takes, so a call selection rejected is typed
    /// from the same selection its diagnosis reads.
    fn typed_candidate(&self, arg_count: usize) -> Option<&Candidate<'db>>;
    /// The selected candidate, else the first applicable one when none is
    /// most specific: `None` when no candidate applies.
    fn applicable_candidate(&self) -> Option<&Candidate<'db>>;
    /// The type of the call, typed `typed` through its
    /// [`typed_candidate`](Self::typed_candidate): unknown when an argument
    /// of unresolved type leaves its method open, as javac's
    /// `Attr.checkIdInternal` gives a method selected for an erroneous
    /// argument an erroneous type, so nothing is said of a member the type
    /// of an unrelated overload lacks.
    fn invocation_type(&self, ctx: &InferenceContext<'db>, typed: InferTy<'db>) -> InferTy<'db>;
    /// The first phase with an applicable candidate and the candidates
    /// applicable in it; no candidate in the loose phase when none applies.
    fn applicable(&self) -> (Phase, Vec<&Candidate<'db>>);
}

impl<'db> CallSelectionOps<'db> for vlie_inference_context::state::CallSelection<'db> {
    /// The selection at a call among `candidates`, through `receiver` or the
    /// implicit `this`, with the explicit type arguments `type_args`.
    fn of_call(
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
    fn of_candidates(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        type_args: &[Type<'db>],
    ) -> Self {
        let lists = vlie_inference_functional::java_poly_arguments::with_explicit_type_args(
            ctx, lists, type_args,
        );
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
    fn among(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_types: &[Type<'db>],
        args: &[ExprId<'db>],
    ) -> Self {
        debug_assert!(vlie_inference_context::utils::is_java(ctx));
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
            {
                let (best, has_unique_best) =
                    select_most_specific_index(ctx, &accessible, phase, &applicable, args);
                if best.is_some() {
                    let undecided = undecided(ctx, &accessible, &pertinent, args, &potential);
                    return Self {
                        lists,
                        accessible: Some(accessible),
                        type_args: Vec::new(),
                        pertinent,
                        applicable: Some((phase, applicable)),
                        best,
                        has_unique_best,
                        undecided,
                    };
                }
            }
        }
        let potential = potentially_applicable(ctx, &lists, args);
        let applicable = applicable_indices(ctx, &lists, &pertinent, args, &potential);
        let (best, has_unique_best) = match &applicable {
            Some((phase, applicable)) => {
                select_most_specific_index(ctx, &lists, *phase, applicable, args)
            }
            None => (None, false),
        };
        let undecided = undecided(ctx, &lists, &pertinent, args, &potential);
        Self {
            lists,
            accessible: None,
            type_args: Vec::new(),
            pertinent,
            applicable,
            best,
            has_unique_best,
            undecided,
        }
    }

    /// Every candidate of the call.
    fn candidates(&self) -> &[Candidate<'db>] {
        &self.lists
    }

    /// The candidates selection chose among.
    fn pool(&self) -> &[Candidate<'db>] {
        self.accessible.as_deref().unwrap_or(&self.lists)
    }

    /// Whether selection already chose among the accessible subset because an
    /// accessible candidate applied.
    fn chose_accessible(&self) -> bool {
        self.accessible.is_some()
    }

    /// Whether JLS 15.12.2.5 identified a unique most specific applicable
    /// candidate in the winning phase.
    fn has_unique_most_specific(&self) -> bool {
        self.has_unique_best
    }

    /// Retain the overload pool for navigation when selection has no winner.
    fn record_navigation_candidates(
        &self,
        ctx: &mut InferenceContext<'db>,
        expr: ExprId<'db>,
        names: impl Iterator<Item = ResolvedName<'db>>,
    ) {
        let has_applicable = self
            .applicable
            .as_ref()
            .is_some_and(|(_, indices)| !indices.is_empty());
        if !has_applicable || !self.has_unique_best {
            let names: Vec<_> = names.collect();
            if !names.is_empty() {
                ctx.in_progress.call_candidates.insert(expr, names);
            }
        } else {
            ctx.in_progress.call_candidates.remove(&expr);
        }
    }

    /// The selected candidate: `None` when no phase has an applicable one.
    fn best(&self) -> Option<&Candidate<'db>> {
        self.best.map(|i| &self.pool()[i])
    }

    /// Whether the call invokes the first of the candidates it was made
    /// among, and is not ambiguous.
    fn settles_on_first(&self) -> bool {
        // Selection among the accessible ones alone leaves out the others.
        let considered =
            self.accessible.is_none() || self.lists.first().is_some_and(|first| first.accessible);
        considered && self.best == Some(0) && self.has_unique_best
    }

    /// The candidate a call with `arg_count` arguments is typed through: the
    /// selected one, else the first applicable one when none is most
    /// specific, which the diagnosis reports as ambiguous, else the one
    /// `recovery_candidate` takes, so a call selection rejected is typed
    /// from the same selection its diagnosis reads.
    fn typed_candidate(&self, arg_count: usize) -> Option<&Candidate<'db>> {
        self.applicable_candidate()
            .or_else(|| recovery_candidate(&self.lists, arg_count))
    }

    /// The selected candidate, else the first applicable one when none is
    /// most specific: `None` when no candidate applies.
    fn applicable_candidate(&self) -> Option<&Candidate<'db>> {
        self.best()
    }

    /// The type of the call, typed `typed` through its
    /// [`typed_candidate`](Self::typed_candidate): unknown when an argument
    /// of unresolved type leaves its method open, as javac's
    /// `Attr.checkIdInternal` gives a method selected for an erroneous
    /// argument an erroneous type, so nothing is said of a member the type
    /// of an unrelated overload lacks.
    fn invocation_type(&self, ctx: &InferenceContext<'db>, typed: InferTy<'db>) -> InferTy<'db> {
        if self.undecided {
            ctx.error_ty()
        } else {
            typed
        }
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

/// The function type arities a functional argument can meet.
#[derive(Copy, Clone, Debug)]
pub enum FunctionArity<'db> {
    /// A lambda meets only its own number of parameters.
    Exactly(usize),
    /// A method reference meets the arities its methods take, which
    /// `crate::callable_reference_signatures::method_ref_admits_arity` decides.
    OfMethodRef(ExprId<'db>),
}

impl<'db> FunctionArity<'db> {
    pub fn admits(self, ctx: &InferenceContext<'db>, arity: usize) -> bool {
        match self {
            FunctionArity::Exactly(n) => n == arity,
            FunctionArity::OfMethodRef(expr) => {
                crate::callable_reference_signatures::method_ref_admits_arity(ctx, expr, arity)
                    .unwrap_or(true)
            }
        }
    }
}

/// What a lambda or method-reference argument's own syntax says about the
/// targets it can meet. Either needs a functional interface target.
#[derive(Clone, Debug)]
pub struct LambdaShape<'db> {
    /// The function literal the argument is.
    pub literal: Option<ExprId<'db>>,
    pub value_ok: bool,
    pub void_ok: bool,
    /// The type of the expression a lambda with no parameters returns, which
    /// no target can change, so a candidate whose function type returns an
    /// unrelated class can't take it.
    pub result: Option<Type<'db>>,
    /// The function type arities the argument can meet.
    pub arity: FunctionArity<'db>,
    /// The method an exact method reference names, whose parameters the
    /// function type's must meet (JLS 15.12.2.2, 18.2.1).
    pub exact: Option<vlie_inference_receiver_lookup::callback_signatures::ExactMethodRef<'db>>,
}

/// §15.12.2: the first phase in which any candidate is applicable, with the
/// candidates applicable in it. `potential` marks the candidates that are
/// potentially applicable (§15.12.2.1), from [`potentially_applicable`]; an
/// empty mask admits every candidate.
pub fn applicable_by_phase<'a, 'db>(
    ctx: &InferenceContext<'db>,
    lists: &'a [Candidate<'db>],
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    potential: &[Potential],
) -> Option<(Phase, Vec<&'a Candidate<'db>>)> {
    let (phase, applicable) = applicable_indices(ctx, lists, args, exprs, potential)?;
    Some((phase, applicable.into_iter().map(|i| &lists[i]).collect()))
}

/// The indices into `lists` of the candidates applicable in `phase`.
pub fn applicable_in<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    potential: &[Potential],
    phase: Phase,
) -> Vec<usize> {
    (0..lists.len())
        .filter(|&i| {
            // Each candidate's check is speculative work a newer revision
            // makes moot, so a stale request stops between candidates.
            ctx.db.unwind_if_revision_cancelled();
            potential.get(i).is_none_or(|p| p.in_phase(phase))
                && is_applicable(ctx, &lists[i], args, exprs, phase)
        })
        .collect()
}

/// [`applicable_by_phase`] as indices into `lists`.
pub fn applicable_indices<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    potential: &[Potential],
) -> Option<(Phase, Vec<usize>)> {
    debug_assert!(vlie_inference_context::utils::is_java(ctx));
    PHASES.into_iter().find_map(|phase| {
        let applicable = applicable_in(ctx, lists, args, exprs, potential, phase);
        (!applicable.is_empty()).then_some((phase, applicable))
    })
}

/// The [`Candidate`] of each of `candidates` that names a method, a
/// constructor or a top-level function whose declaration can be read, as the
/// call reaches it: unqualified, through the Java receiver `receiver`, or as
/// declared. Shared by overload selection and call-application diagnosis.
pub fn candidate_param_lists<'db>(
    ctx: &InferenceContext<'db>,
    candidates: &[ResolvedName<'db>],
    is_implicit_self: bool,
    receiver: Option<Type<'db>>,
) -> Vec<Candidate<'db>> {
    let site = match receiver {
        _ if is_implicit_self => Site::ImplicitSelf,
        Some(receiver) if vlie_inference_context::utils::is_java(ctx) => {
            Site::Receiver(Receiver::written(receiver))
        }
        _ => Site::Declared,
    };
    candidates
        .iter()
        .filter_map(|c| Candidate::of(ctx, c, site))
        .collect()
}

/// Whether the explicitly typed lambda `lambda` is compatible with `param`, a
/// formal naming no type parameter of the candidate (JLS 18.2.1, 15.27.3):
/// its declared parameter types are the function type's, and each result
/// expression is compatible with the function type's result. A formal whose
/// function type can't be read decides nothing.
pub fn explicit_lambda_fits<'db>(
    ctx: &InferenceContext<'db>,
    lambda: &vlie_inference_context::state::JoinedLambda<'db>,
    param: Type<'db>,
    phase: Phase,
) -> bool {
    let db = ctx.db;
    let declared = lambda.params.as_deref().unwrap_or_default();
    let (target, inferred) =
        crate::functional_descriptors::explicit_lambda_target(ctx, param, declared);
    let Some(function) = crate::functional_descriptors::function_type(target, ctx) else {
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
    if vlie_type_views::kotlin_view::is_unit(db, ctx.view, function.ret)
        || function.ret.has_error(ctx.db)
    {
        return true;
    }
    let mut checker = SubtypeChecker::new(db, ctx.view);
    lambda.results.iter().all(|result| match result {
        vlie_inference_context::state::LambdaResult::Type(t) => {
            checker.is_assignable(*t, function.ret)
        }
        vlie_inference_context::state::LambdaResult::Call(call) => {
            nested_problem_fits(ctx, call, function.ret, phase)
        }
        vlie_inference_context::state::LambdaResult::Branches(branches) => {
            branches.iter().all(|b| {
                let target = if b.nullable_target {
                    function.ret.or_null(db)
                } else {
                    function.ret
                };
                match &b.value {
                    vlie_inference_context::state::LambdaResult::Type(t) => {
                        checker.is_assignable(*t, target)
                    }
                    vlie_inference_context::state::LambdaResult::Call(call) => {
                        nested_problem_fits(ctx, call, target, phase)
                    }
                    vlie_inference_context::state::LambdaResult::Branches(_) => true,
                }
            })
        }
    })
}

/// Fallback specificity selection when [`java_most_specific`] finds no unique
/// winner: a later candidate replaces the current best only on a strict,
/// asymmetric win, so ties keep declaration order — two same-shaped
/// zero-parameter overloads are each "more specific" than the other — and of
/// two mutually more specific candidates the one that isn't abstract wins.
/// The winner's position in `applicable`.
pub fn fallback_most_specific<'db>(
    ctx: &InferenceContext<'db>,
    phase: Phase,
    applicable: &[&Candidate<'db>],
    args: &[ExprId<'db>],
) -> Option<usize> {
    let mut best = 0;
    for (i, &candidate) in applicable.iter().enumerate().skip(1) {
        let current = applicable[best];
        if !more_specific(ctx, candidate, current, phase, args) {
            continue;
        }
        if !more_specific(ctx, current, candidate, phase, args)
            || (current.is_abstract && !candidate.is_abstract)
        {
            best = i;
        }
    }
    (!applicable.is_empty()).then_some(best)
}

/// §15.12.2.5: for an explicitly typed lambda or an exact method reference
/// `arg`, the functional interface `sa` is more specific than the unrelated
/// `sb` when their function types have the same parameter types and `sb`
/// returns `void`, or both return values and `sa`'s is a subtype of `sb`'s. So
/// `() -> assertThrows(...)` takes the `ThrowingSupplier<T>` overload over the
/// `Executable` one. Java only.
pub fn functional_more_specific<'db>(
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
        vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(sa, ctx),
        vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(sb, ctx),
    ) else {
        return false;
    };
    if params_a.len() != params_b.len()
        || !params_a.iter().zip(&params_b).all(|(pa, pb)| {
            pa.has_error(ctx.db)
                || pb.has_error(ctx.db)
                || pa.with_nullability_stripped(ctx.db) == pb.with_nullability_stripped(ctx.db)
        })
    {
        return false;
    }
    match (ret_a.kind(ctx.db), ret_b.kind(ctx.db)) {
        (_, TypeKind::Unit) => true,
        (TypeKind::Unit, _) => false,
        _ => mixed_result_more_specific(ctx, arg, ret_a, ret_b).unwrap_or_else(|| {
            SubtypeChecker::with_rigid(
                ctx.db,
                ctx.view,
                vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                    .clone(),
            )
            .is_subtype_or_primitive_widening(ret_a, ret_b)
        }),
    }
}

/// The shape of the lambda or method reference `a`, `None` for any other
/// expression.
pub fn functional_shape<'db>(
    ctx: &InferenceContext<'db>,
    a: ExprId<'db>,
) -> Option<LambdaShape<'db>> {
    {
        match &ctx.bwsm.body.exprs[a] {
            vlie_hir_queries::Expr::Lambda {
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
                    && !(vlie_inference_context::utils::is_java(ctx)
                        && explicitly_typed(params, param_types)
                        && !matches!(
                            ctx.bwsm.body.exprs[*body],
                            vlie_hir_queries::Expr::Block { .. }
                        )
                        && matches!(
                            ctx.expr_ty(*body),
                            InferTy::Resolved(t) if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, t)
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
            vlie_hir_queries::Expr::MethodRef { .. }
                if vlie_inference_context::utils::is_java(ctx) =>
            {
                let exact_res =
                    crate::callable_reference_signatures::exact_method_ref_result(ctx, a);
                // JLS §15.12.2.1: an exact method reference whose compile-time
                // declaration returns `void` is not potentially compatible with
                // a value-returning functional interface.
                let is_exact_void = exact_res
                    .is_some_and(|t| vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, t));
                Some(LambdaShape {
                    value_ok: !is_exact_void,
                    void_ok: true,
                    result: exact_res.and_then(|t| match t.kind(ctx.db) {
                        TypeKind::Unit => None,
                        TypeKind::Primitive(p) => Some(
                            vlie_type_relations::subtype_checker::primitives::boxed_type(
                                *p, ctx.db, ctx.view,
                            ),
                        ),
                        _ => Some(t),
                    }),
                    arity: FunctionArity::OfMethodRef(a),
                    literal: None,
                    exact: crate::callable_reference_signatures::exact_method_ref_params(ctx, a),
                })
            }
            _ => None,
        }
    }
}

/// Whether Java specificity identifies a unique declaration.
pub fn has_unique_most_specific<'db>(
    ctx: &InferenceContext<'db>,
    phase: Phase,
    applicable: &[&Candidate<'db>],
    args: &[ExprId<'db>],
) -> bool {
    java_most_specific(ctx, phase, applicable, args).is_some()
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
pub fn is_applicable<'db>(
    ctx: &InferenceContext<'db>,
    sig: &Candidate<'db>,
    args: &[Type<'db>],
    exprs: &[ExprId<'db>],
    phase: Phase,
) -> bool {
    debug_assert!(vlie_inference_context::utils::is_java(ctx));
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
            && !args
                .iter()
                .any(|ty| vlie_type_views::kotlin_view::is_unit(db, ctx.view, *ty))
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
    if pairs.iter().any(|(p, a)| !lambda_arity_fits(ctx, *p, *a)) {
        return false;
    }
    let generics = candidate_generics(ctx, sig);
    // Each pair's argument expression: `invocation_pairs` pairs one argument
    // with one parameter in every phase.
    let paired = exprs.len() == pairs.len();
    let expr_at = |index: usize| paired.then(|| exprs.get(index).copied()).flatten();
    let mut joined: Vec<vlie_inference_context::state::Joined<'db>> = Vec::new();
    // The caller's own type variables are fixed types here, not variables to
    // solve (JLS 4.10.2): `int` is no argument for an `E...` of the class
    // the call is made in, though it would be for the candidate's own `<T>`,
    // which goes to the constraint problem below instead.
    // An argument that is itself a type variable is still checked through the
    // variables' bounds alone: several paths can give one variable two owners
    // yet, which a rigid check would read as two unrelated types.
    let rigid = vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx);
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
                        joined.push(vlie_inference_context::state::Joined {
                            pair: open.len(),
                            kind,
                        });
                        open.push((param, standalone));
                    }
                    Meets::ByType(leaf_ty) if generic_param => {
                        if phase == Phase::Strict && needs_boxing(db, param, leaf_ty) {
                            return false;
                        }
                        open.push((param, leaf_ty));
                    }
                    Meets::ByType(leaf_ty) => {
                        let leaf_ty = if uncaptured {
                            vlie_inference_type_lookup::body_scope_type_lookup::upward_projection(
                                db, ctx.view, leaf_ty,
                            )
                        } else {
                            captured_argument(ctx, leaf_ty, param, index)
                        };
                        let checker = if matches!(leaf_ty.kind(db), TypeKind::TypeParam { .. }) {
                            &mut lenient_checker
                        } else {
                            &mut rigid_checker
                        };
                        let leaf_ty = leaf_ty.with_nullability_stripped(db);
                        let param = param.with_nullability_stripped(db);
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
            vlie_inference_type_lookup::body_scope_type_lookup::upward_projection(db, ctx.view, arg)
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
        let arg = arg.with_nullability_stripped(db);
        let param = param.with_nullability_stripped(db);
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
            !crate::call_constraints::solve_for_applicability(
                ctx,
                &crate::call_constraints::Problem {
                    call: None,
                    owner,
                    declared_bounds,
                    pairs: open,
                    return_target: None,
                    recorded: Vec::new(),
                    exact: Vec::new(),
                    mode: vlie_inference_constraints::CompletionMode::Applicability,
                    exceptions: Default::default(),
                },
                &joined,
            )
            .inconsistent
        }
        _ => true,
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
pub fn is_never_functional<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    own_owner: Option<TypeId<'db>>,
) -> bool {
    if crate::functional_descriptors::takes_no_lambda(ty, ctx) {
        return true;
    }
    if !vlie_inference_context::utils::is_java(ctx) {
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
                vlie_declaration_types::DeclKind::Class
                    | vlie_declaration_types::DeclKind::ValueClass
                    | vlie_declaration_types::DeclKind::Enum
                    | vlie_declaration_types::DeclKind::Record
            ) || vlie_type_relations::functional::is_functional_interface(ctx.db, ctx.view, *base)
                == Some(false)
        }
        // JLS 15.12.2.1: a rigid enclosing type variable (not an inference
        // variable of the invoked candidate) is never a functional interface.
        TypeKind::TypeParam { owner, .. } => {
            own_owner != Some(*owner)
                && vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx)
                    .contains(owner)
        }
        TypeKind::Array(_) | TypeKind::Primitive(_) => true,
        _ => false,
    }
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
pub fn java_most_specific<'db>(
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

/// JLS §15.27.2/§15.27.3: a lambda argument's own body shape — not its
/// already-resolved `Type`, which by this point is some concrete `Function`
/// regardless of which target it was pushed against — structurally rules out
/// a candidate whose declared SAM method returns `void` when the lambda is
/// value-compatible only, or vice versa. Shared between
/// [`select_best_candidate`]'s own phased resolution and
/// `diagnose_call_application`'s independent ambiguity check, so a
/// SAM-shape-incompatible candidate is filtered out of both consistently.
/// `args` is empty for a caller that doesn't have the raw argument
/// expressions on hand — the returned `Vec` is then empty and every
/// candidate matches trivially.
pub fn lambda_compat_shapes<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<Option<LambdaShape<'db>>> {
    args.iter().map(|&a| functional_shape(ctx, a)).collect()
}

/// Whether every lambda argument's own body shape (from
/// [`lambda_compat_shapes`]) is compatible with the corresponding parameter's
/// SAM return-voidness and, where its result's class is known, its return
/// type's class.
pub fn lambda_shapes_match<'db>(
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

/// How the argument expression `leaf` meets `param`, a formal of the
/// candidate under test, `generic_param` when it names the candidate's own
/// type parameters (JLS 15.12.2.2, 18.5.1).
pub fn leaf_meets_formal<'db>(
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
        && !crate::call_constraints::resolves_eagerly(ctx, call, param)
    {
        // JLS 15.12.2.2: Phase 1 strict invocation forbids boxing/unboxing even
        // when meeting a generic formal (BUG-1014).
        if phase == Phase::Strict && needs_boxing(db, param, call.ret) {
            return Meets::No;
        }
        if generic_param {
            return Meets::Jointly(
                vlie_inference_context::state::JoinedKind::Call(Box::new(call.clone())),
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
        vlie_hir_queries::Expr::Lambda {
            params,
            param_types,
            ..
        } if explicitly_typed(params, param_types) => {
            let Some(lambda) = explicit_lambda(ctx, leaf, AttributionMode::Normal) else {
                return Meets::Yes;
            };
            if generic_param {
                return Meets::Jointly(
                    vlie_inference_context::state::JoinedKind::Lambda(lambda),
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
        vlie_hir_queries::Expr::MethodRef { .. } if generic_param => {
            match crate::callable_reference_signatures::exact_method_ref_function_type(ctx, leaf) {
                Some(own) => Meets::ByType(own),
                None => Meets::Yes,
            }
        }
        vlie_hir_queries::Expr::Lambda { .. } | vlie_hir_queries::Expr::MethodRef { .. } => {
            Meets::Yes
        }
        _ => Meets::ByType(standalone),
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
pub fn merge_abstracts<'db>(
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
    let sigs: Vec<(MethodSignature<'_, 'db>, MethodSignature<'_, 'db>)> = tied
        .iter()
        .map(|&idx| {
            let c = applicable[idx];
            (MethodSignature::of(ctx, c), MethodSignature::erased(ctx, c))
        })
        .collect();
    [ReturnCheck::Subtype, ReturnCheck::Substitutable]
        .into_iter()
        .find_map(|check| {
            tied.iter()
                .copied()
                .enumerate()
                .find(|&(i, s)| {
                    tied.iter().copied().enumerate().all(|(j, s2)| {
                        if s == s2 {
                            return true;
                        }
                        let (a, b) = (applicable[s], applicable[s2]);
                        let same_sig = same_args(ctx, &sigs[i].0, &sigs[j].0);
                        let is_subsig = same_sig || same_args(ctx, &sigs[i].0, &sigs[j].1);
                        is_subsig && return_more_specific(ctx, a, b, same_sig, check)
                    })
                })
                .map(|(_, s)| s)
        })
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
pub fn mixed_result_more_specific<'db>(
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
        vlie_hir_queries::Expr::MethodRef { .. } => {
            crate::callable_reference_signatures::exact_method_ref_result(ctx, arg)
                .is_some_and(primitive)
        }
        vlie_hir_queries::Expr::Lambda { body, .. } => {
            let values = match ctx.bwsm.body.exprs[*body] {
                vlie_hir_queries::Expr::Block { .. } => {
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

/// §15.12.2.5: whether `a` is more specific than `b` for this call in `phase`.
///
/// When `b` is generic this is §18.5.4: `b`'s type parameters are the
/// variables of a problem in which each of `a`'s parameter types must be a
/// subtype of `b`'s. `a`'s own type parameters are type variables there, not
/// variables of the problem — which is what keeps `of(T[])` and `of(T)` from
/// each counting as more specific than the other: `of(T)` accepts a `T[]`,
/// but `of(T[])` cannot accept a bare type variable.
pub fn more_specific<'db>(
    ctx: &InferenceContext<'db>,
    a: &Candidate<'db>,
    b: &Candidate<'db>,
    phase: Phase,
    args: &[ExprId<'db>],
) -> bool {
    let db = ctx.db;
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
            *sa =
                vlie_inference_context::utils::substitute_type_params(ctx, own_a.owner, *sa, rigid);
        }
    }
    let generics = candidate_generics(ctx, b);
    let mut rigid = rustc_hash::FxHashSet::clone(
        vlie_inference_type_lookup::body_scope_type_lookup::rigid_type_param_owners(ctx),
    );
    if let Some(own_a) = a.type_params.as_ref() {
        rigid.insert(own_a.owner);
    }
    let mut checker = SubtypeChecker::with_rigid(db, ctx.view, rigid);
    let mut open: Vec<(Type<'db>, Type<'db>)> = Vec::new();
    let mut exact: Vec<(u16, Type<'db>)> = Vec::new();
    for (i, (sa, sb)) in params_a.into_iter().zip(params_b).enumerate() {
        if let Some((b_owner, _)) = &generics
            && sb.mentions_type_param_of(db, *b_owner)
        {
            // §18.5.4: for an explicitly typed lambda or an exact method
            // reference meeting two unrelated functional interfaces, `sa` is
            // more specific when its function type's parameters are equal to
            // `sb`'s and its result is a subtype of `sb`'s, a void result of
            // `sb` admitting any. `AsyncFunction<X, V>` beats `Function<I, O>`
            // for `(Throwable t) -> immediateFuture(20)`.
            if let Some(&arg) = args.get(i)
                && pertinent_functional_arg(ctx, arg)
                && !related_interfaces(db, ctx.view, sa, sb)
                && let (Some((params_a, ret_a)), Some((params_b, ret_b))) = (
                    vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                        sa, ctx,
                    ),
                    vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(
                        sb, ctx,
                    ),
                )
                && params_a.len() == params_b.len()
            {
                for (&pa, &pb) in params_a.iter().zip(&params_b) {
                    if !constrain_same_type(db, *b_owner, pa, pb, &mut exact, 0) {
                        return false;
                    }
                }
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
            && !args
                .get(i)
                .is_some_and(|&arg| functional_more_specific(ctx, arg, sa, sb))
        {
            return false;
        }
    }
    match generics {
        Some((owner, declared_bounds)) if !open.is_empty() || !exact.is_empty() => {
            !crate::call_constraints::solve_as_subtyping(
                ctx,
                &crate::call_constraints::Problem {
                    call: None,
                    owner,
                    declared_bounds,
                    pairs: open,
                    return_target: None,
                    recorded: Vec::new(),
                    exact,
                    mode: vlie_inference_constraints::CompletionMode::Full,
                    exceptions: Default::default(),
                },
            )
            .inconsistent
        }
        _ => true,
    }
}

/// Whether the nested generic invocation or diamond `arg`, whose inference
/// stays open as `call`, is compatible with `formal`, a type naming no
/// variable of the enclosing candidate (JLS 18.5.1, 18.5.2.1): its context,
/// minimized to what its return type reaches, solved with `‹R θ → formal›`.
/// Memoized per argument, formal and phase for the body's inference, as
/// javac caches a deferred argument's speculative type per candidate.
pub fn nested_call_fits<'db>(
    ctx: &InferenceContext<'db>,
    arg: ExprId<'db>,
    call: &vlie_inference_context::state::NestedCall<'db>,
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
pub fn nested_problem_fits<'db>(
    ctx: &InferenceContext<'db>,
    call: &vlie_inference_context::state::NestedCall<'db>,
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
    !crate::call_constraints::solve_for_applicability(
        ctx,
        &crate::call_constraints::Problem {
            call: None,
            owner,
            declared_bounds: Vec::new(),
            pairs: vec![(formal, Type::new_error(ctx.db))],
            return_target: None,
            recorded: Vec::new(),
            exact: Vec::new(),
            mode: vlie_inference_constraints::CompletionMode::Applicability,
            exceptions: Default::default(),
        },
        &[vlie_inference_context::state::Joined {
            pair: 0,
            kind: vlie_inference_context::state::JoinedKind::Call(Box::new(call.clone())),
        }],
    )
    .inconsistent
}

/// Whether `arg` is a Java explicitly typed lambda or exact method reference,
/// the arguments §15.12.2.5 compares functional interfaces for.
pub fn pertinent_functional_arg<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    if !vlie_inference_context::utils::is_java(ctx) {
        return false;
    }
    match &ctx.bwsm.body.exprs[arg] {
        // A `var` parameter is implicitly typed (JLS 15.27.1).
        vlie_hir_queries::Expr::Lambda {
            params,
            param_types,
            ..
        } => explicitly_typed(params, param_types),
        vlie_hir_queries::Expr::MethodRef { .. } => {
            crate::callable_reference_signatures::method_ref_is_exact(ctx, arg)
        }
        _ => false,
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
pub fn potentially_applicable<'db>(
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

/// The shapes of the lambda and method-reference results of each Java
/// conditional or `switch` argument in `args` (JLS 15.12.2.1: a conditional
/// is potentially compatible when each of its results is, and javac checks a
/// switch expression's results one by one). Empty for any other argument.
pub fn result_shapes<'db>(
    ctx: &InferenceContext<'db>,
    args: &[ExprId<'db>],
) -> Vec<Vec<LambdaShape<'db>>> {
    args.iter()
        .map(|&a| {
            if !vlie_inference_context::utils::is_java(ctx)
                || !matches!(
                    ctx.bwsm.body.exprs[a],
                    vlie_hir_queries::Expr::If { .. } | vlie_hir_queries::Expr::Match { .. }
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

/// Whether the results of each conditional or `switch` argument, by their
/// shapes in `results` ([`result_shapes`]), each meet the parameter at its
/// position.
pub fn result_shapes_match<'db>(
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

/// Whether a search among `candidates` with the argument types `arg_tys`,
/// through the Java receiver `receiver`, finds two or more maximally
/// specific methods and no rule of JLS 15.12.2.5 picks one: the search a
/// method reference's compile-time declaration comes from then finds none,
/// javac's `ref.ambiguous` (JLS 15.13.1).
pub fn search_is_ambiguous<'db>(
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
            .any(|t| t.has_error(ctx.db))
        && !has_unique_most_specific(ctx, phase, &applicable, &[])
}

/// Overload selection (JLS §15.12.2): the most specific candidate of the first
/// phase that has an applicable one — see [`CallSelection`]. `None` when no
/// phase has any: recovery is the caller's choice, since only the caller
/// knows whether it is typing an expression (recover) or deciding a
/// diagnostic (do not). `type_args` are the call's explicit type arguments,
/// from [`vlie_inference_invocation_checks::invocation_checks::explicit_type_arg_types`]; see
/// [`vlie_inference_functional::java_poly_arguments::with_explicit_type_args`].
pub fn select_best_candidate<'db>(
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

/// Most-specific selection among the candidates of `lists` at `applicable`,
/// as an index into `lists`, paired with whether [`java_most_specific`]
/// identified a unique most specific applicable candidate (otherwise falling
/// back to [`fallback_most_specific`]).
pub fn select_most_specific_index<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    phase: Phase,
    applicable: &[usize],
    args: &[ExprId<'db>],
) -> (Option<usize>, bool) {
    let candidates: Vec<&Candidate<'db>> = applicable.iter().map(|&i| &lists[i]).collect();
    if let Some(best) = java_most_specific(ctx, phase, &candidates, args) {
        return (Some(applicable[best]), true);
    }
    let best = fallback_most_specific(ctx, phase, &candidates, args).map(|b| applicable[b]);
    (best, false)
}

/// Whether a lambda or method reference of `shape` is potentially compatible
/// with `param_ty` (JLS 15.12.2.1).
pub fn shape_matches<'db>(
    ctx: &InferenceContext<'db>,
    shape: &LambdaShape<'db>,
    param_ty: Type<'db>,
    own_owner: Option<TypeId<'db>>,
) -> bool {
    if !vlie_inference_context::utils::is_java(ctx) {
        // Kotlin lambda blocks return their last expression and can coerce
        // that result to Unit. Java's explicit-return body shapes do not
        // decide their applicability; check the literal's parameter list.
        return !is_never_functional(ctx, param_ty, own_owner)
            && match (shape.arity, shape.literal) {
                (FunctionArity::Exactly(count), Some(literal)) => {
                    vlie_inference_type_attribution::functional_targets::literal_meets_function_type(
                        ctx, literal, count, param_ty,
                    )
                    .unwrap_or(true)
                }
                _ => true,
            };
    }
    let Some((sam_params, sam_ret)) =
        vlie_inference_receiver_lookup::callback_signatures::extract_sam_signature(param_ty, ctx)
    else {
        // A class, an enum or a primitive is never a functional
        // interface. An interface whose single method can't be
        // read, from a classpath gap, is left alone.
        return !is_never_functional(ctx, param_ty, own_owner);
    };
    if !shape.arity.admits(ctx, sam_params.len()) {
        return false;
    }
    if let Some(exact) = &shape.exact
        && !exact_method_ref_meets(ctx, exact, &sam_params)
    {
        return false;
    }
    if vlie_type_views::kotlin_view::is_unit(ctx.db, ctx.view, sam_ret) {
        return shape.void_ok;
    }
    shape.value_ok
        && shape
            .result
            .is_none_or(|result| classes_related(ctx, result, sam_ret))
}

/// Whether arguments `args` whose types, `pertinent`, didn't wholly resolve
/// leave open which of the candidates `lists` the call invokes, and those it
/// can invoke don't all have one result type.
///
/// An unresolved type fits every parameter, so it can apply a candidate the
/// type it stands for doesn't, and end the search in an earlier phase than
/// that type would: `m(String, int)` beside `m(Object, Integer)` for `m(x,
/// 1)`. Read as a type nothing is known of, it applies a candidate only when
/// whatever it stands for does ([`unknown_types`]). The search ends no later
/// than the first phase where such a candidate is, so the call can invoke
/// each candidate applicable up to there, and is decided when these are just
/// the ones certain to be. A result that names a method's own type variable
/// is no other method's result, whatever the two look like.
pub fn undecided<'db>(
    ctx: &InferenceContext<'db>,
    lists: &[Candidate<'db>],
    pertinent: &[Type<'db>],
    args: &[ExprId<'db>],
    potential: &[Potential],
) -> bool {
    if lists.len() <= 1 {
        return false;
    }
    let first_result = lists[0].result.probe().with_nullability_stripped(ctx.db);
    if lists[1..]
        .iter()
        .all(|c| c.result.probe().with_nullability_stripped(ctx.db) == first_result)
    {
        return false;
    }
    let mut arg_unresolved = Vec::with_capacity(args.len());
    let mut any_unresolved = false;
    let mut unresolved_by_form = false;
    for &arg in args {
        let leaves = result_leaves(ctx, arg);
        let unresolved = leaves.iter().any(|&leaf| {
            !read_by_form(ctx, leaf)
                && matches!(ctx.expr_ty(leaf), InferTy::Resolved(ty) if ty.has_error(ctx.db))
        });
        if unresolved {
            any_unresolved = true;
            if leaves.iter().any(|&leaf| read_by_form(ctx, leaf)) {
                unresolved_by_form = true;
            }
        }
        arg_unresolved.push(unresolved);
    }
    if !any_unresolved {
        return false;
    }
    let known = unknown_types(ctx, pertinent, &arg_unresolved, unresolved_by_form);
    let mut invocable = vec![false; lists.len()];
    let mut certain_mask = vec![false; lists.len()];
    for phase in PHASES {
        for i in applicable_in(ctx, lists, pertinent, args, potential, phase) {
            invocable[i] = true;
        }
        let certain = known
            .as_ref()
            .filter(|(first, _)| *first <= phase)
            .map(|(_, known)| applicable_in(ctx, lists, known, args, potential, phase))
            .unwrap_or_default();
        if !certain.is_empty() {
            certain_mask.fill(false);
            for i in certain {
                certain_mask[i] = true;
            }
            if invocable
                .iter()
                .enumerate()
                .all(|(i, &inv)| !inv || certain_mask[i])
            {
                return false;
            }
            break;
        }
    }
    let mut results = invocable
        .iter()
        .enumerate()
        .filter(|&(_, &inv)| inv)
        .map(|(i, _)| lists[i].result.probe().with_nullability_stripped(ctx.db));
    results
        .next()
        .is_some_and(|first| results.any(|result| result != first))
}
