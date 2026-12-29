// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_def::ClassViewKey;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_types::{
    InferVarFlavour, InferVarId, IntegerConstant, Nullability, PrimitiveType, Type, TypeArg,
    TypeKind,
};

use super::super::super::bounds::{Bound, BoundSource};
use super::super::super::{
    CompletionMode, Constraint, InferencePolicy, InferenceSession, KotlinCompletionMode, Reduced,
    Rel, Resolution, StepSet,
};
use super::super::KotlinPolicy;

fn applied<'db>(
    db: &'db dyn vlie_salsa::Db,
    base: TypeId<'db>,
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

/// Integer-literal-type approximation runs inside the solver through
/// `KotlinPolicy::approximate`: `KotlinPolicy::resolve` preserves the
/// [`TypeKind::IntegerLiteral`] until `approximate` settles it to `Int` by
/// default, to a fitting proper upper bound (`Long`, `Byte`, `Long?`), to
/// `UInt` / `ULong` for unsigned `1u`, preserves `Nothing?` nullability
/// from lower bounds (`Long?` / `Int?`), ignores non-fitting upper bounds
/// (`Byte` for `300`), settles nested literals inside compound types through
/// `fix_next`, and keeps `Comparable<T>` (`maxOf(1, 2)`) open until resolution.
#[test]
fn integer_literal_type_approximates_inside_solver_through_policy_approximate() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin("class Box<T>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let int_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let long_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Long);
    let byte_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Byte);
    let long_nullable = Type::new(
        db,
        crate::kotlin_view::builtin(db, view, "Long")
            .kind(db)
            .clone(),
        Nullability::Nullable,
    );
    let int_nullable = Type::new(
        db,
        crate::kotlin_view::builtin(db, view, "Int")
            .kind(db)
            .clone(),
        Nullability::Nullable,
    );
    let uint_ty = crate::kotlin_view::builtin(db, view, "UInt");
    let ulong_ty = crate::kotlin_view::builtin(db, view, "ULong");
    let number_ty = crate::kotlin_view::builtin(db, view, "Number");
    let null_ty = Type::null_type(db);
    let box_id = vlie_def::workspace_type_index(db)
        .lookup("", "Box")
        .first()
        .copied()
        .expect("Box declared");
    let comparable_id = vlie_def::kotlin_builtin_type_id_in_view(db, view, "Comparable")
        .expect("kotlin.Comparable");

    let ilt = |value: Option<i64>, unsigned: bool| {
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant { value, unsigned }),
            Nullability::NotNull,
        )
    };
    let one = ilt(Some(1), false);
    let two = ilt(Some(2), false);
    let three_hundred = ilt(Some(300), false);
    let one_u = ilt(Some(1), true);

    // 1. `resolve` keeps the literal type; `approximate` settles it to `Int` by default.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(one, BoundSource::Argument(0)));
    sess.incorporate(db, &KotlinPolicy);
    let resolved = KotlinPolicy.resolve(db, &sess, sess.var(t).expect("t"), StepSet::EqLower);
    assert!(
        matches!(resolved, Resolution::Solved(ty) if ty == one),
        "resolve must leave ILT unapproximated for approximate()"
    );
    assert_eq!(
        KotlinPolicy.approximate(db, &sess, sess.var(t).expect("t"), one),
        int_ty
    );
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(int_ty));

    // 2. Upper bound naming `Long` settles `1` to `Long` (e.g. `val x: Long = id(1)`).
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(one, BoundSource::Argument(0)));
    sess.push_bound(t, Bound::upper(long_ty, BoundSource::ExpectedType));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(long_ty));

    // 3. Unsigned literal `1u` settles to `UInt` by default and `ULong` with upper bound `ULong`.
    for (upper, expected, label) in [
        (None, uint_ty, "1u default UInt"),
        (Some(ulong_ty), ulong_ty, "1u with ULong upper bound"),
    ] {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(t, Bound::lower(one_u, BoundSource::Argument(0)));
        if let Some(u) = upper {
            sess.push_bound(t, Bound::upper(u, BoundSource::ExpectedType));
        }
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // 4. `maxOf(1, 2)` (`T : Comparable<T>`) settles to `Int` without target
    //    and `Long` / `Byte` with a fitting target without early default settling.
    for (target, expected, label) in [
        (None, int_ty, "maxOf(1, 2) default Int"),
        (Some(long_ty), long_ty, "val x: Long = maxOf(1, 2)"),
        (Some(byte_ty), byte_ty, "val x: Byte = maxOf(1, 2)"),
    ] {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        let comp_t = applied(
            db,
            comparable_id,
            vec![TypeArg::Invariant(sess.var_type(db, t))],
        );
        sess.push_bound(t, Bound::upper(comp_t, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::lower(one, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::lower(two, BoundSource::Argument(1)));
        if let Some(u) = target {
            sess.push_bound(t, Bound::upper(u, BoundSource::ExpectedType));
        }
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // 5. Nullable literal (`pick(1, null)`) settles to `Int?` by default and
    //    `Long?` when bounded above by `Long?`.
    for (upper, expected, label) in [
        (None, int_nullable, "pick(1, null) default Int?"),
        (
            Some(long_nullable),
            long_nullable,
            "val x: Long? = pick(1, null)",
        ),
    ] {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        sess.push_bound(t, Bound::lower(one, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::lower(null_ty, BoundSource::Argument(1)));
        if let Some(u) = upper {
            sess.push_bound(t, Bound::upper(u, BoundSource::ExpectedType));
        }
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // 6. Non-fitting upper bound (`Byte` for `300`) and non-integer upper bound
    //    (`Number` for `1`) fall back to `Int`, and nested literals in compound
    //    types (`Box<ILT(1)>`) approximate through `fix_next` to `Box<Int>`.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::upper(byte_ty, BoundSource::ExpectedType));
    assert_eq!(
        KotlinPolicy.approximate(db, &sess, sess.var(t).expect("t"), three_hundred),
        int_ty
    );

    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(one, BoundSource::Argument(0)));
    sess.push_bound(t, Bound::upper(number_ty, BoundSource::ExpectedType));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(int_ty));

    let box_ilt = applied(db, box_id, vec![TypeArg::Invariant(one)]);
    let box_int = applied(db, box_id, vec![TypeArg::Invariant(int_ty)]);
    assert_eq!(
        KotlinPolicy.approximate(db, &sess, sess.var(t).expect("t"), box_ilt),
        box_int
    );

    // 7. Nested compound literal solution runs through `sess.solve` (`fix_next`).
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(box_ilt, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(box_int));
}

/// `reduce_integer_literal` handles both `kotlin.Comparable` and
/// `java.lang.Comparable` (including contravariant `Comparable<? super T>`,
/// ground fitting vs non-fitting checks, and `*` / `Nothing`), decomposes
/// RHS intersections, aliases, flexible types, and captures, and rejects
/// non-supertype non-ground compound targets (`Box<α>`, `Array<α>`,
/// `(α) -> Unit`, rigid `TypeParam`, reverse subtyping, and equality).
#[test]
fn integer_literal_reduction_covers_java_comparable_decompositions_and_rejections() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin("class Box<T>\nclass Pair<A, B>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let int_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let long_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Long);
    let byte_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Byte);
    let any_ty = crate::kotlin_view::builtin(db, view, "Any");
    let number_ty = crate::kotlin_view::builtin(db, view, "Number");
    let nothing_ty = Type::new_never(db, Nullability::NotNull);
    let box_id = vlie_def::workspace_type_index(db)
        .lookup("", "Box")
        .first()
        .copied()
        .expect("Box declared");
    let java_comp_id = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("java.lang", &["Comparable"]),
    );
    let ilt = |value: Option<i64>, unsigned: bool| {
        Type::new(
            db,
            TypeKind::IntegerLiteral(IntegerConstant { value, unsigned }),
            Nullability::NotNull,
        )
    };
    let one = ilt(Some(1), false);
    let two = ilt(Some(2), false);
    let three_hundred = ilt(Some(300), false);
    let one_u = ilt(Some(1), true);

    // 1. Java `T extends java.lang.Comparable<? super T>` solves to `Int`
    //    by default and `Long` / `Byte` with a fitting target.
    for (target, expected, label) in [
        (None, int_ty, "Java Comparable default Int"),
        (Some(long_ty), long_ty, "Java Comparable Long target"),
        (Some(byte_ty), byte_ty, "Java Comparable Byte target"),
    ] {
        let mut sess = InferenceSession::new(view);
        sess.nullable_occurrences = true;
        let t = sess.new_var(InferVarFlavour::Invocation);
        let comp_super_t = applied(
            db,
            java_comp_id,
            vec![TypeArg::Contravariant(sess.var_type(db, t))],
        );
        sess.push_bound(t, Bound::upper(comp_super_t, BoundSource::DeclaredBound));
        sess.push_bound(t, Bound::lower(one, BoundSource::Argument(0)));
        sess.push_bound(t, Bound::lower(two, BoundSource::Argument(1)));
        if let Some(u) = target {
            sess.push_bound(t, Bound::upper(u, BoundSource::ExpectedType));
        }
        sess.solve(
            db,
            &KotlinPolicy,
            CompletionMode::Kotlin(KotlinCompletionMode::Full),
        );
        assert!(!sess.inconsistent, "{label}");
        assert_eq!(
            sess.var(t).and_then(|v| v.instantiation),
            Some(expected),
            "{label}"
        );
    }

    // 2. Ground `java.lang.Comparable<...>` checks fitting/star/Nothing and
    //    rejects non-fitting (`Any`, `Byte` for 300, `Long` for 1u).
    let sess = InferenceSession::new(view);
    let check_rel = |lhs: Type<'_>, rhs: Type<'_>, rel: Rel| {
        let mut out = Reduced::default();
        KotlinPolicy.reduce(
            db,
            &sess,
            Constraint {
                lhs,
                rhs,
                rel,
                source: BoundSource::Argument(0),
            },
            &mut out,
        )
    };
    assert!(check_rel(
        one,
        applied(db, java_comp_id, vec![TypeArg::Star]),
        Rel::Subtype
    ));
    assert!(check_rel(
        one,
        applied(db, java_comp_id, vec![TypeArg::Contravariant(nothing_ty)]),
        Rel::Subtype
    ));
    assert!(!check_rel(
        one,
        applied(db, java_comp_id, vec![TypeArg::Invariant(any_ty)]),
        Rel::Subtype
    ));
    assert!(!check_rel(
        three_hundred,
        applied(db, java_comp_id, vec![TypeArg::Invariant(byte_ty)]),
        Rel::Subtype
    ));
    assert!(!check_rel(
        one_u,
        applied(db, java_comp_id, vec![TypeArg::Invariant(long_ty)]),
        Rel::Subtype
    ));

    // 3. Non-ground rejections and decompositions.
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let a = sess.new_var(InferVarFlavour::Invocation);
    let ta = sess.var_type(db, a);
    let box_a = applied(db, box_id, vec![TypeArg::Invariant(ta)]);
    let arr_a = Type::new(db, TypeKind::Array(ta), Nullability::NotNull);
    let fn_a = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([ta]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let rigid_tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let comp_a = applied(db, java_comp_id, vec![TypeArg::Invariant(ta)]);

    fn check_open<'db>(
        db: &'db dyn vlie_salsa::Db,
        sess: &InferenceSession<'db>,
        lhs: Type<'db>,
        rhs: Type<'db>,
        rel: Rel,
    ) -> (bool, Vec<(InferVarId, Bound<'db>)>) {
        let mut out = Reduced::default();
        (
            KotlinPolicy.reduce(
                db,
                sess,
                Constraint {
                    lhs,
                    rhs,
                    rel,
                    source: BoundSource::Argument(0),
                },
                &mut out,
            ),
            out.bounds,
        )
    }

    // Non-supertype non-ground targets fail under Subtype, reverse Subtype, and Equal.
    for bad in [box_a, arr_a, fn_a, rigid_tp] {
        assert!(
            !check_open(db, &sess, one, bad, Rel::Subtype).0,
            "one <: {bad:?}"
        );
        assert!(
            !check_open(db, &sess, bad, one, Rel::Subtype).0,
            "{bad:?} <: one"
        );
        assert!(
            !check_open(db, &sess, one, bad, Rel::Equal).0,
            "one = {bad:?}"
        );
        assert!(
            !check_open(db, &sess, bad, one, Rel::Equal).0,
            "{bad:?} = one"
        );
    }
    assert!(!check_open(db, &sess, one, comp_a, Rel::Equal).0);
    assert!(!check_open(db, &sess, comp_a, one, Rel::Subtype).0);

    // RHS intersection `Number & Comparable<α>`: signed succeeds, unsigned fails.
    let num_and_comp = Type::new(
        db,
        TypeKind::Intersection(Box::new([number_ty, comp_a])),
        Nullability::NotNull,
    );
    let (ok, bounds) = check_open(db, &sess, one, num_and_comp, Rel::Subtype);
    assert!(ok);
    assert_eq!(
        bounds,
        vec![(a, Bound::lower(one, BoundSource::Argument(0)))]
    );
    assert!(!check_open(db, &sess, one_u, num_and_comp, Rel::Subtype).0);

    // Alias, Flexible, and Captured decompositions.
    let alias_comp = Type::new(
        db,
        TypeKind::Alias {
            alias_id: box_id,
            expansion: comp_a,
        },
        Nullability::NotNull,
    );
    let (ok, bounds) = check_open(db, &sess, one, alias_comp, Rel::Subtype);
    assert!(ok);
    assert_eq!(
        bounds,
        vec![(a, Bound::lower(one, BoundSource::Argument(0)))]
    );

    let flex_comp = Type::new(
        db,
        TypeKind::Flexible {
            lower: comp_a,
            upper: comp_a,
        },
        Nullability::NotNull,
    );
    let (ok, bounds) = check_open(db, &sess, one, flex_comp, Rel::Subtype);
    assert!(ok);
    assert_eq!(
        bounds,
        vec![(a, Bound::lower(one, BoundSource::Argument(0)))]
    );

    let cap_with_lower = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: any_ty,
            lower: Some(ta),
            site: vlie_types::CaptureSite::Argument(0),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let (ok, bounds) = check_open(db, &sess, one, cap_with_lower, Rel::Subtype);
    assert!(ok);
    assert_eq!(
        bounds,
        vec![(a, Bound::lower(one, BoundSource::Argument(0)))]
    );

    let cap_no_lower = Type::new(
        db,
        TypeKind::Captured {
            owner: box_id,
            index: 0,
            upper: any_ty,
            lower: None,
            site: vlie_types::CaptureSite::Argument(1),
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    assert!(!check_open(db, &sess, one, cap_no_lower, Rel::Subtype).0);
}

/// Stack-safe postorder nested literal approximation handles deeply nested
/// compound types (`Box<...<ILT>...>` of depth 2,000) without stack
/// overflow (`REQ-9889`) and memoizes shared-subtree DAGs (`Pair<X, X>` of
/// depth 24) in linear time when solved through `sess.solve`.
#[test]
fn nested_literal_approximation_is_stack_safe_on_deep_types_and_memoizes_shared_dags() {
    let mut db = TestDb::new();
    let (_, file_id) = db.add_kotlin("class Box<T>\nclass Pair<A, B>");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, file_id);
    let int_ty = crate::kotlin_view::value_type(db, view, PrimitiveType::Int);
    let box_id = vlie_def::workspace_type_index(db)
        .lookup("", "Box")
        .first()
        .copied()
        .expect("Box declared");
    let pair_id = vlie_def::workspace_type_index(db)
        .lookup("", "Pair")
        .first()
        .copied()
        .expect("Pair declared");
    let one = Type::new(
        db,
        TypeKind::IntegerLiteral(IntegerConstant {
            value: Some(1),
            unsigned: false,
        }),
        Nullability::NotNull,
    );

    // 1. Deeply nested Box<Box<...<ILT>...>> solved through `sess.solve` (`fix_next`).
    const DEPTH: usize = 2_000;
    let mut deep_ilt = one;
    let mut deep_int = int_ty;
    for _ in 0..DEPTH {
        deep_ilt = applied(db, box_id, vec![TypeArg::Invariant(deep_ilt)]);
        deep_int = applied(db, box_id, vec![TypeArg::Invariant(deep_int)]);
    }
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(deep_ilt, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(deep_int));

    // 2. Shared-subtree diamond DAG of depth 24 (2^24 logical leaves, 25 unique nodes).
    const DAG_DEPTH: usize = 24;
    let mut dag_ilt = one;
    let mut dag_int = int_ty;
    for _ in 0..DAG_DEPTH {
        dag_ilt = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(dag_ilt), TypeArg::Invariant(dag_ilt)],
        );
        dag_int = applied(
            db,
            pair_id,
            vec![TypeArg::Invariant(dag_int), TypeArg::Invariant(dag_int)],
        );
    }
    let mut sess = InferenceSession::new(view);
    sess.nullable_occurrences = true;
    let t = sess.new_var(InferVarFlavour::Invocation);
    sess.push_bound(t, Bound::lower(dag_ilt, BoundSource::Argument(0)));
    sess.solve(
        db,
        &KotlinPolicy,
        CompletionMode::Kotlin(KotlinCompletionMode::Full),
    );
    assert!(!sess.inconsistent);
    assert_eq!(sess.var(t).and_then(|v| v.instantiation), Some(dag_int));
}
