// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's inference policy, after K2's `resolution.common` constraint system.
//!
//! The engine (`infer/mod.rs`), bound representation (`infer/bounds.rs`), and
//! neutral structural reduction/resolution helpers (`infer/constraints/mod.rs`)
//! are shared with Java; Kotlin's own rules live here:
//!
//! - **Nullability is significant.** K2's `ConstraintInjector` keeps `String`
//!   and `String?` apart, so ground checks compare types as-is, nullable
//!   inference variables (`α?`) reduce directly, and a `Nothing?` lower bound
//!   makes the resolved type nullable.
//! - **No boxing.** Kotlin has no primitive/boxed split at the type level, so
//!   compatibility (`S → T`) is plain subtyping.
//! - **Declaration-site variance.** Bare arguments at `out`/`in` parameters
//!   relax under subtyping via `ReductionOptions::declaration_site_variance`.
//!
//! - **Default upper bound.** `kotlin.Any?` (and unannotated Java `Object` /
//!   platform `kotlin.Any!`) is filtered from declared upper bounds in
//!   `initial_bounds`, while explicit non-null `kotlin.Any` is kept.
//! - **Complete incorporation.** `InferenceSession::incorporate` propagates
//!   inter-variable bounds on both sides and substitutes proper equalities
//!   into all bounds mentioning them.
//!
//! - **Fork-point resolution.** When a Kotlin constraint can hold in more than
//!   one way (such as an intersection type `A<T> & B <: A<F>` or a
//!   multi-bounded declared type parameter), reduction records a
//!   [`super::ForkPoint`] and the solver commits the first consistent branch
//!   by bounded backtracking after incorporating non-fork constraints.
//! - **K2 completion modes.** Supports K2's `Full`, `Partial`,
//!   `UntilFirstLambda`, and `PclaPostponedCall` completion modes, with
//!   `completion::compute_completion_mode` deciding `Full` vs `Partial` for
//!   nested argument calls.
//!
//! Scheduling follows K2's `VariableReadinessCalculator` lexicographic
//! readiness qualities (`FixationReadiness`), breaking ties by declaration
//! order. Resolution follows K2's `TypeVariableDirectionCalculator`
//! (`direction::resolve_direction`): equality first, then upper bounds
//! (`resolve_upper_glb`) before lower bounds for variables occurring only
//! contravariantly in the call's return type (when at least one non-declared
//! proper upper bound exists), and lower-bound `lub` before upper bounds
//! otherwise. Integer literal types are approximated inside the solver through
//! `KotlinPolicy::approximate`. Captured types are approximated there too
//! (keeping a captured type when approximation would contradict a bound), and
//! solved instantiations are verified against their concrete resolved declared
//! bounds (`REQ-6055`).

use std::cmp::Reverse;

use vlie_salsa::{Db, TypeId, WellKnownType};
use vlie_types::{CaptureBounds, CaptureSite, InferVarId, Nullability, Type, TypeArg, TypeKind};

use crate::kotlin_view;
use crate::subtype_checker::SubtypeChecker;

use super::bounds::{Bound, BoundSource};
use super::constraints::{
    ReductionOptions, captured_type, collect_type_variable_owners, has_unreadable_bounds,
    preferring_proper, raw, reduce_structural, reduce_var_bound, resolve_lower_lub,
};
use super::{
    Constraint, ForkPoint, InferVar, InferencePolicy, InferenceSession, Reduced, Rel, Resolution,
    StepSet,
};

pub(crate) mod bounds_check;
mod capture;
pub(crate) mod completion;
mod direction;
mod glb;
mod literal;
mod readiness;

pub(crate) use glb::resolve_upper_glb;

const KOTLIN_REDUCTION: ReductionOptions = ReductionOptions {
    declaration_site_variance: true,
    strict_wildcard_containment: false,
    skip_nested_functional_return: false,
};

/// K2 inference policy.
pub(crate) struct KotlinPolicy;

/// A projected receiver argument with a recursively captured self bound.
/// Its nominal upper approximation loses the capture's identity.
pub(crate) fn recursive_receiver_capture<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    let TypeKind::Captured {
        owner,
        index,
        upper,
        ..
    } = ty.kind(db)
    else {
        return false;
    };
    upper.mentions_type_param_where(db, &|other_owner, other_index| {
        other_owner == *owner && Type::decode_capture_placeholder(other_index) == Some(*index)
    })
}

impl KotlinPolicy {
    /// Reduction after Kotlin's pre-rewrite arms (`TypeParam <: α?`, `T & Any`).
    fn reduce_core<'db>(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        let c = if matches!(c.lhs.kind(db), TypeKind::Alias { .. })
            || matches!(c.rhs.kind(db), TypeKind::Alias { .. })
        {
            Constraint {
                lhs: unwrap_top_alias(db, c.lhs),
                rhs: unwrap_top_alias(db, c.rhs),
                ..c
            }
        } else {
            c
        };

        // `Error` carries no information; constraining on it would let a
        // missing fact masquerade as a bound.
        if matches!(c.lhs.kind(db), TypeKind::Error) || matches!(c.rhs.kind(db), TypeKind::Error) {
            return true;
        }
        if c.lhs == c.rhs {
            return true;
        }

