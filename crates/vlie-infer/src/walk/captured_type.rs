// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The type a Kotlin expression has before its captured types are
//! approximated.
//!
//! K2 captures the projections of a receiver, and the result of a member
//! keeps the captured type until a declaration, a branch or an argument
//! approximates it: `m.get()` on a `Box<out Mode>` has a type of its own
//! below `Mode`, and the local `val x = m.get()` is a `Mode`. A published
//! type holds no solver state, so inference records the approximation and
//! here tells which one stands for a captured type.

use vlie_def::MemberDeclKind;
use vlie_hir::{Expr, ExprId, Stmt};
use vlie_resolve::ResolvedName;
use vlie_salsa::TypeId;
use vlie_types::{CaptureSite, InferTy, Type, TypeArg, TypeKind};

use crate::context::{InferenceContext, substitute_owner_type_params, type_args_as_types};

use super::candidate::Candidate;
use super::receivers::class_with_members_of;

/// The subjects of the `when`s of the body whose value has a captured type.
/// A subject that a `when` declares has the type of its initializer.
pub(crate) fn captured_subjects<'db>(ctx: &InferenceContext<'db>) -> Vec<ExprId<'db>> {
    let body = &ctx.bwsm.body;
    let mut captured = Vec::new();
    for (_, expr) in body.exprs.iter() {
        let Expr::Match { scrutinee, .. } = expr else {
            continue;
        };
        if is_captured_when_subject(ctx, *scrutinee) {
            captured.push(*scrutinee);
        }
    }
    captured
}

/// The same classification while a `when` is attributed. A local read
/// synthesized for a declared subject takes the type of its initializer.
pub(crate) fn is_captured_when_subject<'db>(
    ctx: &InferenceContext<'db>,
    subject: ExprId<'db>,
) -> bool {
    let body = &ctx.bwsm.body;
    let value = match &body.exprs[subject] {
        Expr::LocalRef(binding)
            if ctx
                .bwsm
                .source_map
                .expr_source(subject)
                .is_none_or(Option::is_none) =>
        {
            body.local_declarations
                .get(*binding)
                .and_then(|stmt| match &body.stmts[*stmt] {
                    Stmt::Let { initializer, .. } => *initializer,
                    _ => None,
                })
                .unwrap_or(subject)
        }
        _ => subject,
    };
    type_before_approximation(ctx, value).is_some_and(|ty| is_captured(ctx, ty))
}

/// Whether `ty` is a captured type, possibly made nullable or non-null.
/// Kotlin doesn't capture the argument of a parameter declared `out`, whose
/// projection says nothing new.
fn is_captured<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> bool {
    match ty.kind(ctx.db) {
        TypeKind::Captured { owner, index, .. } => {
            vlie_hir::class_type_params(ctx.db, ctx.view, *owner)
                .get(usize::from(*index))
                .is_none_or(|param| param.variance != vlie_def::Variance::Covariant)
        }
        TypeKind::Flexible { lower, .. } => is_captured(ctx, *lower),
        TypeKind::Alias { expansion, .. } => is_captured(ctx, *expansion),
        TypeKind::Intersection(parts) => parts.iter().any(|&part| is_captured(ctx, part)),
        _ => false,
    }
}

/// The type of `expr` with the captured types that its published one
/// approximates. `None` for an expression that gives none: only the result of
/// a call or the read of a member does.
fn type_before_approximation<'db>(
    ctx: &InferenceContext<'db>,
    expr: ExprId<'db>,
) -> Option<Type<'db>> {
    // A captured type reaches a member's result through each receiver of the
    // chain, so the walk goes to its start and back.
    let mut chain = Vec::new();
    let mut at = Some(expr);
    let mut receiver = None;
    while let Some(expr) = at {
        let expr = ctx.bwsm.body.unannotated(expr)?;
        if let Expr::SafeCall { call, .. } = &ctx.bwsm.body.exprs[expr] {
            at = Some(*call);
            continue;
        }
        if let Some(&ty) = ctx.captured_results.get(&expr) {
            receiver = Some(ty);
            break;
        }
        at = match &ctx.bwsm.body.exprs[expr] {
            Expr::Call { receiver, .. } => *receiver,
            Expr::FieldAccess { receiver, .. } => Some(*receiver),
            Expr::Index { base, .. } => Some(*base),
            Expr::Path(_) => None,
            _ => break,
        };
        chain.push(expr);
        // A smart cast gives the receiver another type.
        if at.is_some_and(|receiver| ctx.smart_casts.contains(&receiver)) {
            break;
        }
    }
    for access in chain.into_iter().rev() {
        receiver = member_result(ctx, access, receiver);
    }
    receiver
}

