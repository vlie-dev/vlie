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

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_salsa::{Db, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::integer_literal::{accepts_constant, default_type};

use super::super::{Constraint, InferVar, InferencePolicy, InferenceSession, Reduced, Rel};
use super::{KotlinPolicy, kotlin_nullable, readiness};

/// Reduces a constraint with a [`TypeKind::IntegerLiteral`] on either side
/// without settling the literal to its default type early.
///
/// An untyped integer constant's only generic supertype is
/// `Comparable<in ILT>` (matching both `kotlin.Comparable` and
/// `java.lang.Comparable`): against a non-ground `Comparable<α>` it reduces
/// to `ILT <: α` while leaving `ILT` open for approximation at resolution
/// time, and against a ground `Comparable<T>` (such as `Comparable<Long>`
/// after `T := Long` in `val x: Long = maxOf(1, 2)`) it checks that `T` holds
/// the constant. Other ground constraints defer to `reduce_ground_kotlin`;
/// against any other non-ground generic class, array, function, or rigid type
/// parameter, the constraint is unsatisfiable.
pub(super) fn reduce_integer_literal<'db>(
    policy: &KotlinPolicy,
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
    let rhs_ilt = matches!(c.rhs.kind(db), TypeKind::IntegerLiteral(_));
    if lhs_ilt.is_none() && !rhs_ilt {
        return None;
    }
    if matches!(
        c.rel,
        Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible
    ) && let Some(constant) = lhs_ilt
        && let TypeKind::Applied { base, args, .. } = c.rhs.kind(db)
        && (base.is(db, WellKnownType::KotlinComparable)
            || base.is(db, WellKnownType::JavaLangComparable))
        && let [arg] = &**args
    {
        if is_ground {
            return match arg {
                TypeArg::Star => Some(true),
                TypeArg::Invariant(compared) | TypeArg::Contravariant(compared) => {
                    Some(accepts_constant(db, *compared, constant) || compared.is_nothing(db))
                }
                TypeArg::Covariant(_) => None,
            };
        }
        return Some(
            arg.inner()
                .is_none_or(|rhs| policy.reduce(db, sess, Constraint { rhs, ..c }, out)),
        );
    }
    if is_ground {
        return None;
    }
    if c.rel == Rel::Subtype && lhs_ilt.is_some() {
        return Some(match c.rhs.kind(db) {
            TypeKind::Intersection(_) => return None,
            TypeKind::Captured { lower, .. } => lower.is_some_and(|lower| {
                let rhs = if c.rhs.nullability(db) == Nullability::Nullable {
                    lower.or_null(db)
                } else {
                    lower
                };
                policy.reduce(db, sess, Constraint { rhs, ..c }, out)
            }),
            TypeKind::Alias { expansion, .. } => {
                let rhs = if c.rhs.nullability(db) == Nullability::Nullable {
                    expansion.or_null(db)
                } else {
                    *expansion
                };
                policy.reduce(db, sess, Constraint { rhs, ..c }, out)
            }
            TypeKind::Flexible { upper, .. } => {
                policy.reduce(db, sess, Constraint { rhs: *upper, ..c }, out)
            }
            TypeKind::Applied { .. }
            | TypeKind::Array(_)
            | TypeKind::Function { .. }
            | TypeKind::TypeParam { .. } => false,
            _ => return None,
        });
    }
    if c.rel == Rel::Subtype && rhs_ilt {
        return Some(match c.lhs.kind(db) {
            TypeKind::Intersection(_) => return None,
            TypeKind::Captured { upper, .. } => {
                let next = c.lhs.captured_upper(db).unwrap_or(*upper);
                let lhs = if c.lhs.nullability(db) == Nullability::Nullable {
                    next.or_null(db)
                } else {
                    next
                };
                policy.reduce(db, sess, Constraint { lhs, ..c }, out)
            }
            TypeKind::Alias { expansion, .. } => {
                let lhs = if c.lhs.nullability(db) == Nullability::Nullable {
                    expansion.or_null(db)
                } else {
                    *expansion
                };
                policy.reduce(db, sess, Constraint { lhs, ..c }, out)
            }
            TypeKind::Flexible { lower, .. } => {
                policy.reduce(db, sess, Constraint { lhs: *lower, ..c }, out)
            }
            TypeKind::Applied { .. }
            | TypeKind::Array(_)
            | TypeKind::Function { .. }
            | TypeKind::TypeParam { .. } => false,
            _ => return None,
        });
    }
    if c.rel == Rel::Equal {
        let other = if lhs_ilt.is_some() { c.rhs } else { c.lhs };
        return Some(match other.kind(db) {
            TypeKind::Alias { expansion, .. } => {
                let expanded = if other.nullability(db) == Nullability::Nullable {
                    expansion.or_null(db)
                } else {
                    *expansion
                };
                let next = if lhs_ilt.is_some() {
                    Constraint { rhs: expanded, ..c }
                } else {
                    Constraint { lhs: expanded, ..c }
                };
                policy.reduce(db, sess, next, out)
            }
            TypeKind::Applied { .. }
            | TypeKind::Array(_)
            | TypeKind::Function { .. }
            | TypeKind::TypeParam { .. }
            | TypeKind::Captured { .. }
            | TypeKind::Intersection(_) => false,
            _ => return None,
        });
    }
    None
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
    if let TypeKind::IntegerLiteral(constant) = t.kind(db) {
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
                matches!(ty.kind(db), TypeKind::Never)
                    && ty.nullability(db) == Nullability::Nullable
            });
        if nullable_from_lower {
            return kotlin_nullable(db, sess.view, settled);
        }
        return settled;
    }
    approximate_nested_literals(db, sess.view, t)
}

