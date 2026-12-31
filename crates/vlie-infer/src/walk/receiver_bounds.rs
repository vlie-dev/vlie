// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class extraction for Kotlin member selection and extension applicability.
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
    pub(super) fn into_classes(self) -> SmallVec<[Type<'db>; 1]> {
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
pub(super) fn receiver_bound_classes<'db>(
    ctx: &InferenceContext<'db>,
    actual: Type<'db>,
) -> ReceiverBounds<'db> {
    if let TypeKind::Applied { base, .. } = actual.kind(ctx.db) {
        if matches!(base.origin(ctx.db), DeclOrigin::Error)
            && !vlie_def::is_kotlin_builtin(base.fqn_ref(ctx.db))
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
                    && !vlie_def::is_kotlin_builtin(base.fqn_ref(ctx.db))
                {
                    saw_unresolved = true;
                } else {
                    classes.push(ty);
                }
            }
            TypeKind::Alias { expansion, .. } => pending.push(*expansion),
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
                match crate::kotlin_view::java_type_for_kotlin(ctx.db, ctx.view, ty, |t| t) {
                    Some(mapped) if mapped != ty => pending.push(mapped),
                    _ => saw_open = true,
                }
            }
            TypeKind::Function { .. } => {
                // Use the parameterized function class for member selection
                // and extension applicability when it can be resolved.
                match crate::subtype_checker::function_class(ctx.db, ctx.view, ty) {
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
pub(super) fn has_incomplete_members<'db>(ctx: &InferenceContext<'db>, actual: Type<'db>) -> bool {
    match receiver_bound_classes(ctx, actual) {
        ReceiverBounds::Unresolved(_) => true,
        ReceiverBounds::Classes(classes) | ReceiverBounds::Open(classes) => classes
            .into_iter()
            .any(|class| !super::resolve::supertypes_fully_resolved(ctx, class)),
    }
}

#[cfg(test)]
mod tests {
    use vlie_hir::FunctionLoc;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{Nullability, Type, TypeKind};

    use super::*;

    #[test]
    fn applied_with_error_origin_returns_unresolved() {
        let mut fixture = TestDb::new();
        let (sf, file) = fixture.add_kotlin("fun f() {}\n");
        fixture.seal_workspace();
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file, vlie_def::ItemLoc::top_level(0), 0);
        let bwsm = vlie_hir::function_body(db, func);
        let fim = vlie_resolve::file_import_map(db, sf);
        let ctx = InferenceContext::new(db, func, bwsm, fim);

        let missing_id = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("p", &["Missing"]),
        );
        let missing_ty = Type::new(
            db,
            TypeKind::Applied {
                base: missing_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        // Fast path.
        assert!(matches!(
            receiver_bound_classes(&ctx, missing_ty),
            ReceiverBounds::Unresolved(_)
        ));
        // Loop arm (wrapped in an alias).
        let alias_id = TypeId::new(
            db,
            DeclOrigin::Source(file),
            FqName::from_segments("p", &["MissingAlias"]),
        );
        let alias_ty = Type::new(
            db,
            TypeKind::Alias {
                alias_id,
                expansion: missing_ty,
            },
            Nullability::NotNull,
        );
        assert!(matches!(
            receiver_bound_classes(&ctx, alias_ty),
            ReceiverBounds::Unresolved(_)
        ));
        // Modeled Kotlin builtin without stdlib still resolves to `Classes`.
        let string_id = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("kotlin", &["String"]),
        );
        let string_ty = Type::new(
            db,
            TypeKind::Applied {
                base: string_id,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        assert!(matches!(
            receiver_bound_classes(&ctx, string_ty),
            ReceiverBounds::Classes(_)
        ));
    }
}
