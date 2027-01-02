// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java and Kotlin coercion classification and SAM conversion compatibility
//! for per-body lowering facts.

use vlie_inference_context::state::{Coercion, CoercionKind, is_coercion_error};
use vlie_salsa::Db;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeKind};
use vlie_type_relations::functional::{FunctionalShape, SamRule, functional_shape};
use vlie_type_relations::subtype_checker::{SamDescriptorAdaptation, SubtypeChecker};

/// Whether `(from, to)` is a non-identity pair of grounded, error-free types
/// eligible to record a coercion in `BodyLoweringFacts`.
pub(crate) fn is_eligible_coercion_pair<'db>(
    db: &'db dyn Db,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    from != to
        && !is_coercion_error(db, from)
        && !is_coercion_error(db, to)
        && !from.has_solver_state(db)
        && !to.has_solver_state(db)
}

/// Whether `ty` is a valid functional (SAM) interface target under `rule`.
pub(crate) fn is_valid_sam_target<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    ty: Type<'db>,
    rule: SamRule,
) -> bool {
    match ty.kind(db) {
        TypeKind::Applied { base, .. } => matches!(
            functional_shape(db, view, *base, rule),
            Some(FunctionalShape::Functional { .. })
        ),
        _ => false,
    }
}

/// Classify value-level coercions converting `from` to `to` for Java or Kotlin
/// and append each applied [`Coercion`] to `out`.
pub(crate) fn classify_value_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sam_rule: SamRule,
    from: Type<'db>,
    to: Type<'db>,
    constant_narrowing: bool,
    out: &mut Vec<Coercion<'db>>,
) {
    if !is_eligible_coercion_pair(db, from, to)
        || matches!(from.kind(db), TypeKind::Never | TypeKind::Unit)
        || matches!(to.kind(db), TypeKind::Never | TypeKind::Unit)
    {
        return;
    }

    if sam_rule.is_kotlin() {
        classify_kotlin_coercions(db, view, sam_rule, from, to, out);
    } else {
        classify_java_coercions(db, view, from, to, constant_narrowing, out);
    }
}

fn classify_java_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
    constant_narrowing: bool,
    out: &mut Vec<Coercion<'db>>,
) {
    use vlie_type_relations::castability::boxed_primitive_of;
    use vlie_type_relations::subtype_checker::primitives::{boxed_type, can_widen_primitive};

    let unboxed_primitive = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Applied { base, .. } => boxed_primitive_of(db, *base),
        _ => None,
    };

    match (from.kind(db), to.kind(db)) {
        (TypeKind::Primitive(p_from), TypeKind::Primitive(p_to)) if p_from != p_to => {
            if can_widen_primitive(*p_from, *p_to) {
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveWidening,
                    from,
                    to,
                });
            } else if constant_narrowing
                && matches!(
                    p_from,
                    PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int
                )
                && matches!(
                    p_to,
                    PrimitiveType::Byte | PrimitiveType::Short | PrimitiveType::Char
                )
            {
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from,
                    to,
                });
            }
        }
        (TypeKind::Primitive(p_from), _) => {
            // JLS 5.2 constant narrowing followed by boxing (`Byte b = 1`).
            if constant_narrowing
                && matches!(
                    p_from,
                    PrimitiveType::Byte
                        | PrimitiveType::Short
                        | PrimitiveType::Char
                        | PrimitiveType::Int
                )
                && let Some(target_prim) = unboxed_primitive(to)
                && target_prim != *p_from
                && !can_widen_primitive(*p_from, target_prim)
            {
                let narrowed = Type::new_primitive(db, target_prim);
                out.push(Coercion {
                    kind: CoercionKind::PrimitiveNarrowing,
                    from,
                    to: narrowed,
                });
                out.push(Coercion {
                    kind: CoercionKind::Boxing,
                    from: narrowed,
                    to,
                });
                return;
            }
            // Boxing is valid only when `boxed(p_from)` converts to `to`
            // (never for invalid assignments such as `String s = 1`).
            let boxed = boxed_type(*p_from, db, view);
            let same_wrapper = unboxed_primitive(to) == Some(*p_from);
            if same_wrapper
                || (!boxed.has_error(db)
                    && SubtypeChecker::new(db, view).is_assignable(
                        boxed.with_nullability_stripped(db),
                        to.with_nullability_stripped(db),
                    ))
            {
                out.push(Coercion {
                    kind: CoercionKind::Boxing,
                    from,
                    to,
                });
            }
        }
        (_, TypeKind::Primitive(p_to)) => {
            if let Some(unboxed_prim) = unboxed_primitive(from)
                && (unboxed_prim == *p_to || can_widen_primitive(unboxed_prim, *p_to))
            {
                let unboxed = Type::new_primitive(db, unboxed_prim);
                out.push(Coercion {
                    kind: CoercionKind::Unboxing,
                    from,
                    to: unboxed,
                });
                if unboxed_prim != *p_to {
                    out.push(Coercion {
                        kind: CoercionKind::PrimitiveWidening,
                        from: unboxed,
                        to,
                    });
                }
            }
        }
        _ => {
            if vlie_type_relations::override_return::raw_unchecked_conversion(db, view, from, to) {
                out.push(Coercion {
                    kind: CoercionKind::UncheckedErasure,
                    from,
                    to,
                });
            }
        }
    }
}

