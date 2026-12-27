// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! [`InferencePolicy`] for Java — JLS §18.
//!
//! Reduction follows §18.2, incorporation all of §18.3
//! ([`Incorporation::Complete`]), resolution §18.4's `InferenceStep`s, and
//! scheduling javac's `GraphSolver`: variables are grouped into strongly
//! connected components over their dependency edges, and a component with no
//! unsolved dependencies is solved first. javac distinguishes two edge kinds,
//! both modeled — `BOUND` (a variable mentions another in one of its bounds,
//! or in its capture bound) and `STUCK` (a variable held up by a lambda or
//! method reference waiting for its inputs).

use vlie_salsa::{Db, WellKnownType};
use vlie_types::{Nullability, Type, TypeArg, TypeKind};

use super::bounds::{Bound, BoundSource};
use super::{
    Constraint, Incorporation, InferVar, InferencePolicy, InferenceSession, Rel, Resolution,
    StepSet,
};
use crate::subtype_checker::{SubtypeChecker, promote_by_declared_variance, variance_owner};

/// JLS §18 inference policy.
pub(crate) struct JavaPolicy;

impl<'db> InferencePolicy<'db> for JavaPolicy {
    /// §18.1.3: each variable starts with its declared bound as an upper
    /// bound.
    ///
    /// The implicit `α <: Object` is left out, and a written `extends Object`
    /// (`<T extends @Nullable Object>`) with it: resolution gives a variable
    /// with no bound at all `Object` itself (REQ-9764), and a bound that every
    /// type meets would only make every variable look bounded from above.
    fn initial_bounds(
        &self,
        db: &'db dyn Db,
        _var: &InferVar<'db>,
        declared: &[Type<'db>],
    ) -> Vec<Bound<'db>> {
        declared
            .iter()
            .filter(|b| !b.is_bare(db, WellKnownType::JavaLangObject))
            .map(|b| Bound::upper(*b, BoundSource::DeclaredBound))
            .collect()
    }

    /// §18.2 reduction — [`reduce_with`], shared with the Kotlin policy.
    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Vec<(vlie_types::InferVarId, Bound<'db>)>,
    ) -> bool {
        reduce_with(self, Lang::Java, db, sess, c, out)
    }

    /// javac's `GraphSolver`: the unsolved variables grouped into strongly
    /// connected components over their dependency edges, a component that
    /// depends on no other solved first, and within it a variable that has a
    /// proper bound before one whose bounds still name the others (ADR-0654).
    fn next_to_fix(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
    ) -> Option<(vlie_types::InferVarId, StepSet)> {
        let unsolved: Vec<&InferVar<'db>> = sess.open_vars().collect();
        if unsolved.is_empty() {
            return None;
        }
        // javac's `BOUND` dependency edge, as JLS 18.4 draws it: `v` depends
        // on `o` when one of `v`'s bounds mentions `o`, unless `v` is a
        // capture variable, whose bounds make `o` depend on it instead, and a
        // capture variable depends on every variable its capture bound
        // mentions. Incorporation keeps a bound between two variables on
        // both, so such a bound is an edge each way. And javac's `STUCK`
        // edge: an output of a lambda or method reference still waiting
        // depends on its inputs.
        let bounds_mention =
            |v: &InferVar<'db>, o| v.bounds.all().any(|b| sess.mentions(db, b.ty, o));
        let capture_mentions = |v: &InferVar<'db>, o| {
            v.capture.as_ref().is_some_and(|c| match &c.wildcard {
                TypeArg::Invariant(t) | TypeArg::Covariant(t) | TypeArg::Contravariant(t) => {
                    sess.mentions(db, *t, o)
                }
                TypeArg::Star => false,
            })
        };
        let depends: Vec<Vec<usize>> = unsolved
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let stuck_on = sess.stuck_inputs_of(v.id);
                (0..unsolved.len())
                    .filter(|&j| {
                        let o = unsolved[j];
                        j != i
                            && (stuck_on.contains(&o.id)
                                || (v.capture.is_none() && bounds_mention(v, o.id))
                                || capture_mentions(v, o.id)
                                || (o.capture.is_some() && bounds_mention(o, v.id)))
                    })
                    .collect()
            })
            .collect();
        let component = strongly_connected_components(&depends);
        // A component is ready when none of its variables depends on a
        // variable outside it: javac's `GraphSolver` solves such a node
        // first, so `PriorityQueue.of(Tuple.of(1, "a"), Tuple.of(2, "b"))`
        // fixes each `of`'s `T1` and `T2`, which depend only on each other,
        // before the `T` whose lower bounds name them, and `T` is the
        // `Tuple2<Integer, String>` their instantiations make.
        let ready = |c: usize| {
            (0..unsolved.len())
                .filter(|&i| component[i] == c)
                .all(|i| depends[i].iter().all(|&j| component[j] == c))
        };
        // A variable with no bounds at all is a ready component of its own
        // that nothing informs; one with bounds goes first, as before.
        let chosen_component = (0..unsolved.len())
            .filter(|&i| !unsolved[i].bounds.is_empty() && ready(component[i]))
            .chain((0..unsolved.len()).filter(|&i| ready(component[i])))
            .map(|i| component[i])
            .next()?;
        // Within the component, javac's `solveBasic` instantiates each
        // variable whose bounds a step accepts, proper bounds alone, before
        // any other: one bounded by a proper equality, then by a proper lower
        // bound, then by a proper upper bound, so a variable whose bounds
        // still name another of the component waits for that one.
        let proper = |b: &Bound<'db>| sess.is_ground(db, b.ty);
        let readiness = |v: &InferVar<'db>| -> u8 {
            if v.bounds.equal.iter().any(proper) {
                3
            } else if v.bounds.lower.iter().any(proper) {
                2
            } else if v.bounds.upper.iter().any(proper) {
                1
            } else {
                0
            }
        };
        let chosen = (0..unsolved.len())
            .filter(|&i| component[i] == chosen_component)
            .max_by_key(|&i| (readiness(unsolved[i]), std::cmp::Reverse(i)))?;
        Some((unsolved[chosen].id, StepSet::Eq))
    }

    /// §18.4 `InferenceStep`.
    ///
    /// `EQ` takes an equality bound; `LOWER` the `lub` of the lower bounds;
    /// `UPPER` the first upper bound. javac's `BoundFilter` admits only proper
    /// bounds. The scheduler already fixes a variable's dependencies first, so
    /// a bound that still mentions an open variable is left only in a cycle or
    /// a self-reference (`B extends Builder<M, B>`): a proper bound is
    /// preferred, and an improper one is used only when nothing proper exists
    /// — javac instantiates a fresh capture there, and the caller closes the
    /// variable left over into a wildcard. javac's `THROWS` and `CAPTURED`
    /// steps are [`resolve_with`]'s.
    fn resolve(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
        steps: StepSet,
    ) -> Resolution<'db> {
        // A Java type has no nullness (JLS 4.1), so the type a variable
        // resolves to has the platform nullability, whatever its bounds came
        // from: `T` inferred from the boxed `1` of `of(1)` is the `Integer`
        // that a later `insert(0, null)` passes `null` to.
        match resolve_with(Lang::Java, db, sess, var, steps) {
            // A variable bounded from above alone whose bounds name itself,
            // `T extends Comparable<T>` with nothing else said, has no
            // instantiation from proper bounds, which is JLS 18.4's first
            // method failing: it resolves by the second, as a fresh type
            // variable ([`fresh_type_variable`]). One an equality or a lower
            // bound names resolves through it.
            Resolution::Solved(t)
                if var.capture.is_none()
                    && var.bounds.equal.is_empty()
                    && var.bounds.lower.is_empty()
                    && sess
                        .vars_in(db, t)
                        .iter()
                        .any(|o| *o == var.id || depends_on(db, sess, *o, var.id)) =>
            {
                fresh_type_variable(db, sess, var).map_or(Resolution::Failed, Resolution::Solved)
            }
            Resolution::Solved(t) => Resolution::Solved(t.with_platform_nullability(db)),
            // JLS 18.4: with no proper bound at all, the glb of the upper
            // bounds is the implicit `Object` (REQ-9764). A variable an
            // error-typed argument or target would have informed is dropped
            // after the solve as blind, so it still stays unresolved
            // (REQ-2415).
            Resolution::NoBound if steps >= StepSet::All => {
                object_type(db, sess.view).map_or(Resolution::NoBound, Resolution::Solved)
            }
            other => other,
        }
    }

    /// JLS 5.1.10: a glb holds at most one class type, the others being
    /// interfaces, so two proper upper bounds that are classes, neither a
    /// subclass of the other, can't both hold (javac's `CheckUpperBounds`,
    /// `incompatible.upper.bounds`). A bound that isn't a class type, such as
    /// a type variable or an array, decides nothing here.
    fn upper_bounds_compatible(
        &self,
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        uppers: &[Type<'db>],
    ) -> bool {
        let classes: Vec<Type<'db>> = uppers
            .iter()
            .copied()
            .filter(|t| match t.kind(db) {
                TypeKind::Applied { base, .. } => matches!(
                    vlie_def::type_decl_in(db, view, *base).kind(db),
                    vlie_def::DeclKind::Class
                        | vlie_def::DeclKind::ValueClass
                        | vlie_def::DeclKind::Enum
                        | vlie_def::DeclKind::Record
                ),
                _ => false,
            })
            .collect();
        let mut checker = SubtypeChecker::new(db, view);
        classes.iter().enumerate().all(|(i, &a)| {
            classes.iter().skip(i + 1).all(|&b| {
                let (TypeKind::Applied { base: x, .. }, TypeKind::Applied { base: y, .. }) =
                    (a.kind(db), b.kind(db))
                else {
                    return true;
                };
                // A Java class type has no nullness (JLS 4.1): a bound read
                // from a `@Nullable` or a not-null declaration names the same
                // class, so the two are related, or not, as classes.
                let (a, b) = (
                    a.with_platform_nullability(db),
                    b.with_platform_nullability(db),
                );
                // One class reached through two classpath entries is one
                // class.
                x.fqn(db) == y.fqn(db) || checker.is_subtype(a, b) || checker.is_subtype(b, a)
            })
        })
    }

    /// JLS 18.3.1, as javac's `CheckUpperBounds` applies it: the generic
    /// classes two upper bounds share are those of their least upper bound,
    /// the minimal ones among the classes both reach, and each pair of type
    /// arguments the two bounds give one of them that are both types is an
    /// equality. `R <: List<String>` beside `R <: Collection<V>` gives
    /// `String = V` through `Collection`. A bound that isn't a class type
    /// reaches no class here.
    fn upper_bounds_imply(
        &self,
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        a: Type<'db>,
        b: Type<'db>,
    ) -> Vec<(Type<'db>, Type<'db>)> {
        let mut out = Vec::new();
        for (ga, gb) in common_generic_supertypes(db, view, a, b) {
            let (TypeKind::Applied { args: xs, .. }, TypeKind::Applied { args: ys, .. }) =
                (ga.kind(db), gb.kind(db))
            else {
                continue;
            };
            for (x, y) in xs.iter().zip(ys.iter()) {
                if let (TypeArg::Invariant(x), TypeArg::Invariant(y)) = (x, y)
                    && x != y
                {
                    out.push((*x, *y));
                }
            }
        }
        out
    }

    /// Java approximation is capture conversion plus `lub`/`glb`, which
    /// resolution already applies, so a resolved type is used as-is.
    fn approximate(&self, _db: &'db dyn Db, t: Type<'db>) -> Type<'db> {
        t
    }

    /// JLS 18.3 whole, as javac's `doIncorporation` runs it.
    fn incorporation(&self) -> Incorporation {
        Incorporation::Complete
    }

    /// JLS 18.4's second method, as javac applies it ([`fresh_type_variable`]).
    fn fresh_type_variable(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
    ) -> Option<Type<'db>> {
        fresh_type_variable(db, sess, var)
    }
}

