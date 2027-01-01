// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolves iterator and destructuring component operators and detects ambiguity.

use vlie_hir_queries::{ExprId, FunctionLoc, InferenceResult};
use vlie_salsa::Db;
use vlie_type_model::{InferTy, Nullability, Type};

use vlie_inference_context::context::InferenceContext;

use vlie_inference_call_selection::delegate_operator_selection::lookup_operator;
use vlie_inference_receiver_lookup::delegate_operator_contracts::{
    OperatorLookup, push_ambiguity_error,
};

use vlie_inference_call_selection::invoke_modifier_checks::report_missing_modifier;
/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`vlie_inference_receiver_lookup::receiver_scope::member_classes`]).
use vlie_inference_receiver_constraints::convention_receiver_types::ForLoop;
use vlie_inference_receiver_constraints::convention_receiver_types::can_be_null;
use vlie_inference_receiver_constraints::convention_receiver_types::resolved_class_receiver;
use vlie_inference_receiver_lookup::convention_receiver_context::body_context;
use vlie_inference_receiver_lookup::convention_receiver_context::is_boolean;
use vlie_inference_expression_disambiguation::extension_conventions::extension_takes;
use vlie_inference_type_attribution::iteration_steps::Steps;

/// Which of the functions `members` an operator can call from the body of
/// `func`, one answer for each, in their order.
pub fn operator_functions<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    members: &[vlie_hir_queries::MemberId<'db>],
) -> Vec<bool> {
    let Some(ctx) = body_context(db, func) else {
        return vec![false; members.len()];
    };
    members
        .iter()
        .map(|member| {
            let name = vlie_name_resolution::ResolvedName::Member {
                owner: member.owner,
                member_index: member.index,
            };
            vlie_inference_candidate_mapping::operator_extension_lookup::is_operator(
                &ctx, &name,
            )
        })
        .collect()
}

/// `K06015`'s destructuring-declaration facet: `val (a, b) = p` desugars to
/// one `p.componentN()` call per bound name, all sharing `p` as their
/// receiver (see `lower_kt_for_stmt`/`lower_kt_property_decl_destructuring`).
/// Each position names a *different* convention function
/// (`component1`, `component2`, …), so — unlike the nullable-receiver check,
/// which only needs to report once per destructuring and gates on
/// `component1` — this resolves and checks ambiguity independently per
/// position, invoked from `infer_call_combine` at every synthetic
/// `p.componentN()` call.
pub fn check_componentn_convention_ambiguity<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    receiver_ty: &InferTy<'db>,
    component_name: &str,
) {
    let Some(receiver_type) = resolved_class_receiver(ctx, receiver_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    let found = lookup_operator::<Walk>(ctx, receiver, receiver_type, component_name, &[]);
    report_lookup(ctx, &found, component_name, range);
}

/// `K06015`'s `for`-loop facet: `for (x in xs)` desugars to `xs.iterator()`
/// then repeated `.next()` calls guarded by `.hasNext()` (see
/// `crates/vlie-hir-queries/src/lower/lower_kotlin/stmt.rs`'s `lower_kt_for_stmt`).
/// The synthetic `iterator()` call drives all three checks so each
/// ambiguity is reported only once, at the iterable:
/// `iterator()` over the iterable's own type, then `hasNext()` and `next()`
/// chained over `iterator()`'s resolved return type (mirroring
/// `check_delegate_contract`'s `provideDelegate` → `getValue`/`setValue`
/// chain). Each is an independent ambiguity check; an ambiguous or
/// unresolvable `iterator()` stops the chain (there is no sound iterator
/// receiver type left to check `hasNext`/`next` against).
pub fn check_for_loop_convention_ambiguity<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &mut InferenceContext<'db>,
    iterable: ExprId<'db>,
    iterable_ty: &InferTy<'db>,
) {
    let Some(iterable_type) = resolved_class_receiver(ctx, iterable_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(iterable);

    let found = for_loop::<Walk>(ctx, iterable, iterable_type);
    report_lookup(ctx, &found.iterator, "iterator", range);
    if let Some(steps) = found.steps {
        report_lookup(ctx, &steps.has_next, "hasNext", range);
        report_lookup(ctx, &steps.next, "next", range);
    }
}

/// The functions that a `for` loop over `iterable`, a value of the type `ty`
/// that a class bounds, calls: `iterator()`, and `hasNext()` and `next()` on
/// its result.
///
/// The result type of a unique applicable `iterator()` is the receiver of the
/// *further* conventions `hasNext()` and `next()`. Every other outcome
/// (missing, none applicable, or ambiguous) soundly stops any further
/// chaining rather than guessing a receiver, and so does a function without
/// the `operator` modifier.
pub fn for_loop<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    ctx: &InferenceContext<'db>,
    iterable: ExprId<'db>,
    ty: Type<'db>,
) -> ForLoop<'db> {
    let iterator = lookup_operator::<Walk>(ctx, iterable, ty, "iterator", &[]);
    let result = match &iterator {
        OperatorLookup::Found(ty, _, false, _) => resolved_class_receiver(ctx, ty),
        _ => None,
    };
    let steps = result.map(|result| Steps {
        iterator: result,
        has_next: lookup_operator::<Walk>(ctx, iterable, result, "hasNext", &[]),
        next: lookup_operator::<Walk>(ctx, iterable, result, "next", &[]),
    });
    ForLoop { iterator, steps }
}

