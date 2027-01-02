// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

// ---------------------------------------------------------------------------
// Migrated tests from tests/crates/vlie-inference-tests/tests/it/castability.rs
// ---------------------------------------------------------------------------

#[test]
fn array_class_castability_follows_jls_5_5() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package java.lang; public class Object {} public interface Cloneable {} \
             public class String {}",
    );
    db.add_java("package java.io; public interface Serializable {}");
    db.add_java("package java.util; public interface List<E> {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let cloneable = applied(db, lookup(db, "java.lang", "Cloneable"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let string_array = array(db, string);
    let list_of_string = applied(
        db,
        lookup(db, "java.util", "List"),
        &[TypeArg::Invariant(string)],
    );
    let non_reifiable_array = array(db, list_of_string);

    for sup in [object, cloneable, serializable] {
        assert_eq!(
            castability(db, view, string_array, sup),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, string_array),
            Castability::Checked
        );
        assert_eq!(
            castability(db, view, sup, non_reifiable_array),
            Castability::Unchecked
        );
    }
    assert_eq!(
        castability(db, view, string_array, string),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, string, string_array),
        Castability::Never
    );
}

#[test]
fn unconditional_pattern_match_handles_primitives_errors_and_arrays() {
    let mut db = TestDb::new();
    let (_, java_file) =
        db.add_java("package java.lang; public class Object {} public class String {}");
    db.add_java("class Animal {} class Dog extends Animal {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, java_file);
    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let long_ty = Type::new_primitive(db, PrimitiveType::Long);
    let float_ty = Type::new_primitive(db, PrimitiveType::Float);
    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let animal = applied(db, lookup(db, "", "Animal"), &[]);
    let dog = applied(db, lookup(db, "", "Dog"), &[]);
    let string_array = array(db, string);
    let error_applied = error_class(db, "", "Missing");

    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, long_ty),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, int_ty, float_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, string, int_ty),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, dog, animal),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, animal, dog),
        Some(false)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, string_array, object),
        Some(true)
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, error_applied, animal),
        None
    );
    assert_eq!(
        is_unconditional_pattern_match(db, view, animal, error_applied),
        None
    );
}

// ---------------------------------------------------------------------------
// is_unconditionally_exact_primitive: exhaustive 8x8 matrix
// ---------------------------------------------------------------------------

#[test]
fn unconditionally_exact_primitive_full_8x8_matrix() {
    use PrimitiveType as P;

    let expected_exact = |from: P, to: P| -> bool {
        from == to
            || matches!(
                (from, to),
                (P::Byte, P::Short | P::Int | P::Long | P::Float | P::Double)
                    | (P::Short, P::Int | P::Long | P::Float | P::Double)
                    | (P::Char, P::Int | P::Long | P::Float | P::Double)
                    | (P::Int, P::Long | P::Double)
                    | (P::Float, P::Double)
            )
    };

    let mut exact_count = 0usize;
    let mut non_exact_count = 0usize;
    for from in P::ALL {
        for to in P::ALL {
            let expected = expected_exact(from, to);
            assert_eq!(
                is_unconditionally_exact_primitive(from, to),
                expected,
                "mismatch for {from:?} -> {to:?}"
            );
            if expected {
                exact_count += 1;
            } else {
                non_exact_count += 1;
            }
        }
    }
    assert_eq!(exact_count, 24);
    assert_eq!(non_exact_count, 40);

    // Explicitly verify JEP 507 lossy widenings and signed/unsigned boundaries.
    assert!(!is_unconditionally_exact_primitive(P::Int, P::Float));
    assert!(!is_unconditionally_exact_primitive(P::Long, P::Float));
    assert!(!is_unconditionally_exact_primitive(P::Long, P::Double));
    assert!(!is_unconditionally_exact_primitive(P::Byte, P::Char));
    assert!(!is_unconditionally_exact_primitive(P::Short, P::Char));
    assert!(!is_unconditionally_exact_primitive(P::Char, P::Short));
    assert!(!is_unconditionally_exact_primitive(P::Char, P::Byte));
    assert!(!is_unconditionally_exact_primitive(P::Boolean, P::Int));
    assert!(!is_unconditionally_exact_primitive(P::Int, P::Boolean));
    assert!(is_unconditionally_exact_primitive(P::Boolean, P::Boolean));
    assert!(is_unconditionally_exact_primitive(P::Int, P::Double));
    assert!(is_unconditionally_exact_primitive(P::Float, P::Double));
}

