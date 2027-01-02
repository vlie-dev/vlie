// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin integer-literal-type reduction and in-solver approximation.
//!
//! Keeps [`TypeKind::IntegerLiteral`] unapproximated through reduction and
//! incorporation (modeling its `Comparable<in ILT>` supertype without early
//! default-type settling), and approximates it inside `KotlinPolicy::approximate`
//! once a variable resolves: to a fitting proper upper bound (`Long`, `Byte`,
//! `ULong`, …) when present, or to `Int` / `UInt` by default, preserving
//! `Nothing?` nullability from lower bounds.

use rustc_hash::FxHashMap;
use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{Nullability, Type, TypeArg, TypeKind};

use vlie_type_relations::subtype_checker::integer_literal::{accepts_constant, default_type};

use crate::ground::kotlin_nullable;
use crate::readiness;
use crate::reduction::reduce;
use vlie_inference_constraints::{Constraint, InferVar, InferenceSession, Reduced, Rel};

/// The argument of `kotlin.Comparable` or `java.lang.Comparable`, when `ty` is
/// one of them.
fn compared_type<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<&'db TypeArg<'db>> {
    match ty.kind(db) {
        TypeKind::Applied { base, args, .. }
            if base.is(db, WellKnownType::KotlinComparable)
                || base.is(db, WellKnownType::JavaLangComparable) =>
        {
            args.first()
        }
        _ => None,
    }
}

/// Reduces a constraint with a [`TypeKind::IntegerLiteral`] on either side
/// without settling the literal to its default type early.
///
/// An untyped integer constant's only generic supertype is
/// `Comparable<in ILT>` (matching both `kotlin.Comparable` and
/// `java.lang.Comparable`): against a non-ground `Comparable<α>` it reduces
/// to `ILT <: α` while leaving `ILT` open for approximation at resolution
/// time, and against a ground `Comparable<T>` (such as `Comparable<Long>`
/// after `T := Long` in `val x: Long = maxOf(1, 2)`) it checks that `T` holds
/// the constant or is an untyped constant itself, which K2 relates to any
/// other. Other ground constraints defer to `reduce_ground_kotlin`, and
/// intersections and flexible types to the policy, which decomposes them;
/// against any other non-ground generic class, array, or function, the
/// constraint is unsatisfiable.
pub(super) fn reduce_integer_literal<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    is_ground: bool,
    out: &mut Reduced<'db>,
) -> Option<bool> {
    let lhs_ilt = match c.lhs.kind(db) {
        TypeKind::IntegerLiteral(constant) => Some(*constant),
        _ => None,
    };
    if c.rel != Rel::Equal
        && let Some(constant) = lhs_ilt
        && let Some(compared) = compared_type(db, c.rhs)
    {
        return match compared {
            TypeArg::Star => Some(true),
            &(TypeArg::Invariant(rhs) | TypeArg::Contravariant(rhs)) if is_ground => Some(
                accepts_constant(db, rhs, constant)
                    || rhs.is_nothing(db)
                    || matches!(rhs.kind(db), TypeKind::IntegerLiteral(_)),
            ),
            TypeArg::Covariant(_) if is_ground => None,
            &(TypeArg::Invariant(rhs) | TypeArg::Covariant(rhs) | TypeArg::Contravariant(rhs)) => {
                Some(reduce(db, sess, Constraint { rhs, ..c }, out))
            }
        };
    }
    if is_ground {
        return None;
    }
    // One side mentions an open variable, so the other is the literal.
    let other = match c.rhs.kind(db) {
        TypeKind::IntegerLiteral(_) => c.lhs,
        _ if lhs_ilt.is_some() => c.rhs,
        _ => return None,
    };
    match other.kind(db) {
        TypeKind::Flexible { .. } => None,
        TypeKind::Intersection(_) if c.rel != Rel::Equal => None,
        TypeKind::Captured { lower, .. } if c.rel != Rel::Equal => {
            // The literal is never null, so a nullable capture is above it
            // where the capture is, and never below it.
            let narrowed = if lhs_ilt.is_some() {
                lower.map(|rhs| Constraint { rhs, ..c })
            } else if other.nullability(db) == Nullability::Nullable {
                None
            } else {
                other.captured_upper(db).map(|lhs| Constraint { lhs, ..c })
            };
            Some(narrowed.is_some_and(|c| reduce(db, sess, c, out)))
        }
        _ => Some(false),
    }
}

/// Approximates any [`TypeKind::IntegerLiteral`] in `t` once `var` resolves:
/// a top-level literal settles to a fitting proper upper bound of `var` (such
/// as `Long` for `val x: Long = id(1)`) or its default (`Int` / `UInt`),
/// preserving `Nothing?` nullability from lower bounds; nested literals inside
/// compound types settle recursively to their default type.
pub(super) fn approximate_integer_literal<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    t: Type<'db>,
) -> Type<'db> {
    if !readiness::contains_integer_literal(db, t) {
        return t;
    }
    let TypeKind::IntegerLiteral(constant) = t.kind(db) else {
        return approximate_nested_literals(db, sess.view, t);
    };
    let settled = var
        .bounds
        .upper
        .iter()
        .filter(|b| sess.is_ground(db, b.ty))
        .map(|b| {
            let inner = match b.ty.kind(db) {
                TypeKind::Flexible { lower, .. } => *lower,
                _ => b.ty,
            };
            Type::new(db, inner.kind(db).clone(), Nullability::NotNull)
        })
        .find(|u| accepts_constant(db, *u, *constant))
        .unwrap_or_else(|| default_type(db, sess.view, *constant));
    let nullable_from_lower = var.bounds.equal.is_empty()
        && var.bounds.lower.iter().any(|b| {
            let mut ty = b.ty;
            while let TypeKind::Flexible { upper, .. } = ty.kind(db) {
                ty = *upper;
            }
            ty.is_nullable_nothing(db)
        });
    if nullable_from_lower {
        kotlin_nullable(db, sess.view, settled)
    } else {
        settled
    }
}

/// Stack-safe postorder approximation of any nested [`TypeKind::IntegerLiteral`]
/// inside compound types to its default type (`Int` / `UInt`), preserving
/// nullability. Memoizes rebuilt nodes so shared subtrees are visited once,
/// shares unchanged subtrees without reallocating, and checks Salsa
/// cancellation (`REQ-9889`).
fn approximate_nested_literals<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    root: Type<'db>,
) -> Type<'db> {
    enum Step<'db> {
        Visit(Type<'db>),
        Build(Type<'db>),
    }

    let mut memo: FxHashMap<Type<'db>, Type<'db>> = FxHashMap::default();
    let mut stack: Vec<Step<'db>> = vec![Step::Visit(root)];

    while let Some(step) = stack.pop() {
        db.unwind_if_revision_cancelled();
        match step {
            Step::Visit(cur) => {
                if memo.contains_key(&cur) {
                    continue;
                }
                stack.push(Step::Build(cur));
                cur.kind(db)
                    .for_each_part(|part| stack.push(Step::Visit(part)));
            }
            Step::Build(cur) => {
                let settled = match cur.kind(db) {
                    TypeKind::IntegerLiteral(constant) => default_type(db, view, *constant),
                    kind => {
                        let mut changed = false;
                        let kind = kind.map_parts(|part| {
                            let settled = memo.get(&part).copied().unwrap_or(part);
                            changed |= settled != part;
                            settled
                        });
                        if changed {
                            Type::new(db, kind, cur.nullability(db))
                        } else {
                            cur
                        }
                    }
                };
                memo.insert(cur, settled);
            }
        }
    }

    memo.get(&root).copied().unwrap_or(root)
}