/// The fresh type variable JLS 18.4's second method makes of `var`, as
/// javac's `instantiateAsUninferredVars` makes it, which this decision
/// follows where it departs from the letter: a variable whose upper bounds
/// name itself or a variable depending back on it, the group a cycle `<A
/// extends List<B>, B extends List<A>>` makes, is a fresh type variable
/// bounded by them, whose every use is its upward projection, the bound with
/// the group's variables as `?` (JLS 4.10.5): `var v = make()` for `<T
/// extends Comparable<T>>` is a `Comparable<?>`, so `v.compareTo(v)` takes no
/// `v`. Any other variable takes the glb of its proper upper bounds, or
/// `Object` with none; its lower bounds are checked against that when the
/// caller incorporates it. A capture variable resolves by its own `CAPTURED`
/// step and has none.
fn fresh_type_variable<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
) -> Option<Type<'db>> {
    if var.capture.is_some() {
        return None;
    }
    let uppers: Vec<Type<'db>> = var.bounds.upper.iter().map(|b| b.ty).collect();
    let group: Vec<vlie_types::InferVarId> = uppers
        .iter()
        .flat_map(|t| sess.vars_in(db, *t))
        .filter(|o| *o == var.id || depends_on(db, sess, *o, var.id))
        .fold(Vec::new(), |mut group, o| {
            if !group.contains(&o) {
                group.push(o);
            }
            group
        });
    if !group.is_empty() {
        let bound = java_glb(db, sess.view, &uppers);
        return Some(project_fresh(db, sess, bound, &group, true).with_platform_nullability(db));
    }
    let proper: Vec<Type<'db>> = uppers
        .into_iter()
        .filter(|t| sess.is_ground(db, *t))
        .collect();
    if proper.is_empty() {
        return object_type(db, sess.view);
    }
    Some(java_glb(db, sess.view, &proper).with_platform_nullability(db))
}

/// `java.lang.Object` at Java's platform nullability, when it can be read.
fn object_type<'db>(db: &'db dyn Db, view: vlie_def::ClassViewKey<'db>) -> Option<Type<'db>> {
    vlie_def::resolve_type_id_in_view(db, view, "java.lang", "Object").map(|base| {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([]),
                outer: None,
            },
            Nullability::Unknown,
        )
    })
}

/// The parameterizations `a` and `b` give each generic class of their least
/// upper bound, the minimal classes both reach (javac's
/// `getParameterizedSupers`), as `(a's, b's)` pairs. A type that isn't a
/// class type reaches no class here.
fn common_generic_supertypes<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> Vec<(Type<'db>, Type<'db>)> {
    let reached = |t: Type<'db>| -> Vec<Type<'db>> {
        if !matches!(t.kind(db), TypeKind::Applied { .. }) {
            return Vec::new();
        }
        std::iter::once(t)
            .chain(
                crate::supertypes::parameterized_supertypes(db, view, t)
                    .iter()
                    .copied(),
            )
            .collect()
    };
    let base = |t: Type<'db>| match t.kind(db) {
        TypeKind::Applied { base, .. } => Some(base.fqn(db)),
        _ => None,
    };
    let (of_a, of_b) = (reached(a), reached(b));
    let common: Vec<(Type<'db>, Type<'db>)> = of_a
        .iter()
        .filter_map(|sa| {
            let fqn = base(*sa)?;
            of_b.iter()
                .find(|sb| base(**sb).as_ref() == Some(&fqn))
                .map(|sb| (*sa, *sb))
        })
        .collect();
    // A common class that another common class reaches is no class of the
    // least upper bound, which names only the minimal ones.
    common
        .iter()
        .filter(|(ga, _)| {
            let fqn = base(*ga);
            !common.iter().any(|(other, _)| {
                base(*other) != fqn
                    && crate::supertypes::parameterized_supertypes(db, view, *other)
                        .iter()
                        .any(|s| base(*s) == fqn)
            })
        })
        .copied()
        .collect()
}

/// JLS 18.5.2.1's third case: whether the variable `var`, an invocation's
/// whole return type, must be resolved from the bound set `sess` before the
/// return type meets `target`, as javac's `needsEagerInstantiation` decides.
/// It must when `target` is primitive and a wrapper class is among `var`'s
/// bounds; when `target` is a reference type no wildcard parameterizes and
/// an equality or lower bound of `var` is wildcard-parameterized, or two
/// proper lower bounds give one generic class different parameterizations
/// (`ArrayList<String>` and `ArrayList<Integer>`); and when `target`
/// parameterizes a class `var`'s equality or lower bound reaches only raw.
/// Each is a bound set where `‹α → T›` wouldn't preserve completeness, so the
/// enclosing inference meets the capture of `var`'s instantiation instead.
///
/// `target` may mention the enclosing invocation's type parameters; only its
/// shape is read.
pub(crate) fn needs_eager_resolution<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: vlie_types::InferVarId,
    target: Type<'db>,
) -> bool {
    use vlie_types::PrimitiveType as P;
    let Some(v) = sess.var(var) else {
        return false;
    };
    if matches!(target.kind(db), TypeKind::Primitive(_)) {
        let is_wrapper = |t: Type<'db>| match t.kind(db) {
            TypeKind::Applied { base, args, .. } if args.is_empty() => [
                P::Boolean,
                P::Byte,
                P::Short,
                P::Int,
                P::Long,
                P::Float,
                P::Double,
                P::Char,
            ]
            .into_iter()
            .any(|p| crate::subtype_checker::primitives::is_boxed_class(p, base, db)),
            _ => false,
        };
        return v.bounds.all().any(|b| is_wrapper(b.ty));
    }
    let wildcard_parameterized = |t: Type<'db>| {
        matches!(t.kind(db), TypeKind::Applied { args, .. }
            if args.iter().any(|a| !matches!(a, TypeArg::Invariant(_))))
    };
    let eq_or_lower = || v.bounds.equal.iter().chain(v.bounds.lower.iter());
    if !wildcard_parameterized(target) {
        if eq_or_lower().any(|b| wildcard_parameterized(b.ty)) {
            return true;
        }
        let proper_lowers: Vec<Type<'db>> = v
            .bounds
            .lower
            .iter()
            .map(|b| b.ty)
            .filter(|t| sess.is_ground(db, *t))
            .collect();
        let mut checker = SubtypeChecker::new(db, sess.view);
        for (i, &a) in proper_lowers.iter().enumerate() {
            for &b in &proper_lowers[i + 1..] {
                let differ = common_generic_supertypes(db, sess.view, a, b)
                    .into_iter()
                    .any(|(ga, gb)| {
                        let (ga, gb) = (
                            ga.with_platform_nullability(db),
                            gb.with_platform_nullability(db),
                        );
                        !(checker.is_subtype(ga, gb) && checker.is_subtype(gb, ga))
                    });
                if differ {
                    return true;
                }
            }
        }
    }
    let TypeKind::Applied {
        base: generic,
        args,
        ..
    } = target.kind(db)
    else {
        return false;
    };
    if args.is_empty() {
        return false;
    }
    let mut checker = SubtypeChecker::new(db, sess.view);
    eq_or_lower().any(|b| match b.ty.kind(db) {
        TypeKind::Applied { base, args, .. } if base == generic => args.is_empty(),
        TypeKind::Applied { base, .. } => {
            match crate::parameterized_supertypes(db, sess.view, b.ty)
                .iter()
                .find(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if base == generic))
            {
                Some(s) => matches!(s.kind(db), TypeKind::Applied { args, .. } if args.is_empty()),
                None => {
                    crate::supertypes::is_raw_class_type(db, sess.view, b.ty)
                        && checker.is_subtype(raw(db, *base), raw(db, *generic))
                }
            }
        }
        _ => false,
    })
}

/// §18.4 resolution, shared by both policies ([`JavaPolicy::resolve`] has the
/// step-by-step account). The languages differ in one respect: Java rejects a
/// primitive instantiation, because a Java argument is boxed before it bounds
/// a variable, so a primitive there means the bounds were wrong
/// (`NoUniqueMinimalInstanceExists`). Kotlin's `Int` is itself the type a
/// variable takes, so `id(5)` instantiates `T` to it.
pub(crate) fn resolve_with<'db>(
    lang: Lang,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    let unusable = |t: Type<'db>| match t.kind(db) {
        TypeKind::Error => true,
        TypeKind::Primitive(_) => lang == Lang::Java,
        _ => false,
    };
    let preferring_proper = |bounds: &[Bound<'db>]| -> Vec<Type<'db>> {
        let proper: Vec<Type<'db>> = bounds
            .iter()
            .filter(|b| sess.is_ground(db, b.ty))
            .map(|b| b.ty)
            .collect();
        if proper.is_empty() {
            bounds.iter().map(|b| b.ty).collect()
        } else {
            proper
        }
    };
    // JLS 18.4: a variable of a capture bound resolves to a fresh capture of
    // its wildcard, by the `CAPTURED` step alone, which comes last.
    if let Some(capture) = &var.capture {
        if steps < StepSet::All {
            return Resolution::NoBound;
        }
        return Resolution::Solved(captured_type(db, sess, var.id, capture));
    }
    // javac's `EQ` step accepts a proper equality alone; an equality with
    // another open variable waits while a proper lower bound can resolve the
    // variable by the `LOWER` step, so `α = β` beside `α :> Integer` makes
    // `α` an `Integer`, which `β` then equals, rather than `α` the variable
    // `β`.
    let proper_lower = lang == Lang::Java
        && var
            .bounds
            .lower
            .iter()
            .any(|b| sess.is_ground(db, b.ty) && !matches!(b.ty.kind(db), TypeKind::Never));
    let equalities = preferring_proper(&var.bounds.equal);
    if let Some(eq) = equalities.first()
        && (sess.is_ground(db, *eq) || !proper_lower)
    {
        return Resolution::Solved(*eq);
    }
    let mut lowers = preferring_proper(&var.bounds.lower);
    // A Java lower bound of the null type, from `() -> null`, or of a body
    // that only throws, says nothing about the variable (JLS 15.27.3), so the
    // variable resolves from its other bounds, as javac's does.
    if lang == Lang::Java {
        lowers.retain(|t| !matches!(t.kind(db), TypeKind::Never));
    }
    // JLS 18.4: a `throws α` variable with no proper lower bound resolves to
    // `RuntimeException` when that is a subtype of each proper upper bound,
    // so a lambda that throws nothing checked makes the call throw nothing
    // checked. The null type is no such bound: `‹null → α›` reduces to true
    // (JLS 18.2.2), so vavr's `getOrElseThrow(x -> null)` throws nothing
    // checked.
    if lang == Lang::Java
        && var.throws
        && steps >= StepSet::All
        && !var
            .bounds
            .lower
            .iter()
            .any(|b| sess.is_ground(db, b.ty) && !matches!(b.ty.kind(db), TypeKind::Never))
        && let Some(runtime) =
            vlie_def::resolve_type_id_in_view(db, sess.view, "java.lang", "RuntimeException")
    {
        let runtime = Type::new(
            db,
            TypeKind::Applied {
                base: runtime,
                args: Box::new([]),
                outer: None,
            },
            Nullability::NotNull,
        );
        let mut checker = SubtypeChecker::new(db, sess.view);
        if var
            .bounds
            .upper
            .iter()
            .filter(|b| sess.is_ground(db, b.ty))
            .all(|b| checker.is_subtype(runtime, b.ty))
        {
            return Resolution::Solved(runtime);
        }
    }
    if steps >= StepSet::EqLower && !lowers.is_empty() {
        // A variable with proper lower bounds resolves to their lub
        // (JLS 18.4), the lub of JLS 4.10.4, taken over the whole set so the
        // order the bounds arrived in never changes it.
        // A type variable in a proper bound is one the inferred code
        // declares, a fixed type there, as for the glb below: `Iterator<T>`
        // is no `Iterator<CAP of ? extends T>`, so their lub is `Iterator<?
        // extends T>`, never one of the two.
        let mut rigid = rustc_hash::FxHashSet::default();
        for lower in &lowers {
            collect_type_variable_owners(db, *lower, &mut rigid);
        }
        let lub = SubtypeChecker::with_rigid(db, sess.view, rigid).jls_lub(&lowers);
        // javac errors rather than defaulting when the lub is unusable
        // (`NoUniqueMinimalInstanceExists`).
        if unusable(lub) {
            return Resolution::Failed;
        }
        // The lub leaves the null type out, but Kotlin's `null` is
        // `Nothing?`, whose lower bound makes the variable nullable:
        // `T :> Nothing?, T :> Int` resolves `T = Int?`.
        if lang == Lang::Kotlin
            && lowers.iter().any(|t| {
                matches!(t.kind(db), TypeKind::Never) && t.nullability(db) == Nullability::Nullable
            })
        {
            return Resolution::Solved(kotlin_nullable(db, sess.view, lub));
        }
        return Resolution::Solved(lub);
    }
    if steps >= StepSet::All
        && let Some(upper) = preferring_proper(&var.bounds.upper).first().copied()
    {
        // JLS 18.4: Java resolves to the glb of the proper upper bounds.
        // Kotlin keeps the first, its results unchanged by this decision
        // (ADR-0403).
        let resolved = if lang == Lang::Java {
            java_glb(db, sess.view, &preferring_proper(&var.bounds.upper))
        } else {
            upper
        };
        if unusable(resolved) {
            return Resolution::Failed;
        }
        return Resolution::Solved(resolved);
    }
    Resolution::NoBound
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
        // A literal that meets `null` takes its default type first.
        TypeKind::IntegerLiteral(constant) => {
            crate::subtype_checker::integer_literal::default_type(db, view, *constant)
        }
        _ => ty,
    };
    match ty.kind(db) {
        TypeKind::Error | TypeKind::Unit => ty,
        kind => Type::new(db, kind.clone(), Nullability::Nullable),
    }
}