        let is_ground = sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);

        // Kotlin has no primitive/boxed split or raw types at the type level,
        // so compatibility and incorporation subtyping are plain subtyping for
        // non-ground constraints.
        let c = if matches!(c.rel, Rel::Compatible | Rel::SubtypeUnchecked) && !is_ground {
            Constraint {
                rel: Rel::Subtype,
                ..c
            }
        } else {
            c
        };

        if let Some(holds) = reduce_nullable_variable(db, sess, c, out) {
            return holds;
        }

        // A platform occurrence `α!` admits `S?` through its nullable
        // upper end. K2 describes the precise lower constraint as
        // `(S & Any .. S?) <: α`. Keep both ends: an invariant argument
        // can fix `α` to a non-null `S`, but this argument on its own
        // still informs inference with the actual nullable type.
        let platform_var = |ty: Type<'db>| {
            ty.nullability(db) == Nullability::Unknown && sess.var_of(db, ty).is_some()
        };
        let flexible = |ty: Type<'db>| {
            if kotlin_view::holds_null(db, sess.view, ty) {
                Type::new(
                    db,
                    TypeKind::Flexible {
                        lower: kotlin_view::non_null(db, sess.view, ty),
                        upper: ty,
                    },
                    Nullability::Unknown,
                )
            } else {
                ty
            }
        };
        let c = Constraint {
            lhs: if platform_var(c.rhs) {
                flexible(c.lhs)
            } else {
                c.lhs
            },
            rhs: if c.rel == Rel::Equal && platform_var(c.lhs) {
                flexible(c.rhs)
            } else {
                c.rhs
            },
            ..c
        };
        if reduce_var_bound(db, sess, c, out) {
            return true;
        }

        if let Some(holds) = literal::reduce_integer_literal(self, db, sess, c, is_ground, out) {
            return holds;
        }

        // The lower end of a flexible type suffices for subtyping, even
        // when a derived constraint still contains open variables.
        if c.rel == Rel::Subtype
            && let TypeKind::Flexible { lower, .. } = c.lhs.kind(db)
        {
            return self.reduce(db, sess, Constraint { lhs: *lower, ..c }, out);
        }
        if c.rel == Rel::Subtype
            && let TypeKind::Flexible { upper, .. } = c.rhs.kind(db)
        {
            return self.reduce(db, sess, Constraint { rhs: *upper, ..c }, out);
        }

        // In Kotlin, a nullable type (`Nothing?`, `String?`, `List<Int>?`) is
        // never a subtype of a concrete non-null type (`Iterable<α>`, `Box<α>`),
        // and concrete types of opposite nullability are never equal.
        let is_concrete_kind = |ty: Type<'db>| {
            !matches!(
                ty.kind(db),
                TypeKind::InferVar { .. }
                    | TypeKind::TypeParam { .. }
                    | TypeKind::Flexible { .. }
                    | TypeKind::Captured { .. }
                    | TypeKind::Intersection(_)
                    | TypeKind::Error
            )
        };
        if c.rel == Rel::Subtype
            && c.lhs.nullability(db) == Nullability::Nullable
            && c.rhs.nullability(db) == Nullability::NotNull
            && is_concrete_kind(c.rhs)
        {
            return false;
        }
        if c.rel == Rel::Equal
            && is_concrete_kind(c.lhs)
            && is_concrete_kind(c.rhs)
            && matches!(
                (c.lhs.nullability(db), c.rhs.nullability(db)),
                (Nullability::Nullable, Nullability::NotNull)
                    | (Nullability::NotNull, Nullability::Nullable)
            )
        {
            return false;
        }

        if is_ground {
            return reduce_ground_kotlin(db, sess.view, c);
        }

        // Decompose a right-hand intersection first (conjunction: `lhs <: Ri`
        // for every component `Ri`) before forking on a left-hand intersection
        // or multi-bounded type parameter.
        if c.rel == Rel::Subtype
            && let TypeKind::Intersection(parts) = c.rhs.kind(db)
        {
            return parts
                .iter()
                .all(|part| self.reduce(db, sess, Constraint { rhs: *part, ..c }, out));
        }

        // K2 fork point on an intersection LHS (`I1 & ... & In <: rhs`):
        // definitely non-null `T & Any` reduces directly through `T <: rhs?`,
        // while general intersections flatten nested intersections and order
        // right-to-left so smart-cast components added after the declared type
        // (`[declared, narrowed]`) are tried first, matching K2.
        if c.rel == Rel::Subtype
            && let TypeKind::Intersection(parts) = c.lhs.kind(db)
        {
            if glb::is_definitely_non_null(db, c.lhs)
                && let [inner, _] = &**parts
            {
                let rhs = crate::context::nullable_type(db, c.rhs);
                return self.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs: *inner,
                        rhs,
                        ..c
                    },
                    out,
                );
            }
            let mut parts = flatten_intersection(db, c.lhs);
            parts.reverse();
            return reduce_fork_candidates(self, db, sess, c, parts, out);
        }

        // A Kotlin function type is the nominal class `kotlin.FunctionN` (or
        // `kotlin.coroutines.SuspendFunctionN`), so relating a function type
        // against a nominal class, interface, or declared type parameter lowers
        // the function side to its function class before bound reduction or
        // nominal structural reduction (`SPC-0510`, `SPC-0570`).
        match (c.lhs.kind(db), c.rhs.kind(db)) {
            (TypeKind::Applied { .. } | TypeKind::TypeParam { .. }, TypeKind::Function { .. }) => {
                return match crate::subtype_checker::function_class(db, sess.view, c.rhs) {
                    Some(rhs) => self.reduce_core(db, sess, Constraint { rhs, ..c }, out),
                    None => false,
                };
            }
            (TypeKind::Function { .. }, TypeKind::Applied { .. }) => {
                return match crate::subtype_checker::function_class(db, sess.view, c.lhs) {
                    Some(lhs) => self.reduce_core(db, sess, Constraint { lhs, ..c }, out),
                    None => false,
                };
            }
            _ => {}
        }

        // K2 fork point on a declared type parameter LHS with sibling or
        // multiple upper bounds (`S <: rhs`): collect transitive class bounds
        // iteratively with a cycle guard and fork when two or more satisfy
        // `rhs`.
        if c.rel == Rel::Subtype
            && let TypeKind::TypeParam { owner, index } = c.lhs.kind(db)
            && matches!(
                c.rhs.kind(db),
                TypeKind::Applied { .. } | TypeKind::Array(_) | TypeKind::Function { .. }
            )
            && let Some(holds) =
                reduce_multi_bound_type_param(self, db, sess, *owner, *index, c, out)
        {
            return holds;
        }

        // In Kotlin, non-null `Array<T>` is a subtype of `kotlin.Any`, and
        // nullable `Array<T>?` is a subtype only of `kotlin.Any?` / `Any!`.
        if c.rel == Rel::Subtype
            && matches!(c.lhs.kind(db), TypeKind::Array(_))
            && let TypeKind::Applied { base, .. } = c.rhs.kind(db)
            && is_kotlin_any(db, *base)
            && (c.lhs.nullability(db) != Nullability::Nullable
                || c.rhs.nullability(db) != Nullability::NotNull)
        {
            return true;
        }

        let mut unchecked = false;
        reduce_structural(self, db, sess, c, KOTLIN_REDUCTION, out, &mut unchecked)
    }
}

