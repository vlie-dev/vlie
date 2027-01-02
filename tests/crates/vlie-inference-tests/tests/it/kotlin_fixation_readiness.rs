// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::{DeclOrigin, FqName, TypeId};
use vlie_test_mocks::TestDb;
use vlie_type_model::{InferVarFlavour, IntegerConstant, TypeArg};

use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{InferencePolicy, InferenceSession};
use vlie_inference_constraints_kotlin::KotlinPolicy;
use vlie_inference_constraints_kotlin::readiness::{
    contains_integer_literal, fixation_readiness, has_proper_declared_upper_bound,
};
use vlie_salsa::Db;
use vlie_type_model::{InferVarId, Nullability, Type, TypeKind};

fn named<'db>(db: &'db dyn Db, name: &str, nullability: Nullability) -> Type<'db> {
    let base = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]));
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::default(),
            outer: None,
        },
        nullability,
    )
}

fn generic<'db>(db: &'db dyn Db, name: &str, arg: Type<'db>) -> Type<'db> {
    let base = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("p", &[name]));
    Type::new(
        db,
        TypeKind::Applied {
            base,
            args: Box::new([TypeArg::Invariant(arg)]),
            outer: None,
        },
        Nullability::NotNull,
    )
}

fn next_var<'db>(db: &'db dyn Db, sess: &mut InferenceSession<'db>) -> InferVarId {
    sess.incorporate(db, &KotlinPolicy);
    KotlinPolicy
        .next_to_fix(db, sess)
        .expect("at least one open variable exists")
        .0
}