/// The fresh capture `capture` resolves a variable to (JLS 5.1.10): bounded
/// above by a `? extends` wildcard's bound, or else by the declared bound or
/// `Object`, and below by a `? super` wildcard's bound. The capture is the
/// variable's own, so two variables never resolve to one capture.
fn captured_type<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: vlie_types::InferVarId,
    capture: &super::CaptureOf<'db>,
) -> Type<'db> {
    let object = || {
        vlie_def::resolve_type_id_in_view(db, sess.view, "java.lang", "Object").map_or_else(
            || Type::new_error(db),
            |base| {
                Type::new(
                    db,
                    TypeKind::Applied {
                        base,
                        args: Box::new([]),
                        outer: None,
                    },
                    Nullability::Unknown,
                )
            },
        )
    };
    let (upper, lower) = match &capture.wildcard {
        TypeArg::Covariant(t) => (sess.substitute(db, *t), None),
        TypeArg::Contravariant(t) => (
            capture.declared.unwrap_or_else(object),
            Some(sess.substitute(db, *t)),
        ),
        TypeArg::Star | TypeArg::Invariant(_) => (capture.declared.unwrap_or_else(object), None),
    };
    Type::new(
        db,
        TypeKind::Captured {
            owner: capture.owner,
            index: capture.index,
            upper,
            lower,
            site: vlie_types::CaptureSite::Resolution(var),
        },
        Nullability::Unknown,
    )
}

/// Adds to `owners` the owner of each type variable `t` names at any depth:
/// in a type argument, an array's element type, an intersection's part or a
/// capture's bounds.
fn collect_type_variable_owners<'db>(
    db: &'db dyn Db,
    t: Type<'db>,
    owners: &mut rustc_hash::FxHashSet<vlie_salsa::TypeId<'db>>,
) {
    match t.kind(db) {
        TypeKind::TypeParam { owner, .. } => {
            owners.insert(*owner);
        }
        TypeKind::Applied { args, outer, .. } => {
            for arg in args.iter() {
                if let TypeArg::Invariant(a) | TypeArg::Covariant(a) | TypeArg::Contravariant(a) =
                    arg
                {
                    collect_type_variable_owners(db, *a, owners);
                }
            }
            if let Some(outer) = outer {
                collect_type_variable_owners(db, *outer, owners);
            }
        }
        TypeKind::Array(element) => collect_type_variable_owners(db, *element, owners),
        TypeKind::Intersection(parts) => {
            for part in parts.iter() {
                collect_type_variable_owners(db, *part, owners);
            }
        }
        TypeKind::Captured { upper, lower, .. } => {
            collect_type_variable_owners(db, *upper, owners);
            if let Some(lower) = lower {
                collect_type_variable_owners(db, *lower, owners);
            }
        }
        _ => {}
    }
}

/// The greatest lower bound of `uppers` (JLS 5.1.10): each bound no other
/// bound is a subtype of, `Object` dropped beside any other, and an
/// intersection when more than one remains.
fn java_glb<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    uppers: &[Type<'db>],
) -> Type<'db> {
    // A type variable anywhere in proper bounds is one the inferred code
    // declares, a fixed type there (JLS 18.4): no other bound lies below it
    // through its own bound, and a wildcard such as `Box<?>` is not contained
    // by `Box<E>`, so `glb(Box<?>, Box<E>)` is `Box<E>` and `glb(B, T)` is `T`.
    let mut rigid = rustc_hash::FxHashSet::default();
    for upper in uppers {
        collect_type_variable_owners(db, *upper, &mut rigid);
    }
    let mut checker = SubtypeChecker::with_rigid(db, view, rigid);
    let mut minimal: Vec<Type<'db>> = Vec::new();
    for &candidate in uppers {
        if minimal.contains(&candidate) {
            continue;
        }
        if minimal
            .iter()
            .any(|&kept| checker.is_subtype(kept, candidate))
        {
            continue;
        }
        minimal.retain(|&kept| !checker.is_subtype(candidate, kept));
        minimal.push(candidate);
    }
    match minimal.as_slice() {
        [] => uppers[0],
        [only] => *only,
        _ => Type::new(
            db,
            TypeKind::Intersection(minimal.into_boxed_slice()),
            vlie_types::Nullability::NotNull,
        ),
    }
}

/// Which language's reduction rules apply. The structure of §18.2 reduction is
/// shared; the languages differ only in compatibility, in how a ground pair is
/// decided, and in whether a class's declaration-site variance relaxes its
/// type-argument containment.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Lang {
    /// JLS §18.2: compatibility boxes; ground checks ignore nullability.
    Java,
    /// K2: no boxing; ground checks keep nullability.
    Kotlin,
}

