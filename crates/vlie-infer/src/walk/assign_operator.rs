// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The operator a Kotlin compound assignment `a op= b` selects (Kotlin
//! specification, "Compound assignments"): the assignment operator
//! `a.opAssign(b)`, which mutates the value `a` holds, or the value operator
//! `a = a.op(b)`, which writes a new value to `a`. Each is applicable when a
//! member of `a`'s type or an extension in scope whose receiver `a`'s type
//! satisfies accepts `b`, and the value operator also needs its result to be
//! assignable back to `a`. A Kotlin built-in type takes the operators the
//! language gives it instead, because its JVM signatures can't tell a
//! read-only collection from a mutable one. Flow analysis reads the selection
//! to tell whether the assignment writes its target local.

use vlie_hir::{BinaryOp, CompoundAssignOperator, ExprId};
use vlie_resolve::ResolvedName;
use vlie_types::{InferTy, Nullability, Type, TypeKind};

use crate::context::InferenceContext;
use crate::subtype_checker::SubtypeChecker;

use super::candidate::{Candidate, Site};
use super::overload::CallSelection;

/// Record the operator the Kotlin compound assignment `expr_id`, `target op=
/// value`, selects. Nothing is recorded when neither operator applies, or
/// when both do, where the choice rests on whether the target can be
/// reassigned: kotlinc takes the assignment operator for a target that
/// can't, and reports an ambiguity for one that can.
pub(super) fn record_kotlin_compound_assignment<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target: ExprId<'db>,
    value: ExprId<'db>,
    op: BinaryOp,
) {
    let Some((assign_name, value_name)) = operator_names(op) else {
        return;
    };
    let target_ty = match ctx.expr_ty(target) {
        InferTy::Var(_) => return,
        ty => super::overload::arg_type(ctx, &ty),
    };
    if matches!(target_ty.kind(ctx.db), TypeKind::Error) {
        return;
    }
    let selected = match built_in(ctx, target_ty, op) {
        Some(selected) => selected,
        None => declared(ctx, expr_id, target_ty, (assign_name, value_name), value),
    };
    if let Some(selected) = selected {
        ctx.compound_assign_operators.insert(expr_id, selected);
    }
}

/// The selection the declarations of a target type's operators make: its
/// members and the extensions in scope.
fn declared<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_ty: Type<'db>,
    (assign_name, value_name): (&str, &str),
    value: ExprId<'db>,
) -> Option<CompoundAssignOperator> {
    let value_ty = ctx.expr_ty(value);
    let assign = operator_result(ctx, expr_id, target_ty, assign_name, value, &value_ty).is_some();
    let rebinds = operator_result(ctx, expr_id, target_ty, value_name, value, &value_ty)
        .is_some_and(|result| assignable(ctx, result, target_ty));
    match (assign, rebinds) {
        (true, false) => Some(CompoundAssignOperator::Assign),
        (false, true) => Some(CompoundAssignOperator::Value),
        _ => None,
    }
}

/// The assignment operator's name and the value operator's for `op`.
fn operator_names(op: BinaryOp) -> Option<(&'static str, &'static str)> {
    Some(match op {
        BinaryOp::Add => ("plusAssign", "plus"),
        BinaryOp::Sub => ("minusAssign", "minus"),
        BinaryOp::Mul => ("timesAssign", "times"),
        BinaryOp::Div => ("divAssign", "div"),
        BinaryOp::Mod => ("remAssign", "rem"),
        _ => return None,
    })
}

/// The result type of the function `name` the call `target.name(value)`
/// selects: a member of `target_ty`, else an extension in scope whose
/// receiver `target_ty` satisfies.
fn operator_result<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_ty: Type<'db>,
    name: &str,
    value: ExprId<'db>,
    value_ty: &InferTy<'db>,
) -> Option<Type<'db>> {
    let args = [value];
    let arg_types = [super::overload::arg_type(ctx, value_ty)];
    let select = |candidates: Vec<Candidate<'db>>| {
        CallSelection::among(ctx, candidates, &arg_types, &args)
            .applicable_candidate()
            .map(|candidate| candidate.result.probe())
    };
    select(member_candidates(
        ctx, expr_id, target_ty, name, &args, value_ty,
    ))
    .or_else(|| select(extension_candidates(ctx, expr_id, target_ty, name)))
}

