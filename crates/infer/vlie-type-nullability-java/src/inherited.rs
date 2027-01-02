// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Nullability inherited by a Java override in the Kotlin declaration view.

use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use super::NullabilityScope;
use vlie_type_hierarchy::type_resolve::substitute_owner_type_params;
use vlie_type_overrides::override_table::TableMember;
use vlie_type_relations::member_parameters::{
    declared_signature, java_enhancements, resolve_kotlin_member_type_ref,
};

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

/// The positions of a type that stay platform types whatever the overridden
/// declarations say, because an annotation or its scope leaves them
/// unspecified. Each position answers for itself, so the value is shaped
/// like the type.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flexibility {
    /// The type itself.
    pub(super) here: bool,
    /// Its type arguments followed by its enclosing type, or its array element.
    pub(super) inside: Vec<Flexibility>,
    /// Every position inside it that `inside` doesn't list.
    pub(super) elsewhere: bool,
}

impl Flexibility {
    /// The positions of the child at `index`.
    fn of_part(&self, index: usize) -> &Self {
        self.inside.get(index).unwrap_or(self.of_unlisted())
    }

    /// The positions of a part that `inside` doesn't list.
    fn of_unlisted(&self) -> &Self {
        static FLEXIBLE: Flexibility = Flexibility {
            here: true,
            inside: Vec::new(),
            elsewhere: true,
        };
        static OPEN: Flexibility = Flexibility {
            here: false,
            inside: Vec::new(),
            elsewhere: false,
        };
        if self.elsewhere { &FLEXIBLE } else { &OPEN }
    }
}

/// The [`Flexibility`] of each type of a signature.
#[derive(Default)]
pub(super) struct FlexibleSignature {
    pub(super) params: Vec<Flexibility>,
    pub(super) ret: Flexibility,
}

/// How a position takes its nullability from the inherited ones.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Inheritance {
    /// The non-null one prevails, as in a return type.
    Covariant,
    /// They have to agree.
    Invariant,
}

/// Transfer qualifiers from actual overridden declarations before receiver
/// substitution. Collect every signature before applying qualifiers so that
/// a supertype's position in the hierarchy walk cannot decide nullability.
pub(super) fn enhance<'db>(
    ctx: NullabilityScope<'_, 'db>,
    owner: TypeId<'db>,
    index: u32,
    params: &mut [Type<'db>],
    ret: &mut Option<Type<'db>>,
    flexible: &FlexibleSignature,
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
        apply_signatures(ctx, &[signature], params, ret, flexible);
        return;
    }
    if !matches!(
        member.kind,
        vlie_declaration_types::MemberDeclKind::Method { .. }
    ) || member.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
        || member.visibility == vlie_item_tree::Visibility::Private
    {
        return;
    }
    let signatures: Vec<_> =
        vlie_type_overrides::override_table::overridden_signatures(db, ctx.view, owner, index)
            .iter()
            .filter_map(|member| inherited_signature(ctx, owner, member))
            .collect();
    apply_signatures(ctx, &signatures, params, ret, flexible);
}

/// Apply qualifiers from the member's predefined signature or the complete
/// set of inherited signatures to its remaining platform positions.
fn apply_signatures<'db>(
    ctx: NullabilityScope<'_, 'db>,
    signatures: &[Signature<'db>],
    params: &mut [Type<'db>],
    ret: &mut Option<Type<'db>>,
    flexible: &FlexibleSignature,
) {
    let unlisted = Flexibility::default();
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
        let flexible = flexible.params.get(index).unwrap_or(&unlisted);
        *ty = inherit_type(ctx, *ty, &inherited, Inheritance::Invariant, flexible);
    }
    if let Some(ty) = ret.as_mut() {
        let inherited: Vec<_> = signatures
            .iter()
            .filter_map(|signature| signature.ret.map(|ty| signature.evidence(ty)))
            .collect();
        *ty = inherit_type(ctx, *ty, &inherited, Inheritance::Covariant, &flexible.ret);
    }
}