impl<'db> InferencePolicy<'db> for KotlinPolicy {
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        _var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        declared
            .iter()
            .filter(|b| !is_default_upper_bound(db, **b))
            .map(|b| Bound::upper(*b, BoundSource::DeclaredBound))
            .collect()
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        // Two types are equal when each is a subtype of the other, which says
        // of `T` in `T & Any` what it is and that it can hold null.
        if c.rel == Rel::Equal
            && (non_null_variable(db, c.lhs).is_some() || non_null_variable(db, c.rhs).is_some())
        {
            return [(c.lhs, c.rhs), (c.rhs, c.lhs)]
                .into_iter()
                .all(|(lhs, rhs)| {
                    let rel = Rel::Subtype;
                    self.reduce(db, sess, Constraint { lhs, rhs, rel, ..c }, out)
                });
        }
        // `T & Any` is below a type exactly where `T` is below that type made
        // nullable, and the variable of another `U & Any` is that type's.
        if let Some(lhs) = non_null_variable(db, c.lhs) {
            let rhs = non_null_variable(db, c.rhs).unwrap_or(c.rhs);
            let rhs = crate::context::nullable_type(db, rhs);
            return self.reduce(db, sess, Constraint { lhs, rhs, ..c }, out);
        }
        self.reduce_core(db, sess, c, out)
    }

    /// K2's `VariableFixationFinder`: fix the variable of greatest
    /// [`readiness::FixationReadiness`], computed lexicographically across K2's
    /// readiness qualities. Ties go to declaration order, as K2's `maxByOrNull`
    /// chooses the earliest candidate. Only when no open variable has any
    /// proper non-declared constraint does a proper declared upper bound break
    /// ties ahead of wholly unbounded variables.
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        let scored: Vec<(usize, &InferVar<'db>, readiness::FixationReadiness)> = sess
            .open_vars()
            .enumerate()
            .map(|(i, v)| (i, v, readiness::fixation_readiness(db, sess, v)))
            .collect();
        let any_proper = scored.iter().any(|(_, _, r)| r.has_proper_constraints);
        scored
            .into_iter()
            .max_by_key(|(i, v, r)| {
                let declared_fallback =
                    !any_proper && readiness::has_proper_declared_upper_bound(db, sess, v);
                (*r, declared_fallback, Reverse(*i))
            })
            .map(|(_, v, _)| (v.id, StepSet::Eq))
    }

    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        resolve_kotlin(db, sess, var, steps)
    }

    /// K2 type approximation inside the solver. Integer literal types settle
    /// first: a top-level [`TypeKind::IntegerLiteral`] to a fitting proper
    /// upper bound (such as `Long` for `val x: Long = id(1)`) or its default
    /// (`Int` / `UInt`), preserving `Nothing?` nullability from lower bounds,
    /// and nested ones recursively. Captured types are then approximated to
    /// their supertype or subtype by position when resolved from lower or
    /// upper bounds, keeping equality solutions captured inside the constraint
    /// system and keeping the captured type when approximation would
    /// contradict a bound.
    fn approximate(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        let t = literal::approximate_integer_literal(db, sess, var, t);
        if var.capture.is_some()
            || !preferring_proper(db, sess, &var.bounds.equal).is_empty()
            || recursive_receiver_capture(db, t)
                && recursive_declared_capture(db, sess, var) == Some(t)
        {
            return t;
        }
        capture::approximate_captured_type(db, sess, var, t)
    }

    fn check_solved_bounds(&self, db: &'db dyn Db, sess: &mut InferenceSession<'db>) {
        bounds_check::check_solved_bounds(db, sess);
    }

    fn incorporate_fixation(
        &self,
        db: &'db dyn Db,
        sess: &mut InferenceSession<'db>,
        id: InferVarId,
        bound: Bound<'db>,
    ) {
        // K2's NewConstraintSystemImpl.fixVariable incorporates an initial
        // equality before substituting the fixed type. In particular,
        // fixing T to Box<String> must reduce an existing Box<U> <: T.
        // Ground bounds already participate in choosing the instantiation;
        // retain the equality here when it can inform another open variable.
        if !sess.inconsistent
            && !bounds_check::contains_unresolved_type(db, bound.ty)
            && sess.is_ground(db, bound.ty)
            && sess.var(id).is_some_and(|var| {
                var.capture.is_none()
                    && var.bounds.all().any(|b| {
                        sess.vars_in(db, b.ty).into_iter().any(|other| {
                            other != id
                                && sess.var(other).is_some_and(|v| v.instantiation.is_none())
                        })
                    })
            })
        {
            sess.push_bound(id, bound);
            sess.incorporate(db, self);
        }
    }
}

