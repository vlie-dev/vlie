// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 captured-type approximation inside the Kotlin constraint solver.
//!
//! Mirrors K2's `AbstractTypeApproximator` and `ResultTypeResolver`:
//! approximates [`TypeKind::Captured`] values in a resolved variable's type
//! to their approximating supertype or subtype by position, keeping the
//! captured type whenever approximation would introduce a contradiction on
//! the variable's bounds, dependent constraints, or pending fork points.
//!
//! Structural traversal runs on an explicit heap-backed post-order stack
//! (`REQ-9889`) while nested capture-bound unfolding is bounded independently
//! by `MAX_APPROX_DEPTH` and an active self-placeholder guard.

mod contradiction;
mod step;
#[cfg(test)]
mod tests;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_def::{ClassViewKey, Variance};
use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::super::{InferVar, InferenceSession};
use super::kotlin_nullable;

/// Maximum nesting depth when unfolding nested captured-type bounds during
/// approximation, matching K2's `AbstractTypeApproximator` depth limit so
/// deeply nested captures terminate without exponential growth (`REQ-9889`).
const MAX_APPROX_DEPTH: usize = 4;

/// Direction in which captured types are approximated relative to the original
/// type.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
enum ApproxDirection {
    /// Produce a supertype `T_sup` such that `T <: T_sup`.
    ToSupertype,
    /// Produce a subtype `T_sub` such that `T_sub <: T`.
    ToSubtype,
}

impl ApproxDirection {
    fn flip(self) -> Self {
        match self {
            Self::ToSupertype => Self::ToSubtype,
            Self::ToSubtype => Self::ToSupertype,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum ApproximationTargets {
    Captures,
    Declaration,
}

/// Approximate anonymous classes that cannot be exposed in a non-local
/// declaration's inferred type, using the same variance-aware walk as
/// captured types.
pub(super) fn approximate_declaration<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    if crate::kotlin_view::type_graph_all(db, ty, |part, _| {
        !matches!(part.kind(db), TypeKind::Applied { base, .. }
            if matches!(base.origin_ref(db), vlie_salsa::DeclOrigin::Anonymous { .. }))
    }) {
        return ty;
    }
    approximate_type_with_targets(
        db,
        view,
        ty,
        ApproxDirection::ToSupertype,
        ApproximationTargets::Declaration,
    )
}

/// Approximates any [`TypeKind::Captured`] occurrences in `t` for `var` in
/// `sess`, following K2's position-sensitive approximation rules, and keeps
/// `t` unchanged if the approximation would introduce a contradiction against
/// `var`'s bounds, dependent constraints, or pending fork points.
pub(super) fn approximate_captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    t: Type<'db>,
) -> Type<'db> {
    if !contains_captured(db, t) {
        return t;
    }
    let dir = approximation_direction(db, sess, var);
    let candidate = approximate_type(db, sess.view, t, dir);
    if candidate == t {
        return t;
    }
    if contradiction::approximation_introduces_contradiction(db, sess, var, t, candidate) {
        return t;
    }
    candidate
}

/// Approximates any [`TypeKind::Captured`] occurrences in `ty` unconditionally
/// toward its supertype (`approx_to_super == true`) or subtype (`false`), used
/// at call exit and when inspecting `@OnlyInputTypes` bounds.
pub(super) fn approximate_captures<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    ty: Type<'db>,
    approx_to_super: bool,
) -> Type<'db> {
    if !contains_captured(db, ty) {
        return ty;
    }
    let dir = if approx_to_super {
        ApproxDirection::ToSupertype
    } else {
        ApproxDirection::ToSubtype
    };
    approximate_type(db, view, ty, dir)
}

/// Chooses whether `var`'s resolved type should approximate toward its
/// supertype (lower-bound / covariant resolution) or its subtype
/// (upper-bound / contravariant resolution).
fn approximation_direction<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> ApproxDirection {
    let has_proper_eq = var.bounds.equal.iter().any(|b| sess.is_ground(db, b.ty));
    if has_proper_eq {
        return ApproxDirection::ToSupertype;
    }
    if super::resolved_from_upper_bounds(db, sess, var) {
        // A proper upper type inherited through another variable's declared
        // bound is also a result witness. When the result is not solely
        // contravariant, preserve that bound through the usual contradiction
        // check instead of discarding its captured shape into Nothing.
        let dependent_upper = var.bounds.upper.iter().any(|bound| {
            bound.source.is_from_declared_bound()
                && matches!(bound.ty.kind(db), TypeKind::Captured { .. })
        });
        let contravariant = super::direction::resolve_direction(db, sess, var.id)
            == super::direction::ResolveDirection::ToSupertype;
        if contravariant || !dependent_upper {
            return ApproxDirection::ToSubtype;
        }
    }
    ApproxDirection::ToSupertype
}