/// The type of `access`, a member read or called on a value of type
/// `receiver`, or on the recorded receiver for `None`, with the projections
/// of the receiver captured.
fn member_result<'db>(
    ctx: &InferenceContext<'db>,
    access: ExprId<'db>,
    receiver: Option<Type<'db>>,
) -> Option<Type<'db>> {
    let expr = &ctx.bwsm.body.exprs[access];
    let written = match expr {
        Expr::Call { receiver, .. } => *receiver,
        Expr::FieldAccess { receiver, .. } => Some(*receiver),
        Expr::Index { base, .. } => Some(*base),
        _ => None,
    };
    let value = receiver.or_else(|| ctx.table.peek_resolved(&ctx.expr_ty(written?), ctx.db));
    if let Some(value) = value {
        // An indexed array and a called function have no declaration to read.
        if matches!(expr, Expr::Index { .. })
            && let Some(element) = array_element(ctx, bare_receiver(ctx, value))
        {
            return Some(element);
        }
        if let Expr::Call { method_name, .. } = expr
            && method_name.as_str() == vlie_resolve::ConventionName::Invoke.as_str()
            && let Some(result) = function_result(ctx, value)
        {
            return Some(result);
        }
    }
    let read = read_member(ctx, access, receiver, value);
    let invoked = ctx.invoked_operators.get(&access);
    if invoked.is_none() && !calls_property(ctx, access) {
        return read;
    }
    // The call names a value and calls the function it holds or its `invoke`.
    let callee = read.or_else(|| called_local(ctx, access))?;
    match invoked {
        Some(&(owner, index)) => declared_result(ctx, callee, owner, index),
        None => function_result(ctx, callee),
    }
}

/// The type of the declaration that `access` names, read on `receiver`, the
/// dispatch receiver that inference recorded or the written one, `value`.
fn read_member<'db>(
    ctx: &InferenceContext<'db>,
    access: ExprId<'db>,
    receiver: Option<Type<'db>>,
    value: Option<Type<'db>>,
) -> Option<Type<'db>> {
    let (name, owner, index) = member_of(ctx, access)?;
    let dispatch = ctx
        .in_progress
        .dispatch_receiver_types
        .get(&access)
        .copied();
    if let Some(property) = Candidate::extension_property(ctx, &name, dispatch) {
        let receiver = value
            .or_else(|| super::extension_property::implicit_receiver_of(ctx, access, &name))?;
        return super::delegate::captured_extension_result(ctx, &property, receiver);
    }
    declared_result(ctx, receiver.or(dispatch).or(value)?, owner, index)
}

/// The member that `access` reads or calls.
fn member_of<'db>(
    ctx: &InferenceContext<'db>,
    access: ExprId<'db>,
) -> Option<(ResolvedName<'db>, TypeId<'db>, u32)> {
    let facts = &ctx.in_progress;
    let name = facts.path_resolutions.get(access).cloned().or_else(|| {
        let (owner, member_index) = facts
            .call_resolutions
            .get(access)
            .copied()
            .flatten()
            .or_else(|| facts.field_resolutions.get(access).copied().flatten())?;
        Some(ResolvedName::Member {
            owner,
            member_index,
        })
    })?;
    match name {
        ResolvedName::Member {
            owner,
            member_index,
        }
        | ResolvedName::Extension {
            receiver: owner,
            member_index,
        } => Some((name, owner, member_index)),
        _ => None,
    }
}