/// §18.2 reduction, shared by both policies; recursion goes through
/// `policy.reduce`, so a policy sees every constraint it produces.
///
/// A constraint with a variable on either side becomes a bound on that
/// variable. A ground one — neither side mentions an unfixed variable — is
/// decided whole by the subtype checker. Anything else is decomposed: supertype
/// projection and argument-wise containment for parameterized types (§18.2.3),
/// element-wise for arrays, parameter- and return-wise for function types.
pub(crate) fn reduce_with<'db>(
    policy: &dyn InferencePolicy<'db>,
    lang: Lang,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    c: Constraint<'db>,
    out: &mut Vec<(vlie_types::InferVarId, Bound<'db>)>,
) -> bool {
    // `Error` carries no information; constraining on it would let a missing
    // fact masquerade as a bound.
    if matches!(c.lhs.kind(db), TypeKind::Error) || matches!(c.rhs.kind(db), TypeKind::Error) {
        return true;
    }
    // JLS 18.2.2-18.2.4: `‹S = S›`, `‹S <: S›` and `‹S → S›` reduce to true.
    // A variable met with itself, which two equal parameterizations of one
    // nested variable give (`Map<α, β> = Map<String, β>`), bounds nothing:
    // recorded as `β = β`, it resolved the variable to itself.
    if c.lhs == c.rhs {
        return true;
    }

    let is_ground = sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);

    // §18.2.2 / §18.5.1: the null type is compatible with every reference
    // type, so an argument `null` says nothing about a variable — javac drops
    // the constraint rather than recording the null type as a lower bound. A
    // ground `null` is still checked below: it must not convert to a primitive.
    // Kotlin's `null` is `Nothing?`, a lower bound like any other: `Ok(null)`
    // infers `V = Nothing?`, and `listOf(1, null)` an `Int?` element.
    if lang == Lang::Java
        && !is_ground
        && matches!(c.lhs.kind(db), TypeKind::Never)
        && c.lhs.nullability(db) == Nullability::Nullable
    {
        return true;
    }

    // Compatibility is rewritten into subtyping or equality before anything
    // else looks at it. Java follows §18.2.2:
    //
    //   S primitive  →  ‹box(S) → T›
    //   T primitive  →  ‹S = box(T)›
    //   otherwise    →  ‹S <: T›
    //
    // Kotlin has no primitive/boxed split at the type level, so it is plain
    // subtyping. A ground pair is instead decided whole by assignability, which
    // for Java also covers widening and unboxing. javac's unchecked-conversion
    // case for raw types is not modeled.
    let c = if c.rel == Rel::Compatible && !is_ground {
        match (lang, c.lhs.kind(db), c.rhs.kind(db)) {
            (Lang::Java, TypeKind::Primitive(p), _) => {
                let lhs = crate::subtype_checker::primitives::boxed_type(*p, db, sess.view);
                return policy.reduce(db, sess, Constraint { lhs, ..c }, out);
            }
            (Lang::Java, _, TypeKind::Primitive(p)) => Constraint {
                rhs: crate::subtype_checker::primitives::boxed_type(*p, db, sess.view),
                rel: Rel::Equal,
                ..c
            },
            _ => Constraint {
                rel: Rel::Subtype,
                ..c
            },
        }
    } else {
        c
    };

    if let Some(holds) = reduce_nullable_variable(db, sess, c, out) {
        return holds;
    }

    if let Some(id) = sess.var_of(db, c.lhs) {
        // α REL T  →  α <: T (or α = T)
        let bound = match c.rel {
            Rel::Equal => Bound::equal(c.rhs, c.source),
            Rel::Subtype | Rel::Compatible => Bound::upper(c.rhs, c.source),
        };
        out.push((id, bound));
        return true;
    }
    // A Java lambda or method reference has no type of its own: against a
    // bare inference variable it is a poly expression with no target yet
    // (JLS 18.2.1, 18.5.2), so its function type bounds nothing, and the
    // variable takes what the rest of the system says. caffeine's `new
    // AtomicReference<>(TypesafeConfigurator::resolveConfig)` for an
    // `AtomicReference<ConfigSource>` took `V` as `(URI, ClassLoader) ->
    // Config` instead of `ConfigSource`.
    if lang == Lang::Java
        && matches!(c.lhs.kind(db), TypeKind::Function { .. })
        && sess.var_of(db, c.rhs).is_some()
    {
        return true;
    }
    if let Some(id) = sess.var_of(db, c.rhs) {
        // S REL α  →  S <: α (or α = S)
        let bound = match c.rel {
            Rel::Equal => Bound::equal(c.lhs, c.source),
            Rel::Subtype | Rel::Compatible => Bound::lower(c.lhs, c.source),
        };
        out.push((id, bound));
        return true;
    }

    // A constraint neither side of which mentions an unfixed variable is a
    // plain question for the subtype checker. Deciding it here, before any
    // structural decomposition, is what lets the arms below assume a variable
    // is involved — and so answer "no bound" for the shapes that need argument
    // capture, rather than a false contradiction.
    if is_ground {
        return match lang {
            Lang::Java => reduce_ground(db, sess.view, c),
            Lang::Kotlin => reduce_ground_kotlin(db, sess.view, c),
        };
    }

    // §18.2.4: a rigid type variable or capture is never equal to a class,
    // interface or array type.
    if c.rel == Rel::Equal
        && matches!(
            (c.lhs.kind(db), c.rhs.kind(db)),
            (
                TypeKind::TypeParam { .. } | TypeKind::Captured { .. },
                TypeKind::Applied { .. } | TypeKind::Array(_)
            ) | (
                TypeKind::Applied { .. } | TypeKind::Array(_),
                TypeKind::TypeParam { .. } | TypeKind::Captured { .. }
            )
        )
    {
        return false;
    }

    // §18.2.3: a declared type variable on the left of `S <: T` has only its
    // bounds as supertypes.
    if c.rel == Rel::Subtype
        && let TypeKind::TypeParam { owner, index } = c.lhs.kind(db)
        && matches!(
            c.rhs.kind(db),
            TypeKind::Applied { .. } | TypeKind::Array(_)
        )
    {
        return reduce_type_variable(policy, db, sess, *owner, *index, c, out);
    }

    // §18.2.3: no class, interface, or array type is a subtype of a declared
    // (rigid) type variable (inference variables were already intercepted via
    // `sess.var_of` above).
    if c.rel == Rel::Subtype
        && matches!(
            c.lhs.kind(db),
            TypeKind::Applied { .. } | TypeKind::Array(_)
        )
        && matches!(c.rhs.kind(db), TypeKind::TypeParam { .. })
    {
        return false;
    }

    // §18.2.3 for a capture (JLS 5.1.10): it lies below what its upper bound
    // lies below, and above only its lower bound and what lies below that.
    if c.rel == Rel::Subtype {
        if let TypeKind::Captured { upper, .. } = c.lhs.kind(db) {
            let upper = c.lhs.captured_upper(db).unwrap_or(*upper);
            return policy.reduce(db, sess, Constraint { lhs: upper, ..c }, out);
        }
        if let TypeKind::Captured { lower, .. } = c.rhs.kind(db) {
            return match lower {
                Some(lower) => policy.reduce(db, sess, Constraint { rhs: *lower, ..c }, out),
                None => false,
            };
        }
    }

    // A raw type's supertypes are erased (JLS 4.8), so it meets a
    // parameterization of one of their classes only by an unchecked
    // conversion, which javac's incorporation allows (`isSubtypeUnchecked`
    // under `IS_SUBTYPE`) and which bounds no variable: jenkins's
    // `getDescriptorList(JobProperty.class)` with a raw `JobProperty` meets
    // `T extends Describable<T>`.
    if c.rel == Rel::Subtype
        && let (TypeKind::Applied { base: lb, .. }, TypeKind::Applied { base: rb, args, .. }) =
            (c.lhs.kind(db), c.rhs.kind(db))
        && !args.is_empty()
        && crate::supertypes::is_raw_class_type(db, sess.view, c.lhs)
    {
        return SubtypeChecker::new(db, sess.view).is_subtype(raw(db, *lb), raw(db, *rb));
    }

    match (c.lhs.kind(db), c.rhs.kind(db)) {
        // §18.2.3: `S <: G<T1..Tn>`, where `S` is not itself a
        // parameterization of `G`, reduces against the supertype of `S` that
        // is. This is the commonest constraint a generic call produces — an
        // `ArrayList<String>` argument for a `List<T>` parameter.
        // JVM mapped types: `kotlin.collections.List` and `java.util.List`
        // are the same type under two names, so a constraint relating them
        // must decompose their arguments rather than fall to the nominal
        // check below. Without it a Kotlin target never informed a
        // Java-declared generic call — `val a: List<String> = anyList()`
        // left `T` uninformed and inferred `List<error>`.
        (
            TypeKind::Applied {
                base: lb, args: la, ..
            },
            TypeKind::Applied {
                base: rb, args: ra, ..
            },
        ) if lb != rb
            && la.len() == ra.len()
            && vlie_def::same_mapped_type(db, sess.view.target_platform(db), *lb, *rb) =>
        {
            // `MutableList<Dog> <: List<α>` reduces at `List<out E>`'s
            // parameter, the class the subtype checker's comparison reads.
            let owner = variance_owner(db, sess.view.target_platform(db), *lb, *rb);
            la.iter().zip(ra.iter()).enumerate().all(|(i, (l, r))| {
                reduce_type_argument(
                    policy,
                    lang,
                    db,
                    sess,
                    (owner, i),
                    l,
                    r,
                    c.rel,
                    c.source,
                    out,
                )
            })
        }
        (TypeKind::Applied { base: lb, .. }, TypeKind::Applied { base: rb, .. })
            if lb != rb && c.rel == Rel::Subtype =>
        {
            let platform = sess.view.target_platform(db);
            let supertypes = crate::parameterized_supertypes(db, sess.view, c.lhs);
            let of_class = |same: &dyn Fn(vlie_salsa::TypeId<'db>) -> bool| {
                supertypes
                    .iter()
                    .copied()
                    .find(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if same(*base)))
            };
            // A Kotlin `MutableList` is a Java `Collection` under its other
            // name.
            let projected = of_class(&|base| base == *rb)
                .or_else(|| of_class(&|base| vlie_def::same_mapped_type(db, platform, base, *rb)));
            match projected {
                Some(lhs) => policy.reduce(db, sess, Constraint { lhs, ..c }, out),
                // No parameterization of `T`'s class among `S`'s supertypes:
                // JLS reduces to `false`. Whether that class is a supertype at
                // all is the subtype checker's nominal answer — the one a
                // proper pair gets — which absorbs a supertype chain the
                // classpath left unresolved rather than manufacturing a
                // contradiction from it (invariant 1). Answering "no
                // information" instead made an unrelated class look
                // applicable (`Iterator` for `ofAll(Stream<? extends T>)`)
                // once applicability ran on the engine.
                None => SubtypeChecker::new(db, sess.view).is_subtype(raw(db, *lb), raw(db, *rb)),
            }
        }
        // §18.2.3 has no rule for `S = G<...>` when `S` is not itself a
        // parameterization of `G` — equality between two different declared
        // generic bases can only ever hold both ways at once, so it reduces
        // through the same nominal check as the `Subtype` case, in both
        // directions. Left as "no information" instead, an equality this can
        // never satisfy was silently deferred and never revisited: a `List`
        // argument's own `PartialFunction<Integer, T>` supertype (`Seq`'s own
        // indexing) made `List<Month>` look like a `Function1<Integer,
        // List<T2>>` for any `T2` at all, because nothing ever checked that
        // the two return positions — `Month` and `List<T2>` — could be equal.
        (TypeKind::Applied { base: lb, .. }, TypeKind::Applied { base: rb, .. })
            if lb != rb && c.rel == Rel::Equal =>
        {
            let mut checker = SubtypeChecker::new(db, sess.view);
            checker.is_subtype(raw(db, *lb), raw(db, *rb))
                && checker.is_subtype(raw(db, *rb), raw(db, *lb))
        }
        (
            TypeKind::Applied {
                base: lb,
                args: la,
                outer: lo,
            },
            TypeKind::Applied {
                base: rb,
                args: ra,
                outer: ro,
            },
        ) if lb == rb && la.len() == ra.len() => {
            // `Outer<A>.Inner<X>` against `Outer<B>.Inner<Y>` relates both
            // levels: the inner class's own arguments and the enclosing type's.
            la.iter().zip(ra.iter()).enumerate().all(|(i, (l, r))| {
                reduce_type_argument(policy, lang, db, sess, (*lb, i), l, r, c.rel, c.source, out)
            }) && match (lo, ro) {
                (Some(lo), Some(ro)) => policy.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs: *lo,
                        rhs: *ro,
                        ..c
                    },
                    out,
                ),
                _ => true,
            }
        }
        // JLS §4.10.3 & §18.2.3: array covariance applies only to reference
        // element types. A primitive array (`double[]`, `int[]`, …) is never a
        // subtype of or equal to `T[]` or a different primitive array.
        (TypeKind::Array(le), TypeKind::Array(re)) => {
            if matches!(le.kind(db), TypeKind::Primitive(_))
                || matches!(re.kind(db), TypeKind::Primitive(_))
            {
                le.kind(db) == re.kind(db)
            } else {
                policy.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs: *le,
                        rhs: *re,
                        ..c
                    },
                    out,
                )
            }
        }
        // §4.10.3: an array type's direct class/interface supertypes are only
        // `java.lang.Object`, `java.lang.Cloneable`, and `java.io.Serializable`
        // (and `kotlin.Any` in Kotlin). No class or interface type is a subtype
        // of or equal to an array type, and no array type is equal to any class
        // or interface type or a subtype of any other class or interface
        // (whether generic or non-generic, BUG-1014).
        (TypeKind::Applied { .. }, TypeKind::Array(_))
            if matches!(c.rel, Rel::Subtype | Rel::Equal) =>
        {
            false
        }
        (TypeKind::Array(_), TypeKind::Applied { .. }) if c.rel == Rel::Equal => false,
        (TypeKind::Array(_), TypeKind::Applied { base, .. }) if c.rel == Rel::Subtype => {
            let fqn = base.fqn(db);
            fqn.class_path.len() == 1
                && match (fqn.package.as_str(), fqn.class_path[0].as_str()) {
                    ("java.lang", "Object" | "Cloneable") | ("java.io", "Serializable") => true,
                    ("kotlin", "Any") if lang == Lang::Kotlin => true,
                    _ => false,
                }
        }
        // Two function types with as many inputs reduce part by part. A
        // Kotlin extension function type's receiver is its first input, so
        // `A.(B) -> C` meets `(A, B) -> C`, as `check_function_subtype` reads
        // them; Java has no receiver. A `suspend` function type and a plain
        // one are unrelated: Kotlin converts only an argument, before it is
        // constrained.
        //
        // Under equality, as between two invariant type arguments, every part
        // is equal. Under subtyping this is §18.2.1 for a lambda that is
        // already typed: contravariant in the inputs, covariant (by
        // compatibility, so boxing) in the result. This is how a lambda's
        // return type reaches a variable in the callee's return position
        // (`<R> map(Function<T, R>)`'s `R`).
        (
            TypeKind::Function {
                receiver: lr,
                params: lp,
                ret: lret,
                suspend: ls,
            },
            TypeKind::Function {
                receiver: rr,
                params: rp,
                ret: rret,
                suspend: rs,
            },
        ) if matches!(c.rel, Rel::Subtype | Rel::Equal)
            && lr.iter().count() + lp.len() == rr.iter().count() + rp.len() =>
        {
            if ls != rs {
                return false;
            }
            let source = c.source;
            let equal = c.rel == Rel::Equal;
            let input_rel = if equal { Rel::Equal } else { Rel::Compatible };
            let mut pairs: Vec<(Type<'db>, Type<'db>, Rel)> = Vec::with_capacity(lp.len() + 2);
            // §15.27.3: an explicitly-typed lambda parameter (and, by the
            // same rule, a method reference's own declared parameter) is
            // compatible with the function type's corresponding parameter
            // when one of the two is primitive and the other its boxed
            // wrapper — `(int x) -> …` implements `Function<Integer, R>`,
            // and `PrimeNumbers::factorization`'s own `long` parameter
            // implements `Function<? super Integer, R>` the same way,
            // Integer widening to `long` after unboxing. Plain subtyping
            // rejected `Integer <: int` outright and failed the constraint
            // system before it ever reached the return position.
            pairs.extend(
                rr.iter()
                    .chain(rp)
                    .copied()
                    .zip(lr.iter().chain(lp).copied())
                    .map(|(r, l)| (r, l, input_rel)),
            );
            // A `Unit`/`void` result accepts any lambda body: Kotlin coerces
            // the lambda's last expression to `Unit`, and a Java expression
            // lambda is void-compatible when its body is a statement
            // expression (§15.27.3). Neither says anything about the body's type.
            //
            // §18.2.1: an explicit lambda's own body is compatible with the
            // function type's return, not merely a subtype of it — boxing
            // allowed, as an assignment context would. Plain subtyping here
            // recorded a `boolean` body's return as an unboxed lower bound,
            // which javac never does, and a primitive lower bound then fails
            // resolution outright.
            // A Java lambda or method reference returned by a lambda is no
            // type of its own: against a result that is still an inference
            // variable it is a poly expression with no target yet, which
            // bounds nothing (JLS 18.2.1, 15.12.2.2: it is not pertinent to
            // applicability), so spring's `registerBean("int",
            // SmartInitializingSingleton.class, () -> () -> { throw ...; })`
            // takes `T` from the class literal alone.
            let nested_functional = lang == Lang::Java
                && matches!(lret.kind(db), TypeKind::Function { .. })
                && !sess.is_ground(db, *rret);
            if equal {
                pairs.push((*lret, *rret, Rel::Equal));
            } else if !matches!(rret.kind(db), TypeKind::Unit) && !nested_functional {
                pairs.push((*lret, *rret, Rel::Compatible));
            }
            pairs.into_iter().all(|(lhs, rhs, rel)| {
                policy.reduce(
                    db,
                    sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source,
                    },
                    out,
                )
            })
        }
        // §18.2.3: `S <: I1 & .. & In` reduces to `S <: Ii` for every `i`, so
        // eclipse-collections' `HashBag.newBag()` against a
        // `Bag<String> & Collection<String>` target takes `String` from both.
        // §18.2.3: `I1 & .. & In <: T` holds through a component that is a
        // subtype of `T`'s class; javac's `asSuper` takes the first one that
        // is, and with none the constraint is false, so guava's
        // `CacheLoader.from((Function<Object, Object> & Serializable) k -> k)`
        // leaves `from(Supplier<V>)` inapplicable.
        (TypeKind::Intersection(parts), TypeKind::Applied { base: rb, .. })
            if c.rel == Rel::Subtype =>
        {
            let mut checker = SubtypeChecker::new(db, sess.view);
            let through = parts.iter().copied().find(|part| match part.kind(db) {
                TypeKind::Applied { base, .. } => {
                    base == rb || checker.is_subtype(raw(db, *base), raw(db, *rb))
                }
                _ => false,
            });
            match through {
                Some(lhs) => policy.reduce(db, sess, Constraint { lhs, ..c }, out),
                // A component that isn't a class type, a type variable say,
                // may still reach `T`; only an all-class intersection is
                // decided here.
                None => !parts
                    .iter()
                    .all(|p| matches!(p.kind(db), TypeKind::Applied { .. })),
            }
        }
        (_, TypeKind::Intersection(parts)) if c.rel == Rel::Subtype => parts
            .iter()
            .all(|part| policy.reduce(db, sess, Constraint { rhs: *part, ..c }, out)),
        // Mentions an unfixed variable but does not decompose: it is revisited
        // once incorporation or fixing has made it ground.
        _ => true,
    }
}