/// Stack-safe postorder approximation of any nested [`TypeKind::IntegerLiteral`]
/// inside compound types to its default type (`Int` / `UInt`), preserving
/// nullability. Memoizes rebuilt nodes so shared subtrees are visited once,
/// guards cycles via an active-visit set, shares unchanged subtrees without
/// reallocating, and checks Salsa cancellation (`REQ-9889`).
fn approximate_nested_literals<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    root: Type<'db>,
) -> Type<'db> {
    enum Step<'db> {
        Visit(Type<'db>),
        Build(Type<'db>),
    }

    let mut memo: FxHashMap<Type<'db>, Type<'db>> = FxHashMap::default();
    let mut visiting: FxHashSet<Type<'db>> = FxHashSet::default();
    let mut stack: Vec<Step<'db>> = vec![Step::Visit(root)];

    while let Some(step) = stack.pop() {
        db.unwind_if_revision_cancelled();
        match step {
            Step::Visit(cur) => {
                if memo.contains_key(&cur) {
                    continue;
                }
                match cur.kind(db) {
                    TypeKind::IntegerLiteral(constant) => {
                        memo.insert(cur, default_type(db, view, *constant));
                    }
                    TypeKind::Error
                    | TypeKind::Never
                    | TypeKind::Unit
                    | TypeKind::Primitive(_)
                    | TypeKind::TypeParam { .. }
                    | TypeKind::InferVar { .. } => {
                        memo.insert(cur, cur);
                    }
                    _ => {
                        if !visiting.insert(cur) {
                            memo.insert(cur, cur);
                            continue;
                        }
                        stack.push(Step::Build(cur));
                        match cur.kind(db) {
                            TypeKind::Applied { args, outer, .. } => {
                                if let Some(enclosing) = outer {
                                    stack.push(Step::Visit(*enclosing));
                                }
                                for arg in args.iter() {
                                    if let Some(inner) = arg.inner() {
                                        stack.push(Step::Visit(inner));
                                    }
                                }
                            }
                            TypeKind::Array(elem) => stack.push(Step::Visit(*elem)),
                            TypeKind::Function {
                                receiver,
                                params,
                                ret,
                                ..
                            } => {
                                if let Some(recv) = receiver {
                                    stack.push(Step::Visit(*recv));
                                }
                                for &param in params.iter() {
                                    stack.push(Step::Visit(param));
                                }
                                stack.push(Step::Visit(*ret));
                            }
                            TypeKind::Intersection(parts) => {
                                for &part in parts.iter() {
                                    stack.push(Step::Visit(part));
                                }
                            }
                            TypeKind::Flexible { lower, upper } => {
                                stack.push(Step::Visit(*lower));
                                stack.push(Step::Visit(*upper));
                            }
                            TypeKind::Alias { expansion, .. } => {
                                stack.push(Step::Visit(*expansion));
                            }
                            captured @ TypeKind::Captured { .. } => {
                                stack.extend(captured.capture_bounds().map(Step::Visit));
                            }
                            _ => {}
                        }
                    }
                }
            }
            Step::Build(cur) => {
                visiting.remove(&cur);
                if memo.contains_key(&cur) {
                    continue;
                }
                let lookup = |child: Type<'db>| memo.get(&child).copied().unwrap_or(child);
                let mut changed = false;
                let mut map_child = |child: Type<'db>| {
                    let next = lookup(child);
                    if next != child {
                        changed = true;
                    }
                    next
                };
                let rebuilt_kind = match cur.kind(db) {
                    TypeKind::Applied { base, args, outer } => {
                        let new_args: Box<[TypeArg<'db>]> = args
                            .iter()
                            .map(|a| match a {
                                TypeArg::Invariant(x) => TypeArg::Invariant(map_child(*x)),
                                TypeArg::Covariant(x) => TypeArg::Covariant(map_child(*x)),
                                TypeArg::Contravariant(x) => TypeArg::Contravariant(map_child(*x)),
                                TypeArg::Star => TypeArg::Star,
                            })
                            .collect();
                        let new_outer = outer.map(&mut map_child);
                        TypeKind::Applied {
                            base: *base,
                            args: new_args,
                            outer: new_outer,
                        }
                    }
                    TypeKind::Array(elem) => TypeKind::Array(map_child(*elem)),
                    TypeKind::Function {
                        receiver,
                        params,
                        ret,
                        suspend,
                    } => {
                        let new_recv = receiver.map(&mut map_child);
                        let new_params: Box<[Type<'db>]> =
                            params.iter().map(|p| map_child(*p)).collect();
                        let new_ret = map_child(*ret);
                        TypeKind::Function {
                            receiver: new_recv,
                            params: new_params,
                            ret: new_ret,
                            suspend: *suspend,
                        }
                    }
                    TypeKind::Intersection(parts) => {
                        TypeKind::Intersection(parts.iter().map(|p| map_child(*p)).collect())
                    }
                    TypeKind::Flexible { lower, upper } => TypeKind::Flexible {
                        lower: map_child(*lower),
                        upper: map_child(*upper),
                    },
                    TypeKind::Alias {
                        alias_id,
                        expansion,
                    } => TypeKind::Alias {
                        alias_id: *alias_id,
                        expansion: map_child(*expansion),
                    },
                    captured @ TypeKind::Captured { .. } => {
                        captured.map_capture_bounds(&mut map_child)
                    }
                    _ => {
                        memo.insert(cur, cur);
                        continue;
                    }
                };
                let rebuilt = if changed {
                    Type::new(db, rebuilt_kind, cur.nullability(db))
                } else {
                    cur
                };
                memo.insert(cur, rebuilt);
            }
        }
    }

    memo.get(&root).copied().unwrap_or(root)
}

#[cfg(test)]
mod tests;