/// Whether `ty` is or contains a [`TypeKind::Captured`] at any depth, checked
/// iteratively for stack safety (`REQ-9889`).
pub(super) fn contains_captured<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let mut visited = FxHashSet::default();
    let mut work = vec![ty];
    while let Some(current) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !visited.insert(current) {
            continue;
        }
        match current.kind(db) {
            TypeKind::Captured { .. } => return true,
            TypeKind::Applied { args, outer, .. } => {
                for arg in args.iter() {
                    if let Some(inner) = arg.inner() {
                        work.push(inner);
                    }
                }
                if let Some(outer) = outer {
                    work.push(*outer);
                }
            }
            TypeKind::Array(elem) => work.push(*elem),
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                if let Some(receiver) = receiver {
                    work.push(*receiver);
                }
                work.extend(params.iter().copied());
                work.push(*ret);
            }
            TypeKind::Intersection(parts) => work.extend(parts.iter().copied()),
            TypeKind::Flexible { lower, upper } => {
                work.push(*lower);
                work.push(*upper);
            }
            TypeKind::Alias { expansion, .. } => work.push(*expansion),
            _ => {}
        }
    }
    false
}

fn is_active_placeholder<'db>(
    db: &'db dyn Db,
    ty: Type<'db>,
    active_self: &[(TypeId<'db>, u16)],
) -> bool {
    matches!(
        ty.kind(db),
        TypeKind::TypeParam { owner, index }
            if Type::decode_capture_placeholder(*index)
                .is_some_and(|param| active_self.contains(&(*owner, param)))
    )
}

fn kotlin_any_nullable<'db>(db: &'db dyn Db, view: ClassViewKey<'db>) -> Type<'db> {
    let any = crate::kotlin_view::builtin(db, view, "Any");
    Type::new(db, any.kind(db).clone(), Nullability::Nullable)
}

fn nothing_with_nullability<'db>(db: &'db dyn Db, nullability: Nullability) -> Type<'db> {
    let null = if nullability == Nullability::Nullable {
        Nullability::Nullable
    } else {
        Nullability::NotNull
    };
    Type::new_never(db, null)
}

fn is_unbounded_top<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    ty.is_bare(db, WellKnownType::JavaLangObject)
        || (ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) == Nullability::Nullable)
}

fn combine_nullability<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    cap_null: Nullability,
    target: Type<'db>,
    dir: ApproxDirection,
) -> Type<'db> {
    match cap_null {
        Nullability::Nullable => kotlin_nullable(db, view, target),
        Nullability::Unknown
            if dir == ApproxDirection::ToSupertype
                && target.nullability(db) == Nullability::NotNull =>
        {
            target.with_top_nullability(db, Nullability::Unknown)
        }
        _ => target,
    }
}

/// One heap-allocated frame of the iterative post-order structural
/// approximator.
enum Step<'db> {
    Eval {
        ty: Type<'db>,
        dir: ApproxDirection,
        capture_depth: usize,
    },
    StoreMemo {
        key: (Type<'db>, ApproxDirection, usize),
    },
    FinishAnonymous {
        nullability: Nullability,
        dir: ApproxDirection,
    },
    FinishCaptured {
        cap_null: Nullability,
        dir: ApproxDirection,
    },
    EvalArg {
        arg: TypeArg<'db>,
        declared: Variance,
        dir: ApproxDirection,
        capture_depth: usize,
    },
    FinishArgCovariant,
    FinishArgContravariant {
        dir: ApproxDirection,
    },
    FinishArgInvariantDirect,
    FinishArgInvariantSubtype {
        orig: Type<'db>,
    },
    FinishArgInvariantCapturedLower {
        inner: Type<'db>,
        capture_depth: usize,
    },
    FinishArgInvariantSupertype {
        orig: Type<'db>,
    },
    FinishApplied {
        orig: Type<'db>,
        base: TypeId<'db>,
        arg_count: usize,
        has_outer: bool,
        nullability: Nullability,
    },
    FinishArray {
        orig: Type<'db>,
        nullability: Nullability,
    },
    FinishFunction {
        orig: Type<'db>,
        has_receiver: bool,
        param_count: usize,
        suspend: bool,
        nullability: Nullability,
    },
    FinishIntersection {
        orig: Type<'db>,
        count: usize,
        nullability: Nullability,
    },
    FinishFlexible {
        orig: Type<'db>,
        nullability: Nullability,
    },
    FinishAlias {
        orig: Type<'db>,
        expansion: Type<'db>,
        dir: ApproxDirection,
    },
}