/// K2's `VariableReadinessCalculator` ranks each readiness quality
/// lexicographically and breaks ties by declaration order (earlier wins).
/// Every pair puts the lower-readiness variable first so declaration order
/// alone cannot satisfy the assertion.
#[test]
fn fixation_readiness_follows_k2_priority_order_and_breaks_ties_by_declaration_order() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let foo = named(db, "Foo", Nullability::NotNull);
    let foo_flexible = named(db, "Foo", Nullability::Unknown);
    let bar = named(db, "Bar", Nullability::NotNull);
    let null_ty = Type::null_type(db);
    let ilt = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );
    let new_session = || {
        let mut s = InferenceSession::new(view);
        s.nullable_occurrences = true;
        let a = s.new_var(InferVarFlavour::Invocation);
        let b = s.new_var(InferVarFlavour::Invocation);
        (s, a, b)
    };

    // 1. Proper non-declared constraint beats declared-only upper bound.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::upper(foo, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(
        next_var(db, &mut sess),
        b,
        "proper non-declared beats declared"
    );

    // 2. Proper non-declared constraint beats recursive self-type declared
    //    bound (`interface SelfType<S : SelfType<S>>`); recursive self-type
    //    declared bound beats wholly unbounded, whereas a non-recursive
    //    generic bound (`interface Comp<T>`, like `Comparable<T>`) does not
    //    qualify as a self-type constraint.
    let mut self_db = TestDb::new();
    self_db.add_kotlin("interface SelfType<S : SelfType<S>>\ninterface Comp<T>");
    self_db.seal_workspace();
    let sdb = self_db.db();
    let lookup = |name: &str| {
        vlie_declaration_index::workspace_type_index(sdb)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture")
    };
    let applied_arg = |base, arg| {
        Type::new(
            sdb,
            TypeKind::Applied {
                base,
                args: Box::new([arg]),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let self_id = lookup("SelfType");
    let comp_id = lookup("Comp");
    let sbar = named(sdb, "Bar", Nullability::NotNull);

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let self_bound = applied_arg(self_id, TypeArg::Invariant(sess.var_type(sdb, a)));
    sess.push_bound(a, Bound::upper(self_bound, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::upper(sbar, BoundSource::ExpectedType));
    assert_eq!(
        next_var(sdb, &mut sess),
        b,
        "proper arg beats self-type bound"
    );

    // Positive recursive self-type bound (`B : SelfType<B>`, non-ground so
    // the declared-upper-bound fallback cannot select it).
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [_a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let self_bound = applied_arg(self_id, TypeArg::Invariant(sess.var_type(sdb, b)));
    sess.push_bound(b, Bound::upper(self_bound, BoundSource::DeclaredBound));
    sess.incorporate(sdb, &KotlinPolicy);
    assert!(
        fixation_readiness(sdb, &sess, sess.var(b).expect("b")).has_proper_constraints,
        "recursive self-type bound sets HAS_PROPER_CONSTRAINTS"
    );
    assert!(
        !has_proper_declared_upper_bound(sdb, &sess, sess.var(b).expect("b")),
        "non-ground SelfType<B> must not rely on the ground declared-upper-bound fallback"
    );
    assert_eq!(
        KotlinPolicy.next_to_fix(sdb, &sess).expect("open").0,
        b,
        "recursive self-type bound beats unbounded"
    );

    // Star-projected recursive self-type bound (`B : SelfType<*>`) also
    // qualifies on quality 1 itself, not merely via the fallback.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [_a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let self_bound = applied_arg(self_id, TypeArg::Star);
    sess.push_bound(b, Bound::upper(self_bound, BoundSource::DeclaredBound));
    sess.incorporate(sdb, &KotlinPolicy);
    assert!(
        fixation_readiness(sdb, &sess, sess.var(b).expect("b")).has_proper_constraints,
        "star-projected recursive self-type bound sets HAS_PROPER_CONSTRAINTS"
    );
    assert_eq!(
        KotlinPolicy.next_to_fix(sdb, &sess).expect("open").0,
        b,
        "star-projected recursive self-type bound beats unbounded"
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    let comp_bound = applied_arg(comp_id, TypeArg::Invariant(sess.var_type(sdb, b)));
    sess.push_bound(b, Bound::upper(comp_bound, BoundSource::DeclaredBound));
    sess.incorporate(sdb, &KotlinPolicy);
    assert!(
        !fixation_readiness(sdb, &sess, sess.var(b).expect("b")).has_proper_constraints,
        "non-recursive generic bound (like Comparable<T>) must not set HAS_PROPER_CONSTRAINTS"
    );
    assert_eq!(
        KotlinPolicy.next_to_fix(sdb, &sess).expect("open").0,
        a,
        "non-recursive generic bound (like Comparable<T>) is not a self-type constraint"
    );

    // 3. No compound dependency on another open variable beats one with a
    //    compound dependency (`Box<β> <: α` postpones `α` until `β` fixes).
    let (mut sess, a, b) = new_session();
    let box_b = generic(db, "Box", sess.var_type(db, b));
    sess.push_bound(a, Bound::lower(box_b, BoundSource::Argument(0)));
    sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(1)));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(
        next_var(db, &mut sess),
        b,
        "independent variable beats dependent"
    );

    // 4. Non-trivial proper constraint beats trivial lower `Nothing?`.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::lower(null_ty, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(
        next_var(db, &mut sess),
        b,
        "non-trivial beats lower Nothing?"
    );

    // 5. Direct call-site constraint beats one incorporated from a declared
    //    upper bound.
    let (mut sess, a, b) = new_session();
    sess.push_bound(
        a,
        Bound::equal(foo, BoundSource::IncorporatedFromDeclaredBound),
    );
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(
        next_var(db, &mut sess),
        b,
        "direct call constraint beats declared-upper-incorporated"
    );

    // 6. Reified type parameter beats non-reified when both have direct
    //    proper non-trivial constraints.
    let (mut sess, a, b) = new_session();
    sess.mark_reified(b);
    sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(next_var(db, &mut sess), b, "reified beats non-reified");

    // 7. Flexible (platform) lower bound beats non-flexible lower bound.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::equal(foo, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::lower(foo_flexible, BoundSource::Argument(1)));
    assert_eq!(next_var(db, &mut sess), b, "flexible lower beats rigid");

    // 8. Non-ILT constraint beats ILT-only constraint.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::lower(ilt, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(next_var(db, &mut sess), b, "non-ILT beats ILT-only");

    // 9. No explicit lower `Nothing`/`Nothing?` beats having one alongside
    //    another proper bound.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
    sess.push_bound(a, Bound::lower(null_ty, BoundSource::Argument(1)));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    assert_eq!(
        next_var(db, &mut sess),
        b,
        "no lower Nothing? beats lower Nothing?"
    );

    // 10. Proper equality beats proper lower.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::equal(bar, BoundSource::Argument(1)));
    assert_eq!(next_var(db, &mut sess), b, "equality beats lower");

    // 11. Proper non-Nothing lower beats proper non-declared upper (KT-41934).
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::upper(foo, BoundSource::ExpectedType));
    sess.push_bound(b, Bound::lower(bar, BoundSource::Argument(0)));
    assert_eq!(next_var(db, &mut sess), b, "lower beats upper");

    // 12. Ties break in favor of the earlier variable in declaration order.
    let (mut sess, a, b) = new_session();
    sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::lower(bar, BoundSource::Argument(1)));
    assert_eq!(next_var(db, &mut sess), a, "tie goes to declaration order");
}