fn classify_kotlin_coercions<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sam_rule: SamRule,
    from: Type<'db>,
    to: Type<'db>,
    out: &mut Vec<Coercion<'db>>,
) {
    let mut checker = SubtypeChecker::new(db, view).with_sam_rule(sam_rule);
    let kotlin_prim = |ty: Type<'db>| {
        vlie_type_views::kotlin_view::primitive_of(db, ty)
            .or_else(|| vlie_type_views::kotlin_view::primitive_of_kotlin_class(db, ty))
            .or_else(|| match ty.kind(db) {
                TypeKind::Applied { base, .. } => {
                    vlie_type_relations::castability::boxed_primitive_of(db, *base)
                }
                _ => None,
            })
    };
    let from_prim = kotlin_prim(from);
    let to_prim = kotlin_prim(to);
    let from_platform = from.nullability(db) == Nullability::Unknown;

    // A coercion is recorded only when `from` actually converts to `to` under
    // Kotlin's assignability / SAM / suspend rules.
    let same_prim_platform_unbox = from_platform
        && from_prim.is_some()
        && from_prim == to_prim
        && to.nullability(db) == Nullability::NotNull;
    let suspend_conversion = match (from.kind(db), to.kind(db)) {
        (
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend: false,
            },
            TypeKind::Function { suspend: true, .. },
        ) => {
            let lifted = Type::new(
                db,
                TypeKind::Function {
                    receiver: *receiver,
                    params: params.clone(),
                    ret: *ret,
                    suspend: true,
                },
                from.nullability(db),
            );
            checker.is_assignable(lifted, to)
        }
        _ => false,
    };
    let sam_conversion = sam_conversion_compatible(db, view, sam_rule, &mut checker, from, to);

    if !same_prim_platform_unbox
        && !suspend_conversion
        && !sam_conversion
        && !checker.is_assignable(from, to)
    {
        return;
    }

    // Platform type (`T!`) checked against a non-null Kotlin target (`T`).
    if from_platform
        && to.nullability(db) == Nullability::NotNull
        && vlie_inference_flow_facts::facts::type_excludes_null(db, view, to)
    {
        out.push(Coercion {
            kind: CoercionKind::NullCheck,
            from,
            to,
        });
    }

    // Function value or lambda converted to a Kotlin `fun interface` or Java
    // functional (SAM) interface.
    if sam_conversion {
        out.push(Coercion {
            kind: CoercionKind::SamConversion,
            from,
            to,
        });
    }

    // Plain function converted to a `suspend` function target.
    if suspend_conversion {
        out.push(Coercion {
            kind: CoercionKind::SuspendConversion,
            from,
            to,
        });
    }

    // Kotlin JVM primitive boxing / unboxing (`Int` -> `Int?` / `Any` / `T`,
    // or platform `Integer!` -> `Int`).
    let from_non_null_prim = from_prim.is_some() && from.nullability(db) == Nullability::NotNull;
    let to_non_null_prim = to_prim.is_some() && to.nullability(db) == Nullability::NotNull;
    if from_non_null_prim && !to_non_null_prim {
        out.push(Coercion {
            kind: CoercionKind::Boxing,
            from,
            to,
        });
    } else if !from_non_null_prim && to_non_null_prim && from_prim == to_prim {
        out.push(Coercion {
            kind: CoercionKind::Unboxing,
            from,
            to,
        });
    }
}

fn sam_conversion_compatible<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    sam_rule: SamRule,
    checker: &mut SubtypeChecker<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let TypeKind::Function {
        receiver, params, ..
    } = from.kind(db)
    else {
        return false;
    };
    let TypeKind::Applied { base, args, outer } = to.kind(db) else {
        return false;
    };
    if from.nullability(db) == Nullability::Nullable && to.nullability(db) != Nullability::Nullable
    {
        return false;
    }
    let Some(FunctionalShape::Functional {
        method: (owner, member_index),
        ..
    }) = functional_shape(db, view, *base, sam_rule)
    else {
        return false;
    };
    if !checker.is_assignable(from, to) {
        return false;
    }
    let Some(sam_params) = vlie_type_relations::member_parameters::member_parameters_in_view(
        db,
        view,
        *base,
        owner,
        member_index,
    ) else {
        return true;
    };
    if sam_params.method_owner.is_some() {
        return true;
    }
    let from_arity = usize::from(receiver.is_some()) + params.len();
    if from_arity != sam_params.types.len() {
        return false;
    }
    let Some(adaptation) = SamDescriptorAdaptation::new(db, view, *base, args, *outer) else {
        return true;
    };
    receiver
        .iter()
        .chain(params.iter())
        .zip(sam_params.types.iter())
        .all(|(&from_p, &sam_p)| {
            let sam_p = adaptation.adapt(db, view, sam_p);
            checker.is_assignable(sam_p, from_p)
        })
}
