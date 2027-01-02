// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Record-pattern component instantiation and receiver wildcard/capture
//! projection helpers.

use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{CaptureBounds, CaptureSite, InferTy, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_context::context::InferenceContext;
use vlie_inference_context::utils::{CaptureMode, capture_java_type, is_java};
use vlie_inference_type_attribution::member_type_projection::{
    Narrower, WildcardProjector, resolve_body_class_signature_type, substitute_class_type_params,
};
use vlie_inference_type_lookup::body_scope_type_lookup::{narrower_bound, resolve_member_type_ref};

pub use crate::member_access_and_type_resolution::{substitute_receiver_args, type_args_as_solved};

/// JLS §4.10.2 capture conversion at the receiver of a member access, followed
/// immediately by upward projection (`SPC-0580`, "Capture conversion").
///
/// Each top-level `?` argument of `receiver` becomes the corresponding type
/// parameter's declared bound. This has to happen *before* the supertype walk:
/// the wildcard belongs to the receiver's own class, so the bound that applies
/// is the receiver's (`EnumSet<E extends Enum<E>>`), not that of whichever
/// ancestor declares the member (`AbstractCollection<E>`, unbounded). Capturing
/// after the walk made `EnumSet<?>.iterator()` an `Iterator<Object>`.
///
/// An unbounded parameter captures to `Object`, which is exactly what the
/// substitution after the walk produced, so only bounded parameters change.
/// `? extends X` and `? super X` are left as written; that substitution already
/// takes their `X`.
pub fn capture_receiver<'db>(ctx: &InferenceContext<'db>, receiver: Type<'db>) -> Type<'db> {
    let TypeKind::Applied { base, args, outer } = receiver.kind(ctx.db) else {
        return receiver;
    };
    if !args.iter().any(|a| matches!(a, TypeArg::Star)) {
        return receiver;
    }
    let solved = type_args_as_solved(ctx, *base, args);
    let captured: Box<[TypeArg<'db>]> = args
        .iter()
        .zip(solved)
        .map(|(a, ty)| match a {
            TypeArg::Star => TypeArg::Invariant(ty),
            other => other.clone(),
        })
        .collect();
    Type::new(
        ctx.db,
        TypeKind::Applied {
            base: *base,
            args: captured,
            outer: *outer,
        },
        receiver.nullability(ctx.db),
    )
}

/// `owner`'s type arguments as a Java call through `receiver` sees them in its
/// candidates' parameter types: the receiver capture-converted (JLS 5.1.10),
/// then walked to `owner`. `None` when the receiver doesn't reach `owner` as a
/// parameterized type, a raw receiver among them, so the parameters stay as
/// declared.
///
/// The capture happens before the walk because a wildcard belongs to the
/// receiver's own class, whose declared bound is the one met with it.
pub fn java_captured_type_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    receiver: Type<'db>,
) -> Option<Vec<Type<'db>>> {
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, owner).is_empty() {
        return None;
    }
    let captured = capture_java_type(ctx, receiver, CaptureSite::Receiver);
    let args = match captured.kind(ctx.db) {
        TypeKind::Applied { base, args, .. } if *base == owner => args.clone(),
        TypeKind::Applied { .. } | TypeKind::Intersection(_) => {
            vlie_type_hierarchy::supertypes::parameterized_supertypes(ctx.db, ctx.view, captured)
                .iter()
                .find_map(|s| match s.kind(ctx.db) {
                    TypeKind::Applied { base, args, .. } if *base == owner => Some(args.clone()),
                    _ => None,
                })?
        }
        _ => return None,
    };
    if args.is_empty() {
        return None;
    }
    Some(type_args_as_solved(ctx, owner, &args))
}

