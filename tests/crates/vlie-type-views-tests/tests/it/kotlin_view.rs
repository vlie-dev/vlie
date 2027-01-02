// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_type_views::kotlin_view`.

use std::collections::BTreeMap;

use vlie_declaration_index::{ClassViewKey, kotlin_builtin_type_id, resolve_type_id_in_view};
use vlie_salsa::{
    Compilation, CompilationId, DeclOrigin, FileCompilations, FqName, TargetPlatform, TestDb,
    TypeId, WellKnownType,
};
use vlie_type_model::{
    CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind, WarningEnhancementOrigin,
};
use vlie_type_views::kotlin_view::{
    array_element, builtin, is_kotlin, is_preferred_number, is_unit, java_node_for_kotlin,
    java_type_for_kotlin, kotlin_class, kotlin_primitive_class, mapped_java_member_class,
    primitive_of, primitive_of_kotlin_class, top_class, type_graph_all,
    type_is_known_for_comparison, unit_type, unsigned_arithmetic_result, unsigned_name, value_type,
    vararg_array, vararg_parameter, with_array_element,
};
use vlie_type_views::platform_reading::canonicalize_type_in_view;

use crate::{applied, synthetic_id};

#[test]
fn a_value_type_is_a_primitive_to_java_and_a_class_to_kotlin() {
    let (db, java) = TestDb::single_java("class A { }");
    let db = db.db();
    let java_view = ClassViewKey::of_file(db, java.file_id(db));
    let kotlin_view = ClassViewKey::POOL;

    assert!(!is_kotlin(java_view));
    assert!(is_kotlin(kotlin_view));

    assert_eq!(
        value_type(db, java_view, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Int)
    );
    assert_eq!(unit_type(db, java_view), Type::new_unit(db));

    let int = value_type(db, kotlin_view, PrimitiveType::Int);
    assert!(int.is_bare(db, WellKnownType::KotlinInt));
    let kotlin_unit = unit_type(db, kotlin_view);
    assert!(kotlin_unit.is_bare(db, WellKnownType::KotlinUnit));

    assert!(is_unit(db, java_view, Type::new_unit(db)));
    assert!(!is_unit(db, java_view, kotlin_unit));
    assert!(is_unit(db, kotlin_view, Type::new_unit(db)));
    assert!(is_unit(db, kotlin_view, kotlin_unit));
    assert!(!is_unit(db, kotlin_view, kotlin_unit.or_null(db)));
    assert!(!is_unit(db, kotlin_view, int));

    assert_eq!(primitive_of(db, int), Some(PrimitiveType::Int));
    assert_eq!(primitive_of(db, int.or_null(db)), None);
    assert_eq!(
        primitive_of(db, Type::new_primitive(db, PrimitiveType::Char)),
        Some(PrimitiveType::Char)
    );
    // `primitive_of_kotlin_class` returns the primitive regardless of nullability.
    assert_eq!(
        primitive_of_kotlin_class(db, int.or_null(db)),
        Some(PrimitiveType::Int)
    );
    assert_eq!(
        primitive_of_kotlin_class(db, Type::new_primitive(db, PrimitiveType::Int)),
        None
    );

    // `kotlin_primitive_class` rejects nested paths and non-kotlin packages.
    assert_eq!(
        kotlin_primitive_class(db, synthetic_id(db, "java.lang", &["Int"])),
        None
    );
    assert_eq!(
        kotlin_primitive_class(db, synthetic_id(db, "kotlin", &["Int", "Nested"])),
        None
    );

    // `top_class` returns `java.lang.Object` to Java and `kotlin.Any` to Kotlin.
    assert!(top_class(db, java_view).is_bare(db, WellKnownType::JavaLangObject));
    assert!(top_class(db, kotlin_view).is_bare(db, WellKnownType::KotlinAny));
}

