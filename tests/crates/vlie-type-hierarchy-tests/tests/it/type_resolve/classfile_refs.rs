// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for resolve_classfile_type_ref across compilation views and bytecode hierarchies.

use super::*;

#[test]
fn resolve_classfile_type_ref_resolves_qualified_nested_bytecode_builtins_and_type_params() {
    let outer = outer_class_bytes("p/Outer", "<E:Ljava/lang/Object;>Ljava/lang/Object;");
    let inner = inner_class_bytes("p/Outer$Inner", "p/Outer", "Inner");
    let box_bytes = outer_class_bytes("p/Box", "<T:Ljava/lang/Object;>Ljava/lang/Object;");
    let item = plain_class_bytes("p/Item");

    let mut db = TestDb::new();
    install_memory_classpath(
        db.db_mut(),
        &[
            ("p/Outer", outer),
            ("p/Outer$Inner", inner),
            ("p/Box", box_bytes),
            ("p/Item", item),
        ],
    );
    let (_, java_file) = db.add_java("class Reader {}");
    let (_, kotlin_file) = db.add_kotlin("class KReader");
    db.seal_workspace();
    let db = db.db();

    let jvm_view = ClassViewKey::of_file(db, java_file);
    let declared_view = ClassViewKey::of_file(db, kotlin_file);
    assert_eq!(jvm_view.source_view(), SourceView::Jvm);
    assert_eq!(declared_view.source_view(), SourceView::Declared);

    let outer_tid = resolve_type_id_in_view(db, jvm_view, "p", "Outer").unwrap();
    let inner_tid = declared_nested_type_id_in(db, jvm_view, outer_tid, "Inner").unwrap();
    let box_tid = resolve_type_id_in_view(db, jvm_view, "p", "Box").unwrap();
    let item_tid = resolve_type_id_in_view(db, jvm_view, "p", "Item").unwrap();

    // Qualified top-level and nested bytecode classes: `p.Item` and `p.Outer.Inner`.
    let item_ref = TypeRef::named([Name::new("p")], Name::new("Item"));
    assert!(matches!(
        resolve_classfile_type_ref(db, jvm_view, &item_ref, &[], box_tid, None).kind(db),
        TypeKind::Applied { base, .. } if *base == item_tid
    ));

    let nested_ref = TypeRef::named([Name::new("p"), Name::new("Outer")], Name::new("Inner"));
    let resolved_nested = resolve_classfile_type_ref(db, jvm_view, &nested_ref, &[], box_tid, None);
    assert!(matches!(
        resolved_nested.kind(db),
        TypeKind::Applied { base, .. } if *base == inner_tid
    ));

    // Parameterized bytecode class `p.Box<? extends p.Outer.Inner>`.
    let param_box_ref = named_ref(
        &["p"],
        "Box",
        vec![TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, Box::new(nested_ref))),
        }],
        Nullability::NotNull,
    );
    let resolved_box = resolve_classfile_type_ref(db, jvm_view, &param_box_ref, &[], box_tid, None);
    assert!(matches!(
        resolved_box.kind(db),
        TypeKind::Applied { base, args, .. }
            if *base == box_tid
                && args.len() == 1
                && matches!(&args[0], TypeArg::Covariant(t)
                    if matches!(t.kind(db), TypeKind::Applied { base: b, .. } if *b == inner_tid))
    ));

    // Own type param via Named and TypeVariable, plus enclosing bytecode class TP `E` from `p.Outer$Inner`.
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            jvm_view,
            &TypeRef::named([], Name::new("T")),
            &[("T", 0)],
            box_tid,
            None,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: box_tid,
                index: 0,
            },
            Nullability::Unknown,
        )
    );
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            jvm_view,
            &TypeRef::TypeVariable {
                name: Name::new("E"),
                nullable: Nullability::NotNull,
            },
            &[],
            inner_tid,
            None,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: outer_tid,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            jvm_view,
            &TypeRef::named([], Name::new("E")),
            &[],
            inner_tid,
            None,
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: outer_tid,
                index: 0,
            },
            Nullability::Unknown,
        )
    );

    // Kotlin builtin fallback in Declared view (`kotlin.String`, `kotlin.collections.List`),
    // vs absent in JVM view when stdlib is not on classpath.
    let kt_string_ref = named_ref(&["kotlin"], "String", Vec::new(), Nullability::NotNull);
    let kt_list_ref = named_ref(
        &["kotlin", "collections"],
        "List",
        vec![kt_string_ref.clone()],
        Nullability::NotNull,
    );
    let resolved_kt_str =
        resolve_classfile_type_ref(db, declared_view, &kt_string_ref, &[], box_tid, None);
    assert!(matches!(
        resolved_kt_str.kind(db),
        TypeKind::Applied { base, .. }
            if base.fqn(db).package == "kotlin" && base.fqn(db).class_path.as_ref() == ["String"]
    ));
    let resolved_kt_list =
        resolve_classfile_type_ref(db, declared_view, &kt_list_ref, &[], box_tid, None);
    assert!(matches!(
        resolved_kt_list.kind(db),
        TypeKind::Applied { base, args, .. }
            if base.fqn(db).package == "kotlin.collections"
                && base.fqn(db).class_path.as_ref() == ["List"]
                && args.as_ref() == [TypeArg::Invariant(resolved_kt_str)]
    ));
    // Wrong package for a Kotlin builtin does not match the fallback.
    let wrong_pkg_builtin = named_ref(&["other"], "String", Vec::new(), Nullability::NotNull);
    assert_eq!(
        resolve_classfile_type_ref(db, declared_view, &wrong_pkg_builtin, &[], box_tid, None),
        Type::new_error(db)
    );
    // In JVM view without stdlib, `kotlin.String` has no builtin fallback -> Error.
    assert_eq!(
        resolve_classfile_type_ref(db, jvm_view, &kt_string_ref, &[], box_tid, None),
        Type::new_error(db)
    );

    // Primitives, arrays, and missing classes in classfile signatures.
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            jvm_view,
            &TypeRef::Primitive(ItemPrimitiveType::Double),
            &[],
            box_tid,
            None,
        ),
        Type::new_primitive(db, PrimitiveType::Double)
    );
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            jvm_view,
            &TypeRef::named([Name::new("p")], Name::new("Missing")),
            &[],
            box_tid,
            None,
        ),
        Type::new_error(db)
    );
}

