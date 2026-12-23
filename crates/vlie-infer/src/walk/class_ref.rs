// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin class references: `X::class`, `x::class` and the Java class a
//! `KClass` stands for.

use vlie_def::{Name, TypeRef};
use vlie_hir::{Expr, ExprId};
use vlie_salsa::{DeclOrigin, FqName, TypeId, WellKnownType};
use vlie_types::{InferTy, Nullability, Type, TypeArg, TypeKind};

use crate::context::InferenceContext;

/// Type `X::class` whose `X` is written as a type, `Array<Int>::class`.
pub(super) fn infer_class_ref_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &TypeRef,
) {
    let at = ctx.expr_position(expr_id);
    let named = super::resolve::resolve_type_ref_in_body_scope(ctx, type_ref, at);
    super::resolve::report_unresolved_type_ref(ctx, expr_id, type_ref);
    record_named_class(ctx, expr_id, named);
}

/// Type `of::class`. A name of a type refers to that class, and any other
/// expression to the class of its value, which a subclass can be.
pub(super) fn infer_class_ref_expr<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    of: ExprId<'db>,
) {
    if let Some(named) = qualified_type(ctx, of) {
        record_named_class(ctx, expr_id, named);
        return;
    }
    let of_ty = super::func::standalone_result(ctx, ctx.expr_ty(of));
    let InferTy::Resolved(ty) = of_ty else {
        let ty = ctx.error_ty();
        ctx.in_progress.record_expr(expr_id, ty);
        return;
    };
    if super::lint::denotes_type(ctx, of) {
        record_named_class(ctx, expr_id, ty);
    } else {
        let ty = kclass_type(ctx, TypeArg::Covariant(not_null(ctx, ty)));
        ctx.in_progress.record_expr(expr_id, ty);
    }
}

/// The type a dotted name in `a.b.X::class` names. A selection that reached a
/// member is a value of that member's type instead.
fn qualified_type<'db>(ctx: &InferenceContext<'db>, of: ExprId<'db>) -> Option<Type<'db>> {
    if let Some(Some(_)) = ctx.in_progress.field_resolutions.get(of) {
        return None;
    }
    let mut path = Vec::new();
    let mut at = of;
    while let Expr::FieldAccess { receiver, name } = &ctx.bwsm.body.exprs[at] {
        path.push(Name::new(name.as_str()));
        at = *receiver;
    }
    let Expr::Path(root) = &ctx.bwsm.body.exprs[at] else {
        return None;
    };
    if path.is_empty() {
        return None;
    }
    path.extend(root.segments.iter().rev().map(|s| Name::new(s.as_str())));
    path.reverse();
    let name = path.pop()?;
    let type_ref = TypeRef::named(path, name);
    vlie_resolve::resolve_type_ref_to_id(ctx.db, ctx.fim(), &type_ref)?;
    let at = ctx.expr_position(of);
    Some(super::resolve::resolve_type_ref_in_body_scope(
        ctx, &type_ref, at,
    ))
}

fn record_named_class<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    named: Type<'db>,
) {
    if let TypeKind::Applied { base, .. } = named.kind(ctx.db) {
        ctx.in_progress
            .type_names
            .insert(expr_id, vlie_hir::TypeName::ClassLiteral(*base));
    }
    let ty = kclass_type(ctx, TypeArg::Invariant(not_null(ctx, named)));
    ctx.in_progress.record_expr(expr_id, ty);
}

/// A class reference is of a class, or of a value's, so nothing it names is
/// nullable or of platform nullability.
fn not_null<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    Type::new(ctx.db, ty.kind(ctx.db).clone(), Nullability::NotNull)
}

/// `kotlin.reflect.KClass<arg>`. A type that didn't resolve leaves the whole
/// reference unknown.
fn kclass_type<'db>(ctx: &InferenceContext<'db>, arg: TypeArg<'db>) -> InferTy<'db> {
    if arg.inner().is_some_and(|t| t.has_error(ctx.db)) {
        return ctx.error_ty();
    }
    applied(ctx, WellKnownType::KotlinKClass, arg, Nullability::NotNull)
}

/// The type of `reference.name` for the `kotlin.jvm` extension properties
/// that give the Java class of a `KClass`, or `None` for any other property.
pub(super) fn java_class_of_kclass<'db>(
    ctx: &InferenceContext<'db>,
    reference: &InferTy<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    let nullability = match name {
        "java" | "javaObjectType" => Nullability::NotNull,
        "javaPrimitiveType" => Nullability::Nullable,
        _ => return None,
    };
    let InferTy::Resolved(reference) = reference else {
        return None;
    };
    let TypeKind::Applied { base, args, .. } = reference.kind(ctx.db) else {
        return None;
    };
    let [arg] = args.as_ref() else {
        return None;
    };
    base.is(ctx.db, WellKnownType::KotlinKClass)
        .then(|| applied(ctx, WellKnownType::JavaLangClass, arg.clone(), nullability))
}

fn applied<'db>(
    ctx: &InferenceContext<'db>,
    base: WellKnownType,
    arg: TypeArg<'db>,
    nullability: Nullability,
) -> InferTy<'db> {
    let base = well_known_id(ctx, base);
    InferTy::Resolved(Type::new(
        ctx.db,
        TypeKind::Applied {
            base,
            args: Box::new([arg]),
            outer: None,
        },
        nullability,
    ))
}

fn well_known_id<'db>(ctx: &InferenceContext<'db>, known: WellKnownType) -> TypeId<'db> {
    let (package, path) = (known.package(), known.class_path());
    vlie_def::resolve_type_id_in_view(ctx.db, ctx.view, package, known.simple_name())
        .unwrap_or_else(|| {
            TypeId::new(
                ctx.db,
                DeclOrigin::Error,
                FqName::from_segments(package, path),
            )
        })
}