/// Whether `access` is a call that names a property, whose value it calls.
fn calls_property<'db>(ctx: &InferenceContext<'db>, access: ExprId<'db>) -> bool {
    matches!(ctx.bwsm.body.exprs[access], Expr::Call { .. })
        && member_of(ctx, access).is_some_and(|(_, owner, index)| {
            ctx.type_decl(owner)
                .member(ctx.db, index)
                .is_some_and(|member| {
                    matches!(
                        member.kind,
                        MemberDeclKind::Property { .. } | MemberDeclKind::Field { .. }
                    )
                })
        })
}

/// The type of the local whose value the call `access` calls.
fn called_local<'db>(ctx: &InferenceContext<'db>, access: ExprId<'db>) -> Option<Type<'db>> {
    let &(owner, binding) = ctx.value_callees.get(&access)?;
    if owner == ctx.func {
        ctx.table
            .peek_resolved(ctx.binding_types.get(&binding)?, ctx.db)
    } else {
        super::class_facts::captured_declared_type(ctx, owner, binding)
    }
}

fn function_result<'db>(ctx: &InferenceContext<'db>, function: Type<'db>) -> Option<Type<'db>> {
    match bare_receiver(ctx, function).kind(ctx.db) {
        TypeKind::Function { ret, .. } => Some(*ret),
        _ => None,
    }
}

/// The type that the member `index` of `owner` declares, on a receiver of
/// type `receiver`.
fn declared_result<'db>(
    ctx: &InferenceContext<'db>,
    receiver: Type<'db>,
    owner: TypeId<'db>,
    index: u32,
) -> Option<Type<'db>> {
    let class = class_with_members_of(ctx, bare_receiver(ctx, receiver), owner)?;
    match super::resolve::member_type_from_index(ctx, owner, index) {
        InferTy::Resolved(declared) => substitute_captured(ctx, class, owner, declared),
        _ => None,
    }
}

/// `ty` as the class that has the members of a value of that type, without
/// what says where it comes from. A Kotlin `vararg` and a Java array have an
/// `Array<out E>`.
fn bare_receiver<'db>(ctx: &InferenceContext<'db>, mut ty: Type<'db>) -> Type<'db> {
    let mut visited: smallvec::SmallVec<[Type<'db>; 4]> = smallvec::SmallVec::new();
    loop {
        let next = match ty.kind(ctx.db) {
            TypeKind::Flexible { lower, .. } => *lower,
            TypeKind::Alias { expansion, .. } => *expansion,
            TypeKind::Captured { .. } => match ty.captured_upper(ctx.db) {
                Some(upper) => upper,
                None => return ty,
            },
            TypeKind::Array(element)
                if crate::kotlin_view::primitive_of(ctx.db, *element).is_none() =>
            {
                let args = Box::new([TypeArg::Covariant(*element)]);
                return crate::kotlin_view::kotlin_class(ctx.db, ctx.view, "Array", args)
                    .unwrap_or(ty);
            }
            _ => return ty,
        };
        if visited.contains(&ty) {
            return ty;
        }
        visited.push(ty);
        ty = next;
    }
}

/// The element of the Kotlin `Array` `array`, its projection captured.
fn array_element<'db>(ctx: &InferenceContext<'db>, array: Type<'db>) -> Option<Type<'db>> {
    crate::kotlin_view::array_element(ctx.db, ctx.view, array)?;
    match capture(ctx, array).kind(ctx.db) {
        TypeKind::Applied { args, .. } => args.first()?.inner(),
        _ => None,
    }
}

fn capture<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    super::resolve::capture_kotlin_type(ctx, ty, CaptureSite::Receiver)
}

