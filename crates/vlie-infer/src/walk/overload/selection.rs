// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The overload selection made once at a call site, which the call's typing
//! and its diagnosis both read.

use vlie_hir::ExprId;
use vlie_resolve::ResolvedName;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_types::{CaptureSite, InferTy, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;
use crate::walk::candidate::Candidate;

use super::{
    PHASES, Phase, Potential, accessible_sigs, applicable_in, applicable_indices, arg_type,
    candidate_param_lists, pertinent_arg_types, potentially_applicable, recovery_candidate,
    result_leaves, select_most_specific_index,
};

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
/// methods ([`crate::walk::call::DiamondSelection`]), which its inference and its
/// diagnosis read.
pub(crate) struct CallSelection<'db> {
    /// Every candidate, as the call's explicit type arguments make it.
    lists: Vec<Candidate<'db>>,
    /// The accessible candidates, when only some are accessible and one of
    /// them applies; selection then chose among these alone.
    accessible: Option<Vec<Candidate<'db>>>,
    /// The call's explicit type arguments the candidates were read with.
    pub(super) type_args: Vec<Type<'db>>,
    /// Each argument's type as selection reads it (15.12.2.2).
    pub(super) pertinent: Vec<Type<'db>>,
    /// The first phase in which a candidate of the pool applies, and the
    /// indices into the pool of those that apply in it.
    applicable: Option<(Phase, Vec<usize>)>,
    /// The index into the pool of the most specific applicable candidate.
    best: Option<usize>,
    /// Whether JLS 15.12.2.5 identified a unique most specific applicable
    /// candidate in the winning phase.
    has_unique_best: bool,
    /// Whether an argument whose type didn't resolve leaves open which of
    /// several candidates with different results the call invokes
    /// ([`undecided`]).
    undecided: bool,
}