/// The declared-upper-bound fallback applies ONLY when no open variable has
/// a proper non-declared constraint: when variables tie with proper
/// arguments, declaration order wins even if a later variable carries a
/// declared upper bound (`fun <A, B : Animal> pair(a: A, b: B)`).
#[test]
fn declared_upper_bound_fallback_applies_only_when_no_variable_has_proper_constraints() {
    let mut db = TestDb::new();
    db.add_kotlin("class Foo\nopen class Animal\nclass Dog : Animal()");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let lookup = |name: &str| {
        let base = vlie_declaration_index::workspace_type_index(db)
            .lookup("", name)
            .first()
            .copied()
            .expect("declared in fixture");
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: Box::default(),
                outer: None,
            },
            Nullability::NotNull,
        )
    };
    let foo = lookup("Foo");
    let animal = lookup("Animal");
    let dog = lookup("Dog");

    // Tie with proper arguments: earlier unbounded `a` must beat later
    // declared-bounded `b` (declaration order, not declared-bound tiebreak).
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.push_bound(a, Bound::lower(foo, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::lower(dog, BoundSource::Argument(1)));
    assert_eq!(
        next_var(db, &mut sess),
        a,
        "declared bound must not override declaration order when proper constraints exist"
    );
    assert!(!sess.inconsistent);

    // Fallback with NO proper non-declared constraints: later declared-
    // bounded `b` beats earlier wholly unbounded `a`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [_a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
    assert_eq!(
        next_var(db, &mut sess),
        b,
        "declared-upper-bound fallback prefers declared-bounded over wholly unbounded"
    );

    // Fallback tie: two declared-bounded variables with no proper
    // non-declared constraints break ties by declaration order.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let [a, b] = [(); 2].map(|()| sess.new_var(InferVarFlavour::Invocation));
    sess.push_bound(a, Bound::upper(foo, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::upper(animal, BoundSource::DeclaredBound));
    assert_eq!(
        next_var(db, &mut sess),
        a,
        "declared-upper-bound fallback ties go to declaration order"
    );

    // Quality 5: a trivial `lower Nothing?` (`null`) bound must not
    // falsely satisfy `has_proper_non_trivial_other_than_declared_upper`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let v = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(
        v,
        Bound::lower(Type::null_type(db), BoundSource::Argument(0)),
    );
    sess.incorporate(db, &KotlinPolicy);
    let readiness = fixation_readiness(db, &sess, sess.var(v).unwrap());
    assert!(
        !readiness.has_proper_non_trivial_other_than_declared_upper,
        "lower Nothing? must not satisfy quality 5"
    );

    // DAG memoization: a depth-28 diamond DAG with no integer literal
    // terminates immediately instead of taking O(2^28) steps.
    let pair_id = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["Pair"]));
    let mut dag = animal;
    for _ in 0..28 {
        dag = Type::new(
            db,
            TypeKind::Applied {
                base: pair_id,
                args: Box::new([TypeArg::Invariant(dag), TypeArg::Invariant(dag)]),
                outer: None,
            },
            Nullability::NotNull,
        );
    }
    assert!(!contains_integer_literal(db, dag));
}

#[test]
fn quality_5_ignores_trivial_nothing_after_incorporated_declared_bound() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;
    let foo = named(db, "Foo", Nullability::NotNull);
    let bar = named(db, "Bar", Nullability::NotNull);
    let null_ty = Type::null_type(db);

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(
        a,
        Bound::equal(foo, BoundSource::IncorporatedFromDeclaredBound),
    );
    sess.push_bound(a, Bound::lower(null_ty, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::upper(bar, BoundSource::ExpectedType));
    sess.incorporate(db, &KotlinPolicy);

    let readiness_a = fixation_readiness(db, &sess, sess.var(a).unwrap());
    assert!(
        !readiness_a.has_proper_non_trivial_other_than_declared_upper,
        "trivial Nothing? lower bound must not satisfy quality 5 after IncorporatedFromDeclaredBound"
    );
    assert_eq!(
        KotlinPolicy.next_to_fix(db, &sess).expect("open").0,
        b,
        "direct ExpectedType on b must beat IncorporatedFromDeclaredBound + Nothing? on a"
    );
}