/// Approximate any [`TypeKind::Captured`] types before a completed Kotlin
/// call's return type escapes into outer expressions.
pub(crate) fn approximate_exit_captures<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    capture::approximate_captures(db, view, ty, true)
}

/// Approximate anonymous object types in an externally visible inferred
/// declaration type.
pub(crate) fn approximate_declaration_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    capture::approximate_declaration(db, view, ty)
}

/// Whether `resolve_kotlin` settled `var` from upper bounds rather than lower
/// bounds (used to pick contravariant subtype approximation for captures).
fn resolved_from_upper_bounds<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> bool {
    let lowers = preferring_proper(db, sess, &var.bounds.lower);
    let dir = direction::resolve_direction(db, sess, var.id);
    if dir == direction::ResolveDirection::ToSupertype {
        let has_call_upper = var
            .bounds
            .upper
            .iter()
            .any(|b| b.source != BoundSource::DeclaredBound && sess.is_ground(db, b.ty));
        if has_call_upper && !preferring_proper(db, sess, &var.bounds.upper).is_empty() {
            return true;
        }
    }
    lowers.is_empty()
}

/// Kotlin resolution steps: capture, equality (preferring non-ILT equalities),
/// then direction-guided lower/upper resolution — upper bounds (`resolve_upper_glb`)
/// before lower bounds when `var` occurs only contravariantly in the call's
/// return type and carries at least one non-declared proper upper bound, and
/// lower-bound `lub` (preserving `Nothing?` nullability) before upper bounds
/// otherwise.
fn resolve_kotlin<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    if let Some(capture) = &var.capture {
        if steps < StepSet::All {
            return Resolution::NoBound;
        }
        return Resolution::Solved(captured_type(db, sess, var.id, capture));
    }
    let equalities = preferring_proper(db, sess, &var.bounds.equal);
    if let Some(&eq) = equalities
        .iter()
        .find(|t| {
            !matches!(
                t.kind(db),
                TypeKind::IntegerLiteral(_) | TypeKind::Flexible { .. }
            )
        })
        .or_else(|| {
            equalities
                .iter()
                .find(|t| !matches!(t.kind(db), TypeKind::Flexible { .. }))
        })
        .or_else(|| equalities.first())
    {
        let resolved = match eq.kind(db) {
            TypeKind::Flexible { upper, .. } => *upper,
            _ => eq,
        };
        if matches!(resolved.kind(db), TypeKind::Error) {
            return Resolution::Failed;
        }
        return Resolution::Solved(resolved);
    }

    if steps < StepSet::EqLower {
        return Resolution::NoBound;
    }

    let lowers = preferring_proper(db, sess, &var.bounds.lower);
    let dir = direction::resolve_direction(db, sess, var.id);

    if dir == direction::ResolveDirection::ToSupertype {
        if steps >= StepSet::EqLower {
            let has_call_upper = var
                .bounds
                .upper
                .iter()
                .any(|b| b.source != BoundSource::DeclaredBound && sess.is_ground(db, b.ty));
            if has_call_upper {
                let uppers = preferring_proper(db, sess, &var.bounds.upper);
                if !uppers.is_empty() {
                    return resolve_from_uppers(db, sess, var, &uppers);
                }
            }
            if !lowers.is_empty() {
                return resolve_from_lowers(db, sess, var, &lowers);
            }
        }
        if steps >= StepSet::All {
            let uppers = preferring_proper(db, sess, &var.bounds.upper);
            if !uppers.is_empty() {
                return resolve_from_uppers(db, sess, var, &uppers);
            }
        }
        return Resolution::NoBound;
    }

    if steps >= StepSet::EqLower && !lowers.is_empty() {
        return resolve_from_lowers(db, sess, var, &lowers);
    }
    if steps >= StepSet::All {
        if let Some(capture) = recursive_declared_capture(db, sess, var) {
            return Resolution::Solved(capture);
        }
        let uppers = preferring_proper(db, sess, &var.bounds.upper);
        if !uppers.is_empty() {
            return resolve_from_uppers(db, sess, var, &uppers);
        }
    }
    Resolution::NoBound
}

/// A genuinely self-typed class can supply a captured argument to an
/// otherwise uninformed variable. For `class C<T : C<T>>`, the recursive
/// declared bound alone gives `C()` an existential argument `CAP : C<CAP>`.
/// Ordinary F-bounds on non-recursive class parameters (e.g. Comparable)
/// still need actual call-site information. Preserve the capture's recursive
/// identity instead of fixing the variable to a type containing itself.
fn recursive_declared_capture<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Type<'db>> {
    if !var.bounds.lower.is_empty()
        || !var.bounds.equal.is_empty()
        || var
            .bounds
            .upper
            .iter()
            .any(|b| b.source != BoundSource::DeclaredBound)
    {
        return None;
    }
    for bound in &var.bounds.upper {
        let upper = sess.substitute(db, bound.ty);
        let TypeKind::Applied { base, args, .. } = upper.kind(db) else {
            continue;
        };
        if upper.nullability(db) == Nullability::Nullable
            || sess.vars_in(db, upper).iter().any(|&id| id != var.id)
        {
            continue;
        }
        let Some(index) = args
            .iter()
            .position(
                |arg| matches!(arg, TypeArg::Invariant(ty) if sess.var_of(db, *ty) == Some(var.id)),
            )
            .and_then(|index| u16::try_from(index).ok())
        else {
            continue;
        };
        let recursive = crate::declared_bounds::declared_bounds_as_written(db, sess.view, *base, index)
            .is_some_and(|bounds| bounds.into_iter().any(|bound| {
                matches!(bound.kind(db), TypeKind::Applied { base: bound_base, args, .. }
                    if bound_base == base && matches!(args.get(usize::from(index)),
                        Some(TypeArg::Invariant(ty)) if matches!(ty.kind(db), TypeKind::TypeParam { owner, index: bound_index }
                            if owner == base && *bound_index == index)))
            }));
        if !recursive {
            continue;
        }
        let placeholder = Type::capture_self_placeholder(db, *base, index);
        let upper = sess.replace_var(db, upper, var.id, placeholder);
        let capture = Type::capture_group_with_nullability(
            db,
            *base,
            CaptureSite::Resolution(var.id),
            &[CaptureBounds {
                index,
                upper,
                lower: None,
            }],
            Nullability::NotNull,
        )
        .into_iter()
        .next()?;
        let mut checker = SubtypeChecker::new(db, sess.view);
        if var.bounds.upper.iter().all(|bound| {
            let expected = sess.replace_var(db, sess.substitute(db, bound.ty), var.id, capture);
            sess.is_ground(db, expected) && checker.is_subtype(capture, expected)
        }) {
            return Some(capture);
        }
    }
    None
}

