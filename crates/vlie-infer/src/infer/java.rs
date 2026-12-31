// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! [`InferencePolicy`] for Java — JLS §18.
//!
//! Reduction follows §18.2, incorporation all of §18.3, resolution §18.4's
//! `InferenceStep`s, and scheduling javac's `GraphSolver`: variables are
//! grouped into strongly connected components over their dependency edges, and
//! a component with no unsolved dependencies is solved first. javac
//! distinguishes two edge kinds, both modeled — `BOUND` (a variable mentions
//! another in one of its bounds, or in its capture bound) and `STUCK` (a
//! variable held up by a lambda or method reference waiting for its inputs).

use vlie_salsa::{Db, WellKnownType};
use vlie_types::{CaptureSite, Nullability, Type, TypeArg, TypeKind};

use crate::subtype_checker::SubtypeChecker;

use super::bounds::{Bound, BoundSource};
use super::constraints::{
    ReductionOptions, captured_type, collect_type_variable_owners, has_unreadable_bounds,
    preferring_proper, reduce_structural, reduce_var_bound, resolve_lower_lub,
};
use super::{
    Constraint, InferVar, InferencePolicy, InferenceSession, Reduced, Rel, Resolution, StepSet,
};

const JAVA_REDUCTION: ReductionOptions = ReductionOptions {
    declaration_site_variance: false,
    strict_wildcard_containment: true,
    skip_nested_functional_return: true,
};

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

    /// §18.2 reduction: Java null, boxing/unboxing compatibility, raw-type
    /// unchecked conversion, standalone functional expressions, Java ground
    /// checks, and shared structural decomposition.
    fn reduce(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
    ) -> bool {
        let mut unchecked = false;
        self.reduce_with(db, sess, c, out, &mut unchecked)
    }

    fn reduce_with(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        c: Constraint<'db>,
        out: &mut Reduced<'db>,
        unchecked: &mut bool,
    ) -> bool {
        // `Error` carries no information; constraining on it would let a
        // missing fact masquerade as a bound.
        if matches!(c.lhs.kind(db), TypeKind::Error) || matches!(c.rhs.kind(db), TypeKind::Error) {
            return true;
        }
        // JLS 18.2.2-18.2.4: `‹S = S›`, `‹S <: S›` and `‹S → S›` reduce to
        // true.
        if c.lhs == c.rhs {
            return true;
        }

        let is_ground = sess.is_ground(db, c.lhs) && sess.is_ground(db, c.rhs);

        // §18.2.2 / §18.5.1: the null type is compatible with every reference
        // type, so an argument `null` says nothing about a variable — javac
        // drops the constraint rather than recording the null type as a lower
        // bound. A ground `null` is still checked below: it must not convert
        // to a primitive.
        if !is_ground
            && matches!(c.lhs.kind(db), TypeKind::Never)
            && c.lhs.nullability(db) != Nullability::NotNull
        {
            return true;
        }

        // §18.2.2 bullets 2–3 (primitive boxing / unboxing) when non-ground.
        let c = if c.rel == Rel::Compatible && !is_ground {
            match (c.lhs.kind(db), c.rhs.kind(db)) {
                (TypeKind::Primitive(p), _) => {
                    let lhs = crate::subtype_checker::primitives::boxed_type(*p, db, sess.view);
                    return self.reduce_with(db, sess, Constraint { lhs, ..c }, out, unchecked);
                }
                (_, TypeKind::Primitive(p)) => Constraint {
                    rhs: crate::subtype_checker::primitives::boxed_type(*p, db, sess.view),
                    rel: Rel::Equal,
                    ..c
                },
                _ => c,
            }
        } else {
            c
        };

        // A Java lambda or method reference has no type of its own: against a
        // bare inference variable it is a poly expression with no target yet
        // (JLS 18.2.1, 18.5.2), so its function type bounds nothing, and the
        // variable takes what the rest of the system says. Checked before
        // `reduce_var_bound` (a `Function` lhs is never an inference variable).
        if matches!(c.lhs.kind(db), TypeKind::Function { .. }) && sess.var_of(db, c.rhs).is_some() {
            return true;
        }
        if reduce_var_bound(db, sess, c, out) {
            return true;
        }

        // Two function types of matching arity under compatibility or
        // incorporation subtyping decompose through `reduce_structural` even
        // when ground so their input/return constraints run through Java
        // compatibility and raw unchecked-conversion tracking (e.g.,
        // `() -> List` against `() -> List<String>`). Strict `Rel::Subtype`
        // and `Rel::Equal` keep ground strict subtyping semantics.
        let matching_functions = matches!(
            (c.lhs.kind(db), c.rhs.kind(db)),
            (
                TypeKind::Function {
                    receiver: lr,
                    params: lp,
                    ..
                },
                TypeKind::Function {
                    receiver: rr,
                    params: rp,
                    ..
                },
            ) if lr.iter().count() + lp.len() == rr.iter().count() + rp.len()
        );
        if is_ground
            && !(matching_functions && matches!(c.rel, Rel::Compatible | Rel::SubtypeUnchecked))
        {
            return reduce_ground(db, sess.view, c, unchecked);
        }

        // JLS §18.2.2 bullets 4–5 and incorporation (`IS_SUBTYPE`): a raw type
        // (or a type whose supertype/bound reaches `G` only raw) converts to a
        // parameterized `G<T1..Tn>` or array `G<T1..Tn>[]k` only by unchecked
        // conversion, yielding `true` with no bounds and flagging unchecked
        // conversion when the target is non-reifiable. Strict subtyping
        // (`Rel::Subtype`, §18.2.3) and equality (`Rel::Equal`, §18.2.4) reject
        // it.
        if raw_unchecked_conversion(db, sess.view, c.lhs, c.rhs) {
            return match c.rel {
                Rel::Compatible | Rel::SubtypeUnchecked => {
                    if !c.rhs.is_reifiable(db) {
                        *unchecked = true;
                    }
                    true
                }
                Rel::Subtype | Rel::Equal => false,
            };
        }

        // Keep `Rel::Compatible` / `Rel::SubtypeUnchecked` intact for matching
        // function types so `reduce_structural` preserves compatibility on
        // callback inputs/returns while keeping `Rel::Subtype` and `Rel::Equal`
        // strict.
        let c = if !matching_functions && matches!(c.rel, Rel::Compatible | Rel::SubtypeUnchecked) {
            Constraint {
                rel: Rel::Subtype,
                ..c
            }
        } else {
            c
        };

        reduce_structural(self, db, sess, c, JAVA_REDUCTION, out, unchecked)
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
        let pos_of: rustc_hash::FxHashMap<vlie_types::InferVarId, usize> = unsolved
            .iter()
            .enumerate()
            .map(|(i, v)| (v.id, i))
            .collect();
        let mut depends: Vec<Vec<usize>> = vec![Vec::new(); unsolved.len()];
        for (i, v) in unsolved.iter().enumerate() {
            for input in sess.stuck_inputs_of(v.id) {
                if let Some(&j) = pos_of.get(&input)
                    && j != i
                {
                    depends[i].push(j);
                }
            }
            if let Some(c) = &v.capture {
                if let Some(t) = c.wildcard.inner() {
                    for o in sess.vars_in(db, t) {
                        if let Some(&j) = pos_of.get(&o)
                            && j != i
                        {
                            depends[i].push(j);
                        }
                    }
                }
                for b in v.bounds.all() {
                    for o in sess.vars_in(db, b.ty) {
                        if let Some(&j) = pos_of.get(&o)
                            && j != i
                        {
                            depends[j].push(i);
                        }
                    }
                }
            } else {
                for b in v.bounds.all() {
                    for o in sess.vars_in(db, b.ty) {
                        if let Some(&j) = pos_of.get(&o)
                            && j != i
                        {
                            depends[i].push(j);
                        }
                    }
                }
            }
        }
        for edges in &mut depends {
            edges.sort_unstable();
            edges.dedup();
        }
        let component = strongly_connected_components(&depends);
        // A component is ready when none of its variables depends on a
        // variable outside it: javac's `GraphSolver` solves such a node
        // first, so `PriorityQueue.of(Tuple.of(1, "a"), Tuple.of(2, "b"))`
        // fixes each `of`'s `T1` and `T2`, which depend only on each other,
        // before the `T` whose lower bounds name them, and `T` is the
        // `Tuple2<Integer, String>` their instantiations make.
        let num_components = component.iter().copied().max().map_or(0, |m| m + 1);
        let mut component_ready = vec![true; num_components];
        for (i, edges) in depends.iter().enumerate() {
            let ci = component[i];
            if component_ready[ci] && edges.iter().any(|&j| component[j] != ci) {
                component_ready[ci] = false;
            }
        }
        // A variable with no bounds at all is a ready component of its own
        // that nothing informs; one with bounds goes first, as before.
        let chosen_component = (0..unsolved.len())
            .filter(|&i| !unsolved[i].bounds.is_empty() && component_ready[component[i]])
            .chain((0..unsolved.len()).filter(|&i| component_ready[component[i]]))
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
    /// `UPPER` the `glb` of the upper bounds. javac's `BoundFilter` admits only
    /// proper bounds. The scheduler already fixes a variable's dependencies
    /// first, so a bound that still mentions an open variable is left only in a
    /// cycle or a self-reference (`B extends Builder<M, B>`): a proper bound is
    /// preferred, and an improper one is used only when nothing proper exists
    /// — javac instantiates a fresh capture there, and the caller closes the
    /// variable left over into a wildcard. javac's `THROWS` and `CAPTURED`
    /// steps are handled in `resolve_java`.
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
        match resolve_java(db, sess, var, steps) {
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
            Resolution::Solved(t) => Resolution::Solved(t.with_nullability_stripped(db)),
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
        existing_uppers: &[Type<'db>],
        added: Type<'db>,
    ) -> bool {
        let is_class = |t: Type<'db>| match t.kind(db) {
            TypeKind::Applied { base, .. } => matches!(
                vlie_def::type_decl_in(db, view, *base).kind(db),
                vlie_def::DeclKind::Class
                    | vlie_def::DeclKind::ValueClass
                    | vlie_def::DeclKind::Enum
                    | vlie_def::DeclKind::Record
            ),
            _ => false,
        };
        if !is_class(added) {
            return true;
        }
        let TypeKind::Applied { base: y, .. } = added.kind(db) else {
            return true;
        };
        let added_stripped = added.with_nullability_stripped(db);
        let y_fqn = y.fqn(db);
        let mut checker = SubtypeChecker::new(db, view);
        existing_uppers.iter().copied().all(|a| {
            if !is_class(a) {
                return true;
            }
            let TypeKind::Applied { base: x, .. } = a.kind(db) else {
                return true;
            };
            // A Java class type has no nullness at any depth (JLS 4.1,
            // REQ-5850): strip nested annotations before comparing.
            let a_stripped = a.with_nullability_stripped(db);
            // One class reached through two classpath entries is one class.
            x.fqn(db) == y_fqn
                || checker.is_subtype(a_stripped, added_stripped)
                || checker.is_subtype(added_stripped, a_stripped)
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
    fn approximate(
        &self,
        _db: &'db dyn Db,
        _sess: &InferenceSession<'db>,
        _var: &InferVar<'db>,
        t: Type<'db>,
    ) -> Type<'db> {
        t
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

    fn fresh_cycle_instantiations(
        &self,
        db: &'db dyn Db,
        sess: &InferenceSession<'db>,
        var: &InferVar<'db>,
    ) -> Option<Vec<(vlie_types::InferVarId, Type<'db>)>> {
        let is_upper_only = |v: &InferVar<'db>| {
            v.instantiation.is_none()
                && v.capture.is_none()
                && v.bounds.equal.is_empty()
                && v.bounds.lower.is_empty()
                && !v.bounds.upper.is_empty()
        };
        if !is_upper_only(var) {
            return None;
        }
        let mut group: Vec<vlie_types::InferVarId> = vec![var.id];
        let mut idx = 0;
        while idx < group.len() {
            let cur = group[idx];
            idx += 1;
            let Some(v) = sess.var(cur) else { continue };
            for b in &v.bounds.upper {
                for o in sess.vars_in(db, b.ty) {
                    if !group.contains(&o) && depends_on(db, sess, o, var.id) {
                        group.push(o);
                    }
                }
            }
        }
        if group.len() < 2 {
            return None;
        }
        if !group
            .iter()
            .all(|&id| sess.var(id).is_some_and(is_upper_only))
        {
            return None;
        }
        let mut out = Vec::with_capacity(group.len());
        for &id in &group {
            let v = sess.var(id)?;
            let ty = fresh_type_variable(db, sess, v)?;
            out.push((id, ty));
        }
        Some(out)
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
        return Some(project_fresh(db, sess, bound, &group, true).with_nullability_stripped(db));
    }
    let proper: Vec<Type<'db>> = uppers
        .into_iter()
        .filter(|t| sess.is_ground(db, *t))
        .collect();
    if proper.is_empty() {
        return object_type(db, sess.view);
    }
    Some(java_glb(db, sess.view, &proper).with_nullability_stripped(db))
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
/// parameterizes a class `var`'s equality or lower bound reaches only raw
/// ([`raw_unchecked_conversion`]), as a raw `Sub` does the `Base` of `class
/// Sub<X> extends Base<String>` (JLS 4.8).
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
    // A method reference's return type below Java 26 bounds `var` with its
    // wildcards uncaptured, which its captures' site records.
    let uncaptured = |a: &TypeArg<'db>| match a {
        TypeArg::Invariant(t) => matches!(
            t.kind(db),
            TypeKind::Captured {
                site: CaptureSite::MethodReference(_),
                ..
            }
        ),
        TypeArg::Covariant(_) | TypeArg::Contravariant(_) | TypeArg::Star => true,
    };
    let wildcard_parameterized = |t: Type<'db>| matches!(t.kind(db), TypeKind::Applied { args, .. } if args.iter().any(uncaptured));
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
                            ga.with_nullability_stripped(db),
                            gb.with_nullability_stripped(db),
                        );
                        !(checker.is_subtype(ga, gb) && checker.is_subtype(gb, ga))
                    });
                if differ {
                    return true;
                }
            }
        }
    }
    // The bound that reaches `target`'s class only raw is the one that
    // converts to `target` by unchecked conversion alone.
    matches!(target.kind(db), TypeKind::Applied { .. })
        && eq_or_lower().any(|b| raw_unchecked_conversion(db, sess.view, b.ty, target))
}