/// The declared bounds `declared` of the captures of `args`, with the bound
/// of each `? extends` / `out` projection met (JLS 5.1.10 / K2). Which of the
/// two bounds is the narrower is decided with the other captures in place of
/// their placeholders, bounded by both.
pub fn meet_wildcard_bounds<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    args: &[TypeArg<'db>],
    site: CaptureSite,
    declared: Vec<CaptureBounds<'db>>,
    mode: CaptureMode,
) -> Vec<CaptureBounds<'db>> {
    let written = |b: &CaptureBounds<'db>| match &args[usize::from(b.index)] {
        TypeArg::Covariant(t) => Some(match mode {
            CaptureMode::Java => t.with_nullability_stripped(ctx.db),
            CaptureMode::Kotlin => *t,
        }),
        _ => None,
    };
    if !declared.iter().any(|b| written(b).is_some()) {
        return declared;
    }
    let both = |bound: Type<'db>, declared: Type<'db>| {
        let nullability = match mode {
            CaptureMode::Java => Nullability::Unknown,
            CaptureMode::Kotlin
                if vlie_type_hierarchy::kotlin_nullability::holds_null(ctx.db, ctx.view, bound)
                    && vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, declared,
                    ) =>
            {
                Nullability::Nullable
            }
            CaptureMode::Kotlin => Nullability::NotNull,
        };
        Type::new(
            ctx.db,
            TypeKind::Intersection(Box::new([bound, declared])),
            nullability,
        )
    };
    let unmet: Vec<CaptureBounds<'db>> = declared
        .iter()
        .map(|b| CaptureBounds {
            upper: written(b).map_or(b.upper, |bound| both(bound, b.upper)),
            ..*b
        })
        .collect();
    let capture_null = match mode {
        CaptureMode::Java => Nullability::Unknown,
        CaptureMode::Kotlin => Nullability::NotNull,
    };
    let captures: Vec<Type<'db>> = Type::capture_group(ctx.db, owner, site, &unmet, capture_null);
    declared
        .iter()
        .map(|b| {
            let Some(bound) = written(b) else {
                return *b;
            };
            let others = |i: u16| {
                let at = unmet.iter().position(|b| b.index == i)?;
                (i != b.index).then(|| captures[at])
            };
            let known = b.upper.replace_capture_placeholders(ctx.db, owner, &others);
            let upper = match narrower_bound(ctx, owner, bound, known, mode) {
                Some(Narrower::Written) => bound,
                Some(Narrower::Declared) => b.upper,
                None => both(bound, b.upper),
            };
            CaptureBounds { upper, ..*b }
        })
        .collect()
}

/// The greatest lower bound of a wildcard's bound and the declared bound of
/// the parameter of `owner` it stands for (JLS 5.1.10): the narrower of the
/// two when one is a subtype of the other, and their intersection otherwise.
pub fn meet_with_declared_bound<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    bound: Type<'db>,
    declared: Type<'db>,
    mode: CaptureMode,
) -> Type<'db> {
    match narrower_bound(ctx, owner, bound, declared, mode) {
        Some(Narrower::Written) => bound,
        Some(Narrower::Declared) => declared,
        None => {
            let nullability = match mode {
                CaptureMode::Kotlin
                    if vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, bound,
                    ) && vlie_type_hierarchy::kotlin_nullability::holds_null(
                        ctx.db, ctx.view, declared,
                    ) =>
                {
                    Nullability::Nullable
                }
                _ => Nullability::NotNull,
            };
            Type::new(
                ctx.db,
                TypeKind::Intersection(Box::new([bound, declared])),
                nullability,
            )
        }
    }
}

/// The upward projection (JLS 4.10.5) of `ty`, a member's type read through a
/// receiver whose `owner` arguments `receiver_args` include wildcards, in its
/// type-argument positions. Capture makes each such type parameter of
/// `owner` a fresh variable, and a type argument that is the variable
/// projects to a wildcard: `? super L` for a `? super L` receiver argument,
/// else `? extends U` with `U` its upper bound, `?` for `Object`. A type
/// argument that mentions the variable deeper projects to `? extends` its own
/// projection, and a `? super` of the variable with no lower bound to `?`.
/// So `BoundedLocalCache<?, ?>.removalListener()` is a
/// `RemovalListener<?, ?>` and `Class<?>.getSuperclass()` a `Class<?>`,
/// where substituting each variable's bound gave `RemovalListener<Object,
/// Object>` and `Class<? super Object>`, types the member's value never has.
/// A variable outside every type argument is left for the substitution that
/// follows, which gives it its upper bound, its projection there.
///
/// It is Kotlin's approximation of a star-projected receiver. A Java
/// receiver is captured before its members are read (ADR-0610), so its
/// arguments are all its captures and this leaves its member's type alone;
/// Java reaches the projection only where a diamond's selection reads a
/// constructor with its class's type parameters as wildcards (ADR-0541).
pub fn project_wildcard_args<'db>(
    ctx: &InferenceContext<'db>,
    owner: TypeId<'db>,
    ty: Type<'db>,
    receiver_args: &[TypeArg<'db>],
) -> Type<'db> {
    if receiver_args
        .iter()
        .all(|a| matches!(a, TypeArg::Invariant(_)))
    {
        return ty;
    }
    let solved = type_args_as_solved(ctx, owner, receiver_args);
    let mut projector = WildcardProjector {
        db: ctx.db,
        owner,
        receiver_args,
        solved: &solved,
        mentions_memo: rustc_hash::FxHashMap::default(),
        project_memo: rustc_hash::FxHashMap::default(),
    };
    projector.project_type(ty, 0)
}