/// Approximates `root` to a supertype or subtype without captured types in
/// accordance with K2's `AbstractTypeApproximator`.
///
/// Uses an explicit heap-allocated post-order stack so deeply nested compound
/// types consume constant Rust stack space (`REQ-9889`) and each structural
/// node is visited once without repeated descendant scans. `capture_depth`
/// tracks only nested `TypeKind::Captured` unfoldings up to `MAX_APPROX_DEPTH`.
fn approximate_type<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    root: Type<'db>,
    dir: ApproxDirection,
) -> Type<'db> {
    approximate_type_with_targets(db, view, root, dir, ApproximationTargets::Captures)
}

fn approximate_type_with_targets<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    root: Type<'db>,
    dir: ApproxDirection,
    targets: ApproximationTargets,
) -> Type<'db> {
    let mut active_self: Vec<(TypeId<'db>, u16)> = Vec::new();
    let mut active_anon: Vec<TypeId<'db>> = Vec::new();
    let mut memo: FxHashMap<(Type<'db>, ApproxDirection, usize), (Type<'db>, bool)> =
        FxHashMap::default();
    let mut values: Vec<(Type<'db>, bool)> = Vec::new();
    let mut arg_values: Vec<(Option<TypeArg<'db>>, bool)> = Vec::new();
    let mut stack: Vec<Step<'db>> = vec![Step::Eval {
        ty: root,
        dir,
        capture_depth: 0,
    }];

    while let Some(step) = stack.pop() {
        db.unwind_if_revision_cancelled();
        match step {
            Step::Eval {
                ty,
                dir,
                capture_depth,
            } => {
                let key = (ty, dir, capture_depth);
                if active_self.is_empty() && active_anon.is_empty() {
                    if let Some(&cached) = memo.get(&key) {
                        values.push(cached);
                        continue;
                    }
                    stack.push(Step::StoreMemo { key });
                }
                step::eval_type(
                    db,
                    view,
                    ty,
                    dir,
                    capture_depth,
                    targets,
                    &mut active_self,
                    &mut active_anon,
                    &mut values,
                    &mut stack,
                );
            }
            Step::StoreMemo { key } => {
                if active_self.is_empty()
                    && active_anon.is_empty()
                    && let Some(&result) = values.last()
                {
                    memo.insert(key, result);
                }
            }
            Step::FinishAnonymous { nullability, dir } => {
                active_anon.pop();
                if let Some((bound, _)) = values.pop() {
                    values.push((combine_nullability(db, view, nullability, bound, dir), true));
                }
            }
            Step::FinishCaptured { cap_null, dir } => {
                active_self.pop();
                if let Some((bound, _)) = values.pop() {
                    let approx = combine_nullability(db, view, cap_null, bound, dir);
                    values.push((approx, true));
                }
            }
            Step::EvalArg {
                arg,
                declared,
                dir,
                capture_depth,
            } => step::eval_type_arg(
                db,
                view,
                &arg,
                declared,
                dir,
                capture_depth,
                &active_self,
                &mut arg_values,
                &mut stack,
            ),
            Step::FinishArgCovariant => {
                if let Some((next, touched)) = values.pop() {
                    arg_values.push((Some(TypeArg::Covariant(next)), touched));
                }
            }
            Step::FinishArgContravariant { dir } => {
                if let Some((next, touched)) = values.pop() {
                    let arg =
                        if touched && dir == ApproxDirection::ToSupertype && next.is_nothing(db) {
                            TypeArg::Star
                        } else {
                            TypeArg::Contravariant(next)
                        };
                    arg_values.push((Some(arg), touched));
                }
            }
            Step::FinishArgInvariantDirect => {
                if let Some((next, touched)) = values.pop() {
                    arg_values.push((Some(TypeArg::Invariant(next)), touched));
                }
            }
            Step::FinishArgInvariantSubtype { orig } => {
                if let Some((_, touched)) = values.pop() {
                    if touched {
                        arg_values.push((None, true));
                    } else {
                        arg_values.push((Some(TypeArg::Invariant(orig)), false));
                    }
                }
            }
            Step::FinishArgInvariantCapturedLower {
                inner,
                capture_depth,
            } => {
                if let Some((lo, _)) = values.pop() {
                    if !lo.is_nothing(db) {
                        arg_values.push((Some(TypeArg::Contravariant(lo)), true));
                    } else {
                        stack.push(Step::FinishArgInvariantSupertype { orig: inner });
                        stack.push(Step::Eval {
                            ty: inner,
                            dir: ApproxDirection::ToSupertype,
                            capture_depth,
                        });
                    }
                }
            }
            Step::FinishArgInvariantSupertype { orig } => {
                if let Some((hi, touched)) = values.pop() {
                    let arg = if !touched || hi == orig {
                        TypeArg::Invariant(orig)
                    } else if matches!(orig.kind(db), TypeKind::Captured { .. })
                        && is_unbounded_top(db, hi)
                    {
                        TypeArg::Star
                    } else {
                        TypeArg::Covariant(hi)
                    };
                    arg_values.push((Some(arg), touched));
                }
            }
            Step::FinishApplied {
                orig,
                base,
                arg_count,
                has_outer,
                nullability,
            } => {
                let outer = if has_outer { values.pop() } else { None };
                let start = arg_values.len().saturating_sub(arg_count);
                let mut any_touched = outer.is_some_and(|(_, touched)| touched);
                let mut collapse = false;
                let mut rebuilt = Vec::with_capacity(arg_count);
                for (arg_opt, touched) in arg_values.drain(start..) {
                    any_touched |= touched;
                    match arg_opt {
                        Some(arg) => rebuilt.push(arg),
                        None => collapse = true,
                    }
                }
                if collapse {
                    values.push((nothing_with_nullability(db, nullability), true));
                } else if !any_touched {
                    values.push((orig, false));
                } else {
                    let built = Type::new(
                        db,
                        TypeKind::Applied {
                            base,
                            args: rebuilt.into_boxed_slice(),
                            outer: outer.map(|(ty, _)| ty),
                        },
                        nullability,
                    );
                    values.push((built, true));
                }
            }
            Step::FinishArray { orig, nullability } => {
                if let Some((elem, touched)) = values.pop() {
                    if !touched {
                        values.push((orig, false));
                    } else {
                        values.push((Type::new(db, TypeKind::Array(elem), nullability), true));
                    }
                }
            }
            Step::FinishFunction {
                orig,
                has_receiver,
                param_count,
                suspend,
                nullability,
            } => {
                let Some((ret, ret_touched)) = values.pop() else {
                    continue;
                };
                let start = values.len().saturating_sub(param_count);
                let mut any_touched = ret_touched;
                let mut params = Vec::with_capacity(param_count);
                for (param, touched) in values.drain(start..) {
                    any_touched |= touched;
                    params.push(param);
                }
                let receiver = if has_receiver { values.pop() } else { None };
                any_touched |= receiver.is_some_and(|(_, touched)| touched);
                if !any_touched {
                    values.push((orig, false));
                } else {
                    let built = Type::new(
                        db,
                        TypeKind::Function {
                            receiver: receiver.map(|(ty, _)| ty),
                            params: params.into_boxed_slice(),
                            ret,
                            suspend,
                        },
                        nullability,
                    );
                    values.push((built, true));
                }
            }
            Step::FinishIntersection {
                orig,
                count,
                nullability,
            } => {
                let start = values.len().saturating_sub(count);
                let mut any_touched = false;
                let mut parts = Vec::with_capacity(count);
                for (part, touched) in values.drain(start..) {
                    any_touched |= touched;
                    parts.push(part);
                }
                if !any_touched {
                    values.push((orig, false));
                } else if parts.iter().any(|part| part.is_nothing(db)) {
                    // Intersecting with bottom is bottom, even if several
                    // independently approximated components collapse to it.
                    values.push((nothing_with_nullability(db, nullability), true));
                } else if nullability == Nullability::NotNull
                    && let [first, second] = parts.as_slice()
                    && second.is_bare(db, WellKnownType::KotlinAny)
                    && second.nullability(db) == Nullability::NotNull
                {
                    values.push((crate::kotlin_view::non_null(db, view, *first), true));
                } else if nullability == Nullability::NotNull
                    && let [first, second] = parts.as_slice()
                    && first.is_bare(db, WellKnownType::KotlinAny)
                    && first.nullability(db) == Nullability::NotNull
                {
                    values.push((crate::kotlin_view::non_null(db, view, *second), true));
                } else {
                    let built = Type::new(
                        db,
                        TypeKind::Intersection(parts.into_boxed_slice()),
                        nullability,
                    );
                    values.push((built, true));
                }
            }
            Step::FinishFlexible { orig, nullability } => {
                let (Some((upper, u_touched)), Some((lower, l_touched))) =
                    (values.pop(), values.pop())
                else {
                    continue;
                };
                if !l_touched && !u_touched {
                    values.push((orig, false));
                } else {
                    let built = Type::new(db, TypeKind::Flexible { lower, upper }, nullability);
                    values.push((built, true));
                }
            }
            Step::FinishAlias {
                orig,
                expansion,
                dir,
            } => {
                if let Some((approx, touched)) = values.pop() {
                    if !touched || approx == expansion {
                        values.push((orig, false));
                    } else {
                        let approx =
                            combine_nullability(db, view, orig.nullability(db), approx, dir);
                        values.push((approx, true));
                    }
                }
            }
        }
    }

    values.pop().map_or(root, |(ty, _)| ty)
}
