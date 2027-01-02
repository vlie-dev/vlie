// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_test_mocks::TestDb;
use vlie_type_model::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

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

fn captured<'db>(
    db: &'db dyn vlie_salsa::Db,
    owner: vlie_salsa::TypeId<'db>,
    index: u16,
    upper: Type<'db>,
    lower: Option<Type<'db>>,
    nullability: Nullability,
    arg_slot: u16,
) -> Type<'db> {
    Type::new(
        db,
        TypeKind::Captured {
            owner,
            index,
            upper,
            lower,
            site: CaptureSite::Argument(arg_slot),
            siblings: Box::default(),
        },
        nullability,
    )
}

/// Post-solve declared-bound checking records each distinct violating type
/// parameter at most once (`REQ-6055`), catches recursive `Self<T>` LUB
/// violations, respects all-nullable vs mixed multi-bound intersections
/// against `T : Any`, and skips unresolved bounds.
#[test]
fn solved_approximated_argument_violating_declared_bound_is_flagged_as_declared_bound() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "interface Self<out S>
             class A : Self<A>
             class B : Self<B>
             interface I1
             interface I2
             class Rock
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
    let self_id = lookup("Self");
    let a_ty = applied(db, lookup("A"), vec![]);
    let b_ty = applied(db, lookup("B"), vec![]);
    let i1 = applied(db, lookup("I1"), vec![]);
    let i2 = applied(db, lookup("I2"), vec![]);
    let i1_n = Type::new(db, i1.kind(db).clone(), Nullability::Nullable);
    let i2_n = Type::new(db, i2.kind(db).clone(), Nullability::Nullable);
    let any = vlie_type_views::kotlin_view::builtin(db, view, "Any");
    let rock = applied(db, lookup("Rock"), vec![]);
    let box_id = lookup("Box");

    // 1. Recursive `Self<T>` LUB violation -> 1 violation recorded.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    let self_t = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, t))]);
    sess.push_bound(t, Bound::upper(self_t, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::lower(a_ty, BoundSource::Argument(0)));
    sess.push_bound(t, Bound::lower(b_ty, BoundSource::Argument(1)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert_eq!(sess.declared_bound_violations, vec![t]);

    // 2. One type parameter with two violated `where` bounds (`T : I1, T : I2`)
    //    records at most one violation for `t`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::upper(i1, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::upper(i2, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::lower(rock, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert_eq!(sess.declared_bound_violations, vec![t]);

    // 3. Two distinct violating parameters (both post-solve `Self` and
    //    incorporation-time `<A : I1, B : I2>`) record BOTH distinct variables.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let x = sess.new_var(InferVarFlavour::Invocation);
    let y = sess.new_var(InferVarFlavour::Invocation);
    let self_x = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, x))]);
    let self_y = applied(db, self_id, vec![TypeArg::Invariant(sess.var_type(db, y))]);
    sess.push_bound(x, Bound::upper(self_x, BoundSource::DeclaredBound));
    sess.push_bound(y, Bound::upper(self_y, BoundSource::DeclaredBound));
    sess.push_bound(x, Bound::lower(a_ty, BoundSource::Argument(0)));
    sess.push_bound(x, Bound::lower(b_ty, BoundSource::Argument(1)));
    sess.push_bound(y, Bound::lower(a_ty, BoundSource::Argument(2)));
    sess.push_bound(y, Bound::lower(b_ty, BoundSource::Argument(3)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert_eq!(sess.declared_bound_violations, vec![x, y]);

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let a = sess.new_var(InferVarFlavour::Invocation);
    let b = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(a, Bound::upper(i1, BoundSource::DeclaredBound));
    sess.push_bound(b, Bound::upper(i2, BoundSource::DeclaredBound));
    sess.push_bound(a, Bound::lower(rock, BoundSource::Argument(0)));
    sess.push_bound(b, Bound::lower(rock, BoundSource::Argument(1)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(sess.inconsistent);
    assert_eq!(sess.declared_bound_violations.len(), 2);
    assert!(sess.declared_bound_violations.contains(&a));
    assert!(sess.declared_bound_violations.contains(&b));

    // 4. All-nullable intersection capture (`(I1? & I2?)?`) violates `T : Any`,
    //    whereas mixed (`I1? & I2`) satisfies `T : Any`.
    let all_null_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1_n, i2_n])),
        Nullability::Nullable,
    );
    let mixed_inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([i1_n, i2])),
        Nullability::NotNull,
    );
    let cap_all_null = captured(db, box_id, 0, all_null_inter, None, Nullability::NotNull, 0);
    let cap_mixed = captured(db, box_id, 0, mixed_inter, None, Nullability::NotNull, 1);

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::upper(any, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::lower(cap_all_null, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(
        sess.inconsistent,
        "all-nullable (I1? & I2?)? violates T : Any"
    );
    assert_eq!(sess.declared_bound_violations, vec![t]);

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::upper(any, BoundSource::DeclaredBound));
    sess.push_bound(t, Bound::lower(cap_mixed, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent, "mixed (I1? & I2) satisfies T : Any");

    // 5. Unknown/error declared bound is skipped without spurious violation.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(
        t,
        Bound::upper(Type::new_error(db), BoundSource::DeclaredBound),
    );
    sess.push_bound(t, Bound::lower(rock, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert!(sess.declared_bound_violations.is_empty());
}

#[test]
fn contains_unresolved_type_handles_depth_28_diamond_dag() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin("class Pair<A, B>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let pair_id = vlie_declaration_index::workspace_type_index(db)
        .lookup("", "Pair")
        .first()
        .copied()
        .expect("Pair declared");
    let any = vlie_type_views::kotlin_view::builtin(db, view, "Any");

    let mut dag = any;
    for _ in 0..28 {
        dag = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(dag), TypeArg::Invariant(dag)],
        );
    }
    assert!(
        !vlie_inference_constraints::contains_unresolved_type(db, dag),
        "depth-28 diamond DAG of kotlin.Any must not be flagged unresolved"
    );

    let mut err_dag = Type::new_error(db);
    for _ in 0..28 {
        err_dag = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(err_dag), TypeArg::Invariant(err_dag)],
        );
    }
    assert!(vlie_inference_constraints::contains_unresolved_type(
        db, err_dag
    ));
}
