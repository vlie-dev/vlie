// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability inherited by a Java override in the Kotlin declaration view.

use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::context::{InferenceContext, substitute_owner_type_params};
use crate::member_parameters::{
    declared_signature, java_enhancements, resolve_kotlin_member_type_ref,
};
use crate::override_table::TableMember;

/// The source of a qualifier determines what an unadorned type variable
/// means. Mapped Kotlin members and predefined JDK signatures model the
/// Kotlin view of a Java API directly; an ordinary Kotlin declaration's
/// variable occurrence leaves a Java override flexible.
#[derive(Copy, Clone, PartialEq, Eq)]
enum QualifierOrigin {
    KotlinDeclaration,
    JavaApiView,
}

#[derive(Copy, Clone)]
struct InheritedType<'db> {
    ty: Type<'db>,
    origin: QualifierOrigin,
}

impl<'db> InheritedType<'db> {
    fn with_type(self, ty: Type<'db>) -> Self {
        Self { ty, ..self }
    }

    fn nullability(self, db: &dyn Db) -> Nullability {
        if self.origin == QualifierOrigin::KotlinDeclaration
            && matches!(self.ty.kind(db), TypeKind::TypeParam { .. })
            && self.ty.nullability(db) == Nullability::NotNull
        {
            Nullability::Unknown
        } else {
            self.ty.nullability(db)
        }
    }
}

struct Signature<'db> {
    params: Vec<Option<Type<'db>>>,
    ret: Option<Type<'db>>,
    origin: QualifierOrigin,
}

impl<'db> Signature<'db> {
    fn evidence(&self, ty: Type<'db>) -> InheritedType<'db> {
        InheritedType {
            ty,
            origin: self.origin,
        }
    }
}

/// Transfer qualifiers from actual overridden declarations before receiver
/// substitution. Collect every signature before applying qualifiers so that
/// a supertype's position in the hierarchy walk cannot decide nullability.
pub(super) fn enhance<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    index: u32,
    params: &mut [Type<'db>],
    ret: &mut Option<Type<'db>>,
) {
    let db = ctx.db;
    if !params
        .iter()
        .chain(ret.iter())
        .any(|ty| ty.contains_platform_nullability(db))
    {
        return;
    }
    let Some(member) = ctx.type_decl(owner).member(db, index) else {
        return;
    };
    if let Some(signature) = predefined_signature(ctx, owner, owner, index) {
        apply_signatures(ctx, &[signature], params, ret);
        return;
    }
    if !matches!(member.kind, vlie_def::MemberDeclKind::Method { .. })
        || member.modifiers.contains(vlie_def::Modifiers::STATIC)
        || member.visibility == vlie_def::Visibility::Private
    {
        return;
    }
    let signatures: Vec<_> =
        crate::override_table::overridden_signatures(db, ctx.view, owner, index)
            .iter()
            .filter_map(|member| inherited_signature(ctx, owner, member))
            .collect();
    apply_signatures(ctx, &signatures, params, ret);
}

/// Apply qualifiers from the member's predefined signature or the complete
/// set of inherited signatures to its remaining platform positions.
fn apply_signatures<'db>(
    ctx: &InferenceContext<'db>,
    signatures: &[Signature<'db>],
    params: &mut [Type<'db>],
    ret: &mut Option<Type<'db>>,
) {
    for (index, ty) in params.iter_mut().enumerate() {
        let inherited: Vec<_> = signatures
            .iter()
            .filter_map(|signature| {
                signature
                    .params
                    .get(index)
                    .copied()
                    .flatten()
                    .map(|ty| signature.evidence(ty))
            })
            .collect();
        *ty = inherit_type(ctx, *ty, &inherited, false);
    }
    if let Some(ty) = ret.as_mut() {
        let inherited: Vec<_> = signatures
            .iter()
            .filter_map(|signature| signature.ret.map(|ty| signature.evidence(ty)))
            .collect();
        *ty = inherit_type(ctx, *ty, &inherited, true);
    }
}

/// Kotlin table entries are already read through the overriding owner's
/// supertypes. Java table entries erase nullability for override comparison,
/// so read a predefined signature with its qualifiers and substitute the
/// same owner's arguments before using it as enhancement evidence.
fn inherited_signature<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    member: &TableMember<'db>,
) -> Option<Signature<'db>> {
    let db = ctx.db;
    if member.from_any {
        return None;
    }
    if !member.is_java {
        return Some(Signature {
            params: member
                .parameters
                .iter()
                .map(|parameter| {
                    parameter.ty.map(|ty| {
                        if parameter.vararg {
                            Type::new(db, TypeKind::Array(ty), Nullability::NotNull)
                        } else {
                            ty
                        }
                    })
                })
                .collect(),
            ret: member.ty,
            origin: if vlie_def::is_kotlin_mapped_type(
                db,
                ctx.view.target_platform(db),
                member.owner,
            ) {
                QualifierOrigin::JavaApiView
            } else {
                QualifierOrigin::KotlinDeclaration
            },
        });
    }
    predefined_signature(ctx, owner, member.owner, member.index)
}