/// §18.4 Java resolution steps (`CAPTURED`, `EQ`, `THROWS`, `LOWER`, `UPPER`).
///
/// Java rejects a primitive instantiation, because a Java argument is boxed
/// before it bounds a variable, so a primitive there means the bounds were
/// wrong (`NoUniqueMinimalInstanceExists`).
fn resolve_java<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: &InferVar<'db>,
    steps: StepSet,
) -> Resolution<'db> {
    let unusable = |t: Type<'db>| matches!(t.kind(db), TypeKind::Error | TypeKind::Primitive(_));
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
    let proper_lower = var
        .bounds
        .lower
        .iter()
        .any(|b| sess.is_ground(db, b.ty) && !matches!(b.ty.kind(db), TypeKind::Never));
    let equalities = preferring_proper(db, sess, &var.bounds.equal);
    if let Some(&eq) = equalities.first()
        && (sess.is_ground(db, eq) || !proper_lower)
    {
        if unusable(eq) {
            return Resolution::Failed;
        }
        return Resolution::Solved(eq);
    }
    let mut lowers = preferring_proper(db, sess, &var.bounds.lower);
    // A Java lower bound of the null type, from `() -> null`, or of a body
    // that only throws, says nothing about the variable (JLS 15.27.3), so the
    // variable resolves from its other bounds, as javac's does.
    lowers.retain(|t| !matches!(t.kind(db), TypeKind::Never));
    // JLS 18.4: a `throws α` variable with no proper lower bound resolves to
    // `RuntimeException` when that is a subtype of each proper upper bound,
    // so a lambda that throws nothing checked makes the call throw nothing
    // checked.
    if var.throws
        && steps >= StepSet::All
        && !proper_lower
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
        let lub = resolve_lower_lub(db, sess.view, &lowers);
        if unusable(lub) {
            return Resolution::Failed;
        }
        return Resolution::Solved(lub);
    }
    if steps >= StepSet::All {
        let uppers = preferring_proper(db, sess, &var.bounds.upper);
        if !uppers.is_empty() {
            let resolved = java_glb(db, sess.view, &uppers);
            if unusable(resolved) {
                return Resolution::Failed;
            }
            return Resolution::Solved(resolved);
        }
    }
    Resolution::NoBound
}

