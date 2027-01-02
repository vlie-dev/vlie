// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{CompletionMode, InferenceSession, KotlinCompletionMode};
use vlie_inference_constraints_kotlin::KotlinPolicy;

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