// ---------------------------------------------------------------------------
// boxed_primitive_of
// ---------------------------------------------------------------------------

#[test]
fn boxed_primitive_of_recognizes_all_eight_wrappers_and_rejects_others() {
    let (test_db, primary) = jdk_db(&[
        "class Integer {} class Boolean {} class Outer { static class Integer {} }",
        "package com.example; public class Integer {} public class Double {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let wrappers = [
        ("Boolean", PrimitiveType::Boolean),
        ("Byte", PrimitiveType::Byte),
        ("Short", PrimitiveType::Short),
        ("Character", PrimitiveType::Char),
        ("Integer", PrimitiveType::Int),
        ("Long", PrimitiveType::Long),
        ("Float", PrimitiveType::Float),
        ("Double", PrimitiveType::Double),
    ];
    for (name, expected) in wrappers {
        let tid = lookup(db, "java.lang", name);
        assert_eq!(boxed_primitive_of(db, tid), Some(expected));
    }

    for non_wrapper in ["Object", "Number", "String", "Void", "Cloneable"] {
        assert_eq!(
            boxed_primitive_of(db, lookup(db, "java.lang", non_wrapper)),
            None
        );
    }
    assert_eq!(
        boxed_primitive_of(db, lookup(db, "java.util", "List")),
        None
    );
    assert_eq!(boxed_primitive_of(db, lookup(db, "", "Integer")), None);
    assert_eq!(boxed_primitive_of(db, lookup(db, "", "Boolean")), None);
    assert_eq!(
        boxed_primitive_of(db, lookup(db, "com.example", "Integer")),
        None
    );
    assert_eq!(
        boxed_primitive_of(db, lookup(db, "com.example", "Double")),
        None
    );
    let nested_int = nested(db, view, lookup(db, "", "Outer"), "Integer");
    assert_eq!(boxed_primitive_of(db, nested_int), None);

    let missing = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("com.missing", &["Integer"]),
    );
    assert_eq!(boxed_primitive_of(db, missing), None);
}

// ---------------------------------------------------------------------------
// is_array_supertype
// ---------------------------------------------------------------------------

#[test]
fn is_array_supertype_matches_only_object_cloneable_serializable() {
    let (test_db, _) = jdk_db(&[
        "class Object {} interface Cloneable {} interface Serializable {}",
        "package com.example; public class Object {} public interface Cloneable {}",
    ]);
    let db = test_db.db();

    assert!(is_array_supertype(db, lookup(db, "java.lang", "Object")));
    assert!(is_array_supertype(db, lookup(db, "java.lang", "Cloneable")));
    assert!(is_array_supertype(
        db,
        lookup(db, "java.io", "Serializable")
    ));

    for (pkg, name) in [
        ("java.lang", "String"),
        ("java.lang", "Number"),
        ("java.lang", "Comparable"),
        ("java.util", "List"),
        ("", "Object"),
        ("", "Cloneable"),
        ("", "Serializable"),
        ("com.example", "Object"),
        ("com.example", "Cloneable"),
    ] {
        assert!(!is_array_supertype(db, lookup(db, pkg, name)));
    }
}

// ---------------------------------------------------------------------------
// same
// ---------------------------------------------------------------------------