/// Whether a Kotlin `for` in the body of `func` can loop over `iterable`, an
/// expression of that body with the type `ty`, where `inference` is that of
/// the body: operator functions answer `iterator()`, and `hasNext()` with a
/// `Boolean` and `next()` on its result.
///
/// As kotlinc does, this accepts a member whatever its visibility.
pub fn for_loop_takes<'db, Walk: vlie_inference_context::ExprWalk<'db>>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    inference: &InferenceResult<'db>,
    iterable: ExprId<'db>,
    ty: Type<'db>,
) -> bool {
    let Some(mut ctx) = body_context(db, func) else {
        return false;
    };
    ctx.binding_types.extend(
        inference
            .binding_types
            .iter()
            .map(|(binding, &ty)| (binding, InferTy::Resolved(ty))),
    );
    // The language gives an array its `iterator()`, whatever the classpath has.
    let is_array = vlie_type_views::kotlin_view::array_element(db, ctx.view, ty).is_some();
    if is_array && ty.nullability(db) != Nullability::Nullable {
        return true;
    }
    let Some(receiver) = resolved_class_receiver(&ctx, &InferTy::Resolved(ty)) else {
        return false;
    };
    // Null has the operators that an extension gives it alone.
    let answers = |receiver: Type<'db>, name: &str, lookup: &OperatorLookup<'db>| {
        matches!(lookup, OperatorLookup::Found(_, _, false, _))
            && (!can_be_null(&ctx, receiver) || extension_takes(&ctx, iterable, receiver, name))
    };
    let found = for_loop::<Walk>(&ctx, iterable, receiver);
    answers(receiver, "iterator", &found.iterator)
        && found.steps.is_some_and(|steps| {
            answers(steps.iterator, "hasNext", &steps.has_next)
                && answers(steps.iterator, "next", &steps.next)
                && matches!(
                    &steps.has_next,
                    OperatorLookup::Found(InferTy::Resolved(ty), ..) if is_boolean(&ctx, *ty)
                )
        })
}

/// Reports what [`lookup_operator`] found for one convention member
/// (`iterator`/`hasNext`/`next`/`componentN`) by `name`, gathering members of
/// all receiver bounds as one candidate set: `K06015` at `range` when the
/// resolution is ambiguous, and `K18005` when only a function without the
/// `operator` modifier answers. An empty `range` has no place to report an
/// ambiguity at.
pub fn report_lookup<'db>(
    ctx: &mut InferenceContext<'db>,
    lookup: &OperatorLookup<'db>,
    name: &str,
    range: rowan::TextRange,
) {
    match lookup {
        OperatorLookup::Found(_, _, true, _) => report_missing_modifier(ctx, range, name),
        OperatorLookup::Ambiguous if !range.is_empty() => push_ambiguity_error(ctx, range, name),
        OperatorLookup::Found(..)
        | OperatorLookup::Ambiguous
        | OperatorLookup::Missing
        | OperatorLookup::NoneApplicable => {}
    }
}