/// §18.2.3 containment for the arguments at one position of two
/// parameterizations of the same class, or of a JVM mapped-type pair: `l <= r`
/// under subtyping, `l = r` under equality. Only reached when a variable is
/// involved — ground pairs are decided whole. `param` is the class and index of
/// the type parameter the two arguments stand for; for a mapped pair, the
/// class [`variance_owner`] names.
///
/// In Kotlin, a bare argument under subtyping first takes the parameter's
/// declaration-site variance, as the subtype checker's nominal comparison
/// does: with `class Producer<out T>`, `Producer<Cat> <: Producer<α>` gives
/// `Cat <: α`, and with `class Consumer<in T>`, `Consumer<Animal> <:
/// Consumer<α>` gives `α <: Animal`. Under equality, and for an invariant
/// parameter, a bare pair stays an equality. Java has no declaration-site
/// variance — javac reads a Kotlin `Producer<out T>` as an invariant
/// `Producer<T>` — so a Java bare pair is an equality whatever the class
/// declares, as JLS 18.2.3 states.
#[expect(
    clippy::too_many_arguments,
    reason = "parameters not yet grouped; #865"
)]
fn reduce_type_argument<'db>(
    policy: &dyn InferencePolicy<'db>,
    lang: Lang,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    param: (vlie_salsa::TypeId<'db>, usize),
    l: &TypeArg<'db>,
    r: &TypeArg<'db>,
    rel: Rel,
    source: BoundSource,
    out: &mut Vec<(vlie_types::InferVarId, Bound<'db>)>,
) -> bool {
    use TypeArg::{Contravariant, Covariant, Invariant, Star};
    let promoted;
    let (l, r) = if lang == Lang::Kotlin
        && rel == Rel::Subtype
        && (matches!(l, Invariant(_)) || matches!(r, Invariant(_)))
    {
        let declared = vlie_hir::class_type_params(db, sess.view, param.0)
            .get(param.1)
            .map(|tp| tp.variance);
        promoted = (
            promote_by_declared_variance(declared, l),
            promote_by_declared_variance(declared, r),
        );
        (&promoted.0, &promoted.1)
    } else {
        (l, r)
    };
    let (lhs, rhs, rel) = match (l, r) {
        // `? extends T` contains a `?` only when the capture's upper bound,
        // the parameter's declared bound, is a subtype of `T`. Only the
        // bound's class is checked, so this records no bound and rejects
        // only a `T` whose class the bound never reaches. Applied only when
        // the session decides applicability (`solve_for_applicability`).
        (Star, Covariant(t)) if rel == Rel::Subtype && sess.capture_star_arguments => {
            return SubtypeChecker::new(db, sess.view)
                .star_within_upper_bound(param.0, param.1, *t);
        }
        // A declared wildcard compared with another method's parameter
        // (JLS 18.5.4) is contained by no type: `‹? <= α›` and `‹? = α›` are
        // false (JLS 18.2.3, 18.2.4), so `assertThat(Map<?, ?>)` is no more
        // specific than `<K, V> assertThat(Map<K, V>)`, as javac's
        // `Resolve.MostSpecificCheck` finds.
        (Star | Covariant(_) | Contravariant(_), Invariant(_)) if sess.uncaptured_wildcards => {
            return false;
        }
        // Otherwise a `?` on either side needs capture to say anything about
        // a variable, and a `?` parameter constrains nothing.
        (Star, _) | (_, Star) => return true,
        // `List<S>` is a `List<T>` only when `S = T`.
        (Invariant(s), Invariant(t)) => (*s, *t, Rel::Equal),
        // Under equality both arguments must be the same kind of wildcard.
        (Covariant(s), Covariant(t)) | (Contravariant(s), Contravariant(t))
            if rel == Rel::Equal =>
        {
            (*s, *t, Rel::Equal)
        }
        _ if rel == Rel::Equal => return true,
        // `? extends T` contains both `S` and `? extends S` when `S <: T`.
        (Invariant(s) | Covariant(s), Covariant(t)) => (*s, *t, Rel::Subtype),
        // `? super T` contains both `S` and `? super S` when `T <: S`.
        (Invariant(s) | Contravariant(s), Contravariant(t)) => (*t, *s, Rel::Subtype),
        // An argument reaches the system captured (`walk::solve`), and a
        // return type through its capture bound, so a `? extends S` meets an
        // invariant variable position here only in a bound incorporation
        // derived, such as a lub's `List<? extends Number>` below `List<α>`.
        // javac captures that side within subtyping; this projects the capture
        // to its upper bound, `α = S`, so it doesn't tell two captures of one
        // wildcard type apart.
        (Covariant(s), Invariant(t)) => (*s, *t, Rel::Equal),
        // The remaining mixes (`? super` for an invariant position, `? extends`
        // against `? super` and back) either need a real capture or are not
        // containments at all; neither may invent a bound.
        _ => return true,
    };
    policy.reduce(
        db,
        sess,
        Constraint {
            lhs,
            rhs,
            rel,
            source,
        },
        out,
    )
}

/// §18.2.3 with a type variable `S` — a declared type parameter, not a
/// variable of this problem — on the left of `S <: T`, `T` a class or array
/// type that still mentions a variable: `S`'s supertypes are its declared
/// bounds, so the bound that has `T`'s class among its supertypes is reduced
/// against `T` (`SPC-0580`, "Type variables in reduction (JLS 18.2.3)").
///
/// An unbounded `S` has only the top class above it, so it is `false` against
/// any other class and every array type — `of(T[])` can never take a bare
/// `U`, which is what makes it more specific than `of(T)`. When no bound is a
/// parameterization of `T`'s class, whether any of them is a subtype of it at
/// all is the subtype checker's nominal answer, the one a proper pair gets.
/// Nothing is decided by an owner whose bounds cannot be read, or by a bound
/// the declaration could not resolve (invariant 1).
fn reduce_type_variable<'db>(
    policy: &dyn InferencePolicy<'db>,
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
    c: Constraint<'db>,
    out: &mut Vec<(vlie_types::InferVarId, Bound<'db>)>,
) -> bool {
    if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error) {
        return true;
    }
    let Some(declared) = vlie_hir::class_type_params(db, sess.view, owner)
        .get(usize::from(index))
        .map(|tp| tp.bounds.len())
    else {
        return true;
    };
    let ids = crate::declared_bounds::type_param_bound_classes(db, sess.view, owner, index);
    let vars = crate::declared_bounds::type_param_bound_siblings(db, sess.view, owner, index);
    if ids.len() + vars.len() < declared {
        return true;
    }
    // A bound that is itself a type variable (`<T, U extends T>`): `S`'s
    // supertypes are that variable's.
    if let Some(v) = vars.first() {
        let lhs = Type::new(
            db,
            TypeKind::TypeParam { owner, index: *v },
            c.lhs.nullability(db),
        );
        return policy.reduce(db, sess, Constraint { lhs, ..c }, out);
    }
    let TypeKind::Applied { base: target, .. } = c.rhs.kind(db) else {
        // No declared bound of a type variable is an array type.
        return false;
    };
    if ids.is_empty() {
        return is_top_class(db, *target);
    }
    // The bounds with their own arguments, so `T <: Tr<α>` for `<A, T extends
    // Tr<A>>` gives `α = A`: a raw bound would say nothing of `α`.
    let bounds: Vec<Type<'db>> =
        crate::declared_bounds::declared_bound_types(db, sess.view, owner, index)
            .filter(|typed| typed.len() == ids.len())
            .unwrap_or_else(|| ids.iter().map(|b| raw(db, *b)).collect());
    let reaching = bounds.into_iter().find(|bound| {
        matches!(bound.kind(db), TypeKind::Applied { base, .. } if base == target)
            || crate::parameterized_supertypes(db, sess.view, *bound)
                .iter()
                .any(|s| matches!(s.kind(db), TypeKind::Applied { base, .. } if base == target))
    });
    match reaching {
        Some(bound) => policy.reduce(db, sess, Constraint { lhs: bound, ..c }, out),
        // No bound is a parameterization of `T`'s class: whether any of them
        // is a subtype of it at all is the subtype checker's nominal answer,
        // the one a proper pair gets. Answering "no information" instead made
        // a variable bounded only by `Object` look like an `Iterable`, so
        // `assertThat(T)` and `assertThat(Iterable<? extends E>)` were each
        // more specific than the other.
        None => {
            let mut checker = SubtypeChecker::new(db, sess.view);
            ids.iter()
                .any(|bound| checker.is_subtype(raw(db, *bound), raw(db, *target)))
        }
    }
}

