// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java constraint solving policy and JLS applicability reductions.
//!
//! Reduction follows §18.2, incorporation all of §18.3, resolution §18.4's
//! `InferenceStep`s, and scheduling javac's `GraphSolver`: variables are
//! grouped into strongly connected components over their dependency edges, and
//! a component with no unsolved dependencies is solved first. javac
//! distinguishes two edge kinds, both modeled — `BOUND` (a variable mentions
//! another in one of its bounds, or in its capture bound) and `STUCK` (a
//! variable held up by a lambda or method reference waiting for its inputs).

#[cfg(test)]
use vlie_test_support as _;

use vlie_salsa::{Db, WellKnownType};
use vlie_type_model::{CaptureSite, Nullability, Type, TypeArg, TypeKind};

use vlie_type_relations::SubtypeChecker;
use vlie_type_relations::override_return::raw_unchecked_conversion;

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::constraints::{
    ReductionOptions, captured_type, collect_type_variable_owners, has_unreadable_bounds,
    preferring_proper, reduce_structural, reduce_var_bound, resolve_lower_lub,
};
use vlie_inference_constraints::{
    Constraint, InferVar, InferencePolicy, InferenceSession, Reduced, Rel, Resolution, StepSet,
};

const JAVA_REDUCTION: ReductionOptions = ReductionOptions {
    declaration_site_variance: false,
    strict_wildcard_containment: true,
    skip_nested_functional_return: true,
};

/// JLS §18 inference policy.
pub struct JavaPolicy;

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
                    let lhs = vlie_type_relations::subtype_checker::primitives::boxed_type(
                        *p, db, sess.view,
                    );
                    return self.reduce_with(db, sess, Constraint { lhs, ..c }, out, unchecked);
                }
                (_, TypeKind::Primitive(p)) => Constraint {
                    rhs: vlie_type_relations::subtype_checker::primitives::boxed_type(
                        *p, db, sess.view,
                    ),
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
    ) -> Option<(vlie_type_model::InferVarId, StepSet)> {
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
        let pos_of: rustc_hash::FxHashMap<vlie_type_model::InferVarId, usize> = unsolved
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
        let component = vlie_type_model::graph::strongly_connected_components(&depends);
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
        view: vlie_declaration_index::ClassViewKey<'db>,
        existing_uppers: &[Type<'db>],
        added: Type<'db>,
    ) -> bool {
        let is_class = |t: Type<'db>| match t.kind(db) {
            TypeKind::Applied { base, .. } => matches!(
                vlie_declaration_index::type_decl_in(db, view, *base).kind(db),
                vlie_declaration_types::DeclKind::Class
                    | vlie_declaration_types::DeclKind::ValueClass
                    | vlie_declaration_types::DeclKind::Enum
                    | vlie_declaration_types::DeclKind::Record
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
        view: vlie_declaration_index::ClassViewKey<'db>,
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

    /// JLS 18.4's second method, as javac applies it.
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
    ) -> Option<Vec<(vlie_type_model::InferVarId, Type<'db>)>> {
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
        let mut group: Vec<vlie_type_model::InferVarId> = vec![var.id];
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
    let group: Vec<vlie_type_model::InferVarId> = uppers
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
fn object_type<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
) -> Option<Type<'db>> {
    vlie_declaration_index::resolve_type_id_in_view(db, view, "java.lang", "Object").map(|base| {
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
    view: vlie_declaration_index::ClassViewKey<'db>,
    a: Type<'db>,
    b: Type<'db>,
) -> Vec<(Type<'db>, Type<'db>)> {
    let reached = |t: Type<'db>| -> Vec<Type<'db>> {
        if !matches!(t.kind(db), TypeKind::Applied { .. }) {
            return Vec::new();
        }
        std::iter::once(t)
            .chain(
                vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, t)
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
                    && vlie_type_hierarchy::supertypes::parameterized_supertypes(db, view, *other)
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
pub fn needs_eager_resolution<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var: vlie_type_model::InferVarId,
    target: Type<'db>,
) -> bool {
    use vlie_type_model::PrimitiveType as P;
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
            .any(|p| vlie_type_relations::subtype_checker::primitives::is_boxed_class(p, base, db)),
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
        && let Some(runtime) = vlie_declaration_index::resolve_type_id_in_view(
            db,
            sess.view,
            "java.lang",
            "RuntimeException",
        )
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
pub fn java_glb<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
        .map(|&ty| {
            (
                vlie_inference_constraints::constraints::canonical_type_key(db, ty),
                ty,
            )
        })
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
            vlie_type_model::Nullability::NotNull,
        ),
    }
}

fn reduce_ground<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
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
    from: vlie_type_model::InferVarId,
    to: vlie_type_model::InferVarId,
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
    group: &[vlie_type_model::InferVarId],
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