/// The member functions named `name` of `target_ty`, its own and inherited
/// ones, each read as a member of the target's type.
fn member_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_ty: Type<'db>,
    name: &str,
    args: &[ExprId<'db>],
    value_ty: &InferTy<'db>,
) -> Vec<Candidate<'db>> {
    let call = super::call::ReceiverCall {
        expr_id,
        method_name: name,
        args,
        arg_tys: std::slice::from_ref(value_ty),
        type_args: &[],
    };
    let Some(lookup) = super::call::SelectionLookup::at_site(ctx, &call, target_ty) else {
        return Vec::new();
    };
    super::kotlin_call::receiver_members(
        ctx,
        lookup.tid,
        &lookup.receiver_args,
        lookup.written,
        &lookup.supers,
        name,
    )
    .into_iter()
    .map(|member| member.candidate)
    .collect()
}

/// The extension functions named `name` in scope at `expr_id` whose receiver
/// `target_ty` satisfies, each with its receiver left out of its
/// parameters.
fn extension_candidates<'db>(
    ctx: &InferenceContext<'db>,
    expr_id: ExprId<'db>,
    target_ty: Type<'db>,
    name: &str,
) -> Vec<Candidate<'db>> {
    let scope = ctx
        .bwsm
        .scopes
        .expr_scopes
        .get(&expr_id)
        .copied()
        .unwrap_or(ctx.bwsm.scopes.root);
    vlie_resolve::resolve_callee_in_body(
        ctx.db,
        ctx.fim(),
        ctx.func,
        &ctx.bwsm,
        scope,
        name,
        &crate::InferredSupertypes,
    )
    .iter()
    .filter_map(|resolved| extension_candidate(ctx, resolved, target_ty))
    .collect()
}

/// `resolved` as an extension on `target_ty`, or `None` when it is no
/// extension or its receiver doesn't accept the target.
fn extension_candidate<'db>(
    ctx: &InferenceContext<'db>,
    resolved: &ResolvedName<'db>,
    target_ty: Type<'db>,
) -> Option<Candidate<'db>> {
    match resolved {
        // A source top-level function lists its value parameters alone.
        ResolvedName::TopLevelFn { file, item_index } => {
            let sf = ctx.db.lookup_file(*file)?;
            let vlie_def::Item::Function(f) =
                ctx.declarations(sf).items.get(*item_index as usize)?
            else {
                return None;
            };
            let receiver_ref = f.receiver_type.as_ref()?;
            let fim = vlie_resolve::file_import_map(ctx.db, sf);
            let receiver = crate::context::resolve_type_ref_impl(ctx.db, &fim, receiver_ref);
            if !receiver_accepts(ctx, receiver, target_ty) {
                return None;
            }
            Candidate::of(ctx, resolved, Site::Declared)
        }
        // A top-level function read from its file's facade class has its
        // extension receiver as its first parameter. An operator is a member
        // or an extension, so a facade's operator of two parameters is an
        // extension.
        ResolvedName::Member { owner, .. }
        | ResolvedName::Extension {
            receiver: owner, ..
        } if ctx.type_decl(*owner).is_kotlin_file_facade(ctx.db) => {
            let mut candidate = Candidate::of(ctx, resolved, Site::Declared)?;
            if candidate.params.len() != 2 || candidate.varargs {
                return None;
            }
            let receiver = candidate.params.remove(0);
            receiver_accepts(ctx, receiver, target_ty).then_some(candidate)
        }
        _ => None,
    }
}

