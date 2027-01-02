// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `fqn_dotted` and `read_only_collection_type`.

use super::*;

// ============================================================================
// Part 1: `fqn_dotted`
// ============================================================================

#[test]
fn fqn_dotted_top_level_and_nested_with_and_without_package() {
    let mut tdb = TestDb::new();
    tdb.add_java("package a.b; public class Outer { public static class Inner { public static class Leaf {} } }\n");
    tdb.add_java("package single; public class Alone {}\n");
    tdb.add_java("public class Plain {}\npublic class DefaultOuter { public static class DefaultInner { public static class Deep {} } }\n");
    let (_, kt_file) = tdb.add_kotlin("package k.pkg\nclass KtOuter { class KtInner }\n");
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);

    assert_eq!(
        fqn_dotted(db, class_id(db, view, "single", "Alone")),
        "single.Alone"
    );
    let outer = class_id(db, view, "a.b", "Outer");
    let inner = declared_nested_type_id_in(db, view, outer, "Inner").expect("Inner");
    let leaf = declared_nested_type_id_in(db, view, inner, "Leaf").expect("Leaf");
    assert_eq!(fqn_dotted(db, outer), "a.b.Outer");
    assert_eq!(fqn_dotted(db, inner), "a.b.Outer.Inner");
    assert_eq!(fqn_dotted(db, leaf), "a.b.Outer.Inner.Leaf");

    // Unnamed (default) package: no leading dot.
    assert_eq!(fqn_dotted(db, class_id(db, view, "", "Plain")), "Plain");
    let def_outer = class_id(db, view, "", "DefaultOuter");
    let def_inner =
        declared_nested_type_id_in(db, view, def_outer, "DefaultInner").expect("DefaultInner");
    let def_deep = declared_nested_type_id_in(db, view, def_inner, "Deep").expect("Deep");
    assert_eq!(fqn_dotted(db, def_outer), "DefaultOuter");
    assert_eq!(fqn_dotted(db, def_inner), "DefaultOuter.DefaultInner");
    assert_eq!(fqn_dotted(db, def_deep), "DefaultOuter.DefaultInner.Deep");

    // Kotlin source & builtins.
    let kt_outer = class_id(db, view, "k.pkg", "KtOuter");
    let kt_inner = declared_nested_type_id_in(db, view, kt_outer, "KtInner").expect("KtInner");
    assert_eq!(fqn_dotted(db, kt_outer), "k.pkg.KtOuter");
    assert_eq!(fqn_dotted(db, kt_inner), "k.pkg.KtOuter.KtInner");
    assert_eq!(
        fqn_dotted(db, kt_builtin(db, view, "String")),
        "kotlin.String"
    );
    assert_eq!(
        fqn_dotted(db, kt_builtin(db, view, "List")),
        "kotlin.collections.List"
    );
    assert_eq!(
        fqn_dotted(db, kt_builtin(db, view, "MutableMap")),
        "kotlin.collections.MutableMap"
    );

    // Synthetic error-origin TypeIds (packaged, default package, empty).
    let err_pkg = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("x.y", &["One", "Two"]),
    );
    let err_default = TypeId::new(db, DeclOrigin::Error, FqName::from_segments("", &["Bare"]));
    let err_empty = TypeId::new(db, DeclOrigin::Error, FqName::empty());
    assert_eq!(fqn_dotted(db, err_pkg), "x.y.One.Two");
    assert_eq!(fqn_dotted(db, err_default), "Bare");
    assert_eq!(fqn_dotted(db, err_empty), "");
}

#[test]
fn fqn_dotted_bytecode_top_level_nested_and_default_package() {
    let mut tdb = TestDb::new();
    let (_, kt_file) = tdb.add_kotlin("fun f() {}\n");
    tdb.seal_workspace();

    let ic = [InnerClassSpec {
        inner: "bin/pkg/BinOuter$BinInner",
        outer: "bin/pkg/BinOuter",
        simple: "BinInner",
        access: ACC_PUBLIC | ACC_STATIC,
    }];
    let pkg_outer = ClassFileBuilder::build(
        &ClassSpec::new("bin/pkg/BinOuter")
            .major(52)
            .inner_classes(&ic),
    );
    let pkg_inner = ClassFileBuilder::build(
        &ClassSpec::new("bin/pkg/BinOuter$BinInner")
            .major(52)
            .inner_classes(&ic),
    );
    let def_top = ClassFileBuilder::build(&ClassSpec::new("RootBin").major(52));
    mount_classes(
        &mut tdb,
        &[
            ("bin/pkg/BinOuter", pkg_outer),
            ("bin/pkg/BinOuter$BinInner", pkg_inner),
            ("RootBin", def_top),
        ],
    );

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let outer = classpath_type_id(db, "bin.pkg", "BinOuter").expect("BinOuter");
    let inner = declared_nested_type_id_in(db, view, outer, "BinInner").expect("BinInner");
    let root = classpath_type_id(db, "", "RootBin").expect("RootBin");
    assert_eq!(fqn_dotted(db, outer), "bin.pkg.BinOuter");
    assert_eq!(fqn_dotted(db, inner), "bin.pkg.BinOuter.BinInner");
    assert_eq!(fqn_dotted(db, root), "RootBin");
}

