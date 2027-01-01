// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::TestDb;
use vlie_type_model::{CaptureSite, InferVarFlavour, Nullability, Type, TypeArg, TypeKind};

use super::{ApproxDirection, approximate_type};
use crate::KotlinPolicy;
use vlie_inference_constraints::bounds::{Bound, BoundSource};
use vlie_inference_constraints::{
    CompletionMode, InferenceSession, KotlinCompletionMode,
};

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

/// Structural approximation runs on a heap-backed stack (deep nesting does not
/// overflow, `REQ-9889`), while nested capture-bound unfolding stops at
/// `MAX_APPROX_DEPTH` and recursive F-bound placeholders terminate via
/// `active_self`.
#[test]
fn captured_type_approximation_handles_deep_nesting_and_respects_capture_depth_limit() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Dog
         class Producer<out T>
         class Box<T>
         class Box0<T>
         class Box1<T>
         class Box2<T>
         class Box3<T>
         class Box4<T>
         class Box5<T>
         interface Self<out S : Self<S>>
         interface Sink<in S : Sink<S>>",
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
    let dog = applied(db, lookup("Dog"), vec![]);
    let producer_id = lookup("Producer");
    let box_id = lookup("Box");
    let box_ids = [
        lookup("Box0"),
        lookup("Box1"),
        lookup("Box2"),
        lookup("Box3"),
        lookup("Box4"),
        lookup("Box5"),
    ];
    let self_id = lookup("Self");

    // 1. 300-deep structural nesting `Producer<...<Captured(out Dog)>...>`
    //    approximates iteratively without consuming 300 Rust stack frames.
    const DEPTH: usize = 300;
    let mut deep_in = captured(db, box_id, 0, dog, None, Nullability::NotNull, 0);
    let mut deep_expected = dog;
    for _ in 0..DEPTH {
        deep_in = applied(db, producer_id, vec![TypeArg::Invariant(deep_in)]);
        deep_expected = applied(db, producer_id, vec![TypeArg::Invariant(deep_expected)]);
    }
    assert_eq!(
        approximate_type(db, view, deep_in, ApproxDirection::ToSupertype),
        deep_expected,
        "300-deep Producer<...<CAP>...> must approximate iteratively"
    );

    // 2. Capture-unfolding depth limit (`MAX_APPROX_DEPTH = 4`): 6 distinct
    //    nested captures unfold 4 layers (`Box0..Box3`) and widen `Box4`'s
    //    capture at depth 4 to `Box4<*>`.
    let mut chain = dog;
    for (slot, &owner) in box_ids.iter().enumerate().rev() {
        let cap = captured(db, owner, 0, chain, None, Nullability::NotNull, slot as u16);
        chain = applied(db, owner, vec![TypeArg::Invariant(cap)]);
    }
    let approx = approximate_type(db, view, chain, ApproxDirection::ToSupertype);
    assert!(
        !super::contains_captured(db, approx),
        "approximated chain must be capture-free"
    );
    let mut expected = applied(db, box_ids[4], vec![TypeArg::Star]);
    for &owner in box_ids[..4].iter().rev() {
        expected = applied(db, owner, vec![TypeArg::Covariant(expected)]);
    }
    assert_eq!(approx, expected);

    // 3. Recursive F-bound capture `Captured(upper = Self<CAPTURE_SELF>)`
    //    terminates cleanly via `active_self` to `Self<*>`.
    for owner in [self_id, lookup("Sink")] {
        let self_placeholder = Type::capture_self_placeholder(db, owner, 0);
        let self_bound = applied(db, owner, vec![TypeArg::Invariant(self_placeholder)]);
        let f_cap = captured(db, owner, 0, self_bound, None, Nullability::NotNull, 7);
        assert_eq!(
            approximate_type(db, view, f_cap, ApproxDirection::ToSupertype),
            applied(db, owner, vec![TypeArg::Star])
        );
    }
}

