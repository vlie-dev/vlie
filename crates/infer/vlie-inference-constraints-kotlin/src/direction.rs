// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K2 type-variable direction calculation (`TypeVariableDirectionCalculator`)
//! and shared Kotlin type-variance walking.
//!
//! Determines whether a Kotlin inference variable resolves from its
//! lower bounds first (`ResolveDirection::ToSubtype` or
//! `ResolveDirection::Unknown`) or from its upper bounds first
//! (`ResolveDirection::ToSupertype`) based on its effective variance
//! in the call's return type and dependent bounds.

use std::collections::VecDeque;

use rustc_hash::{FxHashMap, FxHashSet};
use vlie_item_tree::Variance;
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Type, TypeArg, TypeKind};

use vlie_inference_constraints::InferenceSession;
use vlie_inference_constraints::bounds::Bound;

/// Direction in which `KotlinPolicy::resolve` prefers bounds when resolving an
/// open inference variable.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum ResolveDirection {
    /// Variable occurs only covariantly: prefer lower bounds (least upper
    /// bound) before upper bounds.
    ToSubtype,
    /// Variable occurs only contravariantly: prefer upper bounds (greatest
    /// lower bound / intersection) before lower bounds.
    ToSupertype,
    /// Variable occurs invariantly, in both covariant and contravariant
    /// positions, or not at all in the return type: prefer lower bounds first.
    Unknown,
}

/// Monotone lattice of effective variance positions reached for a variable.
///
/// Each bit flips from `false` to `true` at most once during the fixpoint, and
/// each bit triggers its own monotone outgoing propagation, guaranteeing an
/// order-independent unique least fixpoint (`REQ-2403`) that terminates cleanly
/// on cyclic bounds (`REQ-9889`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct DirectionBits {
    covariant: bool,
    contravariant: bool,
    invariant: bool,
}

