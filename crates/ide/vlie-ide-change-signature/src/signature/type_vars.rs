// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether a type that names type variables fits another.
//!
//! [`SubtypeChecker`](vlie_inference_bodies::SubtypeChecker) takes a type argument that names a type variable for
//! any other, since a diagnostic may only report what it knows. A change of
//! types needs the opposite: it may only make what is known to compile.

use rustc_hash::FxHashSet;
use vlie_declaration_index::ClassViewKey;
use vlie_inference_bodies::{SubtypeChecker, parameterized_supertypes};
use vlie_salsa::Db;
use vlie_type_model::{Type, TypeArg, TypeKind};

/// How many pairs of types a comparison reads at most.
const MOST_PAIRS: usize = 256;

/// Whether a value of type `from` can go where `to` is expected. What a call
/// gives the variables of the class or method it calls isn't known here, so a
/// type variable stands for itself alone.
pub(super) fn converts<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    checker: &mut SubtypeChecker<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let mut pending = vec![(from, to)];
    let mut seen: FxHashSet<(Type<'db>, Type<'db>)> = FxHashSet::default();
    while let Some((from, to)) = pending.pop() {
        if from == to || !seen.insert((from, to)) {
            continue;
        }
        // The arguments of a class that inherits from its own instances can
        // grow without end.
        if seen.len() > MOST_PAIRS || !checker.is_assignable(from, to) {
            return false;
        }
        if !from.has_type_param(db) && !to.has_type_param(db) {
            continue;
        }
        let (from, to) = (lower(db, from).capture_upper_bound(db), lower(db, to));
        match (from.kind(db), to.kind(db)) {
            (
                TypeKind::TypeParam { owner, index },
                TypeKind::TypeParam {
                    owner: other_owner,
                    index: other_index,
                },
            ) if owner == other_owner && index == other_index => {}
            (_, TypeKind::TypeParam { .. }) => return false,
            (
                _,
                TypeKind::Captured {
                    lower: Some(lower), ..
                },
            ) => {
                pending.push((from, *lower));
            }
            (_, TypeKind::Captured { lower: None, .. }) => return false,
            (TypeKind::Array(from), TypeKind::Array(to)) => pending.push((*from, *to)),
            (_, TypeKind::Applied { base, args, .. }) if !args.is_empty() => {
                let Some(given) = arguments(db, view, from, *base) else {
                    return false;
                };
                // A raw type converts to any parameterization (JLS 5.1.9).
                for (given, taken) in given.iter().zip(args) {
                    match (given, taken) {
                        (_, TypeArg::Star) => {}
                        (TypeArg::Invariant(given), TypeArg::Invariant(taken)) => {
                            pending.extend([(*given, *taken), (*taken, *given)]);
                        }
                        (
                            TypeArg::Invariant(given) | TypeArg::Covariant(given),
                            TypeArg::Covariant(taken),
                        ) => pending.push((*given, *taken)),
                        (
                            TypeArg::Invariant(given) | TypeArg::Contravariant(given),
                            TypeArg::Contravariant(taken),
                        ) => pending.push((*taken, *given)),
                        _ => return false,
                    }
                }
            }
            // The variable of `from` is erased here: `T` fits `Object`.
            _ => {}
        }
    }
    true
}

/// `ty` without the upper bound of a platform type.
fn lower<'db>(db: &'db dyn Db, ty: Type<'db>) -> Type<'db> {
    match ty.kind(db) {
        TypeKind::Flexible { lower, .. } => *lower,
        _ => ty,
    }
}

/// The type arguments that `ty` gives its supertype `base`.
fn arguments<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    base: vlie_salsa::TypeId<'db>,
) -> Option<Vec<TypeArg<'db>>> {
    let of = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Applied {
            base: class, args, ..
        } if *class == base => Some(args.to_vec()),
        _ => None,
    };
    of(ty)
        .or_else(|| {
            parameterized_supertypes(db, view, ty)
                .iter()
                .find_map(|&ty| of(ty))
        })
        .or_else(|| {
            let TypeKind::TypeParam { owner, index } = ty.kind(db) else {
                return None;
            };
            vlie_inference_bodies::type_parameter_upper_bounds(db, view, *owner, *index)
                .into_iter()
                .find_map(|bound| {
                    of(bound).or_else(|| {
                        parameterized_supertypes(db, view, bound)
                            .iter()
                            .find_map(|&sup| of(sup))
                    })
                })
        })
}