#[test]
fn same_compares_fqn_and_ignores_nullability_across_type_shapes() {
    let (test_db, primary) = jdk_db(&[
        "class Outer<T> { class Inner<U> {} }",
        "class Holder<A, B> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let str_id = lookup(db, "java.lang", "String");
    let int_id = lookup(db, "java.lang", "Integer");
    let list_id = lookup(db, "java.util", "List");
    let outer_id = lookup(db, "", "Outer");
    let inner_id = nested(db, view, outer_id, "Inner");
    let holder_id = lookup(db, "", "Holder");

    let str_nn = applied_null(db, str_id, &[], Nullability::NotNull);
    let str_null = applied_null(db, str_id, &[], Nullability::Nullable);
    let str_unk = applied_null(db, str_id, &[], Nullability::Unknown);
    let int_nn = applied(db, int_id, &[]);

    assert!(same(db, str_nn, str_nn));
    assert!(same(db, str_nn, str_null));
    assert!(same(db, str_null, str_unk));
    assert!(!same(db, str_nn, int_nn));

    // Same FQN across distinct DeclOrigins (Source vs Bytecode) stays one type.
    let bytecode_string = applied(
        db,
        TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments("java.lang", &["String"]),
        ),
        &[],
    );
    assert!(same(db, str_nn, bytecode_string));

    // Generic arguments: variance, arity, and nested nullability.
    let list_raw = applied(db, list_id, &[]);
    let list_str_nn = applied(db, list_id, &[TypeArg::Invariant(str_nn)]);
    let list_str_null = applied_null(
        db,
        list_id,
        &[TypeArg::Invariant(str_null)],
        Nullability::Nullable,
    );
    let list_cov = applied(db, list_id, &[TypeArg::Covariant(str_nn)]);
    let list_cov_null = applied(db, list_id, &[TypeArg::Covariant(str_null)]);
    let list_contra = applied(db, list_id, &[TypeArg::Contravariant(str_nn)]);
    let list_contra_unk = applied(db, list_id, &[TypeArg::Contravariant(str_unk)]);
    let list_star = applied(db, list_id, &[TypeArg::Star]);
    let list_star_null = applied_null(db, list_id, &[TypeArg::Star], Nullability::Nullable);

    assert!(same(db, list_str_nn, list_str_null));
    assert!(same(db, list_cov, list_cov_null));
    assert!(same(db, list_contra, list_contra_unk));
    assert!(same(db, list_star, list_star_null));
    assert!(!same(db, list_raw, list_str_nn));
    assert!(!same(db, list_str_nn, list_cov));
    assert!(!same(db, list_cov, list_contra));
    assert!(!same(db, list_cov, list_star));

    // Enclosing `outer` comparisons.
    let outer_str_nn = applied(db, outer_id, &[TypeArg::Invariant(str_nn)]);
    let outer_str_null = applied_null(
        db,
        outer_id,
        &[TypeArg::Invariant(str_null)],
        Nullability::Nullable,
    );
    let outer_int = applied(db, outer_id, &[TypeArg::Invariant(int_nn)]);
    let inner_a = applied_outer(db, inner_id, &[TypeArg::Invariant(int_nn)], outer_str_nn);
    let inner_b = Type::new(
        db,
        TypeKind::Applied {
            base: inner_id,
            args: Box::new([TypeArg::Invariant(int_nn)]),
            outer: Some(outer_str_null),
        },
        Nullability::Nullable,
    );
    let inner_diff_outer = applied_outer(db, inner_id, &[TypeArg::Invariant(int_nn)], outer_int);
    let inner_no_outer = applied(db, inner_id, &[TypeArg::Invariant(int_nn)]);

    assert!(same(db, inner_a, inner_b));
    assert!(!same(db, inner_a, inner_diff_outer));
    assert!(!same(db, inner_a, inner_no_outer));
    assert!(!same(db, inner_no_outer, inner_a));

    // Arrays, primitives, type params, captures, and special kinds.
    let arr_nn = array(db, str_nn);
    let arr_null = Type::new(db, TypeKind::Array(str_null), Nullability::Nullable);
    let arr_int = array(db, Type::new_primitive(db, PrimitiveType::Int));
    let arr_long = array(db, Type::new_primitive(db, PrimitiveType::Long));
    assert!(same(db, arr_nn, arr_null));
    assert!(!same(db, arr_nn, arr_int));
    assert!(!same(db, arr_int, arr_long));
    assert!(same(
        db,
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Int),
    ));
    assert!(!same(
        db,
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Long),
    ));

    let tp_a = tparam(db, holder_id, 0);
    let tp_a_null = Type::new(
        db,
        TypeKind::TypeParam {
            owner: holder_id,
            index: 0,
        },
        Nullability::Nullable,
    );
    let tp_b = tparam(db, holder_id, 1);
    let tp_other = tparam(db, outer_id, 0);
    assert!(same(db, tp_a, tp_a_null));
    assert!(!same(db, tp_a, tp_b));
    assert!(!same(db, tp_a, tp_other));

    let cap1 = captured(db, holder_id, 0, str_nn, None, 1);
    let cap1_null = Type::new(
        db,
        TypeKind::Captured {
            owner: holder_id,
            index: 0,
            upper: str_null,
            lower: None,
            site: CaptureSite::Expression(1),
            siblings: Box::new([]),
        },
        Nullability::Nullable,
    );
    let cap2 = captured(db, holder_id, 0, str_nn, None, 2);
    assert!(same(db, cap1, cap1_null));
    assert!(!same(db, cap1, cap2));

    assert!(same(db, Type::new_unit(db), Type::new_unit(db)));
    assert!(same(db, Type::new_error(db), Type::new_error(db)));
    assert!(same(db, Type::null_type(db), Type::null_type(db)));
    assert!(!same(db, Type::new_unit(db), Type::new_error(db)));
    assert!(!same(db, Type::null_type(db), Type::java_null_type(db)));

    // Depth-cap guard: 35-deep arrays terminate cleanly.
    let mut deep_nn = str_nn;
    let mut deep_null = str_null;
    for _ in 0..35 {
        deep_nn = array(db, deep_nn);
        deep_null = array(db, deep_null);
    }
    assert!(same(db, deep_nn, deep_nn));
    assert!(!same(db, deep_nn, deep_null));
}