#[test]
fn kotlin_reads_java_primitives_with_modeled_builtins_without_stdlib() {
    let (db, _) = TestDb::single_kotlin("fun f() = 1");
    let db = db.db();
    let view = ClassViewKey::POOL;
    for primitive in PrimitiveType::ALL {
        let name = primitive.kotlin_name();
        assert!(resolve_type_id_in_view(db, view, "kotlin", name).is_none());
        let expected = kotlin_builtin_type_id(db, name).unwrap();
        assert_eq!(expected.origin(db), DeclOrigin::Error);
        let jvm = Type::new_primitive(db, primitive);
        let read = canonicalize_type_in_view(db, view, jvm);
        assert!(matches!(
            read.kind(db),
            TypeKind::Applied { base, args, .. } if *base == expected && args.is_empty()
        ));
        assert_eq!(primitive_of_kotlin_class(db, read), Some(primitive));
        assert!(type_is_known_for_comparison(db, read));
    }
}

#[test]
fn type_is_known_for_comparison_and_type_graph_all_cover_all_kinds() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;

    let err = Type::new_error(db);
    let unknown_class = applied(
        db,
        TypeId::new(
            db,
            DeclOrigin::Error,
            FqName::from_segments("app", &["Missing"]),
        ),
        vec![],
        Nullability::NotNull,
    );
    let modeled_builtin = builtin(db, view, "Int");
    let resolved_class = applied(
        db,
        synthetic_id(db, "app", &["Known"]),
        vec![],
        Nullability::NotNull,
    );

    assert!(!type_is_known_for_comparison(db, err));
    assert!(!type_is_known_for_comparison(db, unknown_class));
    assert!(type_is_known_for_comparison(db, modeled_builtin));
    assert!(type_is_known_for_comparison(db, resolved_class));

    // Builtin inside a compound type still counts as known, while unknown class inside fails.
    let known_arr = Type::new(db, TypeKind::Array(modeled_builtin), Nullability::NotNull);
    let bad_arr = Type::new(db, TypeKind::Array(unknown_class), Nullability::NotNull);
    assert!(type_is_known_for_comparison(db, known_arr));
    assert!(!type_is_known_for_comparison(db, bad_arr));

    // Walk every compound kind in `type_graph_all`, including warning_enhancement and captures.
    let fn_ty = Type::new(
        db,
        TypeKind::Function {
            receiver: Some(modeled_builtin),
            params: Box::new([resolved_class]),
            ret: Type::new_unit(db),
            suspend: false,
        },
        Nullability::NotNull,
    );
    let inter = Type::new(
        db,
        TypeKind::Intersection(Box::new([fn_ty, known_arr])),
        Nullability::NotNull,
    );
    let flex = Type::new(
        db,
        TypeKind::Flexible {
            lower: inter,
            upper: inter.or_null(db),
        },
        Nullability::Unknown,
    );
    let cap = Type::new(
        db,
        TypeKind::Captured {
            owner: synthetic_id(db, "app", &["Box"]),
            index: 0,
            upper: flex,
            lower: Some(resolved_class),
            site: CaptureSite::Receiver,
            siblings: Box::default(),
        },
        Nullability::NotNull,
    );
    let outer_applied = Type::new(
        db,
        TypeKind::Applied {
            base: synthetic_id(db, "app", &["Outer", "Inner"]),
            args: Box::new([TypeArg::Covariant(cap), TypeArg::Star]),
            outer: Some(resolved_class),
        },
        Nullability::NotNull,
    )
    .with_warning_enhancement(db, bad_arr, WarningEnhancementOrigin::JavaAnnotation);

    // Warning enhancement containing an unknown class makes `type_is_known_for_comparison` false.
    assert!(!type_is_known_for_comparison(db, outer_applied));

    // Predicate can short-circuit and push synthetic neighbors without revisiting.
    let mut visits = 0usize;
    let pushed = applied(
        db,
        synthetic_id(db, "app", &["Extra"]),
        vec![],
        Nullability::NotNull,
    );
    let ok = type_graph_all(db, known_arr, |ty, work| {
        visits += 1;
        if ty == known_arr {
            work.push(pushed);
            work.push(pushed); // duplicate should be skipped
        }
        true
    });
    assert!(ok);
    assert_eq!(visits, 3);
}