impl<'db> CallSelection<'db> {
    /// The selection at a call among `candidates`, through `receiver` or the
    /// implicit `this`, with the explicit type arguments `type_args`.
    pub(in crate::walk) fn of_call(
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
    pub(in crate::walk) fn of_candidates(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_tys: &[InferTy<'db>],
        args: &[ExprId<'db>],
        type_args: &[Type<'db>],
    ) -> Self {
        let lists = crate::walk::java_call::with_explicit_type_args(ctx, lists, type_args);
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
    pub(in crate::walk) fn among(
        ctx: &InferenceContext<'db>,
        lists: Vec<Candidate<'db>>,
        arg_types: &[Type<'db>],
        args: &[ExprId<'db>],
    ) -> Self {
        debug_assert!(crate::walk::flow::is_java(ctx));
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
    pub(in crate::walk) fn candidates(&self) -> &[Candidate<'db>] {
        &self.lists
    }

    /// The candidates selection chose among.
    pub(super) fn pool(&self) -> &[Candidate<'db>] {
        self.accessible.as_deref().unwrap_or(&self.lists)
    }

    /// Whether selection already chose among the accessible subset because an
    /// accessible candidate applied.
    pub(super) fn chose_accessible(&self) -> bool {
        self.accessible.is_some()
    }

    /// Whether JLS 15.12.2.5 identified a unique most specific applicable
    /// candidate in the winning phase.
    pub(super) fn has_unique_most_specific(&self) -> bool {
        self.has_unique_best
    }

    /// Retain the overload pool for navigation when selection has no winner.
    pub(in crate::walk) fn record_navigation_candidates(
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
    pub(in crate::walk) fn best(&self) -> Option<&Candidate<'db>> {
        self.best.map(|i| &self.pool()[i])
    }

    /// Whether the call invokes the first of the candidates it was made
    /// among, and is not ambiguous.
    pub(in crate::walk) fn settles_on_first(&self) -> bool {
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
    pub(in crate::walk) fn typed_candidate(&self, arg_count: usize) -> Option<&Candidate<'db>> {
        self.applicable_candidate()
            .or_else(|| recovery_candidate(&self.lists, arg_count))
    }

    /// The selected candidate, else the first applicable one when none is
    /// most specific: `None` when no candidate applies.
    pub(in crate::walk) fn applicable_candidate(&self) -> Option<&Candidate<'db>> {
        self.best()
    }

    /// The type of the call, typed `typed` through its
    /// [`typed_candidate`](Self::typed_candidate): unknown when an argument
    /// of unresolved type leaves its method open, as javac's
    /// `Attr.checkIdInternal` gives a method selected for an erroneous
    /// argument an erroneous type, so nothing is said of a member the type
    /// of an unrelated overload lacks.
    pub(in crate::walk) fn invocation_type(
        &self,
        ctx: &InferenceContext<'db>,
        typed: InferTy<'db>,
    ) -> InferTy<'db> {
        if self.undecided {
            ctx.error_ty()
        } else {
            typed
        }
    }

    /// The first phase with an applicable candidate and the candidates
    /// applicable in it; no candidate in the loose phase when none applies.
    pub(super) fn applicable(&self) -> (Phase, Vec<&Candidate<'db>>) {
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
    pub(in crate::walk) site: Type<'db>,
    pub(in crate::walk) selection: CallSelection<'db>,
    /// The applicability diagnosis, established before invocation inference
    /// and retained for the checks that need the invocation's final type.
    pub(in crate::walk) diagnosis: super::CallDiagnosis<'db>,
}

impl<'db> ReceiverSelection<'db> {
    /// Diagnose the selected overloads before attributing the invocation
    /// through its candidate. As for a bare call, a rejected overload set
    /// is typed only for recovery (JLS 15.12.2).
    pub(in crate::walk) fn diagnosed(
        ctx: &mut InferenceContext<'db>,
        call: &crate::walk::call::ReceiverCall<'_, 'db>,
        site: Type<'db>,
        candidates: &[ResolvedName<'db>],
        selection: CallSelection<'db>,
    ) -> Self {
        selection.record_navigation_candidates(ctx, call.expr_id, candidates.iter().cloned());
        // A selected but inaccessible method's access error can be folded
        // into an overload error by the applicability diagnosis.
        if let Some(candidate) = selection.typed_candidate(call.args.len())
            && let ResolvedName::Member {
                owner,
                member_index,
            } = candidate.name
        {
            crate::walk::resolve::check_member_visible(ctx, owner, member_index, call.expr_id);
        }
        let diagnosis = super::diagnose_call_application(
            ctx,
            call.expr_id,
            call.method_name,
            candidates,
            &selection,
            call.args,
            call.arg_tys,
            None,
        );
        Self {
            site,
            selection,
            diagnosis,
        }
    }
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
fn undecided<'db>(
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

/// The types `pertinent` of the arguments with a fresh type variable,
/// of which only `Object` is known to be a supertype, for each part that
/// didn't resolve, and the first phase in which they tell what applies: an
/// expression of no type at all can be of a primitive type, which strict
/// invocation doesn't box. `None` when a conditional or `switch` argument has
/// such a part, because its results are checked by form, each on its own.
fn unknown_types<'db>(
    ctx: &InferenceContext<'db>,
    pertinent: &[Type<'db>],
    arg_unresolved: &[bool],
    unresolved_by_form: bool,
) -> Option<(Phase, Vec<Type<'db>>)> {
    if arg_unresolved.len() != pertinent.len() || unresolved_by_form {
        return None;
    }
    let mut first = Phase::Strict;
    let mut made = 0;
    let types = arg_unresolved
        .iter()
        .zip(pertinent)
        .map(|(&unresolved, &ty)| {
            if !unresolved {
                return ty;
            }
            if matches!(ty.kind(ctx.db), TypeKind::Error) {
                first = Phase::Loose;
            }
            with_unknown_parts(ctx, ty, &mut made)
        })
        .collect();
    Some((first, types))
}

/// `ty` with a fresh type variable for each part that didn't resolve, `made`
/// counting them: `X[]` for `Missing[]` and `List<X>` for `List<Missing>`.
fn with_unknown_parts<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    made: &mut u16,
) -> Type<'db> {
    with_unknown_parts_within(ctx, ty, made, 0)
}

fn with_unknown_parts_within<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    made: &mut u16,
    depth: u8,
) -> Type<'db> {
    const MAX_DEPTH: u8 = 32;
    let db = ctx.db;
    if !ty.has_error(db) {
        return ty;
    }
    let kind = match ty.kind(db) {
        TypeKind::Array(elem) if depth < MAX_DEPTH => {
            TypeKind::Array(with_unknown_parts_within(ctx, *elem, made, depth + 1))
        }
        TypeKind::Applied { base, args, outer }
            if depth < MAX_DEPTH && !matches!(base.origin(db), DeclOrigin::Error) =>
        {
            TypeKind::Applied {
                base: *base,
                args: args
                    .iter()
                    .map(|arg| match arg {
                        TypeArg::Invariant(t) => {
                            TypeArg::Invariant(with_unknown_parts_within(ctx, *t, made, depth + 1))
                        }
                        TypeArg::Covariant(t) => {
                            TypeArg::Covariant(with_unknown_parts_within(ctx, *t, made, depth + 1))
                        }
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(
                            with_unknown_parts_within(ctx, *t, made, depth + 1),
                        ),
                        TypeArg::Star => TypeArg::Star,
                    })
                    .collect(),
                outer: outer.map(|o| with_unknown_parts_within(ctx, o, made, depth + 1)),
            }
        }
        _ => {
            let index = *made;
            *made = made.saturating_add(1);
            TypeKind::Captured {
                owner: TypeId::new(
                    db,
                    DeclOrigin::Error,
                    FqName::from_segments("<unresolved>", &[]),
                ),
                index,
                upper: crate::walk::entry::object_type(db, ctx.view),
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::default(),
            }
        }
    };
    Type::new(db, kind, ty.nullability(db))
}

/// Whether the argument `arg` tells what it fits: each expression that can
/// be its value does so by its form or has a known type.
pub(super) fn selected_by_form_or_type<'db>(ctx: &InferenceContext<'db>, arg: ExprId<'db>) -> bool {
    result_leaves(ctx, arg)
        .into_iter()
        .all(|leaf| read_by_form(ctx, leaf) || !arg_type(ctx, &ctx.expr_ty(leaf)).has_error(ctx.db))
}

/// Whether the expression `leaf` is a lambda, a method reference or an open
/// nested generic invocation, whose form decides what it fits (JLS
/// 15.12.2.2).
fn read_by_form<'db>(ctx: &InferenceContext<'db>, leaf: ExprId<'db>) -> bool {
    matches!(
        ctx.bwsm.body.exprs[leaf],
        vlie_hir::Expr::Lambda { .. } | vlie_hir::Expr::MethodRef { .. }
    ) || ctx.nested_calls.contains_key(&leaf)
}