/// The component types of the record a record pattern names (JLS 14.30.1),
/// in declaration order, with the record's type arguments substituted from
/// the pattern's own type or, for a raw pattern, from the matched value's
/// type through the record's corresponding supertype. A class-file record
/// answers from its `Record` attribute. `None` for
/// a generic record no type argument reaches, so its component patterns stay
/// untyped. `record` is the record type resolved in the pattern's scope.
pub fn record_component_types<'db>(
    ctx: &InferenceContext<'db>,
    record: Type<'db>,
    matched: &InferTy<'db>,
) -> Option<Vec<Type<'db>>> {
    let TypeKind::Applied { base, args, .. } = record.kind(ctx.db) else {
        return None;
    };
    let declared: Vec<Type<'db>> = match base.origin(ctx.db) {
        DeclOrigin::Source(file) => {
            let sf = ctx.db.lookup_file(file)?;
            let tree = ctx.declarations(sf);
            let class = vlie_declaration_index::class_item_for_fqn(tree, &base.fqn(ctx.db))?;
            if class.kind != vlie_item_tree::ClassKind::Record {
                return None;
            }
            let owner_fim = vlie_name_resolution::file_import_map(ctx.db, sf);
            class
                .record_components
                .iter()
                .map(|c| resolve_member_type_ref(ctx, *base, &owner_fim, &c.type_ref))
                .collect()
        }
        DeclOrigin::Local { .. } => {
            let class = vlie_hir_queries::local_class_item(ctx.db, *base)?;
            if class.kind != vlie_item_tree::ClassKind::Record {
                return None;
            }
            class
                .record_components
                .iter()
                .map(|c| resolve_body_class_signature_type(ctx, *base, &c.type_ref))
                .collect()
        }
        _ => ctx
            .type_decl(*base)
            .record_component_type_refs(ctx.db)?
            .iter()
            .map(|t| {
                vlie_inference_context::context::resolve_type_ref_with_owner(
                    ctx.db,
                    ctx.fim(),
                    t,
                    Some(*base),
                )
            })
            .collect(),
    };
    if vlie_hir_queries::class_type_params(ctx.db, ctx.view, *base).is_empty() {
        return Some(declared);
    }
    let instantiated = if args.is_empty() {
        let InferTy::Resolved(matched) = matched else {
            return None;
        };
        instantiate_raw_record_pattern(ctx, *base, *matched)?
    } else {
        record
    };
    let TypeKind::Applied {
        args: type_args, ..
    } = instantiated.kind(ctx.db)
    else {
        return None;
    };
    let solved = type_args_as_solved(ctx, *base, type_args);
    Some(
        declared
            .into_iter()
            .map(|t| substitute_class_type_params(ctx, *base, t, &solved))
            .collect(),
    )
}

/// Instantiates a raw generic record pattern (`case Box(A a)`) from the
/// matched selector or enclosing component type, expanding type variables,
/// captures, flexible wrappers, and intersections through the shared Java
/// upper-bound helper and combining constraints across all applicable bounds.
fn instantiate_raw_record_pattern<'db>(
    ctx: &InferenceContext<'db>,
    base: TypeId<'db>,
    matched: Type<'db>,
) -> Option<Type<'db>> {
    let leaves = vlie_type_hierarchy::expand_java_upper_bounds(ctx.db, ctx.view, matched)?;
    if !is_java(ctx) {
        let canonical_base = vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, base);
        let direct: Vec<Type<'db>> = leaves
            .into_iter()
            .filter(|leaf| {
                matches!(
                    leaf.kind(ctx.db),
                    TypeKind::Applied { base: matched_base, .. }
                        if vlie_declaration_index::canonical_in_view(ctx.db, ctx.view, *matched_base)
                            == canonical_base
                )
            })
            .collect();
        return vlie_type_relations::castability::as_sub_from_bounds(
            ctx.db, ctx.view, &direct, base,
        );
    }
    vlie_type_relations::castability::as_sub_from_bounds(ctx.db, ctx.view, &leaves, base)
}
