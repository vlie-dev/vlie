// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Checks the types of Java accessor candidates.

use vlie_salsa::TypeId;
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// The property a Java getter gives a receiver. It keeps the getter the
/// lookup selected, which every use of the property reads.
use vlie_inference_receiver_lookup::java_accessor_shapes::MAX_TYPE_DEPTH;
use vlie_inference_receiver_lookup::java_accessor_shapes::has_accessor_shape;
use vlie_inference_receiver_lookup::java_accessor_shapes::kotlin_side_of_mapped;

/// Whether a Java method is itself named as a Kotlin property, as with
/// record components or the properties of JVM-mapped Kotlin classes.
pub fn is_direct_read_accessor<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member: &vlie_declaration_types::MemberDecl,
) -> bool {
    use vlie_declaration_types::{DeclKind, MemberDeclKind};
    use vlie_item_tree::Modifiers;
    if !has_accessor_shape(ctx, owner, member, 0)
        || !vlie_inference_context::utils::owner_is_java(ctx, owner)
    {
        return false;
    }
    let decl = ctx.type_decl(owner);
    // Java annotations declare their element methods as read-only Kotlin
    // properties. A record's instance fields identify its components.
    if decl.kind(ctx.db) == DeclKind::AnnotationDecl {
        return true;
    }
    if decl.kind(ctx.db) == DeclKind::Record
        && decl
            .members_named_in(ctx.db, vlie_core::Language::Java, &member.name)
            .iter()
            .any(|field| {
                matches!(field.kind, MemberDeclKind::Field { .. })
                    && !field.modifiers.contains(Modifiers::STATIC)
            })
    {
        return true;
    }
    // A concrete Java override evicts the inherited accessor from ordinary
    // member lookup, but keeps its mapped Kotlin property. Test the actual
    // JVM method of the mapped ancestor as well as its Kotlin property:
    // properties backed by differently named getters do not qualify here.
    let receiver = crate::member_type_projection::identity_class_type(ctx, owner);
    let supertypes =
        vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, receiver);
    std::iter::once(owner)
        .chain(supertypes.iter().filter_map(|ty| match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        }))
        .any(|mapped| {
            let Some(kotlin) = kotlin_side_of_mapped(ctx, mapped) else {
                return false;
            };
            ctx.type_decl(mapped)
                .members_named_in(ctx.db, vlie_core::Language::Java, &member.name)
                .iter()
                .any(|candidate| has_accessor_shape(ctx, mapped, candidate, 0))
                && ctx
                    .type_decl(kotlin)
                    .members_named_in(ctx.db, vlie_core::Language::Kotlin, &member.name)
                    .iter()
                    .any(|property| matches!(property.kind, MemberDeclKind::Property { .. }))
        })
}

/// Same type bounded.
pub fn same_type_bounded<'db>(
    ctx: &InferenceContext<'db>,
    a: Type<'db>,
    b: Type<'db>,
    depth: usize,
) -> bool {
    if a == b {
        return true;
    }
    let unresolved = |ty: Type<'db>| matches!(ty.kind(ctx.db), TypeKind::Error);
    if unresolved(a) || unresolved(b) {
        return true;
    }
    if depth >= MAX_TYPE_DEPTH {
        return false;
    }
    let (a_null, b_null) = (a.nullability(ctx.db), b.nullability(ctx.db));
    if a_null != b_null && a_null != Nullability::Unknown && b_null != Nullability::Unknown {
        return false;
    }
    let next = depth + 1;
    let same_arg = |a: &TypeArg<'db>, b: &TypeArg<'db>| match (a, b) {
        (TypeArg::Invariant(a), TypeArg::Invariant(b))
        | (TypeArg::Covariant(a), TypeArg::Covariant(b))
        | (TypeArg::Contravariant(a), TypeArg::Contravariant(b)) => {
            same_type_bounded(ctx, *a, *b, next)
        }
        (a, b) => a == b,
    };
    match (a.kind(ctx.db), b.kind(ctx.db)) {
        (
            TypeKind::Applied {
                base: a_base,
                args: a_args,
                outer: a_outer,
            },
            TypeKind::Applied {
                base: b_base,
                args: b_args,
                outer: b_outer,
            },
        ) => {
            let platform = ctx.view.target_platform(ctx.db);
            vlie_declaration_types::same_mapped_type(ctx.db, platform, *a_base, *b_base)
                && a_args.len() == b_args.len()
                && a_args.iter().zip(b_args).all(|(a, b)| same_arg(a, b))
                && match (a_outer, b_outer) {
                    (Some(a), Some(b)) => same_type_bounded(ctx, *a, *b, next),
                    _ => true,
                }
        }
        (TypeKind::Array(a), TypeKind::Array(b)) => same_type_bounded(ctx, *a, *b, next),
        (a, b) => a == b,
    }
}