/// Kotlin table entries are already read through the overriding owner's
/// supertypes. Java table entries erase nullability for override comparison,
/// so read a predefined signature with its qualifiers and substitute the
/// same owner's arguments before using it as enhancement evidence.
fn inherited_signature<'db>(
    ctx: NullabilityScope<'_, 'db>,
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
            origin: if vlie_declaration_types::is_kotlin_mapped_type(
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
    ctx: NullabilityScope<'_, 'db>,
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
    let arguments =
        vlie_type_relations::override_return::owner_reach(db, ctx.view, owner, declaring)??;
    let enclosing =
        vlie_type_relations::override_return::owner_enclosing(db, ctx.view, owner, declaring);
    let resolve = |reference: &vlie_item_tree::TypeRef| {
        let ty = resolve_kotlin_member_type_ref(db, ctx.fim(), declaring, index, reference)?;
        let ty = substitute_owner_type_params(db, declaring, ty, &arguments, None);
        Some(vlie_type_hierarchy::type_resolve::substitute_enclosing(
            db, enclosing, ty,
        ))
    };
    Some(Signature {
        params: signature.params.iter().map(resolve).collect(),
        ret: signature.ret.as_ref().and_then(resolve),
        origin: QualifierOrigin::JavaApiView,
    })
}

/// A definitely non-null variable is represented by `T & Any`, not simply
/// a non-null occurrence of a variable whose replacement may hold null.
fn definitely_non_null(db: &dyn Db, ty: Type<'_>) -> bool {
    matches!(ty.kind(db), TypeKind::Intersection(parts)
        if matches!(parts.as_ref(), [_, any] if any.is_bare(db, WellKnownType::KotlinAny)))
}

/// Merge qualifiers at the current position. Return types are covariant at
/// the root; parameters and nested positions require agreement. Flexible
/// inherited types supply no rigid qualifier, and a position that is
/// `flexible` takes none.
fn inherit_type<'db>(
    ctx: NullabilityScope<'_, 'db>,
    ty: Type<'db>,
    inherited: &[InheritedType<'db>],
    inheritance: Inheritance,
    flexible: &Flexibility,
) -> Type<'db> {
    let db = ctx.db;
    if !ty.contains_platform_nullability(db) {
        return ty;
    }
    let inherited: Vec<_> = inherited
        .iter()
        .copied()
        .filter(|evidence| {
            vlie_type_views::kotlin_view::type_is_known_for_comparison(db, evidence.ty)
        })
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
                        && vlie_declaration_types::same_mapped_type(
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
            let outer_position = args.len();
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
                    let flexible = flexible.of_part(index);
                    let inherit =
                        |ty| inherit_type(ctx, ty, &nested, Inheritance::Invariant, flexible);
                    match arg {
                        TypeArg::Invariant(t) => TypeArg::Invariant(inherit(*t)),
                        TypeArg::Covariant(t) => TypeArg::Covariant(inherit(*t)),
                        TypeArg::Contravariant(t) => TypeArg::Contravariant(inherit(*t)),
                        TypeArg::Star => TypeArg::Star,
                    }
                })
                .collect();
            let outer = outer.map(|outer| {
                let nested: Vec<_> = matching
                    .iter()
                    .filter_map(|&(evidence, _, outer)| outer.map(|ty| evidence.with_type(ty)))
                    .collect();
                inherit_type(
                    ctx,
                    outer,
                    &nested,
                    Inheritance::Invariant,
                    flexible.of_part(outer_position),
                )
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
        _ => match vlie_type_views::kotlin_view::array_element(db, ctx.view, ty) {
            Some(element) => {
                let nested: Vec<_> = inherited
                    .iter()
                    .filter_map(|&evidence| {
                        vlie_type_views::kotlin_view::array_element(db, ctx.view, evidence.ty)
                            .map(|ty| evidence.with_type(ty))
                    })
                    .collect();
                let element = inherit_type(
                    ctx,
                    element,
                    &nested,
                    Inheritance::Invariant,
                    flexible.of_part(0),
                );
                vlie_type_views::kotlin_view::with_array_element(db, ty, element)
            }
            None => ty,
        },
    };
    if flexible.here
        || ty.nullability(db) != Nullability::Unknown
        || ty.warning_enhancement(db).is_some()
    {
        return ty;
    }
    let non_null = inherited
        .iter()
        .any(|evidence| evidence.nullability(db) == Nullability::NotNull);
    let nullable = inherited
        .iter()
        .any(|evidence| evidence.nullability(db) == Nullability::Nullable);
    if non_null && (inheritance == Inheritance::Covariant || !nullable) {
        if inherited
            .iter()
            .any(|evidence| definitely_non_null(db, evidence.ty))
        {
            return vlie_type_hierarchy::kotlin_nullability::definitely_non_null(db, ctx.view, ty);
        }
        return super::with_java_top_nullability(db, ctx.view, ty, Nullability::NotNull);
    }
    if nullable && !non_null {
        return super::with_java_top_nullability(db, ctx.view, ty, Nullability::Nullable);
    }
    ty
}