#[test]
fn java_type_and_node_for_kotlin_cover_all_mapped_classes_and_arrays() {
    let (mut db, sf) = TestDb::single_kotlin("class Anchor");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));

    // Primitives and Unit.
    assert_eq!(
        java_type_for_kotlin(
            db,
            view,
            Type::new_primitive(db, PrimitiveType::Long),
            |t| t
        ),
        Some(builtin(db, view, "Long"))
    );
    assert_eq!(
        java_type_for_kotlin(db, view, Type::new_unit(db), |t| t),
        Some(builtin(db, view, "Unit"))
    );

    // All 17 directly mapped Java classes.
    let mapped_cases = [
        ("java.lang", "Boolean", "Boolean"),
        ("java.lang", "Byte", "Byte"),
        ("java.lang", "Short", "Short"),
        ("java.lang", "Integer", "Int"),
        ("java.lang", "Long", "Long"),
        ("java.lang", "Float", "Float"),
        ("java.lang", "Double", "Double"),
        ("java.lang", "Character", "Char"),
        ("java.lang", "Object", "Any"),
        ("java.lang", "String", "String"),
        ("java.lang", "CharSequence", "CharSequence"),
        ("java.lang", "Comparable", "Comparable"),
        ("java.lang", "Number", "Number"),
        ("java.lang", "Throwable", "Throwable"),
        ("java.lang", "Cloneable", "Cloneable"),
        ("java.lang", "Enum", "Enum"),
        ("java.lang.annotation", "Annotation", "Annotation"),
    ];
    for (pkg, j_name, k_name) in mapped_cases {
        let j_ty = applied(
            db,
            synthetic_id(db, pkg, &[j_name]),
            vec![],
            Nullability::Nullable,
        );
        let mapped = java_type_for_kotlin(db, view, j_ty, |t| t)
            .unwrap_or_else(|| panic!("expected mapping for {pkg}.{j_name}"));
        assert_eq!(mapped.nullability(db), Nullability::Nullable);
        assert!(matches!(
            mapped.kind(db),
            TypeKind::Applied { base, .. } if base.fqn_ref(db).class_path[..] == [k_name]
        ));
    }

    // Java collection (`java.util.List`) returns None from `java_type_for_kotlin`
    // (since it stands for both List and MutableList), but `java_node_for_kotlin`
    // maps it to `kotlin.collections.MutableList`.
    let j_list = applied(
        db,
        synthetic_id(db, "java.util", &["List"]),
        vec![TypeArg::Invariant(builtin(db, view, "String"))],
        Nullability::Unknown,
    );
    assert_eq!(java_type_for_kotlin(db, view, j_list, |t| t), None);
    let node_list = java_node_for_kotlin(db, view, j_list);
    assert_eq!(node_list.nullability(db), Nullability::Unknown);
    assert!(matches!(
        node_list.kind(db),
        TypeKind::Applied { base, .. }
            if base.fqn_ref(db).package.as_str() == "kotlin.collections"
                && base.fqn_ref(db).class_path[..] == ["MutableList"]
    ));

    // Boxed primitive via `java_node_for_kotlin` maps to Kotlin primitive class.
    let j_integer = applied(
        db,
        synthetic_id(db, "java.lang", &["Integer"]),
        vec![],
        Nullability::Nullable,
    );
    let node_int = java_node_for_kotlin(db, view, j_integer);
    assert_eq!(
        primitive_of_kotlin_class(db, node_int),
        Some(PrimitiveType::Int)
    );
    assert_eq!(node_int.nullability(db), Nullability::Nullable);

    // Non-java class stays untouched in both functions.
    let custom = applied(
        db,
        synthetic_id(db, "app", &["Custom"]),
        vec![],
        Nullability::NotNull,
    );
    assert_eq!(java_type_for_kotlin(db, view, custom, |t| t), None);
    assert_eq!(java_node_for_kotlin(db, view, custom), custom);
    assert_eq!(
        java_node_for_kotlin(db, view, Type::new_error(db)),
        Type::new_error(db)
    );

    // Reference array produces Flexible `Array<T>..Array<out T>?` with proper bound nullabilities.
    let elem = builtin(db, view, "String");
    for (outer_null, exp_lo, exp_hi) in [
        (
            Nullability::Unknown,
            Nullability::NotNull,
            Nullability::Nullable,
        ),
        (
            Nullability::NotNull,
            Nullability::NotNull,
            Nullability::NotNull,
        ),
        (
            Nullability::Nullable,
            Nullability::Nullable,
            Nullability::Nullable,
        ),
    ] {
        let j_arr = Type::new(db, TypeKind::Array(elem), outer_null);
        let flex = java_type_for_kotlin(db, view, j_arr, |t| t).expect("flexible array");
        assert_eq!(flex.nullability(db), outer_null);
        let TypeKind::Flexible { lower, upper } = flex.kind(db) else {
            panic!("expected Flexible");
        };
        assert_eq!(lower.nullability(db), exp_lo);
        assert_eq!(upper.nullability(db), exp_hi);
    }
}