// ---------------------------------------------------------------------------
// castability: void (Unit), primitives, boxing/unboxing, null (Never)
// ---------------------------------------------------------------------------

#[test]
fn void_castability_is_never_to_judgeable_and_unknown_to_non_judgeable() {
    let (test_db, primary) = jdk_db(&["class Box<T> {}"]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let unit = Type::new_unit(db);
    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let tp = tparam(db, lookup(db, "", "Box"), 0);
    let int_arr = array(db, Type::new_primitive(db, PrimitiveType::Int));
    let null_ty = Type::java_null_type(db);

    for p in PrimitiveType::ALL {
        let pty = Type::new_primitive(db, p);
        assert_eq!(castability(db, view, unit, pty), Castability::Never);
        assert_eq!(castability(db, view, pty, unit), Castability::Unknown);
    }
    for judgeable_ty in [object, string, int_arr, tp, null_ty] {
        assert_eq!(
            castability(db, view, unit, judgeable_ty),
            Castability::Never
        );
        assert_eq!(
            castability(db, view, judgeable_ty, unit),
            Castability::Unknown
        );
    }

    let err = Type::new_error(db);
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([object, string])),
        Nullability::NotNull,
    );
    let func = Type::new(
        db,
        TypeKind::Function {
            receiver: None,
            params: Box::new([]),
            ret: unit,
            suspend: false,
        },
        Nullability::NotNull,
    );
    let ivar = Type::new(
        db,
        TypeKind::InferVar {
            id: InferVarId::new(1),
            flavour: InferVarFlavour::Invocation,
        },
        Nullability::NotNull,
    );
    for non_judgeable in [unit, err, inter, func, ivar] {
        assert_eq!(
            castability(db, view, unit, non_judgeable),
            Castability::Unknown
        );
    }
}

