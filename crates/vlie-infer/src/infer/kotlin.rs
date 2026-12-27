// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin's inference policy, after K2's `resolution.common` constraint system.
//!
//! The engine, the bound algebra and the solve loop are shared with Java; the
//! differences the research behind `SPC-0570` ("Language policy") found are
//! all confined to how a constraint *reduces*:
//!
//! - **Nullability is significant.** K2's `ConstraintInjector` keeps `String`
//!   and `String?` apart, so a ground check here uses the subtype checker
//!   as-is, where Java first takes both sides at platform nullability.
//! - **No boxing.** Kotlin has no primitive/boxed split at the type level, so
//!   compatibility (`S → T`) is plain subtyping instead of JLS §18.2.2's
//!   boxing rewrites.
//!
//! Scheduling follows K2's `VariableFixationFinder` readiness order,
//! simplified to the states this model can tell apart. Resolution reuses
//! §18.4's steps: `ResultTypeResolver` also takes the common supertype of the
//! lower bounds before the upper bounds. Its `TypeVariableDirectionCalculator`,
//! which resolves a variable occurring only contravariantly in the return type
//! from its upper bounds first, is not modeled. A variable an integer literal
//! type instantiates is approximated when it is resolved, and there are no
//! captured types to approximate yet.

use std::cmp::Reverse;

use vlie_salsa::Db;
use vlie_salsa::WellKnownType;
use vlie_types::{InferVarId, Nullability, Type, TypeKind};

use super::bounds::{Bound, BoundSource};
use super::java::{JavaPolicy, Lang, reduce_with, resolve_with};
use super::{Constraint, InferVar, InferencePolicy, InferenceSession, Rel, Resolution, StepSet};
use crate::kotlin_view;
use crate::subtype_checker::integer_literal::default_type;
use crate::subtype_checker::integer_literal::is_integer_type;

/// K2 inference policy.
pub(crate) struct KotlinPolicy;

impl<'db> InferencePolicy<'db> for KotlinPolicy {
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        JavaPolicy.initial_bounds(db, var, declared)
    }

    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Vec<(InferVarId, Bound<'db>)>,
    ) -> bool {
        // An untyped constant is comparable with whatever it turns out to be,
        // so `T : Comparable<T>` leaves `mx(1, 2)` a `Long` where one is
        // expected. To any other class or array it
        // is an `Int`.
        if let TypeKind::IntegerLiteral(constant) = c.lhs.kind(db) {
            if let TypeKind::Applied { base, args, .. } = c.rhs.kind(db)
                && base.is(db, WellKnownType::KotlinComparable)
                && let [arg] = &**args
            {
                return arg.inner().is_none_or(|compared| {
                    let rhs = compared;
                    self.reduce(db, sess, Constraint { rhs, ..c }, out)
                });
            }
            // A class file's `vararg other: T` is a Java array of `T`.
            if !sess.is_ground(db, c.rhs) && !matches!(c.rhs.kind(db), TypeKind::InferVar { .. }) {
                let lhs = default_type(db, sess.view, *constant);
                return self.reduce(db, sess, Constraint { lhs, ..c }, out);
            }
        }
        // A `T` that can hold null is an `α?` exactly where `T & Any` is an
        // `α`.
        if matches!(c.rhs.kind(db), TypeKind::InferVar { .. })
            && c.rhs.nullability(db) == Nullability::Nullable
            && matches!(c.lhs.kind(db), TypeKind::TypeParam { .. })
        {
            let lhs = kotlin_view::non_null(db, sess.view, c.lhs);
            return reduce_with(self, Lang::Kotlin, db, sess, Constraint { lhs, ..c }, out);
        }
        // `T & Any` is a type exactly where `T` is that type made nullable.
        if let TypeKind::Intersection(parts) = c.lhs.kind(db)
            && let [variable, any] = &**parts
            && any.is_bare(db, WellKnownType::KotlinAny)
            && matches!(variable.kind(db), TypeKind::InferVar { .. })
        {
            let lhs = *variable;
            let rhs = crate::context::nullable_type(db, c.rhs);
            let rel = if c.rel == Rel::Equal {
                Rel::Subtype
            } else {
                c.rel
            };
            return self.reduce(db, sess, Constraint { lhs, rhs, rel, ..c }, out);
        }
        reduce_with(self, Lang::Kotlin, db, sess, c, out)
    }

    /// K2's `VariableFixationFinder`: fix the variable of greatest readiness.
    /// K2 ranks a dozen readiness states; the ones this model can tell apart
    /// are kept, highest first — a proper equality constraint, a proper lower
    /// constraint, a proper upper constraint of the call's own, only the
    /// declared upper bound, nothing proper at all. Ties go to declaration
    /// order, as they do in K2.
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(InferVarId, StepSet)> {
        let proper = |b: &Bound<'db>| sess.is_ground(db, b.ty);
        let readiness = |v: &InferVar<'db>| -> u8 {
            if v.bounds.equal.iter().any(proper) {
                4
            } else if v.bounds.lower.iter().any(proper) {
                3
            } else if v
                .bounds
                .upper
                .iter()
                .any(|b| proper(b) && b.source != BoundSource::DeclaredBound)
            {
                2
            } else if v.bounds.upper.iter().any(proper) {
                1
            } else {
                0
            }
        };
        sess.open_vars()
            .enumerate()
            .max_by_key(|(i, v)| (readiness(v), Reverse(*i)))
            .map(|(_, v)| (v.id, StepSet::Eq))
    }

    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        match resolve_with(Lang::Kotlin, db, sess, var, steps) {
            Resolution::Solved(t) => Resolution::Solved(settled_literal(db, sess, var, t)),
            unsolved => unsolved,
        }
    }

    fn approximate(&self, _db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        t
    }
}

