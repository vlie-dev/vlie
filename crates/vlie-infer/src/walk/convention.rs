// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin `for`-loop (`iterator`/`hasNext`/`next`), destructuring-declaration
//! (`componentN`), and value-call (`invoke`) convention checks.
//!
//! `for`-loop and destructuring lookups reuse [`super::delegate::lookup_operator`]
//! — the same receiver-scoped member-closure resolution the delegate-operator
//! facet (`getValue`/`setValue`/`provideDelegate`) established — reporting
//! ambiguity under `K06015` (`KConventionCallAmbiguity`) and a missing
//! `operator` modifier under `K18005` (`KOperatorModifierRequired`). Value
//! `invoke` checks inspect the selected `invoke` declaration first so an
//! unrelated same-arity `operator` extension does not suppress `K18005` on an
//! unmarked member `invoke`.

use vlie_def::{MemberDeclKind, MemberItem};
use vlie_hir::{ExprId, FunctionLoc, InferenceResult, MemberId};
use vlie_resolve::ResolvedName;
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{InferTy, Nullability, PrimitiveType, Type, TypeKind};

use crate::context::InferenceContext;

use super::candidate::Candidate;
use super::delegate::{OperatorLookup, extension_result, lookup_operator, push_ambiguity_error};
use super::operator_selection::is_operator;

/// The receiver type when at least one concrete class type bounds `ty` (after
/// peeling type aliases, flexible types, captured types, intersections, and
/// type parameter bounds via [`super::receivers::member_classes`]).
fn resolved_class_receiver<'db>(
    ctx: &InferenceContext<'db>,
    ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    let InferTy::Resolved(t) = *ty else {
        return None;
    };
    super::receivers::member_classes(ctx, t)
        .into_iter()
        .any(|class| matches!(class.kind(ctx.db), TypeKind::Applied { .. }))
        .then_some(t)
}

/// Reports what [`lookup_operator`] found for one convention member
/// (`iterator`/`hasNext`/`next`/`componentN`) by `name`, gathering members of
/// all receiver bounds as one candidate set: `K06015` at `range` when the
/// resolution is ambiguous, and `K18005` when only a function without the
/// `operator` modifier answers. An empty `range` has no place to report an
/// ambiguity at.
fn report_lookup<'db>(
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

/// What a `for` loop finds for the functions it calls.
struct ForLoop<'db> {
    /// `iterator()` on the value it loops over.
    iterator: OperatorLookup<'db>,
    /// The type `iterator()` gives, when a class bounds it, with `hasNext()`
    /// and `next()` on it. `None` where no operator answers `iterator()`:
    /// kotlinc reads nothing from an `iterator` it can't call as one.
    steps: Option<Steps<'db>>,
}

/// What a `for` loop finds on its iterator.
struct Steps<'db> {
    iterator: Type<'db>,
    has_next: OperatorLookup<'db>,
    next: OperatorLookup<'db>,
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
fn for_loop<'db>(
    ctx: &InferenceContext<'db>,
    iterable: ExprId<'db>,
    ty: Type<'db>,
) -> ForLoop<'db> {
    let iterator = lookup_operator(ctx, iterable, ty, "iterator", &[]);
    let result = match &iterator {
        OperatorLookup::Found(ty, _, false, _) => resolved_class_receiver(ctx, ty),
        _ => None,
    };
    let steps = result.map(|result| Steps {
        iterator: result,
        has_next: lookup_operator(ctx, iterable, result, "hasNext", &[]),
        next: lookup_operator(ctx, iterable, result, "next", &[]),
    });
    ForLoop { iterator, steps }
}

/// Whether a Kotlin `for` in the body of `func` can loop over `iterable`, an
/// expression of that body with the type `ty`, where `inference` is that of
/// the body: operator functions answer `iterator()`, and `hasNext()` with a
/// `Boolean` and `next()` on its result.
///
/// As kotlinc does, this accepts a member whatever its visibility.
pub fn for_loop_takes<'db>(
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
    let is_array = crate::kotlin_view::array_element(db, ctx.view, ty).is_some();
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
    let found = for_loop(&ctx, iterable, receiver);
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

/// Whether a value of the type `ty` that a class bounds can be null: the type
/// says so, or each of the classes that bound it does.
fn can_be_null<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    ty.nullability(ctx.db) == Nullability::Nullable
        || super::receivers::member_classes(ctx, ty)
            .iter()
            .all(|class| class.nullability(ctx.db) == Nullability::Nullable)
}

/// Which of the functions `members` an operator can call from the body of
/// `func`, one answer for each, in their order. Kotlin declares such a
/// function with `operator`, on it or on one it overrides, and takes a Java
/// method as one.
pub fn operator_functions<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    members: &[MemberId<'db>],
) -> Vec<bool> {
    let Some(ctx) = body_context(db, func) else {
        return vec![false; members.len()];
    };
    members
        .iter()
        .map(|member| {
            let name = ResolvedName::Member {
                owner: member.owner,
                member_index: member.index,
            };
            is_operator(&ctx, &name)
        })
        .collect()
}

/// A context for questions about the body of `func`, which knows no type of a
/// local.
fn body_context<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Option<InferenceContext<'db>> {
    let file = db.lookup_file(func.file(db))?;
    let body = vlie_hir::function_body(db, func);
    let imports = vlie_resolve::file_import_map(db, file);
    Some(InferenceContext::new(db, func, body, imports))
}