/// Whether `tid` is the top class every reference type has as a supertype:
/// `java.lang.Object`, or Kotlin's `Any`.
fn is_top_class<'db>(db: &'db dyn Db, tid: vlie_salsa::TypeId<'db>) -> bool {
    let fqn = tid.fqn(db);
    let is = |package: &str, name: &str| {
        fqn.package.as_str() == package
            && fqn.class_path.len() == 1
            && fqn.class_path[0].as_str() == name
    };
    is("java.lang", "Object") || is("kotlin", "Any")
}

/// Whether `t` is a type parameter whose declared bounds cannot be read: its
/// owner is a synthetic, `Error`-origin placeholder with no declaration behind
/// it, a method's of a class whose members can't be read. A function's own
/// type parameters are owned by a location-keyed origin whose bounds are
/// read, a local or anonymous class method's too (ADR-0651). Whether such a
/// type is a subtype of
/// anything is not a known fact, so a
/// ground check on it answers "holds" (invariant 1) rather than manufacturing
/// a contradiction out of missing information.
fn has_unreadable_bounds<'db>(db: &'db dyn Db, t: Type<'db>) -> bool {
    matches!(
        t.kind(db),
        TypeKind::TypeParam { owner, .. } if matches!(owner.origin(db), vlie_salsa::DeclOrigin::Error)
    )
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
    out: &mut Vec<(vlie_types::InferVarId, Bound<'db>)>,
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
            || matches!(
                t.kind(db),
                TypeKind::TypeParam { .. } | TypeKind::InferVar { .. }
            )
    };
    let non_null = |t: Type<'db>| Type::new(db, t.kind(db).clone(), Nullability::NotNull);
    // Two nullable variables relate as the variables do.
    if let (Some(a), Some(b)) = (lhs, rhs) {
        let b = sess.var_type(db, b);
        out.push((
            a,
            match c.rel {
                Rel::Equal => Bound::equal(b, c.source),
                Rel::Subtype | Rel::Compatible => Bound::upper(b, c.source),
            },
        ));
        return Some(true);
    }
    if let Some(var) = lhs {
        if !takes_null(c.rhs) {
            return Some(false);
        }
        match sess.var_of(db, c.rhs) {
            Some(above) => out.push((above, Bound::lower(c.lhs, c.source))),
            None => out.push((var, Bound::upper(c.rhs, c.source))),
        }
        if c.rel == Rel::Equal {
            out.push((var, Bound::lower(non_null(c.rhs), c.source)));
        }
    }
    if let Some(var) = rhs {
        if c.rel == Rel::Equal {
            if !takes_null(c.lhs) {
                return Some(false);
            }
            match sess.var_of(db, c.lhs) {
                Some(above) => out.push((above, Bound::lower(c.rhs, c.source))),
                None => out.push((var, Bound::upper(c.lhs, c.source))),
            }
        }
        out.push((var, Bound::lower(non_null(c.lhs), c.source)));
    }
    Some(true)
}

/// Decide a ground constraint under Kotlin's rules: nullability is part of the
/// question, so both sides are compared as they are.
fn reduce_ground_kotlin<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    c: Constraint<'db>,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let mut checker = SubtypeChecker::new(db, view);
    // A platform type `T!` is any type from `T` to `T?`, so it is a subtype
    // of what its lower bound `T` is one of.
    let lower = |t: Type<'db>| {
        if t.nullability(db) == Nullability::Unknown {
            Type::new(db, t.kind(db).clone(), Nullability::NotNull)
        } else {
            t
        }
    };
    let mut is_subtype = |sub: Type<'db>, sup: Type<'db>| checker.is_subtype(lower(sub), sup);
    match c.rel {
        Rel::Subtype => is_subtype(c.lhs, c.rhs),
        Rel::Equal => is_subtype(c.lhs, c.rhs) && is_subtype(c.rhs, c.lhs),
        Rel::Compatible => checker.is_assignable(c.lhs, c.rhs),
    }
}

/// Decide a ground constraint — neither side mentions an unfixed variable —
/// with the subtype checker. One that does not hold is a `false` bound.
///
/// Both sides are compared with their nullness removed at every depth: the
/// top level, each type argument, wildcard bound, array element and
/// intersection component (REQ-5850). javac's subtyping never reads a type-use
/// annotation, and Java has one nullness diagnostic, which this is not, so a
/// `Supplier<@Nullable String>` meeting a `Supplier<String>`, or a `String[]`
/// meeting one whose element is not-null, must not make a whole system
/// inconsistent over nothing. The null type keeps its own nullability, so it
/// still does not convert to a primitive.
fn reduce_ground<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    c: Constraint<'db>,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let (l, r) = (
        c.lhs.with_nullability_stripped(db),
        c.rhs.with_nullability_stripped(db),
    );
    let mut checker = SubtypeChecker::new(db, view);
    match c.rel {
        Rel::Subtype => checker.is_subtype(l, r),
        Rel::Equal => {
            // In a proper equality the caller's variables are fixed, even
            // inside an invariant argument, and each is one type of its own:
            // neither Cursor<X> and Cursor<Cursor<X>> nor Cursor<X> and
            // Cursor<Y> for distinct X and Y are one instantiation of the
            // same inference variable (JLS 18.2.4, 4.10.2).
            let mut owners = rustc_hash::FxHashSet::default();
            collect_type_variable_owners(db, l, &mut owners);
            collect_type_variable_owners(db, r, &mut owners);
            let mut rigid = SubtypeChecker::with_distinct_rigid(db, view, owners);
            rigid.is_subtype(l, r) && rigid.is_subtype(r, l)
        }
        // §18.2.2: two proper types are compatible when `S` converts to `T` in
        // a loose invocation context — subtyping, widening, boxing, unboxing.
        Rel::Compatible => checker.is_assignable(l, r),
    }
}

/// Whether the open variable `from` reaches `to` through the bounds of open
/// variables (javac's `BOUND` edges).
fn depends_on<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    from: vlie_types::InferVarId,
    to: vlie_types::InferVarId,
) -> bool {
    let mut seen = vec![from];
    let mut work = vec![from];
    while let Some(v) = work.pop() {
        let Some(var) = sess.var(v) else {
            continue;
        };
        if var.instantiation.is_some() {
            continue;
        }
        for b in var.bounds.all() {
            for o in sess.vars_in(db, b.ty) {
                if o == to {
                    return true;
                }
                if !seen.contains(&o) {
                    seen.push(o);
                    work.push(o);
                }
            }
        }
    }
    false
}

/// `t` with each type argument that mentions a variable of `group`, fresh
/// type variables of one capture step, read as the upward projection of
/// that variable (JLS 4.10.5): `? extends` its upper bound, itself with the
/// group's variables as `?`, when `expand` allows a level and the bound
/// isn't `Object`, and `?` otherwise. `List<Z>` for `Z extends List<Z>` is a
/// `List<? extends List<?>>`, which a cast to `List<String>` can't reach.
fn project_fresh<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    t: Type<'db>,
    group: &[vlie_types::InferVarId],
    expand: bool,
) -> Type<'db> {
    let projection = |x: Type<'db>| -> TypeArg<'db> {
        let bound = sess
            .var_of(db, x)
            .filter(|_| expand)
            .and_then(|o| sess.var(o))
            .and_then(|o| o.bounds.upper.first().map(|b| b.ty))
            .filter(|b| !b.is_bare(db, WellKnownType::JavaLangObject));
        match bound {
            Some(b) => TypeArg::Covariant(project_fresh(db, sess, b, group, false)),
            None => TypeArg::Star,
        }
    };
    match t.kind(db) {
        TypeKind::Applied { base, args, outer } => {
            let args: Box<[TypeArg<'db>]> = args
                .iter()
                .map(|a| match a {
                    TypeArg::Invariant(x) | TypeArg::Covariant(x) | TypeArg::Contravariant(x)
                        if group.iter().any(|o| sess.mentions(db, *x, *o)) =>
                    {
                        projection(*x)
                    }
                    other => other.clone(),
                })
                .collect();
            Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args,
                    outer: *outer,
                },
                t.nullability(db),
            )
        }
        TypeKind::Intersection(parts) => Type::new(
            db,
            TypeKind::Intersection(
                parts
                    .iter()
                    .map(|p| project_fresh(db, sess, *p, group, expand))
                    .collect(),
            ),
            t.nullability(db),
        ),
        _ => t,
    }
}

/// The strongly connected component of each node of the graph whose edges
/// `depends` lists per node, as a component number per node (Tarjan's
/// algorithm). Two nodes share a number exactly when each reaches the other.
fn strongly_connected_components(depends: &[Vec<usize>]) -> Vec<usize> {
    struct Walk<'a> {
        depends: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        next_index: usize,
        component: Vec<usize>,
        next_component: usize,
    }
    impl Walk<'_> {
        fn visit(&mut self, v: usize) {
            self.index[v] = Some(self.next_index);
            self.low[v] = self.next_index;
            self.next_index += 1;
            self.stack.push(v);
            self.on_stack[v] = true;
            for &w in &self.depends[v] {
                match self.index[w] {
                    None => {
                        self.visit(w);
                        self.low[v] = self.low[v].min(self.low[w]);
                    }
                    Some(index) if self.on_stack[w] => self.low[v] = self.low[v].min(index),
                    Some(_) => {}
                }
            }
            if Some(self.low[v]) == self.index[v] {
                while let Some(w) = self.stack.pop() {
                    self.on_stack[w] = false;
                    self.component[w] = self.next_component;
                    if w == v {
                        break;
                    }
                }
                self.next_component += 1;
            }
        }
    }
    let n = depends.len();
    let mut walk = Walk {
        depends,
        index: vec![None; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        next_index: 0,
        component: vec![0; n],
        next_component: 0,
    };
    for v in 0..n {
        if walk.index[v].is_none() {
            walk.visit(v);
        }
    }
    walk.component
}