/// The greatest lower bound of `uppers` (JLS 5.1.10): each bound no other
/// bound is a subtype of, `Object` dropped beside any other, and an
/// intersection when more than one remains.
pub(crate) fn java_glb<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    uppers: &[Type<'db>],
) -> Type<'db> {
    if uppers.is_empty() {
        return Type::new_error(db);
    }
    // Sort by deterministic structural key so incomparable upper bounds always
    // yield the same canonical intersection regardless of arrival order
    // (REQ-2403).
    let mut keyed: Vec<(String, Type<'db>)> = uppers
        .iter()
        .map(|&ty| (super::constraints::canonical_type_key(db, ty), ty))
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    keyed.dedup_by(|a, b| a.1 == b.1);

    // A type variable anywhere in proper bounds is one the inferred code
    // declares, a fixed type there (JLS 18.4): no other bound lies below it
    // through its own bound, and a wildcard such as `Box<?>` is not contained
    // by `Box<E>`, so `glb(Box<?>, Box<E>)` is `Box<E>` and `glb(B, T)` is `T`.
    let mut rigid = rustc_hash::FxHashSet::default();
    for &(_, upper) in &keyed {
        collect_type_variable_owners(db, upper, &mut rigid);
    }
    let mut checker = SubtypeChecker::with_rigid(db, view, rigid);
    let mut minimal: Vec<Type<'db>> = Vec::new();
    for (_, candidate) in keyed {
        salsa::Database::unwind_if_revision_cancelled(db);
        let stripped_candidate = candidate.with_nullability_stripped(db);
        if minimal
            .iter()
            .any(|&kept| checker.is_subtype(kept.with_nullability_stripped(db), stripped_candidate))
        {
            continue;
        }
        minimal.retain(|&kept| {
            !checker.is_subtype(stripped_candidate, kept.with_nullability_stripped(db))
        });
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
/// Whether `from` converts to `to` by JLS §18.2.2 bullets 4–5 / §5.1.9
/// unchecked conversion: `to` is a parameterized type `G<T1..Tn>` or an array
/// `G<T1..Tn>[]k` (`k >= 1`), `from` has no supertype of the form `G<...>` (or
/// `G<...>[]k`), and the raw type `G` (or `G[]k`) is a supertype of `from`.
///
/// Uses an explicit worklist with visited tracking and Salsa cancellation
/// checks so deeply nested arrays or cyclic recovery types cannot overflow the
/// stack or spin.
pub(crate) fn raw_unchecked_conversion<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    from: Type<'db>,
    to: Type<'db>,
) -> bool {
    let mut visited: rustc_hash::FxHashSet<(Type<'db>, Type<'db>)> =
        rustc_hash::FxHashSet::default();
    let mut work: Vec<(Type<'db>, Type<'db>)> = vec![(from, to)];
    while let Some((cur_from, cur_to)) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !visited.insert((cur_from, cur_to)) {
            continue;
        }
        match (cur_from.kind(db), cur_to.kind(db)) {
            (TypeKind::Array(fe), TypeKind::Array(te)) => {
                work.push((*fe, *te));
            }
            (TypeKind::Applied { .. }, TypeKind::Applied { base, .. })
                if is_parameterized(db, cur_to) =>
            {
                if reaches_through_raw_type(db, view, cur_from, *base) {
                    return true;
                }
            }
            (TypeKind::TypeParam { .. }, TypeKind::Applied { .. } | TypeKind::Array(_)) => {
                let mut seen_bounds: rustc_hash::FxHashSet<Type<'db>> =
                    rustc_hash::FxHashSet::default();
                let mut bound_work = vec![cur_from];
                let mut concrete_bounds = Vec::new();
                let mut has_param_super = false;
                while let Some(bound) = bound_work.pop() {
                    db.unwind_if_revision_cancelled();
                    if !seen_bounds.insert(bound) {
                        continue;
                    }
                    match bound.kind(db) {
                        TypeKind::TypeParam { owner, index } => {
                            if let Some(bounds) = crate::declared_bounds::declared_bounds_as_written(
                                db, view, *owner, *index,
                            ) {
                                bound_work.extend(bounds);
                            }
                        }
                        TypeKind::Intersection(parts) => bound_work.extend(parts.iter().copied()),
                        TypeKind::Captured { upper, .. } => {
                            bound_work.push(bound.captured_upper(db).unwrap_or(*upper));
                        }
                        TypeKind::Applied { .. } | TypeKind::Array(_) => {
                            if has_parameterized_supertype_of(db, view, bound, cur_to) {
                                has_param_super = true;
                                break;
                            }
                            concrete_bounds.push(bound);
                        }
                        _ => {}
                    }
                }
                if !has_param_super {
                    for bound in concrete_bounds {
                        work.push((bound, cur_to));
                    }
                }
            }
            (TypeKind::Captured { upper, .. }, TypeKind::Applied { .. } | TypeKind::Array(_)) => {
                let upper = cur_from.captured_upper(db).unwrap_or(*upper);
                work.push((upper, cur_to));
            }
            (TypeKind::Intersection(parts), TypeKind::Applied { .. } | TypeKind::Array(_))
                if !parts
                    .iter()
                    .any(|&p| has_parameterized_supertype_of(db, view, p, cur_to)) =>
            {
                for &part in parts.iter() {
                    work.push((part, cur_to));
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether `ty` is a parameterized class or interface type (including a member
/// of a parameterized enclosing class, JLS §4.5).
fn is_parameterized<'db>(db: &'db dyn Db, mut ty: Type<'db>) -> bool {
    let mut visited = rustc_hash::FxHashSet::default();
    while visited.insert(ty) {
        db.unwind_if_revision_cancelled();
        let TypeKind::Applied { args, outer, .. } = ty.kind(db) else {
            break;
        };
        if !args.is_empty() {
            return true;
        }
        let Some(enclosing) = outer else { break };
        ty = *enclosing;
    }
    false
}

/// Whether the concrete class or array type `from` has a parameterized
/// supertype matching `to`'s generic declaration (and array depth).
fn has_parameterized_supertype_of<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    mut from: Type<'db>,
    mut to: Type<'db>,
) -> bool {
    while let (TypeKind::Array(fe), TypeKind::Array(te)) = (from.kind(db), to.kind(db)) {
        db.unwind_if_revision_cancelled();
        from = *fe;
        to = *te;
    }
    match (from.kind(db), to.kind(db)) {
        (
            TypeKind::Applied {
                base: fb, args: fa, ..
            },
            TypeKind::Applied { base: tb, .. },
        ) if is_parameterized(db, to) => {
            if crate::supertypes::is_raw_class_type(db, view, from) {
                return false;
            }
            if fb == tb {
                return is_parameterized(db, from);
            }
            matches!(
                crate::supertypes::supertype_view(db, view, *fb, fa, *tb),
                Some(crate::supertypes::SupertypeView::Args(_))
            )
        }
        _ => false,
    }
}

/// Whether the class type `ty` reaches `target` only through a raw type: `ty`
/// itself is raw, or one of the supertypes on its way to `target` is named raw
/// in an `extends` or `implements` clause (JLS §4.8).
pub(crate) fn reaches_through_raw_type<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    ty: Type<'db>,
    target: vlie_salsa::TypeId<'db>,
) -> bool {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        return false;
    };
    if crate::supertypes::is_raw_class_type(db, view, ty) {
        let erased = |id: vlie_salsa::TypeId<'db>| {
            crate::supertypes::erased_class_type(db, view, id, Nullability::NotNull)
        };
        return *base == target
            || SubtypeChecker::new(db, view).is_subtype(erased(*base), erased(target));
    }
    *base != target
        && crate::supertypes::supertype_view(db, view, *base, args, target)
            == Some(crate::supertypes::SupertypeView::Raw)
}

fn reduce_ground<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    c: Constraint<'db>,
    unchecked: &mut bool,
) -> bool {
    if has_unreadable_bounds(db, c.lhs) || has_unreadable_bounds(db, c.rhs) {
        return true;
    }
    let (l, r) = (
        c.lhs.with_nullability_stripped(db),
        c.rhs.with_nullability_stripped(db),
    );
    // A proper Java constraint has no inference variables of this session.
    // Its declared variables stand for fixed, distinct types, including in
    // subtyping and compatibility (JLS 18.2.2–4, 4.10.2).
    let mut owners = rustc_hash::FxHashSet::default();
    collect_type_variable_owners(db, l, &mut owners);
    collect_type_variable_owners(db, r, &mut owners);
    let mut strict = SubtypeChecker::with_distinct_rigid(db, view, owners).strict();
    match c.rel {
        Rel::Subtype => strict.is_subtype(l, r),
        Rel::Equal => strict.is_subtype(l, r) && strict.is_subtype(r, l),
        Rel::SubtypeUnchecked => {
            if strict.is_subtype(l, r) {
                true
            } else if raw_unchecked_conversion(db, view, l, r) {
                if !r.is_reifiable(db) {
                    *unchecked = true;
                }
                true
            } else {
                false
            }
        }
        // §18.2.2: two proper types are compatible when `S` converts to `T` in
        // a loose invocation context — subtyping, widening, boxing, unboxing,
        // or unchecked conversion (JLS 5.1.9).
        Rel::Compatible => {
            if strict.is_assignable(l, r) {
                true
            } else if raw_unchecked_conversion(db, view, l, r) {
                if !r.is_reifiable(db) {
                    *unchecked = true;
                }
                true
            } else {
                false
            }
        }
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
                    TypeArg::Contravariant(x)
                        if group.iter().any(|o| sess.mentions(db, *x, *o)) =>
                    {
                        TypeArg::Star
                    }
                    TypeArg::Invariant(x) | TypeArg::Covariant(x)
                        if group.iter().any(|o| sess.mentions(db, *x, *o)) =>
                    {
                        projection(*x)
                    }
                    other => other.clone(),
                })
                .collect();
            let outer = outer.map(|o| {
                if group.iter().any(|g| sess.mentions(db, o, *g)) {
                    project_fresh(db, sess, o, group, false)
                } else {
                    o
                }
            });
            Type::new(
                db,
                TypeKind::Applied {
                    base: *base,
                    args,
                    outer,
                },
                t.nullability(db),
            )
        }
        TypeKind::Array(elem) => {
            let projected_elem = if let Some(o) = sess.var_of(db, *elem)
                && group.contains(&o)
            {
                sess.var(o)
                    .filter(|_| expand)
                    .and_then(|v| v.bounds.upper.first().map(|b| b.ty))
                    .filter(|b| !b.is_bare(db, WellKnownType::JavaLangObject))
                    .map(|b| project_fresh(db, sess, b, group, false))
                    .or_else(|| object_type(db, sess.view))
                    .unwrap_or(*elem)
            } else {
                project_fresh(db, sess, *elem, group, expand)
            };
            Type::new(db, TypeKind::Array(projected_elem), t.nullability(db))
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
/// `depends` lists per node, as a component number per node (iterative Tarjan's
/// algorithm so deep variable chains cannot overflow the stack). Two nodes
/// share a number exactly when each reaches the other.
fn strongly_connected_components(depends: &[Vec<usize>]) -> Vec<usize> {
    let n = depends.len();
    let mut index: Vec<Option<usize>> = vec![None; n];
    let mut low = vec![0usize; n];
    let mut on_stack = vec![false; n];
    let mut tarjan_stack = Vec::new();
    let mut next_index = 0usize;
    let mut component = vec![0usize; n];
    let mut next_component = 0usize;
    let mut call_stack: Vec<(usize, usize)> = Vec::new();

    for start in 0..n {
        if index[start].is_some() {
            continue;
        }
        index[start] = Some(next_index);
        low[start] = next_index;
        next_index += 1;
        tarjan_stack.push(start);
        on_stack[start] = true;
        call_stack.push((start, 0));

        while let Some((v, next_edge)) = call_stack.last_mut() {
            let v = *v;
            if *next_edge < depends[v].len() {
                let w = depends[v][*next_edge];
                *next_edge += 1;
                if w >= n {
                    continue;
                }
                match index[w] {
                    None => {
                        index[w] = Some(next_index);
                        low[w] = next_index;
                        next_index += 1;
                        tarjan_stack.push(w);
                        on_stack[w] = true;
                        call_stack.push((w, 0));
                    }
                    Some(w_idx) if on_stack[w] => {
                        low[v] = low[v].min(w_idx);
                    }
                    Some(_) => {}
                }
            } else {
                if Some(low[v]) == index[v] {
                    while let Some(w) = tarjan_stack.pop() {
                        on_stack[w] = false;
                        component[w] = next_component;
                        if w == v {
                            break;
                        }
                    }
                    next_component += 1;
                }
                let finished_low = low[v];
                call_stack.pop();
                if let Some(&(parent, _)) = call_stack.last() {
                    low[parent] = low[parent].min(finished_low);
                }
            }
        }
    }
    component
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::InferVarFlavour;

    use crate::infer::constraints::raw;

    use super::*;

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
        let mut out = Reduced::default();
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
        assert_eq!(out.bounds.len(), 1);
        assert_eq!(out.bounds[0].0, a);
        assert_eq!(out.bounds[0].1.kind, super::super::BoundKind::Upper);
        assert_eq!(out.bounds[0].1.ty, foo);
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
        let mut out = Reduced::default();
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
        assert_eq!(out.bounds[0].1.kind, super::super::BoundKind::Lower);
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
        let mut out = Reduced::default();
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
        assert_eq!(out.bounds.len(), 1);
        assert_eq!(out.bounds[0].1.kind, super::super::BoundKind::Equal);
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
        let mut out = Reduced::default();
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
        assert!(out.bounds.is_empty());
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
            Resolution::Solved(t) => assert_eq!(t, foo.with_nullability_stripped(db)),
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
        let mut out = Reduced::default();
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
        assert_eq!(
            out.bounds.len(),
            1,
            "expected exactly `α = Foo`, got {out:?}"
        );
        assert_eq!(out.bounds[0].0, a);
        assert_eq!(out.bounds[0].1.kind, super::super::BoundKind::Equal);
        assert_eq!(out.bounds[0].1.ty, foo);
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
        let mut out = Reduced::default();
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
        assert_eq!(
            out.bounds.len(),
            1,
            "expected exactly `Foo <: α`, got {out:?}"
        );
        assert_eq!(out.bounds[0].0, a);
        assert_eq!(out.bounds[0].1.kind, super::super::BoundKind::Lower);
        assert_eq!(out.bounds[0].1.ty, foo);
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
        let mut out = Reduced::default();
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
        assert!(out.bounds.is_empty());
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
            let mut out = Reduced::default();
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
            assert!(out.bounds.is_empty());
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
        let mut out = Reduced::default();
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
        assert_eq!(
            out.bounds.len(),
            1,
            "expected exactly `Integer <: α`, got {out:?}"
        );
        assert_eq!(out.bounds[0].0, a);
        assert_eq!(out.bounds[0].1.kind, super::super::BoundKind::Lower);
        let TypeKind::Applied { base, .. } = out.bounds[0].1.ty.kind(db) else {
            panic!(
                "the lower bound must be the boxed class, got {:?}",
                out.bounds[0].1.ty
            );
        };
        assert_eq!(
            base.fqn(db).class_path.last().map(|s| s.as_str()),
            Some("Integer")
        );
    }

    #[test]
    fn raw_type_unchecked_conversion_applies_to_compatibility_not_subtyping_or_equality() {
        // JLS 18.2.2 vs 18.2.3/18.2.4: a raw type (or a class whose supertype
        // is raw) converts to a parameterization `G<T1..Tn>` or array
        // `G<T1..Tn>[]k` by unchecked conversion under compatibility
        // (`Rel::Compatible`), yielding true with no bounds; subtyping
        // (`Rel::Subtype`, e.g. type-argument containment or §18.5.4
        // most-specific checks) and equality (`Rel::Equal`) must reject it.
        let (mut db, _) = TestDb::single_java(
            "class Box<E> {}
             class List<E> {}
             class ArrayList<E> extends List<E> {}
             class RawSub extends ArrayList {}",
        );
        db.seal_workspace();
        let db = db.db();
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let box_id = id("Box");
        let list_id = id("List");
        let raw_list = raw(db, list_id);
        let raw_array_list = raw(db, id("ArrayList"));
        let raw_sub = raw(db, id("RawSub"));
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let var_ty = sess.var_type(db, a);
        let list_of_a = applied(db, list_id, vec![TypeArg::Invariant(var_ty)], nn);
        let arr = |t| Type::new(db, TypeKind::Array(t), nn);

        for (label, lhs, rhs) in [
            ("List -> List<α>", raw_list, list_of_a),
            ("ArrayList -> List<α>", raw_array_list, list_of_a),
            ("RawSub -> List<α>", raw_sub, list_of_a),
            ("List[] -> List<α>[]", arr(raw_list), arr(list_of_a)),
            ("RawSub[] -> List<α>[]", arr(raw_sub), arr(list_of_a)),
        ] {
            let mut out = Reduced::default();
            assert!(
                JavaPolicy.reduce(
                    db,
                    &sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel: Rel::Compatible,
                        source: BoundSource::Argument(0),
                    },
                    &mut out,
                ),
                "compatibility {label} must hold by unchecked conversion"
            );
            assert!(
                out.bounds.is_empty(),
                "unchecked conversion {label} must emit no bounds, got {:?}",
                out.bounds
            );
        }

        for (label, lhs, rhs, rel) in [
            ("List <: List<α>", raw_list, list_of_a, Rel::Subtype),
            (
                "ArrayList <: List<α>",
                raw_array_list,
                list_of_a,
                Rel::Subtype,
            ),
            ("RawSub <: List<α>", raw_sub, list_of_a, Rel::Subtype),
            (
                "List[] <: List<α>[]",
                arr(raw_list),
                arr(list_of_a),
                Rel::Subtype,
            ),
            ("List = List<α>", raw_list, list_of_a, Rel::Equal),
            (
                "Box<List> -> Box<List<α>>",
                applied(db, box_id, vec![TypeArg::Invariant(raw_list)], nn),
                applied(db, box_id, vec![TypeArg::Invariant(list_of_a)], nn),
                Rel::Compatible,
            ),
            (
                "Box<List> -> Box<? extends List<α>>",
                applied(db, box_id, vec![TypeArg::Invariant(raw_list)], nn),
                applied(db, box_id, vec![TypeArg::Covariant(list_of_a)], nn),
                Rel::Compatible,
            ),
            (
                "Box<RawSub> -> Box<? extends List<α>>",
                applied(db, box_id, vec![TypeArg::Invariant(raw_sub)], nn),
                applied(db, box_id, vec![TypeArg::Covariant(list_of_a)], nn),
                Rel::Compatible,
            ),
            (
                "Box<List[]> -> Box<? extends List<α>[]>",
                applied(db, box_id, vec![TypeArg::Invariant(arr(raw_list))], nn),
                applied(db, box_id, vec![TypeArg::Covariant(arr(list_of_a))], nn),
                Rel::Compatible,
            ),
        ] {
            let mut out = Reduced::default();
            assert!(
                !JavaPolicy.reduce(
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
                "{label} must reduce to false"
            );
        }
    }

    #[test]
    fn unchecked_flag_distinguishes_reifiable_and_incorporation_raw_conversions() {
        let (mut db, _) = TestDb::single_java(
            "class Box<E> {}
             class List<E> {}
             class ArrayList<E> extends List<E> {}
             class RawSub extends ArrayList {}
             class Item {}",
        );
        db.seal_workspace();
        let db = db.db();
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let box_id = id("Box");
        let list_id = id("List");
        let array_list_id = id("ArrayList");
        let item = raw(db, id("Item"));
        let raw_list = raw(db, list_id);
        let raw_sub = raw(db, id("RawSub"));
        let list_star = applied(db, list_id, vec![TypeArg::Star], nn);
        let arr = |t| Type::new(db, TypeKind::Array(t), nn);

        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let var_a = sess.var_type(db, a);
        let list_of_a = applied(db, list_id, vec![TypeArg::Invariant(var_a)], nn);
        let list_of_item = applied(db, list_id, vec![TypeArg::Invariant(item)], nn);
        let array_list_of_item = applied(db, array_list_id, vec![TypeArg::Invariant(item)], nn);

        // Non-reifiable targets flag unchecked conversion under Compatible and SubtypeUnchecked.
        for (label, lhs, rhs, rel) in [
            ("List -> List<α>", raw_list, list_of_a, Rel::Compatible),
            ("RawSub -> List<α>", raw_sub, list_of_a, Rel::Compatible),
            (
                "List[] -> List<α>[]",
                arr(raw_list),
                arr(list_of_a),
                Rel::Compatible,
            ),
            (
                "List -> List<Item>",
                raw_list,
                list_of_item,
                Rel::Compatible,
            ),
            (
                "List <:u List<α>",
                raw_list,
                list_of_a,
                Rel::SubtypeUnchecked,
            ),
            (
                "List <:u List<Item>",
                raw_list,
                list_of_item,
                Rel::SubtypeUnchecked,
            ),
        ] {
            let mut out = Reduced::default();
            let mut unchecked = false;
            assert!(
                JavaPolicy.reduce_with(
                    db,
                    &sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source: BoundSource::Argument(0),
                    },
                    &mut out,
                    &mut unchecked,
                ),
                "{label} must hold"
            );
            assert!(unchecked, "{label} must flag unchecked conversion");
        }

        // Reifiable targets (`List<?>`, `List<?>[]`) and parameterized sources must NOT flag unchecked.
        for (label, lhs, rhs, rel) in [
            ("List -> List<?>", raw_list, list_star, Rel::Compatible),
            (
                "List[] -> List<?>[]",
                arr(raw_list),
                arr(list_star),
                Rel::Compatible,
            ),
            (
                "ArrayList<Item> -> List<α>",
                array_list_of_item,
                list_of_a,
                Rel::Compatible,
            ),
            ("List<α> <: List", list_of_a, raw_list, Rel::Subtype),
        ] {
            let mut out = Reduced::default();
            let mut unchecked = false;
            assert!(
                JavaPolicy.reduce_with(
                    db,
                    &sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel,
                        source: BoundSource::Argument(0),
                    },
                    &mut out,
                    &mut unchecked,
                ),
                "{label} must hold"
            );
            assert!(!unchecked, "{label} must not flag unchecked conversion");
        }

        // Incorporation (`IS_SUBTYPE`) accepts `<T, W extends List<T>>` with `W = List`
        // and marks the session unchecked, while rejecting `W = Box<List>` against
        // `W extends Box<? extends List<T>>`.
        let mut inc_ok = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let t = inc_ok.new_var(InferVarFlavour::Invocation);
        let w = inc_ok.new_var(InferVarFlavour::Invocation);
        let list_of_t = applied(
            db,
            list_id,
            vec![TypeArg::Invariant(inc_ok.var_type(db, t))],
            nn,
        );
        inc_ok.push_bound(w, Bound::upper(list_of_t, BoundSource::DeclaredBound));
        inc_ok.push_bound(w, Bound::equal(raw_list, BoundSource::Argument(0)));
        inc_ok.incorporate(db, &JavaPolicy);
        assert!(!inc_ok.inconsistent);
        assert!(inc_ok.unchecked_conversion());

        let mut inc_fail = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let t2 = inc_fail.new_var(InferVarFlavour::Invocation);
        let w2 = inc_fail.new_var(InferVarFlavour::Invocation);
        let box_ext_list_t = applied(
            db,
            box_id,
            vec![TypeArg::Covariant(applied(
                db,
                list_id,
                vec![TypeArg::Invariant(inc_fail.var_type(db, t2))],
                nn,
            ))],
            nn,
        );
        let box_raw_list = applied(db, box_id, vec![TypeArg::Invariant(raw_list)], nn);
        inc_fail.push_bound(w2, Bound::upper(box_ext_list_t, BoundSource::DeclaredBound));
        inc_fail.push_bound(w2, Bound::equal(box_raw_list, BoundSource::Argument(0)));
        inc_fail.incorporate(db, &JavaPolicy);
        assert!(inc_fail.inconsistent);
    }

    #[test]
    fn function_reduction_keeps_strict_subtyping_and_equality() {
        let (mut db, _) = TestDb::single_java(
            "class List<E> {}
             class Item {}",
        );
        db.seal_workspace();
        let db = db.db();
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let list_id = id("List");
        let raw_list = raw(db, list_id);
        let item = raw(db, id("Item"));
        let list_of_item = applied(db, list_id, vec![TypeArg::Invariant(item)], nn);
        let list_star = applied(db, list_id, vec![TypeArg::Star], nn);

        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let list_of_a = applied(
            db,
            list_id,
            vec![TypeArg::Invariant(sess.var_type(db, a))],
            nn,
        );
        let fn_ret = |ret| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([]),
                    ret,
                    suspend: false,
                },
                nn,
            )
        };

        // Ground and open function types returning raw `List`:
        // - Under `Rel::Compatible`: holds, sets `unchecked` for non-reifiable
        //   targets (`List<Item>`, `List<α>`), and keeps `unchecked == false`
        //   for reifiable `List<?>`.
        // - Under `Rel::Subtype` and `Rel::Equal`: strictly rejected, never
        //   setting `unchecked`.
        for (label, rhs_ret, expect_unchecked) in [
            ("ground () -> List<Item>", list_of_item, true),
            ("open () -> List<α>", list_of_a, true),
            ("reifiable () -> List<?>", list_star, false),
        ] {
            let lhs = fn_ret(raw_list);
            let rhs = fn_ret(rhs_ret);

            let mut out = Reduced::default();
            let mut unchecked = false;
            assert!(
                JavaPolicy.reduce_with(
                    db,
                    &sess,
                    Constraint {
                        lhs,
                        rhs,
                        rel: Rel::Compatible,
                        source: BoundSource::Argument(0),
                    },
                    &mut out,
                    &mut unchecked,
                ),
                "Compatible {label} must hold"
            );
            assert_eq!(
                unchecked, expect_unchecked,
                "Compatible {label} unchecked flag mismatch"
            );
            assert!(
                out.bounds.is_empty(),
                "Compatible {label} must emit no bounds"
            );

            for rel in [Rel::Subtype, Rel::Equal] {
                let mut out = Reduced::default();
                let mut unchecked = false;
                assert!(
                    !JavaPolicy.reduce_with(
                        db,
                        &sess,
                        Constraint {
                            lhs,
                            rhs,
                            rel,
                            source: BoundSource::Argument(0),
                        },
                        &mut out,
                        &mut unchecked,
                    ),
                    "{rel:?} {label} must be strictly rejected"
                );
                assert!(!unchecked, "{rel:?} {label} must never set unchecked flag");
            }
        }
    }

    #[test]
    fn raw_unchecked_conversion_handles_deep_arrays_and_cyclic_bounds() {
        let (mut db, _) = TestDb::single_java(
            "class List<E> {}
             class Item {}
             class Cyclic<T extends U, U extends T> {}
             class Bounded<T extends List> {}",
        );
        db.seal_workspace();
        let db = db.db();
        let view = vlie_def::ClassViewKey::POOL;
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let list_id = id("List");
        let raw_list = raw(db, list_id);
        let list_of_item = applied(
            db,
            list_id,
            vec![TypeArg::Invariant(raw(db, id("Item")))],
            nn,
        );

        // Deeply nested arrays (depth 64) are processed iteratively without stack recursion.
        let mut deep_raw = raw_list;
        let mut deep_param = list_of_item;
        for _ in 0..64 {
            deep_raw = Type::new(db, TypeKind::Array(deep_raw), nn);
            deep_param = Type::new(db, TypeKind::Array(deep_param), nn);
        }
        assert!(raw_unchecked_conversion(db, view, deep_raw, deep_param));
        assert!(!raw_unchecked_conversion(db, view, deep_param, deep_param));

        // Cyclic type-parameter bounds (`T extends U, U extends T`) terminate cleanly.
        let cyclic_t = Type::new(
            db,
            TypeKind::TypeParam {
                owner: id("Cyclic"),
                index: 0,
            },
            nn,
        );
        assert!(!raw_unchecked_conversion(db, view, cyclic_t, list_of_item));

        // Raw-bounded type parameter (`T extends List`) converts to `List<Item>` unchecked.
        let bounded_t = Type::new(
            db,
            TypeKind::TypeParam {
                owner: id("Bounded"),
                index: 0,
            },
            nn,
        );
        assert!(raw_unchecked_conversion(db, view, bounded_t, list_of_item));
    }

    #[test]
    fn release_stuck_incorporates_under_enclosing_owner() {
        let (mut db, _) = TestDb::single_java(
            "class List<E> {}
             class Item {}
             class Obj {}",
        );
        db.seal_workspace();
        let db = db.db();
        let view = vlie_def::ClassViewKey::POOL;
        let id = |n: &str| vlie_def::resolve_type_id(db, "", n).expect("declared above");
        let nn = vlie_types::Nullability::NotNull;
        let raw_list = raw(db, id("List"));
        let list_of_item = applied(
            db,
            id("List"),
            vec![TypeArg::Invariant(raw(db, id("Item")))],
            nn,
        );
        let obj = raw(db, id("Obj"));

        let mut sess = InferenceSession::new(view);
        let v = sess.new_var(InferVarFlavour::Invocation);
        let v_ty = sess.var_type(db, v);
        sess.push_bound(v, Bound::upper(list_of_item, BoundSource::DeclaredBound));
        sess.incorporate(db, &JavaPolicy);

        // Nested call (owner 1): `<A, T> T lateT(Function<A, T> f)` with `A = Obj`
        // and stuck callback `raw -> T`.
        sess.current_owner = 1;
        let a = sess.new_var(InferVarFlavour::Invocation);
        let t = sess.new_var(InferVarFlavour::Invocation);
        let t_ty = sess.var_type(db, t);
        sess.push_bound(a, Bound::equal(obj, BoundSource::Explicit));
        sess.add_stuck(
            db,
            &JavaPolicy,
            vec![a],
            vec![t],
            vec![Constraint {
                lhs: raw_list,
                rhs: t_ty,
                rel: Rel::Compatible,
                source: BoundSource::Argument(0),
            }],
        );
        sess.incorporate(db, &JavaPolicy);
        assert!(!sess.is_unchecked(1));

        // Enclosing call (owner 0): `T -> V`.
        sess.current_owner = 0;
        assert!(sess.add_constraint(
            db,
            &JavaPolicy,
            Constraint {
                lhs: t_ty,
                rhs: v_ty,
                rel: Rel::Compatible,
                source: BoundSource::Argument(0),
            },
        ));
        sess.solve(db, &JavaPolicy, crate::infer::CompletionMode::Full);
        assert!(
            sess.is_unchecked(0),
            "enclosing bound `V extends List<Item>` must charge owner 0, got owners {:?}",
            sess.unchecked_owners
        );
        assert!(
            !sess.is_unchecked(1),
            "nested owner 1 must stay clean, got owners {:?}",
            sess.unchecked_owners
        );
    }

    #[test]
    fn reduce_with_ignores_java_null_type_against_infer_var() {
        let db = TestDb::new();
        let db = db.db();
        let mut sess = InferenceSession::new(vlie_def::ClassViewKey::POOL);
        let a = sess.new_var(InferVarFlavour::Invocation);
        let mut out = Reduced::default();
        let mut unchecked = false;
        assert!(JavaPolicy.reduce_with(
            db,
            &sess,
            Constraint {
                lhs: Type::java_null_type(db),
                rhs: sess.var_type(db, a),
                rel: Rel::Compatible,
                source: BoundSource::Argument(0),
            },
            &mut out,
            &mut unchecked,
        ));
        assert!(out.bounds.is_empty());
        assert!(!unchecked);
    }
}