#[test]
fn resolve_classfile_type_ref_respects_compilation_view_and_enclosing_param_shadowing() {
    let item = plain_class_bytes("p/OnlyInFull");
    let outer = outer_class_bytes("p/Outer", "<T:Ljava/lang/Object;>Ljava/lang/Object;");
    let mid = inner_class_bytes("p/Outer$Mid", "p/Outer", "Mid");
    let deep = inner_class_bytes("p/Outer$Mid$Deep", "p/Outer$Mid", "Deep");

    let reader = Arc::new(MemoryClasspathReader::new());
    let full_path = Path::new("/vlie-memory-classpath/cf-full");
    let empty_path = Path::new("/vlie-memory-classpath/cf-empty");
    reader.add_class(full_path, "p/OnlyInFull", item);
    reader.add_class(full_path, "p/Outer", outer);
    reader.add_class(full_path, "p/Outer$Mid", mid);
    reader.add_class(full_path, "p/Outer$Mid$Deep", deep);
    reader.add_archive(empty_path);

    let mut db = TestDb::new();
    reader.install_on(db.db_mut(), &[full_path, empty_path]);
    let (_, full_file) = db.add_file_at("/w/full/Use.java", "class Use {}", Language::Java);
    let (_, empty_file) = db.add_file_at("/w/empty/Use.java", "class Use {}", Language::Java);
    db.seal_workspace();

    let id = |m: &str| CompilationId {
        module: m.into(),
        name: "main".into(),
    };
    let fc = FileCompilations::new(
        db.db(),
        BTreeMap::from([(full_file, id("full")), (empty_file, id("empty"))]),
        BTreeMap::from([
            (
                id("full"),
                Compilation {
                    archives: Some(Arc::from([full_path.to_path_buf()])),
                    ..Default::default()
                },
            ),
            (
                id("empty"),
                Compilation {
                    archives: Some(Arc::from([empty_path.to_path_buf()])),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(fc);

    let db = db.db();
    let full_view = ClassViewKey::of_file(db, full_file);
    let empty_view = ClassViewKey::of_file(db, empty_file);
    let only_tid = resolve_type_id_in_view(db, full_view, "p", "OnlyInFull").unwrap();
    let outer_tid = resolve_type_id_in_view(db, full_view, "p", "Outer").unwrap();
    let mid_tid = declared_nested_type_id_in(db, full_view, outer_tid, "Mid").unwrap();
    let deep_tid = declared_nested_type_id_in(db, full_view, mid_tid, "Deep").unwrap();

    // Visible in full_view, Error in empty_view.
    let only_ref = TypeRef::named([Name::new("p")], Name::new("OnlyInFull"));
    assert!(matches!(
        resolve_classfile_type_ref(db, full_view, &only_ref, &[], outer_tid, None).kind(db),
        TypeKind::Applied { base, .. } if *base == only_tid
    ));
    assert_eq!(
        resolve_classfile_type_ref(db, empty_view, &only_ref, &[], outer_tid, None),
        Type::new_error(db)
    );

    // Doubly-nested bytecode class `p.Outer.Mid.Deep`.
    let deep_ref = TypeRef::named(
        [Name::new("p"), Name::new("Outer"), Name::new("Mid")],
        Name::new("Deep"),
    );
    assert!(matches!(
        resolve_classfile_type_ref(db, full_view, &deep_ref, &[], outer_tid, None).kind(db),
        TypeKind::Applied { base, .. } if *base == deep_tid
    ));

    // Own method type param `T` shadows enclosing class's `T` in classfile signatures.
    let method_owner = TypeId::new(
        db,
        DeclOrigin::BytecodeMethodTypeParams {
            jar_index: 0,
            class_path: smol_str::SmolStr::new_static("p/Outer.class"),
            member_index: 0,
        },
        FqName::from_segments("p", &["Outer", "m"]),
    );
    let tv_t = TypeRef::TypeVariable {
        name: Name::new("T"),
        nullable: Nullability::NotNull,
    };
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            full_view,
            &tv_t,
            &[("T", 0)],
            method_owner,
            Some((&[("T", 0), ("E", 1)], outer_tid)),
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: method_owner,
                index: 0,
            },
            Nullability::NotNull,
        )
    );
    assert_eq!(
        resolve_classfile_type_ref(
            db,
            full_view,
            &TypeRef::TypeVariable {
                name: Name::new("E"),
                nullable: Nullability::Unknown,
            },
            &[("T", 0)],
            method_owner,
            Some((&[("T", 0), ("E", 1)], outer_tid)),
        ),
        Type::new(
            db,
            TypeKind::TypeParam {
                owner: outer_tid,
                index: 1,
            },
            Nullability::Unknown,
        )
    );
}
