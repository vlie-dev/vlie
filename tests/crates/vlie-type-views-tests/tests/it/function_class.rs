// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_type_views::function_class`.

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::TestDb;
use vlie_type_model::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};
use vlie_type_views::function_class::{
    class_arguments, function_class, is_kotlin_function_class, is_kotlin_function_type,
    is_kotlin_reflection_callable_class, reflected_function_class, reflected_property_class,
};

use crate::{applied, synthetic_id};

#[test]
fn class_arguments_extracts_receiver_params_return_and_suspend_flag() {
    let db = TestDb::new();
    let db = db.db();
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let unit = Type::new_unit(db);

    assert_eq!(class_arguments(db, int), None);
    assert_eq!(class_arguments(db, Type::new_error(db)), None);

    let zero_arg = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let (args, suspend) = class_arguments(db, zero_arg).expect("zero-arg function");
    assert!(!suspend);
    assert_eq!(args.as_ref(), [TypeArg::Invariant(unit)]);

    let recv_suspend = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(int),
            params: Box::new([long, int]),
            ret: unit,
            suspend: true,
        },
        Nullability::Nullable,
    );
    let (args, suspend) = class_arguments(db, recv_suspend).expect("receiver suspend function");
    assert!(suspend);
    assert_eq!(
        args.as_ref(),
        [
            TypeArg::Invariant(int),
            TypeArg::Invariant(long),
            TypeArg::Invariant(int),
            TypeArg::Invariant(unit),
        ]
    );
}

#[test]
fn function_and_reflected_class_helpers_cover_regular_suspend_and_properties() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package kotlin.reflect\n\
         interface KFunction0<out R>\n\
         interface KFunction2<in P1, in P2, out R>\n\
         interface KSuspendFunction1<in P1, out R>\n\
         interface KProperty0<out V>\n\
         interface KProperty1<T, out V>\n\
         interface KMutableProperty0<V>\n\
         interface KMutableProperty1<T, V>",
    );
    let (_, caller) = db.add_kotlin("class Caller");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, caller);

    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let unit = Type::new_unit(db);

    // Non-function returns None.
    assert_eq!(function_class(db, view, int), None);
    assert_eq!(reflected_function_class(db, view, int), None);

    // Regular 0-arg function -> Function0<Unit> and KFunction0<Unit>, preserving nullability.
    let fn0 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit,
            suspend: false,
        },
        Nullability::Nullable,
    );
    let f0 = function_class(db, view, fn0).expect("Function0");
    assert_eq!(f0.nullability(db), Nullability::Nullable);
    assert!(matches!(
        f0.kind(db),
        TypeKind::Applied { base, args, outer: None }
            if base.fqn_ref(db).class_path[..] == ["Function0"]
                && args.as_ref() == [TypeArg::Invariant(unit)]
    ));
    let kf0 = reflected_function_class(db, view, fn0).expect("KFunction0");
    assert_eq!(kf0.nullability(db), Nullability::Nullable);
    assert!(matches!(
        kf0.kind(db),
        TypeKind::Applied { base, args, outer: None }
            if base.fqn_ref(db).package.as_str() == "kotlin.reflect"
                && base.fqn_ref(db).class_path[..] == ["KFunction0"]
                && args.as_ref() == [TypeArg::Invariant(unit)]
    ));

    // Receiver + 1 param -> arity 2 (Function2 / KFunction2).
    let fn2 = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(int),
            params: Box::new([long]),
            ret: unit,
            suspend: false,
        },
        Nullability::Unknown,
    );
    let f2 = function_class(db, view, fn2).expect("Function2");
    assert_eq!(f2.nullability(db), Nullability::Unknown);
    assert!(matches!(
        f2.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["Function2"] && args.len() == 3
    ));
    let kf2 = reflected_function_class(db, view, fn2).expect("KFunction2");
    assert_eq!(kf2.nullability(db), Nullability::Unknown);
    assert!(matches!(
        kf2.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["KFunction2"] && args.len() == 3
    ));

    // Suspend 1-arg -> SuspendFunction1 / KSuspendFunction1.
    let sfn1 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int]),
            ret: long,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let sf1 = function_class(db, view, sfn1).expect("SuspendFunction1");
    assert!(matches!(
        sf1.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["SuspendFunction1"]
                && args.as_ref() == [TypeArg::Invariant(int), TypeArg::Invariant(long)]
    ));
    let ksf1 = reflected_function_class(db, view, sfn1).expect("KSuspendFunction1");
    assert!(matches!(
        ksf1.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["KSuspendFunction1"]
                && args.as_ref() == [TypeArg::Invariant(int), TypeArg::Invariant(long)]
    ));

    // Unresolved arity (no KFunction3 declared) returns None.
    let fn3 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([int, int, int]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    assert_eq!(reflected_function_class(db, view, fn3), None);

    // All 4 reflected property variants.
    let prop_cases = [
        (None, false, "KProperty0", vec![TypeArg::Invariant(long)]),
        (
            Some(int),
            false,
            "KProperty1",
            vec![TypeArg::Invariant(int), TypeArg::Invariant(long)],
        ),
        (
            None,
            true,
            "KMutableProperty0",
            vec![TypeArg::Invariant(long)],
        ),
        (
            Some(int),
            true,
            "KMutableProperty1",
            vec![TypeArg::Invariant(int), TypeArg::Invariant(long)],
        ),
    ];
    for (recv, mutable, expected_name, expected_args) in prop_cases {
        let prop = reflected_property_class(db, view, recv, long, mutable)
            .unwrap_or_else(|| panic!("expected {expected_name}"));
        assert_eq!(prop.nullability(db), Nullability::NotNull);
        assert!(matches!(
            prop.kind(db),
            TypeKind::Applied { base, args, outer: None }
                if base.fqn_ref(db).package.as_str() == "kotlin.reflect"
                    && base.fqn_ref(db).class_path[..] == [expected_name]
                    && args.as_ref() == expected_args.as_slice()
        ));
    }
}