// ============================================================================
// Part 2: `read_only_collection_type`
// ============================================================================

#[test]
fn read_only_collection_type_maps_all_fourteen_inputs_across_nullabilities() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    tdb.add_java(JAVA_UTIL_COLLECTIONS_STUBS);
    let (_, kt_file) = tdb.add_kotlin("fun check() {}\n");
    let (_, java_file) = tdb.add_java("package reader; public class J {}\n");
    tdb.seal_workspace();

    let db = tdb.db();
    let kt_view = ClassViewKey::of_file(db, kt_file);
    let java_view = ClassViewKey::of_file(db, java_file);
    let str_nn = builtin(db, kt_view, "String");
    let int_null = builtin(db, kt_view, "Int").with_top_nullability(db, Nullability::Nullable);

    // 12 single-type-arg inputs (6 Java + 6 Kotlin Mutable*).
    let single_arg_cases = [
        ("java.lang", "Iterable", "Iterable"),
        ("kotlin.collections", "MutableIterable", "Iterable"),
        ("java.util", "Collection", "Collection"),
        ("kotlin.collections", "MutableCollection", "Collection"),
        ("java.util", "List", "List"),
        ("kotlin.collections", "MutableList", "List"),
        ("java.util", "Set", "Set"),
        ("kotlin.collections", "MutableSet", "Set"),
        ("java.util", "Iterator", "Iterator"),
        ("kotlin.collections", "MutableIterator", "Iterator"),
        ("java.util", "ListIterator", "ListIterator"),
        ("kotlin.collections", "MutableListIterator", "ListIterator"),
    ];

    for view in [kt_view, java_view] {
        for (pkg, name, expected_ro) in single_arg_cases {
            let input_base = if pkg == "kotlin.collections" {
                kt_builtin(db, view, name)
            } else {
                class_id(db, view, pkg, name)
            };
            let expected_base = kt_builtin(db, view, expected_ro);
            for nullability in [
                Nullability::NotNull,
                Nullability::Nullable,
                Nullability::Unknown,
            ] {
                let input = applied(
                    db,
                    input_base,
                    &[TypeArg::Invariant(str_nn)],
                    None,
                    nullability,
                );
                let expected = applied(
                    db,
                    expected_base,
                    &[TypeArg::Invariant(str_nn)],
                    None,
                    nullability,
                );
                assert_eq!(
                    read_only_collection_type(db, view, input),
                    Some(expected),
                    "{pkg}.{name} ({nullability:?})"
                );
            }
        }

        // Remaining 2 of the 14: java.util.Map and kotlin.collections.MutableMap.
        for (pkg, name) in [("java.util", "Map"), ("kotlin.collections", "MutableMap")] {
            let input_base = if pkg == "kotlin.collections" {
                kt_builtin(db, view, name)
            } else {
                class_id(db, view, pkg, name)
            };
            let expected_base = kt_builtin(db, view, "Map");
            for nullability in [
                Nullability::NotNull,
                Nullability::Nullable,
                Nullability::Unknown,
            ] {
                let args = [TypeArg::Invariant(str_nn), TypeArg::Invariant(int_null)];
                let input = applied(db, input_base, &args, None, nullability);
                let expected = applied(db, expected_base, &args, None, nullability);
                assert_eq!(
                    read_only_collection_type(db, view, input),
                    Some(expected),
                    "{pkg}.{name} ({nullability:?})"
                );
            }
        }
    }
}