/// The raw `Applied` type for `base`: no type arguments.
fn raw<'db>(db: &'db dyn Db, base: vlie_salsa::TypeId<'db>) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([]),
            outer: None,
        },
        vlie_types::Nullability::NotNull,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::InferVarFlavour;

    fn tid<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]))
    }

    #[test]
    fn a_constraint_with_a_variable_on_the_left_becomes_an_upper_bound() {
        // `α <: Foo` is an upper bound on α; the orientation is what makes
        // §18.4's LOWER/UPPER steps pick the right side, and reversing it
        // would make every declared bound behave as a lower bound.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let foo = raw(db, tid(db, "Foo"));
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: sess.var_type(db, a),
                rhs: foo,
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, a);
        assert_eq!(out[0].1.kind, super::super::BoundKind::Upper);
        assert_eq!(out[0].1.ty, foo);
    }

    #[test]
    fn a_constraint_with_a_variable_on_the_right_becomes_a_lower_bound() {
        // `Foo <: α` is a *lower* bound. Together with the test above this
        // pins both directions of §18.2's variable case.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let foo = raw(db, tid(db, "Foo"));
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: foo,
                rhs: sess.var_type(db, a),
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert_eq!(out[0].1.kind, super::super::BoundKind::Lower);
    }

    #[test]
    fn matching_parameterizations_reduce_their_arguments_invariantly() {
        // §18.2.3: `Box<α>` vs `Box<Foo>` gives `α = Foo`, not `α <: Foo`.
        // Reducing type arguments by subtyping instead would accept
        // `Box<Dog>` where `Box<Animal>` is required.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let foo = raw(db, tid(db, "Foo"));
        let boxid = tid(db, "Box");
        fn boxed<'db>(db: &'db dyn Db, boxid: TypeId<'db>, arg: Type<'db>) -> Type<'db> {
            Type::new(
                db,
                TypeKind::Applied {
                    base: boxid,
                    args: Box::new([TypeArg::Invariant(arg)]),
                    outer: None,
                },
                vlie_types::Nullability::NotNull,
            )
        }
        let var_ty = sess.var_type(db, a);
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: boxed(db, boxid, var_ty),
                rhs: boxed(db, boxid, foo),
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].1.kind, super::super::BoundKind::Equal);
    }

    #[test]
    fn an_error_operand_contributes_no_bound() {
        // `Error` means "missing fact". Recording a bound from it would let an
        // unresolved expression pin a type parameter, which is exactly how the
        // structural matcher produced confident wrong answers.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: sess.var_type(db, a),
                rhs: Type::new_error(db),
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn an_equality_bound_wins_over_a_lower_bound() {
        // §18.4 order: EQ before LOWER before UPPER. A variable with both an
        // equality and a lower bound must take the equality.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let foo = raw(db, tid(db, "Foo"));
        let bar = raw(db, tid(db, "Bar"));
        sess.push_bound(a, Bound::lower(bar, BoundSource::Argument(0)));
        sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(1)));
        sess.incorporate(db, &JavaPolicy);
        match JavaPolicy.resolve(db, &sess, sess.var(a).unwrap(), StepSet::All) {
            Resolution::Solved(t) => assert_eq!(t, foo.with_platform_nullability(db)),
            other => panic!("expected the equality bound to win, got {other:?}"),
        }
    }

    #[test]
    fn a_variable_with_no_bounds_reports_no_bound_not_a_default() {
        // The whole point of invariant 1: an uninformed variable must not
        // silently become `Object`. The engine reports `NoBound` and lets the
        // caller decide, rather than fabricating a type.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        assert!(matches!(
            JavaPolicy.resolve(db, &sess, sess.var(a).unwrap(), StepSet::All),
            Resolution::NoBound
        ));
    }

    fn applied<'db>(
        db: &'db dyn Db,
        base: TypeId<'db>,
        args: Vec<TypeArg<'db>>,
        nullability: vlie_types::Nullability,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into_boxed_slice(),
                outer: None,
            },
            nullability,
        )
    }

    #[test]
    fn a_subclass_argument_reduces_against_its_parameterization_of_the_parameter_class() {
        // §18.2.3: `Crate<Foo> <: Box<α>` projects `Crate<Foo>` onto its own
        // supertype `Box<Foo>`, then gives `α = Foo`. Without the projection
        // the two bases never matched, and the commonest constraint a generic
        // call produces — a subclass argument for a generic parameter class —
        // yielded no bound at all.
        let (mut db, _) =
            TestDb::single_java("class Foo {} class Box<T> {} class Crate<U> extends Box<U> {}");
        db.seal_workspace();
        let db = db.db();
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let foo = applied(db, id("Foo"), vec![], nn);
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let var_ty = sess.var_type(db, a);
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: applied(db, id("Crate"), vec![TypeArg::Invariant(foo)], nn),
                rhs: applied(db, id("Box"), vec![TypeArg::Invariant(var_ty)], nn),
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert_eq!(out.len(), 1, "expected exactly `α = Foo`, got {out:?}");
        assert_eq!(out[0].0, a);
        assert_eq!(out[0].1.kind, super::super::BoundKind::Equal);
        assert_eq!(out[0].1.ty, foo);
    }

    /// The bounds `α <: β`, `β <: γ`, `γ = Foo`, `Box<γ> <: δ` and
    /// `Foo <: α`, pushed in `order` and incorporated by the Java policy.
    fn incorporated<'db>(
        db: &'db dyn Db,
        foo: Type<'db>,
        boxid: TypeId<'db>,
        order: &[usize],
    ) -> (InferenceSession<'db>, Vec<vlie_types::InferVarId>) {
        let nn = vlie_types::Nullability::NotNull;
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let vars: Vec<vlie_types::InferVarId> = (0..4)
            .map(|_| sess.new_var(InferVarFlavour::Invocation))
            .collect();
        let (a, b, g, d) = (vars[0], vars[1], vars[2], vars[3]);
        let (tb, tg) = (sess.var_type(db, b), sess.var_type(db, g));
        let source = BoundSource::Argument(0);
        let initial = [
            (a, Bound::upper(tb, source)),
            (b, Bound::upper(tg, source)),
            (g, Bound::equal(foo, source)),
            (
                d,
                Bound::lower(applied(db, boxid, vec![TypeArg::Invariant(tg)], nn), source),
            ),
            (a, Bound::lower(foo, source)),
        ];
        for &i in order {
            sess.push_bound(initial[i].0, initial[i].1);
        }
        sess.incorporate(db, &JavaPolicy);
        (sess, vars)
    }

    #[test]
    fn incorporation_gives_one_bound_set_whatever_order_the_bounds_arrive_in() {
        // JLS 18.3: incorporation runs to a fixpoint, so the bound set it
        // leaves can't depend on the order its bounds arrived in. Kept on one
        // variable only, `α <: β` gave `β` no lower bound, and the
        // transitive `α <: γ` appeared only when `β` happened to carry `γ`
        // first; substituted only at fixing, `γ = Foo` never reached
        // `Box<γ> <: δ` before resolution.
        let (mut db, _) = TestDb::single_java("class Foo {} class Box<T> {}");
        db.seal_workspace();
        let db = db.db();
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let foo = applied(db, id("Foo"), vec![], nn);
        let boxid = id("Box");
        let bound_sets = |order: &[usize]| {
            let (sess, vars) = incorporated(db, foo, boxid, order);
            assert!(
                !sess.inconsistent && !sess.unsettled,
                "the bounds are consistent in order {order:?}"
            );
            let sets: Vec<rustc_hash::FxHashSet<(super::super::BoundKind, Type<'_>)>> = vars
                .iter()
                .map(|v| {
                    sess.var(*v)
                        .expect("declared above")
                        .bounds
                        .all()
                        .map(|b| (b.kind, b.ty))
                        .collect()
                })
                .collect();
            (sets, vars)
        };
        let (forward, vars) = bound_sets(&[0, 1, 2, 3, 4]);
        for order in [[4, 3, 2, 1, 0], [2, 4, 0, 3, 1], [3, 0, 4, 2, 1]] {
            let (other, _) = bound_sets(&order);
            assert_eq!(forward, other, "order {order:?} gives another bound set");
        }
        let ta = Type::new(
            db,
            TypeKind::InferVar {
                id: vars[0],
                flavour: InferVarFlavour::Invocation,
            },
            nn,
        );
        use super::super::BoundKind::{Lower, Upper};
        assert!(
            forward[0].contains(&(Upper, foo)),
            "`α <: β <: γ = Foo` gives `α <: Foo`: {:?}",
            forward[0]
        );
        assert!(
            forward[1].contains(&(Lower, ta)),
            "`α <: β` is kept on `β` as `β :> α`: {:?}",
            forward[1]
        );
        let box_foo = applied(db, boxid, vec![TypeArg::Invariant(foo)], nn);
        assert!(
            forward[3].contains(&(Lower, box_foo)),
            "`γ = Foo` is substituted into `Box<γ> <: δ`: {:?}",
            forward[3]
        );
    }

    #[test]
    fn a_covariant_wildcard_parameter_gives_a_lower_bound_not_an_equality() {
        // §18.2.3: `Box<Foo>` for `Box<? extends α>` gives `Foo <: α`.
        // Treating the wildcard as invariant pins `α = Foo`, which then
        // contradicts any wider type another argument or the target demands.
        let db = TestDb::new();
        let db = db.db();
        let nn = vlie_types::Nullability::NotNull;
        let foo = raw(db, tid(db, "Foo"));
        let boxid = tid(db, "Box");
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let var_ty = sess.var_type(db, a);
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: applied(db, boxid, vec![TypeArg::Invariant(foo)], nn),
                rhs: applied(db, boxid, vec![TypeArg::Covariant(var_ty)], nn),
                rel: Rel::Subtype,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert_eq!(out.len(), 1, "expected exactly `Foo <: α`, got {out:?}");
        assert_eq!(out[0].0, a);
        assert_eq!(out[0].1.kind, super::super::BoundKind::Lower);
        assert_eq!(out[0].1.ty, foo);
    }

    #[test]
    fn ground_equality_ignores_a_nullability_only_difference() {
        // `Foo` and `Foo!` are the same Java type; only Kotlin gives
        // nullability meaning in an equality. Ground pairs are decided by the
        // subtype checker, whose nullability rule rejects `Foo! <: Foo`, so
        // without removing both sides' nullness first this equality would be
        // unsatisfiable — and one unsatisfiable constraint marks the whole
        // system inconsistent.
        let db = TestDb::new();
        let db = db.db();
        let sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let foo = raw(db, tid(db, "Foo"));
        let foo_platform = Type::new(db, foo.kind(db).clone(), vlie_types::Nullability::Unknown);
        let mut out = Vec::new();
        assert!(
            JavaPolicy.reduce(
                db,
                &sess,
                Constraint {
                    lhs: foo,
                    rhs: foo_platform,
                    rel: Rel::Equal,
                    source: BoundSource::Argument(0),
                },
                &mut out,
            ),
            "`Foo = Foo!` must hold"
        );
        assert!(out.is_empty());
    }

    #[test]
    fn ground_checks_ignore_nullness_below_the_top_level() {
        // REQ-5850: a `Foo!` array element against a not-null one, and a
        // `@Nullable Foo` type argument against a not-null one, are the same
        // Java types; the top-level-only normalization this replaced failed
        // both (RES-1076, Part 7 N1).
        let db = TestDb::new();
        let db = db.db();
        let sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let foo = raw(db, tid(db, "Foo"));
        let with = |n| Type::new(db, foo.kind(db).clone(), n);
        let array = |n| {
            Type::new(
                db,
                TypeKind::Array(with(n)),
                vlie_types::Nullability::NotNull,
            )
        };
        let boxed = |n| {
            applied(
                db,
                tid(db, "Box"),
                vec![TypeArg::Invariant(with(n))],
                vlie_types::Nullability::NotNull,
            )
        };
        for (lhs, rhs, rel) in [
            (
                array(vlie_types::Nullability::Unknown),
                array(vlie_types::Nullability::NotNull),
                Rel::Subtype,
            ),
            (
                boxed(vlie_types::Nullability::NotNull),
                boxed(vlie_types::Nullability::Nullable),
                Rel::Equal,
            ),
        ] {
            let mut out = Vec::new();
            assert!(
                JavaPolicy.reduce(
                    db,
                    &sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source: BoundSource::Argument(0),
                    },
                    &mut out,
                ),
                "{lhs:?} {rel:?} {rhs:?} must hold"
            );
            assert!(out.is_empty());
        }
    }

    #[test]
    fn a_primitive_argument_is_boxed_before_it_bounds_a_variable() {
        // §18.2.2: `‹int → α›` reduces to `‹Integer <: α›`. Treating
        // compatibility as plain subtyping records `int` as a lower bound, and
        // §18.4's LOWER step then fails on a primitive lub — so a generic call
        // passing a primitive (`f(1)` against `<T> f(T)`) came out unresolved.
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let var_ty = sess.var_type(db, a);
        let mut out = Vec::new();
        assert!(JavaPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs: Type::new_primitive(db, vlie_types::PrimitiveType::Int),
                rhs: var_ty,
                rel: Rel::Compatible,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert_eq!(out.len(), 1, "expected exactly `Integer <: α`, got {out:?}");
        assert_eq!(out[0].0, a);
        assert_eq!(out[0].1.kind, super::super::BoundKind::Lower);
        let TypeKind::Applied { base, .. } = out[0].1.ty.kind(db) else {
            panic!(
                "the lower bound must be the boxed class, got {:?}",
                out[0].1.ty
            );
        };
        assert_eq!(
            base.fqn(db).class_path.last().map(|s| s.as_str()),
            Some("Integer")
        );
    }

    /// Declares Kotlin classes with each declaration-site variance, and a
    /// Java class whose parameter is invariant; [`class`] finds them by name.
    fn variance_classes(db: &mut TestDb) {
        db.add_kotlin(
            "open class Animal
             class Cat : Animal()
             class Dog : Animal()
             class Producer<out T>(val value: T)
             class Consumer<in T> { fun take(value: T) {} }
             class Box<T>(val value: T)",
        );
        db.add_java("class Cell<T> {}");
        db.seal_workspace();
    }

    /// The workspace class `name` in the default package.
    fn class<'db>(db: &'db dyn Db, name: &str) -> TypeId<'db> {
        vlie_def::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("the class is declared in the workspace")
    }

    fn generic_of<'db>(db: &'db dyn Db, base: TypeId<'db>, arg: TypeArg<'db>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::new([arg]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        )
    }

    /// The bounds one constraint between two parameterizations of `class`
    /// reduces to, the variable's on `var_on_left`'s side and `arg` on the
    /// other, under `policy`.
    fn reduce_pair<'db>(
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        class: TypeId<'db>,
        arg: Type<'db>,
        var_on_left: bool,
        rel: Rel,
    ) -> Vec<(super::super::BoundKind, Type<'db>)> {
        reduce_against(
            db,
            policy,
            (class, class, TypeArg::Invariant(arg)),
            var_on_left,
            rel,
        )
    }

    /// The bounds `var_class<α>` against `arg_class<arg>` reduces to, the
    /// variable's side on the left when `var_on_left`, under `policy`.
    fn reduce_against<'db>(
        db: &'db dyn Db,
        policy: &dyn InferencePolicy<'db>,
        (var_class, arg_class, arg): (TypeId<'db>, TypeId<'db>, TypeArg<'db>),
        var_on_left: bool,
        rel: Rel,
    ) -> Vec<(super::super::BoundKind, Type<'db>)> {
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let (var_side, arg_side) = (
            generic_of(db, var_class, TypeArg::Invariant(sess.var_type(db, a))),
            generic_of(db, arg_class, arg),
        );
        let (lhs, rhs) = if var_on_left {
            (var_side, arg_side)
        } else {
            (arg_side, var_side)
        };
        let mut out = Vec::new();
        assert!(policy.reduce(
            db,
            &sess,
            Constraint {
                lhs,
                rhs,
                rel,
                source: BoundSource::Argument(0),
            },
            &mut out,
        ));
        assert!(out.iter().all(|(id, _)| *id == a), "{out:?}");
        out.into_iter().map(|(_, b)| (b.kind, b.ty)).collect()
    }

    #[test]
    fn a_bare_argument_at_a_declared_out_position_reduces_by_subtyping() {
        // `class Producer<out T>`: `Producer<Cat> <: Producer<α>` holds for
        // every `α` above `Cat`, so it records `Cat <: α`, not `α = Cat`.
        use super::super::BoundKind::{Lower, Upper};
        use super::super::kotlin::KotlinPolicy;
        let mut db = TestDb::new();
        variance_classes(&mut db);
        let db = db.db();
        let (producer, cat) = (class(db, "Producer"), raw(db, class(db, "Cat")));
        assert_eq!(
            reduce_pair(db, &KotlinPolicy, producer, cat, false, Rel::Subtype),
            [(Lower, cat)]
        );
        assert_eq!(
            reduce_pair(db, &KotlinPolicy, producer, cat, true, Rel::Subtype),
            [(Upper, cat)]
        );
    }

    #[test]
    fn a_bare_argument_at_a_declared_in_position_reduces_by_supertyping() {
        // `class Consumer<in T>`: `Consumer<Animal> <: Consumer<α>` holds for
        // every `α` below `Animal`, so it records `α <: Animal`.
        use super::super::BoundKind::{Lower, Upper};
        use super::super::kotlin::KotlinPolicy;
        let mut db = TestDb::new();
        variance_classes(&mut db);
        let db = db.db();
        let (consumer, animal) = (class(db, "Consumer"), raw(db, class(db, "Animal")));
        assert_eq!(
            reduce_pair(db, &KotlinPolicy, consumer, animal, false, Rel::Subtype),
            [(Upper, animal)]
        );
        assert_eq!(
            reduce_pair(db, &KotlinPolicy, consumer, animal, true, Rel::Subtype),
            [(Lower, animal)]
        );
    }

    #[test]
    fn a_bare_argument_stays_an_equality_under_equality_or_an_invariant_parameter() {
        // Declared variance relaxes only subtyping: `Producer<Cat> =
        // Producer<α>` still pins `α = Cat`, and an invariant Kotlin `Box<T>`
        // or Java `Cell<T>` keeps JLS 18.2.3's `α = Cat` under subtyping.
        use super::super::BoundKind::Equal;
        use super::super::kotlin::KotlinPolicy;
        let mut db = TestDb::new();
        variance_classes(&mut db);
        let db = db.db();
        let cat = raw(db, class(db, "Cat"));
        for name in ["Producer", "Consumer"] {
            assert_eq!(
                reduce_pair(db, &KotlinPolicy, class(db, name), cat, false, Rel::Equal),
                [(Equal, cat)],
                "{name}"
            );
        }
        assert_eq!(
            reduce_pair(
                db,
                &KotlinPolicy,
                class(db, "Box"),
                cat,
                false,
                Rel::Subtype
            ),
            [(Equal, cat)]
        );
        assert_eq!(
            reduce_pair(db, &JavaPolicy, class(db, "Cell"), cat, false, Rel::Subtype),
            [(Equal, cat)]
        );
    }

    #[test]
    fn java_reduces_a_kotlin_declared_variance_argument_to_an_equality() {
        // Java has no declaration-site variance: javac reads `Producer<out T>`
        // and `Consumer<in T>` as invariant, so a Java call over them keeps
        // JLS 18.2.3's `α = Cat` under subtyping.
        use super::super::BoundKind::Equal;
        let mut db = TestDb::new();
        variance_classes(&mut db);
        let db = db.db();
        let cat = raw(db, class(db, "Cat"));
        for name in ["Producer", "Consumer"] {
            for var_on_left in [false, true] {
                assert_eq!(
                    reduce_pair(
                        db,
                        &JavaPolicy,
                        class(db, name),
                        cat,
                        var_on_left,
                        Rel::Subtype
                    ),
                    [(Equal, cat)],
                    "{name}, variable on the left: {var_on_left}"
                );
            }
        }
    }

    #[test]
    fn a_use_site_or_star_projection_meets_a_promoted_parameter_as_written() {
        // `Producer<out Cat>` is the same type as `Producer<Cat>` under
        // `out T`, so it also gives `Cat <: α`; `Producer<*>` against
        // `Producer<α>` needs capture to say anything and records nothing.
        use super::super::BoundKind::Lower;
        use super::super::kotlin::KotlinPolicy;
        let mut db = TestDb::new();
        variance_classes(&mut db);
        let db = db.db();
        let (producer, cat) = (class(db, "Producer"), raw(db, class(db, "Cat")));
        assert_eq!(
            reduce_against(
                db,
                &KotlinPolicy,
                (producer, producer, TypeArg::Covariant(cat)),
                false,
                Rel::Subtype
            ),
            [(Lower, cat)]
        );
        assert_eq!(
            reduce_against(
                db,
                &KotlinPolicy,
                (producer, producer, TypeArg::Star),
                false,
                Rel::Subtype
            ),
            []
        );
    }

    #[test]
    fn a_mapped_pair_reduces_at_the_kotlin_class_variance() {
        // `kotlin.collections.List<out E>`, read from the standard library's
        // metadata, governs `MutableList<Dog> <: List<α>` and a Java
        // `java.util.List<Dog> <: List<α>`: both give `Dog <: α`. A Kotlin
        // `List<α>` against a Java `java.util.List<Cat>` keeps the read-only
        // list's `out E`, and a Java list against an invariant
        // `MutableList<α>` is an equality.
        use super::super::BoundKind::{Equal, Lower, Upper};
        use super::super::kotlin::KotlinPolicy;
        let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() else {
            vlie_common::testing::lacks("the Kotlin standard library jar", false);
            return;
        };
        let mut db = TestDb::new();
        db.add_kotlin("class Dog");
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> =
            std::sync::Arc::from([vlie_salsa::JarEntry::new(stdlib, [0; 16])].as_slice());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let db = db.db();
        let collection = |name| {
            vlie_def::classpath_type_id(db, "kotlin.collections", name)
                .expect("the standard library declares the collection")
        };
        let (list, mutable) = (collection("List"), collection("MutableList"));
        let java_list = TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("java.util", &["List"]),
        );
        let dog = raw(db, class(db, "Dog"));
        let bare = TypeArg::Invariant(dog);
        let reduce = |var_class, arg_class, var_on_left| {
            reduce_against(
                db,
                &KotlinPolicy,
                (var_class, arg_class, bare.clone()),
                var_on_left,
                Rel::Subtype,
            )
        };
        assert_eq!(reduce(list, mutable, false), [(Lower, dog)]);
        assert_eq!(reduce(list, java_list, false), [(Lower, dog)]);
        assert_eq!(reduce(list, java_list, true), [(Upper, dog)]);
        assert_eq!(reduce(mutable, java_list, false), [(Equal, dog)]);
    }

    #[test]
    fn declared_variance_solves_two_parameterizations_to_their_common_bound() {
        // `Producer<Cat>` and `Producer<Dog>` for one `Producer<α>` solve to
        // `α = Animal`, and `Consumer<Animal>` and `Consumer<Cat>` for one
        // `Consumer<α>` to `α = Cat`, where equality contradicted on
        // `Cat = Dog` and `Animal = Cat`.
        use super::super::CompletionMode;
        use super::super::kotlin::KotlinPolicy;
        let mut db = TestDb::new();
        variance_classes(&mut db);
        let db = db.db();
        let ty = |name| raw(db, class(db, name));
        let cases = [
            ("Producer", ["Cat", "Dog"], "Animal"),
            ("Consumer", ["Animal", "Cat"], "Cat"),
        ];
        for (generic, args, solved) in cases {
            let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
            let a = sess.new_var(InferVarFlavour::Invocation);
            let target = generic_of(
                db,
                class(db, generic),
                TypeArg::Invariant(sess.var_type(db, a)),
            );
            for (arg, i) in args.into_iter().zip(0u16..) {
                assert!(sess.add_constraint(
                    db,
                    &KotlinPolicy,
                    Constraint {
                        lhs: generic_of(db, class(db, generic), TypeArg::Invariant(ty(arg))),
                        rhs: target,
                        rel: Rel::Subtype,
                        source: BoundSource::Argument(i),
                    },
                ));
            }
            sess.solve(db, &KotlinPolicy, CompletionMode::Full);
            assert_eq!(
                sess.var(a).and_then(|v| v.instantiation),
                Some(ty(solved)),
                "{generic}<{args:?}>"
            );
        }
    }
}