/// Read the predefined qualifier table for either a source or class-file
/// declaration and resolve its signature through the receiving owner.
fn predefined_signature<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    declaring: TypeId<'db>,
    index: u32,
) -> Option<Signature<'db>> {
    let db = ctx.db;
    let mut signature = declared_signature(db, ctx.view, declaring, index)?;
    if !java_enhancements::enhance(
        db,
        declaring,
        &signature.name,
        &mut signature.params,
        &mut signature.ret,
    ) {
        return None;
    }
    let arguments = crate::override_return::owner_reach(db, ctx.view, owner, declaring)??;
    let enclosing = crate::override_return::owner_enclosing(db, ctx.view, owner, declaring);
    let resolve = |reference: &vlie_def::TypeRef| {
        let ty = resolve_kotlin_member_type_ref(db, ctx.fim(), declaring, index, reference)?;
        let ty = substitute_owner_type_params(db, declaring, ty, &arguments, None);
        Some(crate::context::substitute_enclosing(db, enclosing, ty))
    };
    Some(Signature {
        params: signature.params.iter().map(resolve).collect(),
        ret: signature.ret.as_ref().and_then(resolve),
        origin: QualifierOrigin::JavaApiView,
    })
}

fn expanded<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> Type<'db> {
    while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
        ty = *expansion;
    }
    ty
}

/// A definitely non-null variable is represented by `T & Any`, not simply
/// a non-null occurrence of a variable whose replacement may hold null.
fn definitely_non_null(db: &dyn Db, ty: Type<'_>) -> bool {
    matches!(ty.kind(db), TypeKind::Intersection(parts)
        if matches!(parts.as_ref(), [_, any] if any.is_bare(db, WellKnownType::KotlinAny)))
}