fn resolve_from_lowers<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    lowers: &[Type<'db>],
) -> Resolution<'db> {
    let lub = resolve_kotlin_lowers(db, sess, var, lowers);
    if matches!(lub.kind(db), TypeKind::Error) {
        return Resolution::Failed;
    }
    if var.only_input_types
        && !matches!(lub.kind(db), TypeKind::IntegerLiteral(_))
        && !satisfies_only_input_types(db, sess, var, lub)
    {
        return Resolution::Failed;
    }
    Resolution::Solved(lub)
}

fn resolve_from_uppers<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    uppers: &[Type<'db>],
) -> Resolution<'db> {
    // A variable nothing was known of leaves an unknown bound behind. It
    // contradicts nothing and says nothing, so the known bounds decide, as K2
    // drops an error type from an intersection with other types.
    let known: Vec<_> = uppers
        .iter()
        .copied()
        .filter(|upper| !matches!(upper.kind(db), TypeKind::Error))
        .collect();
    if known.is_empty() {
        return Resolution::NoBound;
    }
    let glb = glb::resolve_upper_glb(db, sess.view, &known);
    if var.only_input_types
        && !matches!(glb.kind(db), TypeKind::IntegerLiteral(_))
        && !satisfies_only_input_types(db, sess, var, glb)
    {
        return Resolution::Failed;
    }
    Resolution::Solved(glb)
}

/// K2 `@kotlin.internal.OnlyInputTypes` check: when a type parameter carries
/// `@OnlyInputTypes` and receives proper non-declared input bounds, the
/// resolved type must match (not widen past) at least one proper input type.
fn satisfies_only_input_types<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    resolved: Type<'db>,
) -> bool {
    if matches!(resolved.kind(db), TypeKind::Never | TypeKind::Error) {
        return true;
    }
    let unwrap_flexible = |ty: Type<'db>| match ty.kind(db) {
        TypeKind::Flexible { lower, .. } => *lower,
        _ => ty,
    };
    let lower_inputs: Vec<Type<'db>> = var
        .bounds
        .lower
        .iter()
        .chain(var.bounds.equal.iter())
        .filter(|b| b.source != BoundSource::DeclaredBound && sess.is_ground(db, b.ty))
        .map(|b| unwrap_flexible(b.ty))
        .filter(|t| {
            !matches!(
                t.kind(db),
                TypeKind::Never | TypeKind::Error | TypeKind::IntegerLiteral(_)
            )
        })
        .collect();
    let upper_inputs: Vec<Type<'db>> = var
        .bounds
        .upper
        .iter()
        .filter(|b| b.source != BoundSource::DeclaredBound && sess.is_ground(db, b.ty))
        .map(|b| unwrap_flexible(b.ty))
        .filter(|t| !matches!(t.kind(db), TypeKind::Error) && !is_default_upper_bound(db, *t))
        .collect();
    if lower_inputs.is_empty() && upper_inputs.is_empty() {
        return true;
    }
    let mut owners = rustc_hash::FxHashSet::default();
    collect_type_variable_owners(db, resolved, &mut owners);
    for &t in lower_inputs.iter().chain(upper_inputs.iter()) {
        collect_type_variable_owners(db, t, &mut owners);
    }
    let mut checker = SubtypeChecker::with_distinct_rigid(db, sess.view, owners);
    let res_nn = kotlin_view::non_null(db, sess.view, unwrap_flexible(resolved));
    let matches_lower = lower_inputs.iter().any(|&input| {
        let approx = capture::approximate_captures(db, sess.view, input, true);
        only_input_components(db, approx).into_iter().any(|comp| {
            let comp_nn = kotlin_view::non_null(db, sess.view, comp);
            checker.is_subtype(res_nn, comp_nn)
        })
    });
    matches_lower
        || upper_inputs.iter().any(|&input| {
            let approx = capture::approximate_captures(db, sess.view, input, false);
            only_input_components(db, approx).into_iter().any(|comp| {
                let comp_nn = kotlin_view::non_null(db, sess.view, comp);
                checker.is_subtype(comp_nn, res_nn)
            })
        })
}

/// Flatten intersection components for `@OnlyInputTypes` checking so a smart-cast
/// input (`P & Q`) accepts a result matching any of its components, while
/// keeping definitely-non-null (`T & Any`) atomic.
fn only_input_components<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<Type<'db>> {
    if glb::is_definitely_non_null(db, ty) {
        return vec![ty];
    }
    let mut out = Vec::new();
    let mut stack = vec![ty];
    while let Some(cur) = stack.pop() {
        match cur.kind(db) {
            TypeKind::Intersection(parts) if !glb::is_definitely_non_null(db, cur) => {
                for &part in parts.iter().rev() {
                    stack.push(part);
                }
            }
            _ => out.push(cur),
        }
    }
    out
}