/// Whether an operator extension `name` without parameters in scope at `at`
/// takes `receiver`, a value that can be null.
fn extension_takes<'db>(
    ctx: &InferenceContext<'db>,
    at: ExprId<'db>,
    receiver: Type<'db>,
    name: &str,
) -> bool {
    super::call::extensions_in_scope(ctx, at, name, receiver)
        .iter()
        .filter(|found| is_operator(ctx, found))
        .filter_map(|found| Candidate::operator_extension(ctx, found))
        .any(|found| found.takes_arity(1) && extension_result(ctx, &found, receiver).is_some())
}

/// Whether `ty` is a `Boolean` that is known not to be null. The boxed type
/// that a Java method declares isn't, unless an annotation says so.
fn is_boolean<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Primitive(primitive) => *primitive == PrimitiveType::Boolean,
        TypeKind::Applied { base, .. } => {
            ty.nullability(ctx.db) == Nullability::NotNull
                && (base.is(ctx.db, WellKnownType::KotlinBoolean)
                    || base.is(ctx.db, WellKnownType::JavaLangBoolean))
        }
        _ => false,
    }
}

/// Whether member `member_index` of `owner` is a method named `name`.
fn member_is_method_named<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member_index: u32,
    name: &str,
) -> bool {
    if let Some(members) = vlie_hir::local_or_anon_members(ctx.db, owner) {
        return matches!(
            members.get(member_index as usize),
            Some(MemberItem::Method(method)) if method.name.as_str() == name
        );
    }
    ctx.type_decl(owner)
        .member(ctx.db, member_index)
        .is_some_and(|member| {
            matches!(member.kind, MemberDeclKind::Method { .. }) && member.name.as_str() == name
        })
}

/// K18005: the convention `name` is answered only by a function without the
/// `operator` modifier.
fn report_missing_modifier(ctx: &mut InferenceContext<'_>, range: rowan::TextRange, name: &str) {
    if !range.is_empty() {
        super::kotlin_call::report_kotlin_overload(
            ctx,
            vlie_common::DiagnosticKind::KOperatorModifierRequired,
            range,
            name,
        );
    }
}

/// K18005 at the call `at` of a value of type `value` whose `invoke` lacks the
/// `operator` modifier.
pub(super) fn check_invoke_modifier<'db>(
    ctx: &mut InferenceContext<'db>,
    at: ExprId<'db>,
    value: Type<'db>,
    args: &[Type<'db>],
) {
    let name = vlie_resolve::ConventionName::Invoke.as_str();
    if let Some((owner, member_index)) = ctx.in_progress.call_resolutions.get(at).copied().flatten()
        && member_is_method_named(ctx, owner, member_index, name)
    {
        let resolved = ResolvedName::Member {
            owner,
            member_index,
        };
        if !super::operator_selection::is_operator(ctx, &resolved) {
            let range = ctx.expr_diagnostic_range(at);
            report_missing_modifier(ctx, range, name);
        }
        return;
    }
    if resolved_class_receiver(ctx, &InferTy::Resolved(value)).is_some()
        && let OperatorLookup::Found(_, _, true, _) = lookup_operator(ctx, at, value, name, args)
    {
        let range = ctx.expr_diagnostic_range(at);
        report_missing_modifier(ctx, range, name);
    }
}

/// `K06015`'s `for`-loop facet: `for (x in xs)` desugars to `xs.iterator()`
/// then repeated `.next()` calls guarded by `.hasNext()` (see
/// `crates/vlie-hir/src/lower/lower_kotlin/stmt.rs`'s `lower_kt_for_stmt`).
/// The synthetic `iterator()` call drives all three checks so each
/// ambiguity is reported only once, at the iterable:
/// `iterator()` over the iterable's own type, then `hasNext()` and `next()`
/// chained over `iterator()`'s resolved return type (mirroring
/// `check_delegate_contract`'s `provideDelegate` → `getValue`/`setValue`
/// chain). Each is an independent ambiguity check; an ambiguous or
/// unresolvable `iterator()` stops the chain (there is no sound iterator
/// receiver type left to check `hasNext`/`next` against).
pub(super) fn check_for_loop_convention_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    iterable: ExprId<'db>,
    iterable_ty: &InferTy<'db>,
) {
    let Some(iterable_type) = resolved_class_receiver(ctx, iterable_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(iterable);

    let found = for_loop(ctx, iterable, iterable_type);
    report_lookup(ctx, &found.iterator, "iterator", range);
    if let Some(steps) = found.steps {
        report_lookup(ctx, &steps.has_next, "hasNext", range);
        report_lookup(ctx, &steps.next, "next", range);
    }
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
pub(super) fn check_componentn_convention_ambiguity<'db>(
    ctx: &mut InferenceContext<'db>,
    receiver: ExprId<'db>,
    receiver_ty: &InferTy<'db>,
    component_name: &str,
) {
    let Some(receiver_type) = resolved_class_receiver(ctx, receiver_ty) else {
        return;
    };
    let range = ctx.expr_diagnostic_range(receiver);
    let found = lookup_operator(ctx, receiver, receiver_type, component_name, &[]);
    report_lookup(ctx, &found, component_name, range);
}