/// Whether a value of `target_ty` satisfies the extension receiver
/// `receiver`, compared by class. A receiver that names no class, such as a
/// type parameter, is never ruled out.
fn receiver_accepts<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    target_ty: Type<'db>,
) -> bool {
    match receiver.kind(ctx.db) {
        TypeKind::Applied { base, .. } => {
            let class = Type::new(
                ctx.db,
                TypeKind::Applied {
                    base: *base,
                    args: Box::new([]),
                    outer: None,
                },
                Nullability::NotNull,
            );
            SubtypeChecker::new(ctx.db, ctx.view).is_subtype(target_ty, class)
        }
        TypeKind::Error => false,
        _ => true,
    }
}

/// Whether the value operator's `result` can be assigned back to a target of
/// `target_ty`, compared by class: `list += x` on a `MutableList` can't take
/// `plus`, which returns a read-only `List`. A result that names no class is
/// never ruled out.
fn assignable<'db>(ctx: &InferenceContext<'db>, result: Type<'db>, target_ty: Type<'db>) -> bool {
    let (TypeKind::Applied { base, .. }, TypeKind::Applied { base: target, .. }) =
        (result.kind(ctx.db), target_ty.kind(ctx.db))
    else {
        return !matches!(result.kind(ctx.db), TypeKind::Error | TypeKind::Unit);
    };
    let class = |base| {
        Type::new(
            ctx.db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    SubtypeChecker::new(ctx.db, ctx.view).is_subtype(class(*base), class(*target))
}

/// The selection for a Kotlin built-in type, or `None` for any other type:
/// the operators the language and `kotlin.collections` give it, which its
/// JVM signatures can't tell, since they erase a read-only collection and a
/// mutable one to the same `java.util` interface. A number, character or
/// string only has the value operators. A mutable collection, a `java.util`
/// one included, takes `plusAssign`/`minusAssign`, and a read-only one
/// `plus`/`minus`; neither has another operator.
fn built_in<'db>(
    ctx: &InferenceContext<'db>,
    target_ty: Type<'db>,
    op: BinaryOp,
) -> Option<Option<CompoundAssignOperator>> {
    use vlie_salsa::WellKnownType as W;

    let db = ctx.db;
    if matches!(target_ty.kind(db), TypeKind::Primitive(_))
        || [
            W::KotlinInt,
            W::KotlinLong,
            W::KotlinShort,
            W::KotlinByte,
            W::KotlinDouble,
            W::KotlinFloat,
            W::KotlinChar,
            W::KotlinString,
        ]
        .into_iter()
        .any(|known| target_ty.is_bare(db, known))
    {
        return Some(Some(CompoundAssignOperator::Value));
    }
    let well_known = |t: Type<'db>| match t.kind(db) {
        TypeKind::Applied { base, .. } => W::of(&base.fqn(db)),
        _ => None,
    };
    let mutable = |t: Type<'db>| {
        matches!(
            well_known(t),
            Some(
                W::KotlinMutableCollection
                    | W::KotlinMutableList
                    | W::KotlinMutableSet
                    | W::KotlinMutableMap
                    | W::JavaUtilCollection
                    | W::JavaUtilList
                    | W::JavaUtilSet
                    | W::JavaUtilMap
            )
        )
    };
    let read_only = |t: Type<'db>| {
        matches!(
            well_known(t),
            Some(W::KotlinCollection | W::KotlinList | W::KotlinSet | W::KotlinMap)
        )
    };
    let selected = if read_only(target_ty) {
        CompoundAssignOperator::Value
    } else if mutable(target_ty)
        || crate::supertypes::parameterized_supertypes(db, ctx.view, target_ty)
            .iter()
            .any(|&sup| mutable(sup))
    {
        CompoundAssignOperator::Assign
    } else {
        return None;
    };
    Some(matches!(op, BinaryOp::Add | BinaryOp::Sub).then_some(selected))
}