/// Merge qualifiers at the current position. Return types are covariant at
/// the root; parameters and nested positions require agreement. Flexible
/// inherited types supply no rigid qualifier.
fn inherit_type<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    inherited: &[InheritedType<'db>],
    covariant: bool,
) -> Type<'db> {
    let db = ctx.db;
    if !ty.contains_platform_nullability(db) {
        return ty;
    }
    let inherited: Vec<_> = inherited
        .iter()
        .map(|&evidence| evidence.with_type(expanded(db, evidence.ty)))
        .filter(|evidence| !evidence.ty.has_error(db))
        .collect();
    if inherited.is_empty() {
        return ty;
    }
    let ty = match ty.kind(db) {
        TypeKind::Applied { base, args, outer } if !args.is_empty() || outer.is_some() => {
            let matching: Vec<_> = inherited
                .iter()
                .filter_map(|&candidate| match candidate.ty.kind(db) {
                    TypeKind::Applied {
                        base: other,
                        args: other_args,
                        outer: other_outer,
                    } if args.len() == other_args.len()
                        && vlie_def::same_mapped_type(
                            db,
                            ctx.view.target_platform(db),
                            *base,
                            *other,
                        ) =>
                    {
                        Some((candidate, other_args, other_outer))
                    }
                    _ => None,
                })
                .collect();
            let args = args
                .iter()
                .enumerate()
                .map(|(index, arg)| {
                    let nested: Vec<_> = matching
                        .iter()
                        .filter_map(|&(evidence, args, _)| {
                            args[index].inner().map(|ty| evidence.with_type(ty))
                        })
                        .collect();
                    match arg {
                        TypeArg::Invariant(t) => {
                            TypeArg::Invariant(inherit_type(ctx, *t, &nested, false))
                        }
                        TypeArg::Covariant(t) => {
                            TypeArg::Covariant(inherit_type(ctx, *t, &nested, false))
                        }
                        TypeArg::Contravariant(t) => {
                            TypeArg::Contravariant(inherit_type(ctx, *t, &nested, false))
                        }
                        TypeArg::Star => TypeArg::Star,
                    }
                })
                .collect();
            let outer = outer.map(|outer| {
                let nested: Vec<_> = matching
                    .iter()
                    .filter_map(|&(evidence, _, outer)| outer.map(|ty| evidence.with_type(ty)))
                    .collect();
                inherit_type(ctx, outer, &nested, false)
            });
            Type::new_with_warning(
                db,
                TypeKind::Applied {
                    base: *base,
                    args,
                    outer,
                },
                ty.nullability(db),
                ty.warning_enhancement(db),
            )
        }
        TypeKind::Array(element) => {
            let nested: Vec<_> = inherited
                .iter()
                .filter_map(|&evidence| {
                    crate::kotlin_view::array_element(db, ctx.view, evidence.ty)
                        .map(|ty| evidence.with_type(ty))
                })
                .collect();
            Type::new_with_warning(
                db,
                TypeKind::Array(inherit_type(ctx, *element, &nested, false)),
                ty.nullability(db),
                ty.warning_enhancement(db),
            )
        }
        TypeKind::Flexible { lower, upper }
            if crate::kotlin_view::array_element(db, ctx.view, ty).is_some() =>
        {
            // Fixed Java reference arrays keep a flexible element
            // projection. Re-express inherited array evidence through
            // the Kotlin Array classifier to enhance both bounds.
            let evidence: Vec<_> = inherited
                .iter()
                .filter_map(|&candidate| {
                    let element = crate::kotlin_view::array_element(db, ctx.view, candidate.ty)?;
                    let TypeKind::Applied { base, .. } = lower.kind(db) else {
                        return None;
                    };
                    Some(candidate.with_type(Type::new(
                        db,
                        TypeKind::Applied {
                            base: *base,
                            args: Box::new([TypeArg::Covariant(element)]),
                            outer: None,
                        },
                        candidate.nullability(db),
                    )))
                })
                .collect();
            Type::new_with_warning(
                db,
                TypeKind::Flexible {
                    lower: inherit_type(ctx, *lower, &evidence, false),
                    upper: inherit_type(ctx, *upper, &evidence, false),
                },
                ty.nullability(db),
                ty.warning_enhancement(db),
            )
        }
        _ => ty,
    };
    if ty.nullability(db) != Nullability::Unknown || ty.warning_enhancement(db).is_some() {
        return ty;
    }
    let non_null = inherited
        .iter()
        .any(|evidence| evidence.nullability(db) == Nullability::NotNull);
    let nullable = inherited
        .iter()
        .any(|evidence| evidence.nullability(db) == Nullability::Nullable);
    if non_null && (covariant || !nullable) {
        if inherited
            .iter()
            .any(|evidence| definitely_non_null(db, evidence.ty))
        {
            return crate::kotlin_view::definitely_non_null(db, ctx.view, ty);
        }
        return inherit_top_nullability(ctx, ty, Nullability::NotNull);
    }
    if nullable && !non_null {
        return inherit_top_nullability(ctx, ty, Nullability::Nullable);
    }
    ty
}

/// A rigid qualifier on a reference array applies to both ends of its
/// flexible projection; subtyping reads the bounds rather than its outer
/// nullability tag.
fn inherit_top_nullability<'db>(
    ctx: &InferenceContext<'db>,
    ty: Type<'db>,
    nullability: Nullability,
) -> Type<'db> {
    let db = ctx.db;
    if let TypeKind::Flexible { lower, upper } = ty.kind(db)
        && crate::kotlin_view::array_element(db, ctx.view, ty).is_some()
    {
        return Type::new_with_warning(
            db,
            TypeKind::Flexible {
                lower: lower.with_top_nullability(db, nullability),
                upper: upper.with_top_nullability(db, nullability),
            },
            nullability,
            ty.warning_enhancement(db),
        );
    }
    ty.with_top_nullability(db, nullability)
}