/// Compute the common supertype of the actual lower evidence and, for a
/// flexible interval, its other endpoint. A proper upper bound may settle
/// the non-null endpoint when another proper argument supplies non-null
/// type evidence. A nullable-only argument or an untyped integer literal
/// cannot independently establish that type.
fn resolve_kotlin_lowers<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    lowers: &[Type<'db>],
) -> Type<'db> {
    let upper_ends: Vec<_> = lowers
        .iter()
        .map(|ty| match ty.kind(db) {
            TypeKind::Flexible { upper, .. } => *upper,
            _ => *ty,
        })
        .collect();
    let actual = kotlin_lower_lub(db, sess.view, &upper_ends);
    if upper_ends == lowers
        || !lowers.iter().any(|ty| {
            !matches!(ty.kind(db), TypeKind::Flexible { .. })
                && !kotlin_view::holds_null(db, sess.view, *ty)
                && !readiness::is_nothing_type(db, *ty)
                && !readiness::contains_integer_literal(db, *ty)
        })
    {
        return actual;
    }
    let fits_upper_bounds = |ty| {
        var.bounds
            .upper
            .iter()
            .filter(|bound| sess.is_ground(db, bound.ty))
            .all(|bound| {
                reduce_ground_kotlin(
                    db,
                    sess.view,
                    Constraint {
                        lhs: ty,
                        rhs: bound.ty,
                        rel: Rel::Subtype,
                        source: bound.source,
                    },
                )
            })
    };
    if fits_upper_bounds(actual) {
        return actual;
    }
    let lower_ends: Vec<_> = lowers
        .iter()
        .map(|ty| match ty.kind(db) {
            TypeKind::Flexible { lower, .. } => *lower,
            _ => *ty,
        })
        .collect();
    let candidate = kotlin_lower_lub(db, sess.view, &lower_ends);
    if !bounds_check::contains_unresolved_type(db, candidate) && fits_upper_bounds(candidate) {
        candidate
    } else {
        actual
    }
}

/// Kotlin's nullable bottom contributes nullability to the lower LUB.
fn kotlin_lower_lub<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    lowers: &[Type<'db>],
) -> Type<'db> {
    let lub = resolve_lower_lub(db, view, lowers);
    // The lub leaves the null type out, but Kotlin's `null` is `Nothing?`,
    // whose lower bound makes the variable nullable: `T :> Nothing?, T :> Int`
    // resolves `T = Int?`. Leave `IntegerLiteral` unapproximated here so
    // `KotlinPolicy::approximate` first settles it against upper bounds (e.g.,
    // `Long?`) before applying nullability.
    if !matches!(lub.kind(db), TypeKind::IntegerLiteral(_))
        && lowers.iter().any(|t| {
            matches!(t.kind(db), TypeKind::Never) && t.nullability(db) == Nullability::Nullable
        })
    {
        kotlin_nullable(db, view, lub)
    } else {
        lub
    }
}

/// Whether `ty` is Kotlin's implicit default upper bound (`kotlin.Any?`,
/// platform `kotlin.Any!`, or `java.lang.Object`). Explicit non-null
/// `kotlin.Any` (`<T : Any>`) is a real constraint and returns `false`.
fn is_default_upper_bound<'db>(db: &'db dyn Db, ty: Type<'db>) -> bool {
    (ty.is_bare(db, WellKnownType::KotlinAny) && ty.nullability(db) != Nullability::NotNull)
        || ty.is_bare(db, WellKnownType::JavaLangObject)
}

/// Whether `tid` is `kotlin.Any`.
fn is_kotlin_any<'db>(db: &'db dyn Db, tid: TypeId<'db>) -> bool {
    let fqn = tid.fqn(db);
    fqn.package.as_str() == "kotlin"
        && fqn.class_path.len() == 1
        && fqn.class_path[0].as_str() == "Any"
}

/// The variable `α` of the definitely non-null type `α & Any`.
fn non_null_variable<'db>(db: &'db dyn Db, ty: Type<'db>) -> Option<Type<'db>> {
    let TypeKind::Intersection(parts) = ty.kind(db) else {
        return None;
    };
    match &**parts {
        [variable, any]
            if any.is_bare(db, WellKnownType::KotlinAny)
                && matches!(variable.kind(db), TypeKind::InferVar { .. }) =>
        {
            Some(*variable)
        }
        _ => None,
    }
}

/// Unwrap top-level `TypeKind::Alias` iteratively with a cycle guard,
/// preserving outer `Nullability::Nullable` (and `Unknown` on `NotNull`).
fn unwrap_top_alias<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> Type<'db> {
    let mut seen = rustc_hash::FxHashSet::default();
    while let TypeKind::Alias { expansion, .. } = ty.kind(db) {
        if !seen.insert(ty) {
            break;
        }
        ty = match ty.nullability(db) {
            Nullability::Nullable => expansion.or_null(db),
            Nullability::Unknown if expansion.nullability(db) == Nullability::NotNull => {
                expansion.with_top_nullability(db, Nullability::Unknown)
            }
            _ => *expansion,
        };
    }
    ty
}