#[test]
fn approximate_captures_handles_depth_28_diamond_dag() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Dog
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
    let dog = applied(db, lookup("Dog"), vec![]);
    let box_id = lookup("Box");
    let pair_id = lookup("Pair");

    let mut dag = captured(db, box_id, 0, dog, None, Nullability::NotNull, 0);
    let mut expected = dog;
    for _ in 0..28 {
        dag = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(dag), TypeArg::Invariant(dag)],
        );
        expected = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(expected), TypeArg::Invariant(expected)],
        );
    }
    assert_eq!(super::approximate_captures(db, view, dag, true), expected);
}

#[test]
fn dependent_captured_upper_bound_keeps_a_proper_result() {
    let (mut db, file) = TestDb::single_kotlin("class Self<T : Self<T>>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let owner = vlie_declaration_index::workspace_type_index(db).lookup("", "Self")[0];
    let placeholder = Type::capture_self_placeholder(db, owner, 0);
    let cap = captured(
        db,
        owner,
        0,
        applied(db, owner, vec![TypeArg::Invariant(placeholder)]),
        None,
        Nullability::NotNull,
        0,
    );
    let upper = applied(db, owner, vec![TypeArg::Invariant(cap)]);
    let intersection = Type::new(
        db,
        TypeKind::Intersection(vec![upper, cap].into_boxed_slice()),
        Nullability::NotNull,
    );
    let mut checker = vlie_type_relations::SubtypeChecker::new(db, view);
    assert!(checker.is_subtype(intersection, cap));
    assert!(checker.is_subtype(cap, intersection));
    let lower_capture = captured(
        db,
        owner,
        0,
        upper,
        Some(intersection),
        Nullability::NotNull,
        1,
    );
    assert!(checker.is_subtype(intersection, lower_capture));
    assert!(approximate_type(db, view, intersection, ApproxDirection::ToSubtype).is_nothing(db));

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.set_return_type(sess.var_type(db, t));
    sess.push_bound(
        t,
        Bound::upper(cap, BoundSource::IncorporatedFromDeclaredBound),
    );
    sess.push_bound(
        t,
        Bound::upper(upper, BoundSource::IncorporatedFromDeclaredBound),
    );
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    let result = sess
        .var(t)
        .and_then(|v| v.instantiation)
        .expect("dependent result");
    assert!(!result.is_nothing(db));
    assert!(checker.is_subtype(result, cap));
    assert!(checker.is_subtype(result, upper));
}

#[test]
fn definitely_non_null_captured_intersection_approximates_to_non_null_upper() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin(
        "class Box<E>
         class Unbounded<U>
         class NonNullBound<V : Any>",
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
    let box_id = lookup("Box");
    let unbounded_id = lookup("Unbounded");
    let non_null_id = lookup("NonNullBound");
    let string_ty = vlie_type_views::kotlin_view::builtin(db, view, "String");
    let string_n = Type::new(db, string_ty.kind(db).clone(), Nullability::Nullable);
    let any_ty = vlie_type_views::kotlin_view::builtin(db, view, "Any");
    let any_n = Type::new(db, any_ty.kind(db).clone(), Nullability::Nullable);
    let u_ty = Type::new(
        db,
        TypeKind::TypeParam {
            owner: unbounded_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let u_n = Type::new(db, u_ty.kind(db).clone(), Nullability::Nullable);
    let v_ty = Type::new(
        db,
        TypeKind::TypeParam {
            owner: non_null_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let v_n = Type::new(db, v_ty.kind(db).clone(), Nullability::Nullable);

    for (slot, upper, expected) in [
        (0u16, string_n, string_ty),
        (1, any_n, any_ty),
        (
            2,
            u_n,
            vlie_type_hierarchy::kotlin_nullability::definitely_non_null(db, view, u_ty),
        ),
        (3, v_n, v_ty),
    ] {
        let cap = captured(db, box_id, 0, upper, None, Nullability::NotNull, slot);
        let dnn = vlie_type_hierarchy::kotlin_nullability::definitely_non_null(db, view, cap);
        assert_eq!(
            approximate_type(db, view, dnn, ApproxDirection::ToSupertype),
            expected
        );
    }
}
