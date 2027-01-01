// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin class references: `X::class`, `x::class` and the Java class a
//! `KClass` stands for.

use vlie_hir_queries::{Expr, ExprId};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{DeclOrigin, FqName, TypeId, WellKnownType};
use vlie_type_model::{InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// Type `X::class` whose `X` is written as a type, `Array<Int>::class`.
pub fn infer_class_ref_type<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    type_ref: &TypeRef,
) {
    let at = ctx.expr_position(expr_id);
    let named =
        crate::member_access_and_type_resolution::resolve_type_ref_in_body_scope(ctx, type_ref, at);
    crate::member_access_and_type_resolution::report_unresolved_type_ref(ctx, expr_id, type_ref);
    record_named_class(ctx, expr_id, named);
}

/// Type `of::class`. A name of a type refers to that class, and any other
/// expression to the class of its value, which a subclass can be.
pub fn infer_class_ref_expr<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    of: ExprId<'db>,
) {
    if let Some(named) = qualified_type(ctx, of) {
        record_named_class(ctx, expr_id, named);
        return;
    }
    let of_ty = vlie_inference_type_attribution::functional_targets::standalone_result(
        ctx,
        ctx.expr_ty(of),
    );
    let InferTy::Resolved(ty) = of_ty else {
        let ty = ctx.error_ty();
        ctx.in_progress.record_expr(expr_id, ty);
        return;
    };
    if vlie_inference_receiver_lookup::lint_denotes_type::denotes_type(ctx, of) {
        record_named_class(ctx, expr_id, ty);
    } else {
        let ty = kclass_type(ctx, TypeArg::Covariant(not_null(ctx, ty)));
        ctx.in_progress.record_expr(expr_id, ty);
    }
}

/// The type a lexical type parameter or dotted classifier name identifies in
/// a class literal. An operand that reached a value keeps its value type.
fn qualified_type<'db>(ctx: &InferenceContext<'db>, of: ExprId<'db>) -> Option<Type<'db>> {
    if matches!(ctx.in_progress.field_resolutions.get(of), Some(Some(_)))
        || matches!(ctx.in_progress.call_resolutions.get(of), Some(Some(_)))
        || ctx
            .in_progress
            .path_resolutions
            .get(of)
            .is_some_and(|resolved| {
                !matches!(
                    resolved,
                    vlie_name_resolution::ResolvedName::Type(_)
                        | vlie_name_resolution::ResolvedName::Error
                )
            })
    {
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
        // A bare class-literal operand can name a lexical type parameter,
        // which has no binding in the value namespace. A value (checked above)
        // or a class of the same name still takes precedence.
        if matches!(
            ctx.in_progress.path_resolutions.get(of),
            Some(vlie_name_resolution::ResolvedName::Type(_))
        ) {
            return None;
        }
        let [name] = root.segments.as_ref() else {
            return None;
        };
        let type_ref = TypeRef::named(Vec::new(), Name::new(name.as_str()));
        let named = crate::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
            ctx,
            &type_ref,
            ctx.expr_position(of),
        );
        return matches!(named.kind(ctx.db), TypeKind::TypeParam { .. }).then_some(named);
    }
    path.extend(root.segments.iter().rev().map(|s| Name::new(s.as_str())));
    path.reverse();
    let name = path.pop()?;
    let type_ref = TypeRef::named(path, name);
    vlie_name_resolution::resolve_type_ref_to_id(ctx.db, ctx.fim(), &type_ref)?;
    let at = ctx.expr_position(of);
    Some(
        crate::member_access_and_type_resolution::resolve_type_ref_in_body_scope(
            ctx, &type_ref, at,
        ),
    )
}

fn record_named_class<'db>(
    ctx: &mut InferenceContext<'db>,
    expr_id: ExprId<'db>,
    named: Type<'db>,
) {
    if let TypeKind::Applied { base, .. } = named.kind(ctx.db) {
        ctx.in_progress
            .type_names
            .insert(expr_id, vlie_hir_queries::TypeName::ClassLiteral(*base));
    }
    let ty = kclass_type(ctx, TypeArg::Invariant(not_null(ctx, named)));
    ctx.in_progress.record_expr(expr_id, ty);
}

/// A class reference is of a class, or of a value's, so nothing it names is
/// nullable or of platform nullability.
pub fn not_null<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    vlie_type_hierarchy::kotlin_nullability::non_null(ctx.db, ctx.view, ty)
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
pub fn java_class_of_kclass<'db>(
    ctx: &InferenceContext<'db>,
    reference: &InferTy<'db>,
    name: &str,
) -> Option<InferTy<'db>> {
    if vlie_inference_context::utils::is_java(ctx) {
        return None;
    }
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
    if !base.is(ctx.db, WellKnownType::KotlinKClass) {
        return None;
    }
    let arg = match arg {
        TypeArg::Invariant(ty) => TypeArg::Invariant(java_class_type_arg(ctx, *ty)),
        TypeArg::Covariant(ty) => TypeArg::Covariant(java_class_type_arg(ctx, *ty)),
        TypeArg::Contravariant(ty) => TypeArg::Contravariant(java_class_type_arg(ctx, *ty)),
        TypeArg::Star => TypeArg::Star,
    };
    Some(applied(ctx, WellKnownType::JavaLangClass, arg, nullability))
}

/// Unwraps a definitely-non-null `T & Any` intersection back to `T` when
/// projecting `KClass<T & Any>.java` to `java.lang.Class<T>`.
fn java_class_type_arg<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    if let TypeKind::Intersection(parts) = ty.kind(ctx.db)
        && parts.len() == 2
        && let Some(&tp) = parts
            .iter()
            .find(|p| matches!(p.kind(ctx.db), TypeKind::TypeParam { .. }))
        && parts.iter().any(|p| {
            *p != tp
                && matches!(
                    p.kind(ctx.db),
                    TypeKind::Applied { base, .. } if base.is(ctx.db, WellKnownType::KotlinAny)
                )
        })
    {
        return tp;
    }
    not_null(ctx, ty)
}

/// The type of a Java annotation element as a Kotlin property. Class-valued
/// elements expose KClass, including a class-valued array's element type.
pub fn java_annotation_value<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    // Java annotation arrays have one dimension. Primitive array classes
    // already have their Kotlin representation.
    if matches!(
        ty.kind(ctx.db),
        TypeKind::Flexible { .. } | TypeKind::Array(_)
    ) && let Some(element) = vlie_type_views::kotlin_view::array_element(ctx.db, ctx.view, ty)
        && let Some(array) = vlie_type_views::kotlin_view::kotlin_class(
            ctx.db,
            ctx.view,
            "Array",
            Box::new([TypeArg::Invariant(java_annotation_scalar(ctx, element))]),
        )
    {
        return array;
    }
    java_annotation_scalar(ctx, ty)
}

fn java_annotation_scalar<'db>(ctx: &InferenceContext<'db>, ty: Type<'db>) -> Type<'db> {
    if let TypeKind::Applied { base, args, .. } = ty.kind(ctx.db)
        && base.is(ctx.db, WellKnownType::JavaLangClass)
        && let [arg] = args.as_ref()
        && let InferTy::Resolved(kclass) = kclass_type(ctx, arg.clone())
    {
        return kclass;
    }
    not_null(ctx, ty)
}

pub fn applied<'db>(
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
    vlie_declaration_index::resolve_type_id_in_view(ctx.db, ctx.view, package, known.simple_name())
        .unwrap_or_else(|| {
            TypeId::new(
                ctx.db,
                DeclOrigin::Error,
                FqName::from_segments(package, path),
            )
        })
}