#[test]
fn primitive_to_primitive_full_8x8_matrix() {
    let (test_db, primary) = jdk_db(&[]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    for from in PrimitiveType::ALL {
        for to in PrimitiveType::ALL {
            let from_ty = Type::new_primitive(db, from);
            let to_ty = Type::new_primitive(db, to);
            let expected = if (from == PrimitiveType::Boolean) == (to == PrimitiveType::Boolean) {
                Castability::Checked
            } else {
                Castability::Never
            };
            assert_eq!(
                castability(db, view, from_ty, to_ty),
                expected,
                "{from:?} -> {to:?}"
            );
        }
    }
}

#[test]
fn primitive_to_reference_boxing_and_widening() {
    let (test_db, primary) = jdk_db(&["class Box<T> {}"]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let comparable_id = lookup(db, "java.lang", "Comparable");
    let int_wrapper = applied(db, lookup(db, "java.lang", "Integer"), &[]);
    let long_wrapper = applied(db, lookup(db, "java.lang", "Long"), &[]);
    let double_wrapper = applied(db, lookup(db, "java.lang", "Double"), &[]);
    let bool_wrapper = applied(db, lookup(db, "java.lang", "Boolean"), &[]);
    let char_wrapper = applied(db, lookup(db, "java.lang", "Character"), &[]);

    let int_ty = Type::new_primitive(db, PrimitiveType::Int);
    let bool_ty = Type::new_primitive(db, PrimitiveType::Boolean);
    let char_ty = Type::new_primitive(db, PrimitiveType::Char);

    let cases = [
        (PrimitiveType::Boolean, "Boolean", false),
        (PrimitiveType::Byte, "Byte", true),
        (PrimitiveType::Short, "Short", true),
        (PrimitiveType::Char, "Character", false),
        (PrimitiveType::Int, "Integer", true),
        (PrimitiveType::Long, "Long", true),
        (PrimitiveType::Float, "Float", true),
        (PrimitiveType::Double, "Double", true),
    ];
    for (prim, wrapper_name, extends_number) in cases {
        let pty = Type::new_primitive(db, prim);
        let wrapper = applied(db, lookup(db, "java.lang", wrapper_name), &[]);
        let comp_self = applied(db, comparable_id, &[TypeArg::Invariant(wrapper)]);
        let comp_star = applied(db, comparable_id, &[TypeArg::Star]);
        let comp_raw = applied(db, comparable_id, &[]);

        assert_eq!(castability(db, view, pty, wrapper), Castability::Checked);
        assert_eq!(castability(db, view, pty, object), Castability::Checked);
        assert_eq!(
            castability(db, view, pty, serializable),
            Castability::Checked
        );
        assert_eq!(castability(db, view, pty, comp_self), Castability::Checked);
        assert_eq!(castability(db, view, pty, comp_star), Castability::Checked);
        assert_eq!(castability(db, view, pty, comp_raw), Castability::Checked);
        assert_eq!(
            castability(db, view, pty, number),
            if extends_number {
                Castability::Checked
            } else {
                Castability::Never
            }
        );
        assert_eq!(castability(db, view, pty, string), Castability::Never);
    }

    // Cross-wrapper casts are forbidden for primitive -> reference.
    assert_eq!(
        castability(db, view, int_ty, long_wrapper),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_ty, double_wrapper),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_ty, bool_wrapper),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, bool_ty, int_wrapper),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, char_ty, int_wrapper),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_ty, char_wrapper),
        Castability::Never
    );

    let comp_str = applied(db, comparable_id, &[TypeArg::Invariant(string)]);
    assert_eq!(castability(db, view, int_ty, comp_str), Castability::Never);
    assert_eq!(
        castability(db, view, int_ty, array(db, int_ty)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, int_ty, array(db, object)),
        Castability::Never
    );

    let tp = tparam(db, lookup(db, "", "Box"), 0);
    assert_eq!(castability(db, view, int_ty, tp), Castability::Never);

    // Target Never or non-judgeable returns Unknown.
    assert_eq!(
        castability(db, view, int_ty, Type::java_null_type(db)),
        Castability::Unknown
    );
    assert_eq!(
        castability(db, view, int_ty, Type::new_error(db)),
        Castability::Unknown
    );
    assert_eq!(
        castability(db, view, int_ty, error_class(db, "", "Missing")),
        Castability::Unknown
    );

    // Missing wrapper class in workspace yields Unknown.
    let (mut bare_db, bare_file) = TestDb::single_java("class OnlyClass {}");
    bare_db.seal_workspace();
    let bdb = bare_db.db();
    let bview = ClassViewKey::of_file(bdb, bare_file.file_id(bdb));
    let only = applied(bdb, lookup(bdb, "", "OnlyClass"), &[]);
    assert_eq!(
        castability(
            bdb,
            bview,
            Type::new_primitive(bdb, PrimitiveType::Int),
            only
        ),
        Castability::Unknown
    );
}