/// Reduce a constraint with Kotlin's `α?` on one side, or answer `None` for
/// any other. `S <: α?` holds for `null` whatever `α` is, so it bounds `α` by
/// the non-null part of `S`; `α? <: T` needs a `T` that takes `null` and
/// bounds `α` by it; and an equality is both. Two variables bound each other
/// as they are written.
fn reduce_nullable_variable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> Option<bool> {
    let (lhs, rhs) = (
        sess.nullable_var_of(db, c.lhs),
        sess.nullable_var_of(db, c.rhs),
    );
    if lhs.is_none() && rhs.is_none() {
        return None;
    }
    let takes_null = |t: Type<'db>| {
        t.nullability(db) != Nullability::NotNull
            || matches!(t.kind(db), TypeKind::InferVar { .. })
            || kotlin_view::holds_null(db, sess.view, t)
    };
    let non_null = |t: Type<'db>| kotlin_view::non_null(db, sess.view, t);
    // Two nullable variables relate as the variables do.
    if let (Some(a), Some(b)) = (lhs, rhs) {
        let b = sess.var_type(db, b);
        out.push_bound(
            a,
            match c.rel {
                Rel::Equal => Bound::equal(b, c.source),
                Rel::Subtype | Rel::SubtypeUnchecked | Rel::Compatible => Bound::upper(b, c.source),
            },
        );
        return Some(true);
    }
    if let Some(var) = lhs {
        let mut rhs = c.rhs;
        if c.rel != Rel::Equal {
            let mut seen = rustc_hash::FxHashSet::default();
            while let TypeKind::Captured {
                lower: Some(lower), ..
            } = rhs.kind(db)
            {
                if !seen.insert(rhs) {
                    return Some(true);
                }
                // A captured contravariant argument accepts every subtype of
                // its actual lower bound, including nullable values. Preserve
                // outer nullability when unfolding `CAP?`.
                rhs = if rhs.nullability(db) == Nullability::Nullable {
                    lower.or_null(db)
                } else {
                    *lower
                };
                rhs = unwrap_top_alias(db, rhs);
            }
            if let Some(b) = sess.nullable_var_of(db, rhs) {
                let b = sess.var_type(db, b);
                out.push_bound(var, Bound::upper(b, c.source));
                return Some(true);
            }
        }
        if !takes_null(rhs) {
            return Some(false);
        }
        match sess.var_of(db, rhs) {
            Some(above) => {
                out.push_bound(above, Bound::lower(c.lhs, c.source));
                // `Nothing? <: α? <: β` holds for every `α`, so `β` must be
                // nullable even if `β` fixes before `α` does.
                let nothing_nullable = Type::new(db, TypeKind::Never, Nullability::Nullable);
                out.push_bound(above, Bound::lower(nothing_nullable, c.source));
                if c.rel == Rel::Equal {
                    // Store the reverse relation on β while it is open.
                    // `β <: α?` cannot become `β <: α`: β may itself be
                    // nullable, even if α has a declared non-null bound.
                    out.push_bound(above, Bound::upper(c.lhs, c.source));
                }
            }
            None => {
                out.push_bound(var, Bound::upper(rhs, c.source));
                if c.rel == Rel::Equal {
                    out.push_bound(var, Bound::lower(non_null(rhs), c.source));
                }
            }
        }
    }
    if let Some(var) = rhs {
        if c.rel == Rel::Equal {
            if !takes_null(c.lhs) {
                return Some(false);
            }
            match sess.var_of(db, c.lhs) {
                Some(above) => {
                    out.push_bound(above, Bound::lower(c.rhs, c.source));
                    let nothing_nullable = Type::new(db, TypeKind::Never, Nullability::Nullable);
                    out.push_bound(above, Bound::lower(nothing_nullable, c.source));
                    out.push_bound(above, Bound::upper(c.rhs, c.source));
                }
                None => {
                    out.push_bound(var, Bound::upper(c.lhs, c.source));
                    out.push_bound(var, Bound::lower(non_null(c.lhs), c.source));
                }
            }
        } else if let Some(below) = sess.var_of(db, c.lhs) {
            // Keep `β <: α?` as an upper bound on `β` rather than stripping `?`
            // from the open variable `β`: when `β` receives a nullable lower
            // bound `S? <: β` or fixes to `S?`, incorporation derives
            // `S? <: α?` -> `S <: α` instead of leaking `S?` into `α`.
            out.push_bound(below, Bound::upper(c.rhs, c.source));
        } else {
            out.push_bound(var, Bound::lower(non_null(c.lhs), c.source));
        }
    }
    Some(true)
}

/// Flatten nested `TypeKind::Intersection` components in left-to-right order
/// using an explicit stack so deeply nested intersections stay stack-safe,
/// preserving definitely non-null `T & Any` intersections intact.
fn flatten_intersection<'db>(db: &'db dyn Db, ty: Type<'db>) -> Vec<Type<'db>> {
    let mut parts = Vec::new();
    let mut stack = vec![ty];
    while let Some(current) = stack.pop() {
        if let TypeKind::Intersection(inner) = current.kind(db)
            && !glb::is_definitely_non_null(db, current)
        {
            for part in inner.iter().rev() {
                stack.push(*part);
            }
        } else {
            parts.push(current);
        }
    }
    parts
}

/// Dry-run each candidate `lhs` for `c`: if 0 succeed return `false`; if 1
/// succeeds emit its reduced bounds and forks directly; if 2 or more succeed
/// record a [`ForkPoint`] so the solver commits the first consistent branch
/// once non-fork constraints are incorporated.
fn reduce_fork_candidates<'db>(
    policy: &KotlinPolicy,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    candidates: Vec<Type<'db>>,
    out: &mut Reduced<'db>,
) -> bool {
    let mut viable: Vec<(Constraint<'db>, Reduced<'db>)> = Vec::new();
    for lhs in candidates {
        let branch = Constraint { lhs, ..c };
        let mut local = Reduced::default();
        if policy.reduce(db, sess, branch, &mut local) {
            viable.push((branch, local));
        }
    }
    match viable.len() {
        0 => false,
        1 => {
            if let Some((_, local)) = viable.into_iter().next() {
                out.extend(local);
            }
            true
        }
        _ => {
            let branches = viable.into_iter().map(|(branch, _)| branch).collect();
            out.push_fork(ForkPoint {
                origin: c,
                branches,
            });
            true
        }
    }
}