impl DirectionBits {
    fn to_direction(self) -> ResolveDirection {
        match (self.covariant, self.contravariant, self.invariant) {
            (true, false, false) => ResolveDirection::ToSubtype,
            (false, true, false) => ResolveDirection::ToSupertype,
            _ => ResolveDirection::Unknown,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DirectionBit {
    Covariant,
    Contravariant,
    Invariant,
}

/// Computes K2's [`ResolveDirection`] for `var_id` from `sess.return_type()`
/// and transitive directional bounds as an order-independent monotone fixpoint
/// (`REQ-2403`) with explicit worklist traversal and cycle protection
/// (`REQ-9889`).
pub(super) fn resolve_direction<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    var_id: InferVarId,
) -> ResolveDirection {
    let Some(return_type) = sess.return_type() else {
        return ResolveDirection::Unknown;
    };
    let return_type = sess.substitute(db, return_type);
    if sess.is_ground(db, return_type) {
        return ResolveDirection::Unknown;
    }

    let mut bits: FxHashMap<InferVarId, DirectionBits> = FxHashMap::default();
    let mut work: VecDeque<(InferVarId, DirectionBit)> = VecDeque::new();

    let mut collected: Vec<(InferVarId, Variance)> = Vec::new();
    walk_type_variances(db, sess, return_type, Variance::Covariant, &mut collected);
    for (id, variance) in collected.drain(..) {
        record_variance(&mut bits, &mut work, id, variance);
    }

    while let Some((id, bit)) = work.pop_front() {
        db.unwind_if_revision_cancelled();
        let Some(var) = sess.var(id) else {
            continue;
        };
        let (prop_variance, extra_bounds): (Variance, &[Bound<'db>]) = match bit {
            DirectionBit::Covariant => (Variance::Covariant, &var.bounds.lower),
            DirectionBit::Contravariant => (Variance::Contravariant, &var.bounds.upper),
            DirectionBit::Invariant => (Variance::Invariant, &[]),
        };
        for bound in var.bounds.equal.iter().chain(extra_bounds.iter()) {
            if sess.is_ground(db, bound.ty) {
                continue;
            }
            collected.clear();
            walk_type_variances(db, sess, bound.ty, prop_variance, &mut collected);
            for (other, variance) in collected.drain(..) {
                record_variance(&mut bits, &mut work, other, variance);
            }
        }
    }

    bits.get(&var_id)
        .copied()
        .unwrap_or_default()
        .to_direction()
}

fn record_variance(
    bits: &mut FxHashMap<InferVarId, DirectionBits>,
    work: &mut VecDeque<(InferVarId, DirectionBit)>,
    id: InferVarId,
    variance: Variance,
) {
    let entry = bits.entry(id).or_default();
    match variance {
        Variance::Covariant if !entry.covariant => {
            entry.covariant = true;
            work.push_back((id, DirectionBit::Covariant));
        }
        Variance::Contravariant if !entry.contravariant => {
            entry.contravariant = true;
            work.push_back((id, DirectionBit::Contravariant));
        }
        Variance::Invariant if !entry.invariant => {
            entry.invariant = true;
            work.push_back((id, DirectionBit::Invariant));
        }
        _ => {}
    }
}

/// Walks `root` iteratively with effective declaration-site and use-site
/// variance, pushing `(id, effective_variance)` into `out` for every open
/// inference variable encountered.
pub(super) fn walk_type_variances<'db>(
    db: &'db dyn Db,
    sess: &InferenceSession<'db>,
    root: Type<'db>,
    root_variance: Variance,
    out: &mut Vec<(InferVarId, Variance)>,
) {
    let mut work: Vec<(Type<'db>, Variance)> = vec![(root, root_variance)];
    let mut visited: FxHashSet<(Type<'db>, Variance)> = FxHashSet::default();
    while let Some((ty, outer)) = work.pop() {
        db.unwind_if_revision_cancelled();
        if !visited.insert((ty, outer)) {
            continue;
        }
        if let Some(id) = sess.any_var_of(db, ty)
            && sess.var(id).is_some_and(|v| v.instantiation.is_none())
        {
            out.push((id, outer));
            continue;
        }
        match ty.kind(db) {
            TypeKind::Applied {
                base,
                args,
                outer: enclosing,
            } => {
                if let Some(enclosing) = enclosing {
                    work.push((*enclosing, outer));
                }
                if !args.is_empty() {
                    let params = vlie_hir_queries::class_type_params(db, sess.view, *base);
                    for (pos, arg) in args.iter().enumerate() {
                        let Some(inner) = arg.inner() else {
                            continue;
                        };
                        let declared = params
                            .get(pos)
                            .map_or(Variance::Invariant, |tp| tp.variance);
                        let effective = composite_variance(outer, declared, arg);
                        work.push((inner, effective));
                    }
                }
            }
            TypeKind::Array(elem) => {
                work.push((*elem, Variance::Invariant));
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                ..
            } => {
                let flipped = reverse_variance(outer);
                if let Some(recv) = receiver {
                    work.push((*recv, flipped));
                }
                for param in params.iter() {
                    work.push((*param, flipped));
                }
                work.push((*ret, outer));
            }
            TypeKind::Intersection(parts) => {
                for part in parts.iter() {
                    work.push((*part, outer));
                }
            }
            TypeKind::Flexible { lower, upper } => {
                work.push((*lower, outer));
                work.push((*upper, outer));
            }
            TypeKind::Captured {
                upper,
                lower,
                siblings,
                ..
            } => {
                let bounds = std::iter::once((*upper, *lower)).chain(
                    siblings
                        .iter()
                        .map(|sibling| (sibling.upper, sibling.lower)),
                );
                for (upper, lower) in bounds {
                    work.push((upper, outer));
                    work.extend(lower.map(|lower| (lower, reverse_variance(outer))));
                }
            }
            _ => {}
        }
    }
}

fn reverse_variance(v: Variance) -> Variance {
    match v {
        Variance::Covariant => Variance::Contravariant,
        Variance::Contravariant => Variance::Covariant,
        Variance::Invariant => Variance::Invariant,
    }
}

fn composite_variance(outer: Variance, declared: Variance, arg: &TypeArg<'_>) -> Variance {
    let arg_variance = match arg {
        TypeArg::Invariant(_) => Variance::Invariant,
        TypeArg::Covariant(_) => Variance::Covariant,
        TypeArg::Contravariant(_) => Variance::Contravariant,
        TypeArg::Star => return Variance::Invariant,
    };
    let effective = match (declared, arg_variance) {
        (Variance::Invariant, v) | (v, Variance::Invariant) => v,
        (a, b) if a == b => a,
        _ => Variance::Invariant,
    };
    match outer {
        Variance::Invariant => Variance::Invariant,
        Variance::Covariant => effective,
        Variance::Contravariant => reverse_variance(effective),
    }
}

#[cfg(test)]
mod tests {
    use vlie_declaration_index::ClassViewKey;
    use vlie_salsa::TestDb;
    use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

    use super::{ResolveDirection, resolve_direction};
    use crate::KotlinPolicy;
    use vlie_inference_constraints::bounds::{Bound, BoundSource};
    use vlie_inference_constraints::{CompletionMode, InferenceSession, KotlinCompletionMode};

    fn applied<'db>(
        db: &'db dyn vlie_salsa::Db,
        base: vlie_salsa::TypeId<'db>,
        args: Vec<TypeArg<'db>>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into_boxed_slice(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    /// K2's `TypeVariableDirectionCalculator` assigns `ToSupertype` when a
    /// variable occurs only contravariantly in the return type (declaration-site
    /// `in`, use-site `in`, function parameter/receiver, nested `out` of `in`,
    /// or transitively through equality/upper bounds), `ToSubtype` when only
    /// covariantly (including double contravariance `Consumer<Consumer<T>>`),
    /// and `Unknown` when invariant, mixed, or absent.
    #[test]
    fn resolve_direction_classifies_contravariant_covariant_mixed_and_transitive_positions() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "class Consumer<in T>
             class Producer<out T>
             class Box<T>
             class Pair<out A, out B>",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file_id);
        let lookup = |name: &str| {
            vlie_declaration_index::workspace_type_index(db)
                .lookup("", name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let consumer = lookup("Consumer");
        let producer = lookup("Producer");
        let box_id = lookup("Box");
        let pair = lookup("Pair");
        let unit = Type::new_unit(db);

        fn check_dir<'db>(
            db: &'db dyn vlie_salsa::Db,
            view: ClassViewKey<'db>,
            build_ret: impl FnOnce(&InferenceSession<'db>, vlie_type_model::InferVarId) -> Type<'db>,
            expected: ResolveDirection,
            label: &str,
        ) {
            let mut sess = InferenceSession::new(view);
            sess.nullable_occurrences = true;
            let t = sess.new_var(InferVarFlavour::Invocation);
            let ret = build_ret(&sess, t);
            sess.set_return_type(ret);
            assert_eq!(resolve_direction(db, &sess, t), expected, "{label}");
        }

        // Contravariant-only positions -> ToSupertype.
        check_dir(
            db,
            view,
            |s, t| applied(db, consumer, vec![TypeArg::Invariant(s.var_type(db, t))]),
            ResolveDirection::ToSupertype,
            "Consumer<T>",
        );
        check_dir(
            db,
            view,
            |s, t| applied(db, box_id, vec![TypeArg::Contravariant(s.var_type(db, t))]),
            ResolveDirection::ToSupertype,
            "Box<in T>",
        );
        check_dir(
            db,
            view,
            |s, t| {
                Type::new(
                    db,
                    TypeKind::Function {
                        receiver: None,
                        params: Box::new([s.var_type(db, t)]),
                        ret: unit,
                        suspend: false,
                    },
                    Nullability::NotNull,
                )
            },
            ResolveDirection::ToSupertype,
            "(T) -> Unit",
        );
        check_dir(
            db,
            view,
            |s, t| {
                Type::new(
                    db,
                    TypeKind::Function {
                        receiver: Some(s.var_type(db, t)),
                        params: Box::new([]),
                        ret: unit,
                        suspend: false,
                    },
                    Nullability::NotNull,
                )
            },
            ResolveDirection::ToSupertype,
            "T.() -> Unit",
        );
        check_dir(
            db,
            view,
            |s, t| {
                let inner = applied(db, consumer, vec![TypeArg::Invariant(s.var_type(db, t))]);
                applied(db, producer, vec![TypeArg::Invariant(inner)])
            },
            ResolveDirection::ToSupertype,
            "Producer<Consumer<T>>",
        );

        // Covariant-only positions -> ToSubtype.
        check_dir(
            db,
            view,
            |s, t| s.var_type(db, t),
            ResolveDirection::ToSubtype,
            "bare T",
        );
        check_dir(
            db,
            view,
            |s, t| applied(db, producer, vec![TypeArg::Invariant(s.var_type(db, t))]),
            ResolveDirection::ToSubtype,
            "Producer<T>",
        );
        check_dir(
            db,
            view,
            |s, t| {
                let inner = applied(db, consumer, vec![TypeArg::Invariant(s.var_type(db, t))]);
                applied(db, consumer, vec![TypeArg::Invariant(inner)])
            },
            ResolveDirection::ToSubtype,
            "Consumer<Consumer<T>> (double contravariance)",
        );

        // Invariant, mixed, and absent positions -> Unknown.
        check_dir(
            db,
            view,
            |s, t| applied(db, box_id, vec![TypeArg::Invariant(s.var_type(db, t))]),
            ResolveDirection::Unknown,
            "Box<T>",
        );
        check_dir(
            db,
            view,
            |s, t| Type::new(db, TypeKind::Array(s.var_type(db, t)), Nullability::NotNull),
            ResolveDirection::Unknown,
            "Array<T>",
        );
        check_dir(
            db,
            view,
            |s, t| {
                Type::new(
                    db,
                    TypeKind::Function {
                        receiver: None,
                        params: Box::new([s.var_type(db, t)]),
                        ret: s.var_type(db, t),
                        suspend: false,
                    },
                    Nullability::NotNull,
                )
            },
            ResolveDirection::Unknown,
            "(T) -> T",
        );
        check_dir(
            db,
            view,
            |s, t| {
                let p = applied(db, producer, vec![TypeArg::Invariant(s.var_type(db, t))]);
                let c = applied(db, consumer, vec![TypeArg::Invariant(s.var_type(db, t))]);
                applied(db, pair, vec![TypeArg::Invariant(p), TypeArg::Invariant(c)])
            },
            ResolveDirection::Unknown,
            "Pair<Producer<T>, Consumer<T>>",
        );
        check_dir(
            db,
            view,
            |_, _| unit,
            ResolveDirection::Unknown,
            "absent from return",
        );

        // Transitive propagation through upper bound `α <: β` and cycle safety.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        sess.set_return_type(applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, a))],
        ));
        sess.push_bound(
            a,
            Bound::upper(sess.var_type(db, b), BoundSource::Argument(0)),
        );
        sess.push_bound(
            b,
            Bound::upper(sess.var_type(db, a), BoundSource::Argument(1)),
        );
        sess.incorporate(db, &KotlinPolicy);
        assert_eq!(
            resolve_direction(db, &sess, a),
            ResolveDirection::ToSupertype
        );
        assert_eq!(
            resolve_direction(db, &sess, b),
            ResolveDirection::ToSupertype
        );

        // Order-independent monotone fixpoint on conflicting transitive graph:
        // `Pair<Consumer<A>, Producer<B>>`, `A = B`, `A <: Producer<C>` yields
        // `A = Unknown, B = Unknown, C = ToSupertype` regardless of variable
        // declaration order, return Pair side order, or bound insertion order.
        for reverse in [false, true] {
            let mut sess = InferenceSession::new(view);
            sess.nullable_occurrences = true;
            let (a, b, c) = if reverse {
                let c = sess.new_var(InferVarFlavour::Invocation);
                let b = sess.new_var(InferVarFlavour::Invocation);
                let a = sess.new_var(InferVarFlavour::Invocation);
                (a, b, c)
            } else {
                let a = sess.new_var(InferVarFlavour::Invocation);
                let b = sess.new_var(InferVarFlavour::Invocation);
                let c = sess.new_var(InferVarFlavour::Invocation);
                (a, b, c)
            };
            let cons_a = applied(db, consumer, vec![TypeArg::Invariant(sess.var_type(db, a))]);
            let prod_b = applied(db, producer, vec![TypeArg::Invariant(sess.var_type(db, b))]);
            let prod_c = applied(db, producer, vec![TypeArg::Invariant(sess.var_type(db, c))]);
            let ret = if reverse {
                applied(
                    db,
                    pair,
                    vec![TypeArg::Invariant(prod_b), TypeArg::Invariant(cons_a)],
                )
            } else {
                applied(
                    db,
                    pair,
                    vec![TypeArg::Invariant(cons_a), TypeArg::Invariant(prod_b)],
                )
            };
            sess.set_return_type(ret);
            if reverse {
                sess.push_bound(a, Bound::upper(prod_c, BoundSource::Argument(1)));
                sess.push_bound(
                    b,
                    Bound::equal(sess.var_type(db, a), BoundSource::Argument(0)),
                );
            } else {
                sess.push_bound(
                    a,
                    Bound::equal(sess.var_type(db, b), BoundSource::Argument(0)),
                );
                sess.push_bound(a, Bound::upper(prod_c, BoundSource::Argument(1)));
            }
            sess.incorporate(db, &KotlinPolicy);
            assert_eq!(
                resolve_direction(db, &sess, a),
                ResolveDirection::Unknown,
                "reverse={reverse}"
            );
            assert_eq!(
                resolve_direction(db, &sess, b),
                ResolveDirection::Unknown,
                "reverse={reverse}"
            );
            assert_eq!(
                resolve_direction(db, &sess, c),
                ResolveDirection::ToSupertype,
                "reverse={reverse}"
            );
        }

        // Mixed transitive variance: `Consumer<A>` with `A <: Consumer<C>`
        // flips contravariance twice so `C` is `ToSubtype`, whereas invariant
        // `Box<A>` with `A <: Producer<C>` leaves `C` `Unknown`, and
        // conflicting `A <: Producer<C>` + `B :> Producer<C>` marks `C` `Unknown`.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, c] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        sess.set_return_type(applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, a))],
        ));
        sess.push_bound(
            a,
            Bound::upper(
                applied(db, consumer, vec![TypeArg::Invariant(sess.var_type(db, c))]),
                BoundSource::Argument(0),
            ),
        );
        sess.incorporate(db, &KotlinPolicy);
        assert_eq!(resolve_direction(db, &sess, c), ResolveDirection::ToSubtype);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, c] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
        sess.set_return_type(applied(
            db,
            box_id,
            vec![TypeArg::Invariant(sess.var_type(db, a))],
        ));
        sess.push_bound(
            a,
            Bound::upper(
                applied(db, producer, vec![TypeArg::Invariant(sess.var_type(db, c))]),
                BoundSource::Argument(0),
            ),
        );
        sess.incorporate(db, &KotlinPolicy);
        assert_eq!(resolve_direction(db, &sess, c), ResolveDirection::Unknown);

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let [a, b, c] = [(); 3].map(|()| sess.new_var(InferVarFlavour::Invocation));
        let cons_a = applied(db, consumer, vec![TypeArg::Invariant(sess.var_type(db, a))]);
        let prod_b = applied(db, producer, vec![TypeArg::Invariant(sess.var_type(db, b))]);
        let prod_c = applied(db, producer, vec![TypeArg::Invariant(sess.var_type(db, c))]);
        sess.set_return_type(applied(
            db,
            pair,
            vec![TypeArg::Invariant(cons_a), TypeArg::Invariant(prod_b)],
        ));
        sess.push_bound(a, Bound::upper(prod_c, BoundSource::Argument(0)));
        sess.push_bound(b, Bound::lower(prod_c, BoundSource::Argument(1)));
        sess.incorporate(db, &KotlinPolicy);
        assert_eq!(resolve_direction(db, &sess, c), ResolveDirection::Unknown);
    }