#[test]
fn reference_to_primitive_unboxing_widening_and_wrapper_casts() {
    let (test_db, primary) = jdk_db(&[
        "class Unbounded<T> {}",
        "class IntBounded<T extends Integer> {}",
        "class StrBounded<T extends String> {}",
        "class NumSer<T extends Number & java.io.Serializable> {}",
    ]);
    let db = test_db.db();
    let view = ClassViewKey::of_file(db, primary);

    let object = applied(db, lookup(db, "java.lang", "Object"), &[]);
    let number = applied(db, lookup(db, "java.lang", "Number"), &[]);
    let string = applied(db, lookup(db, "java.lang", "String"), &[]);
    let serializable = applied(db, lookup(db, "java.io", "Serializable"), &[]);
    let comparable_id = lookup(db, "java.lang", "Comparable");

    let wrapper_ty = |name: &str| applied(db, lookup(db, "java.lang", name), &[]);
    let pty = |p: PrimitiveType| Type::new_primitive(db, p);

    // Wrapper -> primitive follows unboxing + widening primitive conversion (JLS 5.5).
    use PrimitiveType as P;
    let wrapper_pairs = [
        ("Boolean", P::Boolean),
        ("Byte", P::Byte),
        ("Short", P::Short),
        ("Character", P::Char),
        ("Integer", P::Int),
        ("Long", P::Long),
        ("Float", P::Float),
        ("Double", P::Double),
    ];
    for (wname, own_prim) in wrapper_pairs {
        let w = wrapper_ty(wname);
        for target in P::ALL {
            let widened = own_prim == target
                || matches!(
                    (own_prim, target),
                    (P::Byte, P::Short | P::Int | P::Long | P::Float | P::Double)
                        | (P::Short, P::Int | P::Long | P::Float | P::Double)
                        | (P::Char, P::Int | P::Long | P::Float | P::Double)
                        | (P::Int, P::Long | P::Float | P::Double)
                        | (P::Long, P::Float | P::Double)
                        | (P::Float, P::Double)
                );
            let expected = if widened {
                Castability::Checked
            } else {
                Castability::Never
            };
            assert_eq!(
                castability(db, view, w, pty(target)),
                expected,
                "{wname} -> {target:?}"
            );
        }
    }

    // Supertype of wrapper -> primitive casts the reference to the wrapper first.
    let comp_int = applied(
        db,
        comparable_id,
        &[TypeArg::Invariant(wrapper_ty("Integer"))],
    );
    let comp_str = applied(db, comparable_id, &[TypeArg::Invariant(string)]);
    let comp_star = applied(db, comparable_id, &[TypeArg::Star]);
    let comp_raw = applied(db, comparable_id, &[]);

    for sup in [object, number, serializable, comp_int, comp_star, comp_raw] {
        assert_eq!(
            castability(db, view, sup, pty(P::Int)),
            Castability::Checked
        );
    }
    assert_eq!(
        castability(db, view, comp_str, pty(P::Int)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, string, pty(P::Int)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, number, pty(P::Boolean)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, number, pty(P::Char)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, object, pty(P::Boolean)),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, object, pty(P::Char)),
        Castability::Checked
    );

    // Null and arrays never cast to any primitive.
    let int_arr = array(db, pty(P::Int));
    let obj_arr = array(db, object);
    for target in P::ALL {
        assert_eq!(
            castability(db, view, Type::java_null_type(db), pty(target)),
            Castability::Never
        );
        assert_eq!(
            castability(db, view, Type::null_type(db), pty(target)),
            Castability::Never
        );
        assert_eq!(
            castability(db, view, int_arr, pty(target)),
            Castability::Never
        );
        assert_eq!(
            castability(db, view, obj_arr, pty(target)),
            Castability::Never
        );
    }

    // Type parameters and captures cast to primitives through their upper bounds.
    let tp_unbounded = tparam(db, lookup(db, "", "Unbounded"), 0);
    let tp_int = tparam(db, lookup(db, "", "IntBounded"), 0);
    let tp_str = tparam(db, lookup(db, "", "StrBounded"), 0);
    let tp_num_ser = tparam(db, lookup(db, "", "NumSer"), 0);

    assert_eq!(
        castability(db, view, tp_unbounded, pty(P::Int)),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, tp_int, pty(P::Long)),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, tp_int, pty(P::Short)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, tp_str, pty(P::Int)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, tp_num_ser, pty(P::Int)),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, tp_num_ser, pty(P::Boolean)),
        Castability::Never
    );

    let cap_int = captured(
        db,
        lookup(db, "", "Unbounded"),
        0,
        wrapper_ty("Integer"),
        None,
        1,
    );
    let cap_str = captured(db, lookup(db, "", "Unbounded"), 0, string, None, 2);
    assert_eq!(
        castability(db, view, cap_int, pty(P::Double)),
        Castability::Checked
    );
    assert_eq!(
        castability(db, view, cap_int, pty(P::Byte)),
        Castability::Never
    );
    assert_eq!(
        castability(db, view, cap_str, pty(P::Int)),
        Castability::Never
    );

    // Non-judgeable source returns Unknown.
    assert_eq!(
        castability(db, view, Type::new_error(db), pty(P::Int)),
        Castability::Unknown
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([number, serializable])),
        Nullability::NotNull,
    );
    assert_eq!(
        castability(db, view, inter, pty(P::Int)),
        Castability::Unknown
    );

    // Missing wrapper class in workspace returns Unknown for supertype -> primitive.
    let (mut bare_db, bare_file) = TestDb::single_java("class Plain {}");
    bare_db.seal_workspace();
    let bdb = bare_db.db();
    let bview = ClassViewKey::of_file(bdb, bare_file.file_id(bdb));
    let plain = applied(bdb, lookup(bdb, "", "Plain"), &[]);
    assert_eq!(
        castability(bdb, bview, plain, Type::new_primitive(bdb, P::Int)),
        Castability::Unknown
    );
}