/// Cycle-safe transitive bound reduction for a declared type parameter
/// `owner[index]` carrying sibling bounds or two or more upper bounds
/// (`where S : A<Int>, S : SubA` or cyclic `where S : T, S : U, U : S`).
/// Collects all transitive class bounds iteratively with a visited set over
/// `(owner, index)` so cyclic sibling chains cannot overflow the stack
/// (`REQ-9889`). Returns `None` when the parameter has a single direct
/// non-sibling bound so normal single-bound reduction applies.
fn reduce_multi_bound_type_param<'db>(
    policy: &KotlinPolicy,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    owner: TypeId<'db>,
    index: u16,
    c: Constraint<'db>,
    out: &mut Reduced<'db>,
) -> Option<bool> {
    if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error) {
        return None;
    }
    let declared = vlie_hir::class_type_params(db, sess.view, owner)
        .get(usize::from(index))
        .map(|tp| tp.bounds.len())?;
    let initial_vars =
        crate::declared_bounds::type_param_bound_siblings(db, sess.view, owner, index);
    if declared < 2 && initial_vars.is_empty() {
        return None;
    }

    let mut work = vec![(owner, index)];
    let mut visited = rustc_hash::FxHashSet::default();
    let mut class_bounds: Vec<Type<'db>> = Vec::new();
    let mut seen_bounds = rustc_hash::FxHashSet::default();

    while let Some((cur_owner, cur_idx)) = work.pop() {
        if !visited.insert((cur_owner, cur_idx)) {
            continue;
        }
        if matches!(cur_owner.origin(db), vlie_salsa::DeclOrigin::Error) {
            return Some(true);
        }
        let Some(cur_declared) = vlie_hir::class_type_params(db, sess.view, cur_owner)
            .get(usize::from(cur_idx))
            .map(|tp| tp.bounds.len())
        else {
            return Some(true);
        };
        let ids =
            crate::declared_bounds::type_param_bound_classes(db, sess.view, cur_owner, cur_idx);
        let vars =
            crate::declared_bounds::type_param_bound_siblings(db, sess.view, cur_owner, cur_idx);
        if ids.len() + vars.len() < cur_declared {
            return Some(true);
        }
        for &sibling in vars.iter().rev() {
            if !visited.contains(&(cur_owner, sibling)) {
                work.push((cur_owner, sibling));
            }
        }
        let typed_bounds: Vec<Type<'db>> =
            crate::declared_bounds::declared_bound_types(db, sess.view, cur_owner, cur_idx)
                .filter(|typed| typed.len() == ids.len())
                .unwrap_or_else(|| ids.iter().map(|b| raw(db, *b)).collect());
        for bound in typed_bounds {
            if seen_bounds.insert(bound) {
                class_bounds.push(bound);
            }
        }
    }

    if class_bounds.is_empty() {
        return Some(match c.rhs.kind(db) {
            TypeKind::Applied { base, .. }
                if is_kotlin_any(db, *base) || base.is(db, WellKnownType::JavaLangObject) =>
            {
                c.rhs.nullability(db) != Nullability::NotNull
                    || !kotlin_view::holds_null(db, sess.view, c.lhs)
            }
            _ => false,
        });
    }
    Some(reduce_fork_candidates(
        policy,
        db,
        sess,
        c,
        class_bounds,
        out,
    ))
}

/// Decide a ground constraint under Kotlin's rules: nullability is part of the
/// question, so both sides are compared as they are, with every declared type
/// parameter held rigid and distinct.
fn reduce_ground_kotlin<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    c: Constraint<'db>,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let mut owners = rustc_hash::FxHashSet::default();
    collect_type_variable_owners(db, c.lhs, &mut owners);
    collect_type_variable_owners(db, c.rhs, &mut owners);
    let mut checker =
        SubtypeChecker::with_distinct_rigid(db, view, owners).with_flexible_platform();
    // A platform type `T!` is any type from `T` to `T?`, so it is a subtype
    // of what its lower bound `T` is one of. Leave `Flexible` and `Never`
    // (`java_null_type`) untouched.
    let lower = |t: Type<'db>| {
        if t.nullability(db) == Nullability::Unknown
            && matches!(
                t.kind(db),
                TypeKind::Applied { .. }
                    | TypeKind::Array(_)
                    | TypeKind::Function { .. }
                    | TypeKind::TypeParam { .. }
                    | TypeKind::Captured { .. }
                    | TypeKind::Intersection(_)
                    | TypeKind::Alias { .. }
                    | TypeKind::InferVar { .. }
            )
        {
            Type::new(db, t.kind(db).clone(), Nullability::NotNull)
        } else {
            t
        }
    };
    let mut is_subtype = |sub: Type<'db>, sup: Type<'db>| checker.is_subtype(lower(sub), sup);
    match c.rel {
        Rel::Subtype | Rel::SubtypeUnchecked => is_subtype(c.lhs, c.rhs),
        Rel::Equal => is_subtype(c.lhs, c.rhs) && is_subtype(c.rhs, c.lhs),
        Rel::Compatible => checker.is_assignable(c.lhs, c.rhs),
    }
}

/// `ty` as Kotlin's nullable type: a JVM primitive as the nullable Kotlin
/// class it stands for (`int` as `Int?`), and `Nothing` as `Nothing?`.
fn kotlin_nullable<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
) -> Type<'db> {
    let ty = match ty.kind(db) {
        TypeKind::Primitive(primitive) => {
            crate::kotlin_view::builtin(db, view, primitive.kotlin_name())
        }
        _ => ty,
    };
    match ty.kind(db) {
        TypeKind::Error | TypeKind::Unit => ty,
        kind => Type::new(db, kind.clone(), Nullability::Nullable),
    }
}

#[cfg(test)]
mod tests;