#[test]
fn reflected_property_class_returns_none_without_reflection_classes() {
    let (mut db, sf) = TestDb::single_kotlin("class Empty");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let int = Type::new_primitive(db, PrimitiveType::Int);
    assert_eq!(reflected_property_class(db, view, None, int, false), None);
    assert_eq!(
        reflected_property_class(db, view, Some(int), int, true),
        None
    );
}

#[test]
fn reflection_callable_class_predicate_covers_all_known_and_rejected_names() {
    let db = TestDb::new();
    let db = db.db();

    let accepted = [
        ("kotlin", &["Function"][..]),
        ("kotlin.reflect", &["KCallable"]),
        ("kotlin.reflect", &["KFunction"]),
        ("kotlin.reflect", &["KProperty"]),
        ("kotlin.reflect", &["KMutableProperty"]),
        ("kotlin.reflect", &["KProperty0"]),
        ("kotlin.reflect", &["KProperty1"]),
        ("kotlin.reflect", &["KProperty2"]),
        ("kotlin.reflect", &["KMutableProperty0"]),
        ("kotlin.reflect", &["KMutableProperty1"]),
        ("kotlin.reflect", &["KMutableProperty2"]),
        ("kotlin.reflect", &["KFunction0"]),
        ("kotlin.reflect", &["KFunction22"]),
        ("kotlin.reflect", &["KSuspendFunction0"]),
        ("kotlin.reflect", &["KSuspendFunction12"]),
    ];
    for (pkg, path) in accepted {
        let id = synthetic_id(db, pkg, path);
        assert!(
            is_kotlin_reflection_callable_class(db, id),
            "expected reflection callable: {pkg}.{path:?}"
        );
    }

    let rejected = [
        ("kotlin", &["Function0"][..]),
        ("kotlin", &["Function", "Nested"]),
        ("kotlin.reflect", &["KClass"]),
        ("kotlin.reflect", &["KProperty3"]),
        ("kotlin.reflect", &["KFunctionA"]),
        ("kotlin.reflect", &["KSuspendFunction"]),
        ("kotlin.reflect", &["KSuspendFunction1a"]),
        ("kotlin.reflect", &["KFunction0", "Inner"]),
        ("java.lang", &["Function"]),
        ("java.lang", &["KCallable"]),
    ];
    for (pkg, path) in rejected {
        let id = synthetic_id(db, pkg, path);
        assert!(
            !is_kotlin_reflection_callable_class(db, id),
            "expected non-reflection callable: {pkg}.{path:?}"
        );
    }
}