    /// A variable occurring only contravariantly in the call's return type
    /// resolves from its call-site upper bounds before its lower bounds;
    /// covariant, invariant, and mixed variables still prefer lower bounds,
    /// declared-only upper bounds do not widen a call-site lower bound, and
    /// multiple upper bounds resolve to their greatest lower bound regardless
    /// of order.
    #[test]
    fn contravariant_only_variable_resolves_from_upper_bounds_first() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin(
            "open class Animal
             class Cat : Animal()
             interface I1
             interface I2
             class Consumer<in T>
             class Producer<out T>
             class Box<T>",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file_id);
        let lookup = |name: &str| {
            vlie_declaration_index::workspace_type_index(db)
                .lookup("", name)
                .first()
                .copied()
                .expect("declared in fixture")
        };
        let animal = applied(db, lookup("Animal"), vec![]);
        let cat = applied(db, lookup("Cat"), vec![]);
        let i1 = applied(db, lookup("I1"), vec![]);
        let i2 = applied(db, lookup("I2"), vec![]);
        let consumer = lookup("Consumer");
        let producer = lookup("Producer");
        let box_id = lookup("Box");

        // Contravariant-only `Consumer<T>` with lower `Cat` and call-site upper
        // `Animal` -> resolves from upper bound to `Animal`.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, t))],
        ));
        sess.push_bound(t, Bound::lower(cat, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::upper(animal, BoundSource::Argument(1)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent);
        assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(animal));

        // Same bounds under covariant `Producer<T>` and invariant `Box<T>` ->
        // resolves from lower bound to `Cat`.
        for (wrapper, label) in [(producer, "Producer<T>"), (box_id, "Box<T>")] {
            let mut sess = InferenceSession::new(view);
            sess.nullable_occurrences = true;
            let t = sess.new_var(InferVarFlavour::Invocation);
            sess.set_return_type(applied(
                db,
                wrapper,
                vec![TypeArg::Invariant(sess.var_type(db, t))],
            ));
            sess.push_bound(t, Bound::lower(cat, BoundSource::Argument(0)));
            sess.push_bound(t, Bound::upper(animal, BoundSource::Argument(1)));
            sess.solve(
                db,
                &KotlinPolicy,
                CompletionMode::Kotlin(KotlinCompletionMode::Full),
            );
            assert!(!sess.inconsistent, "{label}");
            assert_eq!(
                sess.var(t).and_then(|v| v.instantiation),
                Some(cat),
                "{label}"
            );
        }

        // Declared-only upper bound `T : Animal` with call-site lower `Cat` ->
        // stays `Cat` instead of widening to the declared bound.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, t))],
        ));
        sess.push_bound(t, Bound::lower(cat, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::upper(animal, BoundSource::DeclaredBound));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent);
        assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(cat));

        // Multiple upper bounds (`Animal`, `Cat`) resolve to `Cat` in either
        // arrival order.
        for pair in [[animal, cat], [cat, animal]] {
            let mut sess = InferenceSession::new(view);
            sess.nullable_occurrences = true;
            let t = sess.new_var(InferVarFlavour::Invocation);
            sess.set_return_type(applied(
                db,
                consumer,
                vec![TypeArg::Invariant(sess.var_type(db, t))],
            ));
            sess.push_bound(t, Bound::upper(pair[0], BoundSource::Argument(0)));
            sess.push_bound(t, Bound::upper(pair[1], BoundSource::Argument(1)));
            sess.solve(
                db,
                &KotlinPolicy,
                CompletionMode::Kotlin(KotlinCompletionMode::Full),
            );
            assert!(!sess.inconsistent);
            assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(cat));
        }

        // Incomparable interface upper bounds (`I1`, `I2`) resolve to their
        // intersection `I1 & I2`.
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, t))],
        ));
        sess.push_bound(t, Bound::upper(i1, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::upper(i2, BoundSource::Argument(1)));
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent);
        let solved = sess.var(t).and_then(|v| v.instantiation).expect("solved");
        let TypeKind::Intersection(parts) = solved.kind(db) else {
            panic!("expected intersection of I1 & I2, got {solved:?}");
        };
        assert_eq!(parts.len(), 2);
        assert!(parts.contains(&i1) && parts.contains(&i2));
    }

    #[test]
    fn resolve_direction_follows_fixed_return_type_variable() {
        let mut db = TestDb::new();
        let (_, file_id) = db.add_kotlin("class Consumer<in T>");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, file_id);
        let consumer = vlie_declaration_index::workspace_type_index(db)
            .lookup("", "Consumer")
            .first()
            .copied()
            .expect("Consumer declared");

        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let alpha = sess.new_var(InferVarFlavour::Invocation);
        let beta = sess.new_var(InferVarFlavour::Invocation);
        sess.set_return_type(sess.var_type(db, alpha));
        let consumer_beta = applied(
            db,
            consumer,
            vec![TypeArg::Invariant(sess.var_type(db, beta))],
        );
        sess.fix(db, &KotlinPolicy, alpha, consumer_beta);

        assert_eq!(
            resolve_direction(db, &sess, beta),
            ResolveDirection::ToSupertype
        );
    }
}
