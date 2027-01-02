// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::InferenceSession;
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_inference_constraints_kotlin::direction::{ResolveDirection, resolve_direction};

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