/// `declared`, a member type of `owner`, on a receiver of type `class`, with
/// the captured projections of `class` and of its enclosing types for the
/// type parameters.
fn substitute_captured<'db>(
    ctx: &InferenceContext<'db>,
    class: Type<'db>,
    owner: TypeId<'db>,
    declared: Type<'db>,
) -> Option<Type<'db>> {
    let db = ctx.db;
    let is_owner =
        |ty: &Type<'db>| matches!(ty.kind(db), TypeKind::Applied { base, .. } if *base == owner);
    let captured = capture(ctx, class);
    let site = if is_owner(&captured) {
        captured
    } else {
        *crate::supertypes::parameterized_supertypes(db, ctx.view, captured)
            .iter()
            .find(|ty| is_owner(ty))?
    };
    let mut ty = declared;
    let mut level = Some(site);
    while let Some(site) = level {
        let TypeKind::Applied { base, args, outer } = site.kind(db) else {
            break;
        };
        ty =
            substitute_owner_type_params(db, *base, ty, &type_args_as_types(db, *base, args), None);
        level = outer.map(|outer| capture(ctx, outer));
    }
    Some(ty)
}

#[cfg(test)]
mod tests {
    use vlie_hir::FunctionLoc;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{CaptureBounds, Nullability};

    use super::*;

    #[test]
    fn bare_receiver_terminates_on_mutually_bounded_captures() {
        let mut fixture = TestDb::new();
        let (sf, file) = fixture.add_kotlin("class Box<A : B, B : A>\nfun f() {}\n");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(1), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = vlie_resolve::file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let box_id = TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::from_segments("", &["Box"]),
        );
        let self_a = Type::capture_self_placeholder(db, box_id, 0);
        let self_b = Type::capture_self_placeholder(db, box_id, 1);
        let cap_a = Type::new(
            db,
            TypeKind::Captured {
                owner: box_id,
                index: 0,
                upper: self_b,
                lower: None,
                site: CaptureSite::Receiver,
                siblings: Box::new([CaptureBounds {
                    index: 1,
                    upper: self_a,
                    lower: None,
                }]),
            },
            Nullability::NotNull,
        );
        // Confirm the captures really cycle (`A -> B -> A`) before invoking `bare_receiver`.
        let cap_b = cap_a.captured_upper(db).unwrap();
        assert_eq!(cap_b.captured_upper(db), Some(cap_a));

        let result = bare_receiver(&ctx, cap_a);
        assert!(matches!(result.kind(db), TypeKind::Captured { .. }));
    }

    #[test]
    fn ordinary_block_before_when_is_not_captured_subject() {
        let mut fixture = TestDb::new();
        let (_, file) = fixture.add_kotlin(
            "class Box<T>(private val v: T) { fun get(): T = v }\n\
             fun f(box: Box<out Any>) {\n\
                 val x = box.get()\n\
                 when (x) {\n\
                     else -> Unit\n\
                 }\n\
             }\n\
             fun g(box: Box<out Any>, other: Any) {\n\
                 val x = box.get()\n\
                 when (other) {\n\
                     else -> Unit\n\
                 }\n\
             }\n\
             fun h(box: Box<out Any>) {\n\
                 when (val x = box.get()) {\n\
                     else -> Unit\n\
                 }\n\
             }\n",
        );
        fixture.seal_workspace();
        let db = fixture.db();

        for top_level in [1, 2] {
            let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(top_level), 0);
            let bwsm = vlie_hir::function_body(db, func);
            let result = crate::inference_cyclic(db, func);
            let scrutinee = bwsm
                .body
                .exprs
                .iter()
                .find_map(|(_, e)| match e {
                    Expr::Match { scrutinee, .. } => Some(*scrutinee),
                    _ => None,
                })
                .expect("when expression");
            assert!(
                !result.is_captured_subject(scrutinee),
                "ordinary block before when (top_level={top_level}) must not be recorded as a captured subject"
            );
        }

        // Control: a declared `when (val x = box.get())` subject IS captured.
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(3), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let result = crate::inference_cyclic(db, func);
        let scrutinee = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::Match { scrutinee, .. } => Some(*scrutinee),
                _ => None,
            })
            .expect("when expression");
        assert!(
            result.is_captured_subject(scrutinee),
            "declared `when (val x = box.get())` subject should be recorded as captured"
        );
    }
}
