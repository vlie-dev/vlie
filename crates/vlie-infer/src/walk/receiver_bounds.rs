// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Upper-bound class extraction for Kotlin extension receiver filtering.
//!
//! Per the Kotlin Language Specification ("Type system -> Type parameters /
//! Upper bounds" and "Overload resolution -> Call with an explicit receiver"),
//! a receiver whose static type is a type parameter, intersection, capture,
//! type alias, or flexible type can invoke an extension only if its upper
//! bounds satisfy the extension's receiver type.

use rustc_hash::FxHashSet;
use smallvec::{SmallVec, smallvec};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_types::{Nullability, Type, TypeKind};

use crate::context::InferenceContext;

/// Result of resolving the concrete class or interface upper bounds of a
/// receiver type.
pub(super) enum ReceiverBounds<'db> {
    /// Concrete class or interface types that upper-bound the receiver (empty
    /// for an unbounded type parameter, whose implicit upper bound is `Any?`).
    Classes(SmallVec<[Type<'db>; 1]>),
    /// The receiver is bottom (`Nothing`), a function type, or an unsolved
    /// inference/literal type that cannot rule out extension receivers by class.
    Open,
    /// The receiver or one of its reachable bounds is unresolved (`Error`), so
    /// extension filtering and ambiguity reporting defer for recovery.
    Unresolved,
}

/// Resolves the concrete class or interface types that upper-bound `actual`.
///
/// Traverses all reachable bounds exhaustively with `seen_types` and
/// `seen_vars` cycle guards so cyclic bounds (`A : B, B : A`) terminate while
/// arbitrarily long valid transitive chains (`A : Collection<Int>, B : A, ...`)
/// preserve every reachable bound.
pub(super) fn receiver_bound_classes<'db>(
    ctx: &InferenceContext<'db>,
    actual: Type<'db>,
) -> ReceiverBounds<'db> {
    if matches!(actual.kind(ctx.db), TypeKind::Applied { .. }) {
        return ReceiverBounds::Classes(smallvec![actual]);
    }
    let mut classes = SmallVec::new();
    let mut pending = vec![actual];
    let mut seen_types = FxHashSet::default();
    let mut seen_vars: FxHashSet<(TypeId<'db>, u16)> = FxHashSet::default();
    while let Some(ty) = pending.pop() {
        if !seen_types.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Applied { .. } => classes.push(ty),
            TypeKind::Alias { expansion, .. } => pending.push(*expansion),
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => {
                pending.extend(parts.iter().rev().copied());
            }
            TypeKind::TypeParam { owner, index } => {
                if matches!(owner.origin(ctx.db), DeclOrigin::Error) {
                    return ReceiverBounds::Unresolved;
                }
                if !seen_vars.insert((*owner, *index)) {
                    continue;
                }
                if let Some(written) = crate::declared_bounds::declared_bounds_as_written(
                    ctx.db, ctx.view, *owner, *index,
                ) {
                    pending.extend(written.into_iter().rev());
                } else {
                    let resolved = super::call::resolve_type_param_bound_types(ctx, *owner, *index);
                    pending.extend(resolved.into_iter().rev());
                    let siblings = crate::declared_bounds::type_param_bound_siblings(
                        ctx.db, ctx.view, *owner, *index,
                    );
                    for &sibling in siblings.iter().rev() {
                        pending.push(Type::new(
                            ctx.db,
                            TypeKind::TypeParam {
                                owner: *owner,
                                index: sibling,
                            },
                            Nullability::NotNull,
                        ));
                    }
                }
            }
            TypeKind::Captured { upper, .. } => {
                let upper = ty.captured_upper(ctx.db).unwrap_or(*upper);
                pending.push(upper);
            }
            TypeKind::Array(_) | TypeKind::Primitive(_) | TypeKind::Unit => {
                let Some(mapped) =
                    crate::kotlin_view::java_type_for_kotlin(ctx.db, ctx.view, ty, |t| t)
                else {
                    return ReceiverBounds::Open;
                };
                if matches!(mapped.kind(ctx.db), TypeKind::Applied { .. }) {
                    classes.push(mapped);
                } else {
                    return ReceiverBounds::Open;
                }
            }
            TypeKind::Error => return ReceiverBounds::Unresolved,
            TypeKind::Never
            | TypeKind::InferVar { .. }
            | TypeKind::Function { .. }
            | TypeKind::IntegerLiteral(_) => return ReceiverBounds::Open,
        }
    }
    ReceiverBounds::Classes(classes)
}

/// Whether `actual` itself is `Error` or reaches an unresolved upper bound.
pub(super) fn has_unresolved_bound<'db>(ctx: &InferenceContext<'db>, actual: Type<'db>) -> bool {
    matches!(
        receiver_bound_classes(ctx, actual),
        ReceiverBounds::Unresolved
    )
}