#[test]
fn kotlin_function_class_and_type_predicates_cover_packages_digits_and_nullability() {
    let db = TestDb::new();
    let db = db.db();

    let accepted_classes = [
        ("kotlin", &["Function0"][..]),
        ("kotlin", &["Function22"]),
        ("kotlin.jvm.functions", &["Function0"]),
        ("kotlin.jvm.functions", &["Function15"]),
        ("kotlin.coroutines", &["SuspendFunction0"]),
        ("kotlin.coroutines", &["SuspendFunction3"]),
    ];
    for (pkg, path) in accepted_classes {
        let id = synthetic_id(db, pkg, path);
        assert!(is_kotlin_function_class(db, id), "class {pkg}.{path:?}");
        let non_null = applied(db, id, vec![], Nullability::NotNull);
        let unknown = applied(db, id, vec![], Nullability::Unknown);
        let nullable = applied(db, id, vec![], Nullability::Nullable);
        assert!(is_kotlin_function_type(db, non_null));
        assert!(is_kotlin_function_type(db, unknown));
        assert!(!is_kotlin_function_type(db, nullable));
    }

    let rejected_classes = [
        ("kotlin", &["Function"][..]),
        ("kotlin", &["FunctionX"]),
        ("kotlin", &["SuspendFunction0"]),
        ("kotlin.jvm.functions", &["FunctionN"]),
        ("kotlin.jvm.functions", &["SuspendFunction1"]),
        ("kotlin.coroutines", &["Function0"]),
        ("kotlin.coroutines", &["SuspendFunction"]),
        ("kotlin.coroutines", &["SuspendFunction1x"]),
        ("kotlin", &["Function1", "Inner"]),
        ("java.util.function", &["Function0"]),
    ];
    for (pkg, path) in rejected_classes {
        let id = synthetic_id(db, pkg, path);
        assert!(!is_kotlin_function_class(db, id), "reject {pkg}.{path:?}");
        assert!(!is_kotlin_function_type(
            db,
            applied(db, id, vec![], Nullability::NotNull)
        ));
    }

    // Native Function types: NotNull & Unknown accepted, Nullable rejected.
    let unit = Type::new_unit(db);
    for (nullability, expected) in [
        (Nullability::NotNull, true),
        (Nullability::Unknown, true),
        (Nullability::Nullable, false),
    ] {
        let fn_ty = Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret: unit,
                suspend: false,
            },
            nullability,
        );
        assert_eq!(
            is_kotlin_function_type(db, fn_ty),
            expected,
            "{nullability:?}"
        );
    }

    // Non-function kinds return false.
    assert!(!is_kotlin_function_type(
        db,
        Type::new_primitive(db, PrimitiveType::Int)
    ));
    assert!(!is_kotlin_function_type(db, Type::new_error(db)));
    assert!(!is_kotlin_function_type(db, Type::new_unit(db)));
    assert!(!is_kotlin_function_type(
        db,
        Type::new_never(db, Nullability::NotNull)
    ));
    assert!(!is_kotlin_function_type(
        db,
        Type::new(
            db,
            TypeKind::Array(Type::new_primitive(db, PrimitiveType::Int)),
            Nullability::NotNull
        )
    ));
    assert!(!is_kotlin_function_type(
        db,
        Type::new(
            db,
            TypeKind::Intersection(Box::new([Type::new_unit(db)])),
            Nullability::NotNull
        )
    ));
}

#[test]
fn function_class_and_reflected_function_class_preserve_arities_and_suspend_receivers() {
    let mut db = TestDb::new();
    db.add_kotlin(
        "package kotlin.reflect\n\
         interface KSuspendFunction0<out R>\n\
         interface KSuspendFunction3<in P1, in P2, in P3, out R>",
    );
    let (_, caller) = db.add_kotlin("class Caller");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, caller);

    let int = Type::new_primitive(db, PrimitiveType::Int);
    let long = Type::new_primitive(db, PrimitiveType::Long);
    let unit = Type::new_unit(db);

    // Arities 0..=4 without receiver.
    for arity in 0..=4usize {
        let params: Box<[Type<'_>]> = vec![int; arity].into_boxed_slice();
        let fn_ty = Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params,
                ret: unit,
                suspend: false,
            },
            Nullability::NotNull,
        );
        let expected_name = format!("Function{arity}");
        let fc = function_class(db, view, fn_ty).expect("FunctionN");
        assert!(matches!(
            fc.kind(db),
            TypeKind::Applied { base, args, outer: None }
                if base.fqn_ref(db).class_path[..] == [expected_name.as_str()]
                    && args.len() == arity + 1
        ));
    }

    // Suspend 0-arg and suspend receiver + 2 params (= arity 3).
    let s0 = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit,
            suspend: true,
        },
        Nullability::NotNull,
    );
    let ks0 = reflected_function_class(db, view, s0).expect("KSuspendFunction0");
    assert!(matches!(
        ks0.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["KSuspendFunction0"] && args.len() == 1
    ));

    let s3 = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(int),
            params: Box::new([long, int]),
            ret: unit,
            suspend: true,
        },
        Nullability::Nullable,
    );
    let sf3 = function_class(db, view, s3).expect("SuspendFunction3");
    assert_eq!(sf3.nullability(db), Nullability::Nullable);
    assert!(matches!(
        sf3.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["SuspendFunction3"] && args.len() == 4
    ));
    let ks3 = reflected_function_class(db, view, s3).expect("KSuspendFunction3");
    assert_eq!(ks3.nullability(db), Nullability::Nullable);
    assert!(matches!(
        ks3.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["KSuspendFunction3"] && args.len() == 4
    ));
}