#[test]
fn read_only_collection_type_preserves_variance_outer_and_nested_args_and_drops_warning() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    tdb.add_java(JAVA_UTIL_COLLECTIONS_STUBS);
    let (_, kt_file) = tdb.add_kotlin("class Enclosing\n");
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let j_list = class_id(db, view, "java.util", "List");
    let j_map = class_id(db, view, "java.util", "Map");
    let ro_list = kt_builtin(db, view, "List");
    let ro_map = kt_builtin(db, view, "Map");
    let str_nn = builtin(db, view, "String");
    let str_flex = str_nn.with_top_nullability(db, Nullability::Unknown);
    let enclosing = applied(
        db,
        class_id(db, view, "", "Enclosing"),
        &[],
        None,
        Nullability::NotNull,
    );

    for arg in [
        TypeArg::Invariant(str_flex),
        TypeArg::Covariant(str_nn),
        TypeArg::Contravariant(str_nn),
        TypeArg::Star,
    ] {
        let input = applied(
            db,
            j_list,
            std::slice::from_ref(&arg),
            Some(enclosing),
            Nullability::Nullable,
        );
        assert_eq!(
            read_only_collection_type(db, view, input),
            Some(applied(
                db,
                ro_list,
                &[arg],
                Some(enclosing),
                Nullability::Nullable
            ))
        );
    }

    // Only the outermost collection is mapped; nested java.util.Map is kept verbatim.
    let nested_map = applied(
        db,
        j_map,
        &[TypeArg::Invariant(str_nn), TypeArg::Invariant(str_flex)],
        None,
        Nullability::Unknown,
    );
    let outer_list = applied(
        db,
        j_list,
        &[TypeArg::Invariant(nested_map)],
        None,
        Nullability::NotNull,
    );
    assert_eq!(
        read_only_collection_type(db, view, outer_list),
        Some(applied(
            db,
            ro_list,
            &[TypeArg::Invariant(nested_map)],
            None,
            Nullability::NotNull
        ))
    );

    // Warning enhancement on input is not carried onto the newly constructed read-only type.
    let args = [TypeArg::Invariant(str_nn), TypeArg::Invariant(str_nn)];
    let with_warn = applied(db, j_map, &args, None, Nullability::Unknown).with_warning_enhancement(
        db,
        applied(db, j_map, &args, None, Nullability::NotNull),
        WarningEnhancementOrigin::JavaAnnotation,
    );
    let mapped = read_only_collection_type(db, view, with_warn).expect("mapped map");
    assert_eq!(
        mapped,
        applied(db, ro_map, &args, None, Nullability::Unknown)
    );
    assert_eq!(mapped.warning_enhancement(db), None);
}

#[test]
fn read_only_collection_type_returns_none_for_non_mapped_and_non_applied_types() {
    let mut tdb = TestDb::new();
    tdb.add_java(JAVA_COLLECTIONS_STUBS);
    tdb.add_java(JAVA_UTIL_COLLECTIONS_STUBS);
    tdb.add_java("package custom; public interface List<E> {} public interface Map<K, V> {}\n");
    tdb.add_java("public interface List<E> {}\n");
    let (_, kt_file) = tdb.add_kotlin("class Box<T>\n");
    tdb.seal_workspace();

    let db = tdb.db();
    let view = ClassViewKey::of_file(db, kt_file);
    let str_nn = builtin(db, view, "String");
    let box_id = class_id(db, view, "", "Box");
    let map_entry =
        declared_nested_type_id_in(db, view, class_id(db, view, "java.util", "Map"), "Entry")
            .expect("Map.Entry");

    for base in [
        class_id(db, view, "java.lang", "Object"),
        class_id(db, view, "java.lang", "String"),
        class_id(db, view, "java.util", "ArrayList"),
        class_id(db, view, "java.util", "HashSet"),
        class_id(db, view, "java.util", "HashMap"),
        class_id(db, view, "custom", "List"),
        class_id(db, view, "custom", "Map"),
        class_id(db, view, "", "List"),
        map_entry,
    ] {
        let ty = applied(db, base, &[], None, Nullability::NotNull);
        assert_eq!(
            read_only_collection_type(db, view, ty),
            None,
            "{}",
            fqn_dotted(db, base)
        );
    }

    for ro_name in [
        "Iterable",
        "Collection",
        "List",
        "Set",
        "Map",
        "Iterator",
        "ListIterator",
        "String",
        "Any",
    ] {
        let ty = applied(
            db,
            kt_builtin(db, view, ro_name),
            &[],
            None,
            Nullability::NotNull,
        );
        assert_eq!(read_only_collection_type(db, view, ty), None, "{ro_name}");
    }

    let tp = Type::new(
        db,
        TypeKind::TypeParam {
            owner: box_id,
            index: 0,
        },
        Nullability::NotNull,
    );
    let flex_arr = java_type_for_kotlin(
        db,
        view,
        Type::new(db, TypeKind::Array(str_nn), Nullability::Unknown),
        |e| e,
    )
    .expect("flex array");
    for ty in [
        Type::new_primitive(db, PrimitiveType::Int),
        Type::new_primitive(db, PrimitiveType::Boolean),
        Type::new_primitive(db, PrimitiveType::Double),
        Type::new_unit(db),
        Type::new_error(db),
        Type::new_never(db, Nullability::NotNull),
        Type::null_type(db),
        Type::new(db, TypeKind::Array(str_nn), Nullability::NotNull),
        tp,
        Type::new(
            db,
            TypeKind::Function {
                receiver: None,
                params: Box::new([str_nn]),
                ret: str_nn,
                suspend: false,
            },
            Nullability::NotNull,
        ),
        Type::new(
            db,
            TypeKind::Intersection(Box::new([tp, builtin(db, view, "Any")])),
            Nullability::NotNull,
        ),
        flex_arr,
        Type::new(
            db,
            TypeKind::InferVar {
                id: InferVarId::new(1),
                flavour: InferVarFlavour::Invocation,
            },
            Nullability::NotNull,
        ),
    ] {
        assert_eq!(read_only_collection_type(db, view, ty), None);
    }
}