/// `solution`, with an integer literal type settled as K2 approximates one:
/// the integer type an upper bound of `var` names, `Long` for `val x: Long =
/// id(1)`, and otherwise its default type.
fn settled_literal<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    solution: Type<'db>,
) -> Type<'db> {
    let TypeKind::IntegerLiteral(constant) = solution.kind(db) else {
        return solution;
    };
    var.bounds
        .upper
        .iter()
        .map(|b| Type::new(db, b.ty.kind(db).clone(), Nullability::NotNull))
        .find(|t| is_integer_type(db, *t, constant.unsigned))
        .unwrap_or_else(|| default_type(db, sess.view, *constant))
}

#[cfg(test)]
mod tests {
    use vlie_def::ClassViewKey;
    use vlie_salsa::{Db, TestDb};
    use vlie_types::{InferVarFlavour, Nullability, PrimitiveType, Type, TypeKind};

    use super::super::bounds::{BoundKind, BoundSource};
    use super::super::{Constraint, InferenceSession, Rel};
    use super::KotlinPolicy;

    fn function<'db>(
        db: &'db dyn Db,
        receiver: Option<Type<'db>>,
        params: &[Type<'db>],
        ret: Type<'db>,
        suspend: bool,
    ) -> Type<'db> {
        let kind = TypeKind::Function {
            receiver,
            params: params.into(),
            ret,
            suspend,
        };
        Type::new(db, kind, Nullability::NotNull)
    }

    /// `A.(B) -> C` and `(A, B) -> C` bound each other's variables part by
    /// part, the inputs from above and the result from below, or both equal.
    /// A ground first parameter still has to meet the receiver, and a
    /// `suspend` function type a `suspend` one.
    #[test]
    fn a_receiver_reduces_as_the_first_parameter() {
        let db = TestDb::new();
        let db = db.db();
        let view = ClassViewKey::POOL;
        let [int, long, char] = [PrimitiveType::Int, PrimitiveType::Long, PrimitiveType::Char]
            .map(|p| crate::kotlin_view::value_type(db, view, p));
        // `first`, then `long`, as a receiver function type or a plain one.
        let shape = |extension: bool, first, ret, suspend| {
            if extension {
                function(db, Some(first), &[long], ret, suspend)
            } else {
                function(db, None, &[first, long], ret, suspend)
            }
        };
        let cases = [false, true].into_iter().flat_map(|suspend| {
            [(false, true), (true, false)].map(|(ground, open)| (suspend, ground, open))
        });
        for (suspend, ground_extension, open_extension) in cases {
            for rel in [Rel::Subtype, Rel::Equal] {
                let mut session = InferenceSession::new(view);
                let flavour = InferVarFlavour::Invocation;
                let [input, output] = [(); 2].map(|()| session.new_var(flavour));
                let [a, r] = [input, output].map(|id| {
                    Type::new(db, TypeKind::InferVar { id, flavour }, Nullability::NotNull)
                });
                let constraint = Constraint {
                    lhs: shape(ground_extension, int, char, suspend),
                    rhs: shape(open_extension, a, r, suspend),
                    rel,
                    source: BoundSource::Argument(0),
                };
                assert!(session.add_constraint(db, &KotlinPolicy, constraint));
                let (input_bound, output_bound) = match rel {
                    Rel::Equal => (BoundKind::Equal, BoundKind::Equal),
                    _ => (BoundKind::Upper, BoundKind::Lower),
                };
                let bounds: Vec<_> = session
                    .queue
                    .iter()
                    .map(|(id, bound)| (*id, bound.kind, bound.ty))
                    .collect();
                assert_eq!(
                    bounds,
                    [(input, input_bound, int), (output, output_bound, char)]
                );

                let mismatched_input = Constraint {
                    rhs: function(db, None, &[a, char], r, suspend),
                    lhs: shape(true, int, char, suspend),
                    ..constraint
                };
                let mismatched_receiver = Constraint {
                    rhs: function(db, Some(char), &[long], r, suspend),
                    lhs: shape(false, int, char, suspend),
                    ..constraint
                };
                let mismatched_suspend = Constraint {
                    rhs: shape(open_extension, a, r, !suspend),
                    ..constraint
                };
                for c in [mismatched_input, mismatched_receiver, mismatched_suspend] {
                    assert!(!session.add_constraint(db, &KotlinPolicy, c));
                }
                assert_eq!(session.queue.len(), 2);
            }
        }
    }

    /// ADR-0403 step 6 (REQ-9766): the Kotlin policy reaches the shared
    /// reduction and resolution only as `Lang::Kotlin`, borrows nothing of the
    /// Java policy but its declared-bound initialization, and every Java-only
    /// rule in `java.rs` sits behind a `Lang::Java` guard, so a Kotlin call
    /// can't reach one.
    #[test]
    fn no_java_only_rule_is_reachable_from_the_kotlin_policy() {
        let kotlin = include_str!("kotlin.rs");
        let (policy, _) = kotlin
            .split_once("#[cfg(test)]")
            .expect("the test module follows the policy");
        assert!(
            !policy.contains("Lang::Java"),
            "the Kotlin policy names Lang::Java"
        );
        for call in policy.match_indices("JavaPolicy.") {
            let rest = &policy[call.0 + "JavaPolicy.".len()..];
            assert!(
                rest.starts_with("initial_bounds("),
                "the Kotlin policy calls a Java policy method other than initial_bounds"
            );
        }

        let java = include_str!("java.rs");
        let lines: Vec<&str> = java.lines().collect();
        // The lines of `impl InferencePolicy for JavaPolicy`, which only a
        // Java call reaches.
        let policy_start = lines
            .iter()
            .position(|l| l.starts_with("impl") && l.contains("for JavaPolicy {"))
            .expect("java.rs implements the Java policy");
        let policy_end = policy_start
            + lines[policy_start..]
                .iter()
                .position(|l| *l == "}")
                .expect("the Java policy's impl block closes");
        let in_policy = |index: usize| (policy_start..=policy_end).contains(&index);
        // Whether the free function holding line `index` is called only from
        // the Java policy's methods, so its body needs no guard of its own.
        let called_only_by_the_policy = |index: usize| {
            let Some(name) = lines[..=index].iter().rev().find_map(|l| {
                l.strip_prefix("fn ")
                    .and_then(|rest| rest.split(['<', '(']).next())
            }) else {
                return false;
            };
            let call = format!("{name}(");
            let mut callers = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.contains(&call) && !l.starts_with("fn "));
            callers.clone().next().is_some() && callers.all(|(i, _)| in_policy(i))
        };
        for java_only in ["java_glb(db", "reduce_ground(db"] {
            for (index, line) in lines.iter().enumerate() {
                if !line.contains(java_only) || line.trim_start().starts_with("fn ") {
                    continue;
                }
                let guarded = lines[index.saturating_sub(3)..=index]
                    .iter()
                    .any(|l| l.contains("Lang::Java"))
                    || in_policy(index)
                    || called_only_by_the_policy(index);
                assert!(
                    guarded,
                    "java.rs:{} calls {java_only} without a Lang::Java guard",
                    index + 1
                );
            }
        }
    }
}
