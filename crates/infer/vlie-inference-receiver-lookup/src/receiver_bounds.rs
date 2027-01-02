// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class extraction for Kotlin member selection and extension applicability.
//!
//! Per the Kotlin Language Specification ("Type system -> Type parameters /
//! Upper bounds" and "Overload resolution -> Call with an explicit receiver"),
//! a receiver whose static type is a type parameter, intersection, capture
//! or flexible type can invoke an extension only if its upper
//! bounds satisfy the extension's receiver type.

use rustc_hash::FxHashSet;
use smallvec::{SmallVec, smallvec};
use vlie_salsa::{DeclOrigin, TypeId};
use vlie_type_model::{Nullability, Type, TypeKind};

use vlie_inference_context::context::InferenceContext;

/// Result of resolving the concrete class or interface upper bounds of a
/// receiver type.
pub enum ReceiverBounds<'db> {
    /// Concrete class or interface types that upper-bound the receiver (empty
    /// for an unbounded type parameter, whose implicit upper bound is `Any?`).
    Classes(SmallVec<[Type<'db>; 1]>),
    /// The receiver is bottom (`Nothing`), an unmapped type, or an unsolved
    /// inference/literal type that cannot rule out extension receivers by class.
    /// Retains any class bounds for checking the completeness of member lookup.
    Open(SmallVec<[Type<'db>; 1]>),
    /// The receiver or one of its reachable bounds is unresolved (`Error`), so
    /// extension filtering and call diagnostics defer for recovery.
    Unresolved(SmallVec<[Type<'db>; 1]>),
}

impl<'db> ReceiverBounds<'db> {
    /// Class bounds that are known, including those of an incomplete receiver.
    pub(crate) fn into_classes(self) -> SmallVec<[Type<'db>; 1]> {
        match self {
            Self::Classes(classes) | Self::Open(classes) | Self::Unresolved(classes) => classes,
        }
    }
}

/// Resolves the concrete class or interface types that upper-bound `actual`.
///
/// Traverses all reachable bounds exhaustively with `seen_types` and
/// `seen_vars` cycle guards so cyclic bounds (`A : B, B : A`) terminate while
/// arbitrarily long valid transitive chains (`A : Collection<Int>, B : A, ...`)
/// preserve every reachable bound.
pub fn receiver_bound_classes<'db>(
    ctx: &InferenceContext<'db>,
    actual: Type<'db>,
) -> ReceiverBounds<'db> {
    if let TypeKind::Applied { base, .. } = actual.kind(ctx.db) {
        if matches!(base.origin(ctx.db), DeclOrigin::Error)
            && !vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(ctx.db))
        {
            return ReceiverBounds::Unresolved(SmallVec::new());
        }
        return ReceiverBounds::Classes(smallvec![actual]);
    }
    let mut classes = SmallVec::new();
    let mut pending = vec![actual];
    let mut seen_types = FxHashSet::default();
    let mut seen_vars: FxHashSet<(TypeId<'db>, u16)> = FxHashSet::default();
    let mut saw_open = false;
    let mut saw_unresolved = false;
    while let Some(ty) = pending.pop() {
        if !seen_types.insert(ty) {
            continue;
        }
        match ty.kind(ctx.db) {
            TypeKind::Applied { base, .. } => {
                if matches!(base.origin(ctx.db), DeclOrigin::Error)
                    && !vlie_declaration_index::is_kotlin_builtin(base.fqn_ref(ctx.db))
                {
                    saw_unresolved = true;
                } else {
                    classes.push(ty);
                }
            }
            TypeKind::Flexible { lower, .. } => pending.push(*lower),
            TypeKind::Intersection(parts) => {
                pending.extend(parts.iter().rev().copied());
            }
            TypeKind::TypeParam { owner, index } => {
                if matches!(owner.origin(ctx.db), DeclOrigin::Error) {
                    saw_unresolved = true;
                    continue;
                }
                if !seen_vars.insert((*owner, *index)) {
                    continue;
                }
                if let Some(written) =
                    vlie_type_hierarchy::declared_bounds::declared_bounds_as_written(
                        ctx.db, ctx.view, *owner, *index,
                    )
                {
                    pending.extend(written.into_iter().rev());
                } else {
                    let resolved = vlie_inference_context::utils::resolve_type_param_bound_types(
                        ctx, *owner, *index,
                    );
                    pending.extend(resolved.into_iter().rev());
                    let siblings = vlie_type_hierarchy::declared_bounds::type_param_bound_siblings(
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
                match vlie_type_views::kotlin_view::java_type_for_kotlin(
                    ctx.db,
                    ctx.view,
                    ty,
                    |t| t,
                ) {
                    Some(mapped) if mapped != ty => pending.push(mapped),
                    _ => saw_open = true,
                }
            }
            TypeKind::Function { .. } => {
                // Use the parameterized function class for member selection
                // and extension applicability when it can be resolved.
                match vlie_type_views::function_class::function_class(ctx.db, ctx.view, ty) {
                    Some(class) => pending.push(class),
                    None => saw_open = true,
                }
            }
            TypeKind::Error => saw_unresolved = true,
            TypeKind::Never | TypeKind::InferVar { .. } | TypeKind::IntegerLiteral(_) => {
                saw_open = true;
            }
        }
    }
    if saw_unresolved {
        ReceiverBounds::Unresolved(classes)
    } else if saw_open {
        ReceiverBounds::Open(classes)
    } else {
        ReceiverBounds::Classes(classes)
    }
}

/// Whether missing receiver or upper-bound declarations leave member lookup
/// incomplete. A modeled Kotlin builtin supplies its language-defined bound
/// even without a class file.
pub fn has_incomplete_members<'db>(ctx: &InferenceContext<'db>, actual: Type<'db>) -> bool {
    match receiver_bound_classes(ctx, actual) {
        ReceiverBounds::Unresolved(_) => true,
        ReceiverBounds::Classes(classes) | ReceiverBounds::Open(classes) => classes
            .into_iter()
            .any(|class| !vlie_inference_context::utils::supertypes_fully_resolved(ctx, class)),
    }
}