#[test]
fn mapped_java_member_class_respects_view_platform_and_exclusions() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.util; public interface List<E> {}");
    let (_, kt_jvm) = db.add_kotlin("fun jvm() = 1");
    let (_, kt_common) = db.add_kotlin("fun common() = 1");
    let (_, java_file) = db.add_java("class J {}");
    db.seal_workspace();

    let jvm_id = CompilationId {
        module: "m".into(),
        name: "jvm".into(),
    };
    let common_id = CompilationId {
        module: "m".into(),
        name: "common".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (kt_jvm, jvm_id.clone()),
            (kt_common, common_id.clone()),
            (java_file, jvm_id.clone()),
        ]),
        BTreeMap::from([
            (
                jvm_id,
                Compilation {
                    target_platform: TargetPlatform::Jvm,
                    ..Compilation::default()
                },
            ),
            (
                common_id,
                Compilation {
                    target_platform: TargetPlatform::Common,
                    ..Compilation::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();

    let jvm_view = ClassViewKey::of_file(db, kt_jvm);
    let common_view = ClassViewKey::of_file(db, kt_common);
    let java_view = ClassViewKey::of_file(db, java_file);

    let kt_string = synthetic_id(db, "kotlin", &["String"]);
    let kt_any = synthetic_id(db, "kotlin", &["Any"]);
    let kt_unmapped = synthetic_id(db, "kotlin", &["Result"]);
    let user = synthetic_id(db, "app", &["User"]);

    // Mapped on JVM Kotlin view.
    let mapped = mapped_java_member_class(db, jvm_view, kt_string).expect("java.lang.String");
    assert_eq!(mapped.fqn_ref(db).package.as_str(), "java.lang");
    assert_eq!(mapped.fqn_ref(db).class_path[..], ["String"]);

    // Excluded for Any, unmapped kotlin, non-kotlin, Common platform, and Java view.
    assert_eq!(mapped_java_member_class(db, jvm_view, kt_any), None);
    assert_eq!(mapped_java_member_class(db, jvm_view, kt_unmapped), None);
    assert_eq!(mapped_java_member_class(db, jvm_view, user), None);
    assert_eq!(mapped_java_member_class(db, common_view, kt_string), None);
    assert_eq!(mapped_java_member_class(db, java_view, kt_string), None);
}

#[test]
fn unsigned_vararg_and_number_preference_rules() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;

    let ubyte = builtin(db, view, "UByte");
    let ushort = builtin(db, view, "UShort");
    let uint = builtin(db, view, "UInt");
    let ulong = builtin(db, view, "ULong");
    let int = builtin(db, view, "Int");
    let long = builtin(db, view, "Long");
    let short = builtin(db, view, "Short");
    let byte = builtin(db, view, "Byte");
    let double = builtin(db, view, "Double");
    let float = builtin(db, view, "Float");
    let string = builtin(db, view, "String");

    // unsigned_name
    assert_eq!(unsigned_name(db, ubyte), Some("UByte"));
    assert_eq!(unsigned_name(db, ushort), Some("UShort"));
    assert_eq!(unsigned_name(db, uint), Some("UInt"));
    assert_eq!(unsigned_name(db, ulong), Some("ULong"));
    assert_eq!(unsigned_name(db, uint.or_null(db)), None);
    assert_eq!(unsigned_name(db, int), None);

    // unsigned_arithmetic_result
    assert_eq!(
        unsigned_arithmetic_result(db, view, ubyte, ushort),
        Some(uint)
    );
    assert_eq!(
        unsigned_arithmetic_result(db, view, uint, ulong),
        Some(ulong)
    );
    assert_eq!(
        unsigned_arithmetic_result(db, view, ulong, ubyte),
        Some(ulong)
    );
    assert_eq!(unsigned_arithmetic_result(db, view, uint, int), None);

    // is_preferred_number: signed and unsigned preference order, ignoring nullability.
    assert!(is_preferred_number(db, int, long));
    assert!(is_preferred_number(db, int.or_null(db), short.or_null(db)));
    assert!(is_preferred_number(db, int, byte));
    assert!(is_preferred_number(db, short, byte));
    assert!(is_preferred_number(db, double, float));
    assert!(!is_preferred_number(db, long, short));
    assert!(!is_preferred_number(db, byte, int));
    assert!(!is_preferred_number(db, float, double));
    assert!(is_preferred_number(db, uint, ulong));
    assert!(is_preferred_number(db, uint, ushort));
    assert!(is_preferred_number(db, uint.or_null(db), ubyte));
    assert!(is_preferred_number(db, ushort, ubyte));
    assert!(!is_preferred_number(db, ulong, ushort));
    assert!(!is_preferred_number(db, int, uint));

    // vararg_parameter: primitive -> IntArray, unsigned -> UIntArray, reference -> Array<out String>.
    let vp_int = vararg_parameter(db, view, int);
    assert!(matches!(
        vp_int.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["IntArray"] && args.is_empty()
    ));
    let vp_uint = vararg_parameter(db, view, uint);
    assert!(matches!(
        vp_uint.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["UIntArray"] && args.is_empty()
    ));
    let vp_str = vararg_parameter(db, view, string);
    assert!(matches!(
        vp_str.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn_ref(db).class_path[..] == ["Array"]
                && args.as_ref() == [TypeArg::Covariant(string)]
    ));
}

#[test]
fn array_element_with_array_element_and_vararg_array_handle_all_shapes() {
    let db = TestDb::new();
    let db = db.db();
    let view = ClassViewKey::POOL;

    let str_ty = builtin(db, view, "String");
    let int_ty = builtin(db, view, "Int");
    let any_nullable = builtin(db, view, "Any").or_null(db);

    // Kotlin reference Array<T>, Array<out T>, Array<*>, Array<in T>, and malformed arities.
    let arr_inv = kotlin_class(db, view, "Array", Box::new([TypeArg::Invariant(str_ty)])).unwrap();
    let arr_cov = kotlin_class(db, view, "Array", Box::new([TypeArg::Covariant(str_ty)])).unwrap();
    let arr_star = kotlin_class(db, view, "Array", Box::new([TypeArg::Star])).unwrap();
    let arr_contra = kotlin_class(
        db,
        view,
        "Array",
        Box::new([TypeArg::Contravariant(str_ty)]),
    )
    .unwrap();
    let arr_empty = kotlin_class(db, view, "Array", Box::default()).unwrap();

    assert_eq!(array_element(db, view, arr_inv), Some(str_ty));
    assert_eq!(array_element(db, view, arr_cov), Some(str_ty));
    assert_eq!(array_element(db, view, arr_star), Some(any_nullable));
    assert_eq!(array_element(db, view, arr_contra), Some(any_nullable));
    assert_eq!(array_element(db, view, arr_empty), None);

    // Unsigned arrays yield their unsigned element type.
    for uname in ["UByte", "UShort", "UInt", "ULong"] {
        let uarr = builtin(db, view, &format!("{uname}Array"));
        assert_eq!(
            array_element(db, view, uarr),
            Some(builtin(db, view, uname)),
            "{uname}Array"
        );
    }

    // Non-array classes return None.
    assert_eq!(array_element(db, view, str_ty), None);
    assert_eq!(
        array_element(
            db,
            view,
            applied(
                db,
                synthetic_id(db, "app", &["IntArray"]),
                vec![],
                Nullability::NotNull
            )
        ),
        None
    );

    // `with_array_element` replaces elements in Flexible, Array, and Applied(Invariant/Covariant)
    // while preserving nullability and WarningEnhancement, and leaves Star/non-array untouched.
    let warn_arr =
        arr_inv.with_warning_enhancement(db, arr_cov, WarningEnhancementOrigin::JavaAnnotation);
    let replaced = with_array_element(db, warn_arr, int_ty);
    assert_eq!(array_element(db, view, replaced), Some(int_ty));
    assert_eq!(
        replaced.warning_enhancement(db),
        warn_arr.warning_enhancement(db)
    );

    let replaced_cov = with_array_element(db, arr_cov, int_ty);
    assert_eq!(array_element(db, view, replaced_cov), Some(int_ty));
    assert_eq!(with_array_element(db, arr_star, int_ty), arr_star);
    assert_eq!(with_array_element(db, str_ty, int_ty), str_ty);

    let flex_arr = Type::new(
        db,
        TypeKind::Flexible {
            lower: arr_inv,
            upper: arr_cov,
        },
        Nullability::Unknown,
    );
    let replaced_flex = with_array_element(db, flex_arr, int_ty);
    let TypeKind::Flexible { lower, upper } = replaced_flex.kind(db) else {
        panic!("expected Flexible");
    };
    assert_eq!(array_element(db, view, *lower), Some(int_ty));
    assert_eq!(array_element(db, view, *upper), Some(int_ty));

    // `vararg_array` converts to TypeKind::Array(elem) preserving nullability, or identity for non-array.
    let va = vararg_array(db, view, arr_inv.or_null(db));
    assert_eq!(va.kind(db), &TypeKind::Array(str_ty));
    assert_eq!(va.nullability(db), Nullability::Nullable);
    assert_eq!(vararg_array(db, view, str_ty), str_ty);

    // Unknown builtin name yields TypeKind::Error from `builtin` and None from `kotlin_class`.
    assert_eq!(
        kotlin_class(db, view, "NoSuchBuiltin", Box::default()),
        None
    );
    assert_eq!(builtin(db, view, "NoSuchBuiltin"), Type::new_error(db));
}

#[test]
fn kotlin_reads_java_int_as_the_builtin_visible_in_its_compilation() {
    let mut db = TestDb::new();
    let (_, hidden) = db.add_kotlin("package kotlin; class Int");
    let (_, visible) = db.add_kotlin("package kotlin; class Int");
    let (_, reader) = db.add_kotlin("fun f() = 1");
    db.seal_workspace();
    let id = |name: &str| CompilationId {
        module: "stdlib".into(),
        name: name.into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([
            (hidden, id("hidden")),
            (visible, id("visible")),
            (reader, id("visible")),
        ]),
        BTreeMap::from([
            (id("hidden"), Compilation::default()),
            (id("visible"), Compilation::default()),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let db = db.db();
    let jvm = Type::new_primitive(db, PrimitiveType::Int);
    let mut read_classes = Vec::new();
    for (file, declaration) in [(hidden, hidden), (reader, visible)] {
        let view = ClassViewKey::of_file(db, file);
        assert_ne!(view, ClassViewKey::POOL);
        let expected = resolve_type_id_in_view(db, view, "kotlin", "Int").unwrap();
        assert_eq!(expected.origin(db), DeclOrigin::Source(declaration));
        let read = canonicalize_type_in_view(db, view, jvm);
        assert!(matches!(
            read.kind(db),
            TypeKind::Applied { base, args, .. } if *base == expected && args.is_empty()
        ));
        assert_eq!(
            primitive_of_kotlin_class(db, read),
            Some(PrimitiveType::Int)
        );
        read_classes.push(read);
    }
    assert_ne!(read_classes[0], read_classes[1]);
}

#[test]
fn kotlin_reads_a_java_array_as_an_array_class() {
    let (db, _) = TestDb::single_java("class A { }");
    let db = db.db();
    let view = ClassViewKey::POOL;
    let int = Type::new_primitive(db, PrimitiveType::Int);
    let row = Type::new(db, TypeKind::Array(int), Nullability::Unknown);
    let grid = Type::new(db, TypeKind::Array(row), Nullability::Unknown);
    let read = |ty| canonicalize_type_in_view(db, view, ty);

    let row = read(row);
    assert!(matches!(
        row.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn(db).class_path[..] == ["IntArray"] && args.is_empty()
    ));
    assert_eq!(row.nullability(db), Nullability::Unknown);
    assert_eq!(
        array_element(db, view, row),
        Some(value_type(db, view, PrimitiveType::Int))
    );
    assert_eq!(array_element(db, view, read(grid)), Some(row));
    assert!(!read(grid).has_java_type(db));
}
