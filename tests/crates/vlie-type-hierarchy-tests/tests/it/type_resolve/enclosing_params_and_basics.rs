// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for primitive_type, class_type, signature scopes, and enclosing_class_type_param.

use super::*;

#[test]
fn enclosing_class_type_param_ignores_hidden_outer() {
    let outer = outer_class_bytes("p/Outer", "<T:Ljava/lang/Object;>Ljava/lang/Object;");
    let inner = inner_class_bytes("p/Outer$Inner", "p/Outer", "Inner");

    let reader = Arc::new(MemoryClasspathReader::new());
    let full_path = Path::new("/vlie-memory-classpath/full");
    let orphan_path = Path::new("/vlie-memory-classpath/orphan");
    reader.add_class(full_path, "p/Outer", outer);
    reader.add_class(full_path, "p/Outer$Inner", inner.clone());
    reader.add_class(orphan_path, "p/Outer$Inner", inner);

    let mut db = TestDb::new();
    reader.install_on(db.db_mut(), &[full_path, orphan_path]);
    let (_, full_file) = db.add_file_at("/w/full/Use.java", "class Use {}", Language::Java);
    let (_, orphan_file) = db.add_file_at("/w/orphan/Use.java", "class Use {}", Language::Java);
    db.seal_workspace();

    let id = |m: &str| CompilationId {
        module: m.into(),
        name: "main".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(full_file, id("full")), (orphan_file, id("orphan"))]),
        BTreeMap::from([
            (
                id("full"),
                Compilation {
                    archives: Some(Arc::from([full_path.to_path_buf()])),
                    ..Default::default()
                },
            ),
            (
                id("orphan"),
                Compilation {
                    archives: Some(Arc::from([orphan_path.to_path_buf()])),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);

    let db = db.db();
    let full_view = ClassViewKey::of_file(db, full_file);
    let orphan_view = ClassViewKey::of_file(db, orphan_file);
    let outer_tid = resolve_type_id_in_view(db, full_view, "p", "Outer").unwrap();
    let inner_tid = declared_nested_type_id_in(db, full_view, outer_tid, "Inner").unwrap();

    assert_eq!(
        enclosing_class_type_param(db, full_view, inner_tid, "T", Nullability::NotNull),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: outer_tid,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );
    assert_eq!(
        enclosing_class_type_param(db, orphan_view, inner_tid, "T", Nullability::NotNull),
        None
    );
}

#[test]
fn resolve_signature_type_ref_keeps_class_header_scope_separate_from_member_scope() {
    let (mut db, sf) = TestDb::single_java(
        "package p;\ninterface Node {}\nclass Graph<N extends Node> { static class Node {} }",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let fim = file_import_map(db, sf);
    let outer_node_tid = resolve_type_id_in_view(db, view, "p", "Node").expect("p.Node");
    let graph_tid = resolve_type_id_in_view(db, view, "p", "Graph").expect("p.Graph");
    let nested_node_tid =
        declared_nested_type_id_in(db, view, graph_tid, "Node").expect("p.Graph.Node");
    let node_ref = TypeRef::named([], Name::new("Node"));

    // Class-header scope (`own = Graph`, `enclosing = None`, JLS 6.3): must
    // resolve outer `p.Node`, NOT `p.Graph.Node`.
    let header_resolved =
        resolve_type_ref_with_type_params(db, &fim, &node_ref, &[("N", 0)], graph_tid, None);
    assert!(
        matches!(header_resolved.kind(db), TypeKind::Applied { base, .. } if *base == outer_node_tid),
        "expected outer p.Node in class header, got {header_resolved:?}"
    );

    // Member scope (`enclosing = Some(Graph)`): sees `p.Graph.Node`.
    let method_tp_owner = TypeId::new(
        db,
        DeclOrigin::MethodTypeParams {
            file: sf.file_id(db),
            top_level: 1,
            nesting: Box::new([]),
            member_index: 0,
        },
        FqName::from_segments("p", &["Graph", "m"]),
    );
    let member_resolved = resolve_type_ref_with_type_params(
        db,
        &fim,
        &node_ref,
        &[("M", 0)],
        method_tp_owner,
        Some((&[("N", 0)], graph_tid)),
    );
    assert!(
        matches!(member_resolved.kind(db), TypeKind::Applied { base, .. } if *base == nested_node_tid),
        "expected p.Graph.Node in member scope, got {member_resolved:?}"
    );

    // Synthetic `DeclOrigin::Error` owner (such as `<ctor-subst>`): must
    // fall back to `enclosing` class scope for outer type parameters.
    let (mut kdb, ksf) =
        TestDb::single_kotlin("package p\nclass Outer<E> { inner class Inner<T>(val x: E) }");
    kdb.seal_workspace();
    let kdb = kdb.db();
    let kview = ClassViewKey::of_file(kdb, ksf.file_id(kdb));
    let kfim = file_import_map(kdb, ksf);
    let outer_tid = resolve_type_id_in_view(kdb, kview, "p", "Outer").expect("p.Outer");
    let inner_tid =
        declared_nested_type_id_in(kdb, kview, outer_tid, "Inner").expect("p.Outer.Inner");
    let ctor_owner = TypeId::new(
        kdb,
        DeclOrigin::Error,
        FqName::from_segments("p", &["Outer", "Inner", "<ctor-subst>"]),
    );
    let e_ref = TypeRef::named([], Name::new("E"));
    let e_resolved = resolve_type_ref_with_type_params(
        kdb,
        &kfim,
        &e_ref,
        &[("T", 0)],
        ctor_owner,
        Some((&[], inner_tid)),
    );
    assert!(
        matches!(e_resolved.kind(kdb), TypeKind::TypeParam { owner, index: 0, .. } if *owner == outer_tid),
        "expected Outer.E via enclosing inner class scope, got {e_resolved:?}"
    );

    let missing_ref = TypeRef::named([], Name::new("MissingNested"));
    let unresolved = resolve_type_ref_with_type_params(
        db,
        &fim,
        &missing_ref,
        &[("M", 0)],
        method_tp_owner,
        None,
    );
    assert!(
        matches!(unresolved.kind(db), TypeKind::Error),
        "MethodTypeParams owner must not act as lexical class scope: {unresolved:?}"
    );
}

#[test]
fn wildcard_resolves_real_java_lang_object_when_present() {
    let mut db = TestDb::new();
    let _ = db.add_java("package java.lang;\npublic class Object {}");
    let (use_sf, use_file) = db.add_java("class Use {}");
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, use_file);
    let fim = file_import_map(db, use_sf);
    let real_object = resolve_type_id_in_view(db, view, "java.lang", "Object")
        .expect("workspace java.lang.Object");
    let use_tid = resolve_type_id_in_view(db, view, "", "Use").expect("Use");
    let wildcard = TypeRef::Wildcard { bound: None };

    for resolved in [
        resolve_type_ref_impl(db, &fim, &wildcard),
        resolve_type_ref_with_owner(db, &fim, &wildcard, Some(use_tid)),
        resolve_type_ref_with_type_params(db, &fim, &wildcard, &[], use_tid, None),
    ] {
        assert!(
            matches!(resolved.kind(db), TypeKind::Applied { base, .. } if *base == real_object),
            "expected real java.lang.Object, got {resolved:?}"
        );
    }
}

// ============================================================================
// primitive_type and class_type
// ============================================================================

#[test]
fn primitive_type_maps_all_eight_primitives_and_void_to_unit() {
    let db = TestDb::new();
    let db = db.db();
    let cases = [
        (
            ItemPrimitiveType::Boolean,
            TypeKind::Primitive(PrimitiveType::Boolean),
        ),
        (
            ItemPrimitiveType::Byte,
            TypeKind::Primitive(PrimitiveType::Byte),
        ),
        (
            ItemPrimitiveType::Short,
            TypeKind::Primitive(PrimitiveType::Short),
        ),
        (
            ItemPrimitiveType::Int,
            TypeKind::Primitive(PrimitiveType::Int),
        ),
        (
            ItemPrimitiveType::Long,
            TypeKind::Primitive(PrimitiveType::Long),
        ),
        (
            ItemPrimitiveType::Float,
            TypeKind::Primitive(PrimitiveType::Float),
        ),
        (
            ItemPrimitiveType::Double,
            TypeKind::Primitive(PrimitiveType::Double),
        ),
        (
            ItemPrimitiveType::Char,
            TypeKind::Primitive(PrimitiveType::Char),
        ),
        (ItemPrimitiveType::Void, TypeKind::Unit),
    ];
    for (item_prim, expected_kind) in cases {
        let ty = primitive_type(db, item_prim);
        assert_eq!(ty.kind(db), &expected_kind, "{item_prim:?}");
        assert_eq!(ty.nullability(db), Nullability::NotNull);
    }
}

#[test]
fn class_type_builds_applied_for_ordinary_class_and_never_for_kotlin_nothing() {
    let (mut db, _) = TestDb::single_java("class Plain {}");
    db.seal_workspace();
    let db = db.db();

    let plain = resolve_type_id(db, "", "Plain").unwrap();
    let nothing = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("kotlin", &["Nothing"]),
    );

    for nullability in [
        Nullability::NotNull,
        Nullability::Nullable,
        Nullability::Unknown,
    ] {
        let plain_ty = class_type(db, plain, Box::new([]), None, nullability);
        assert_eq!(
            plain_ty.kind(db),
            &TypeKind::Applied {
                base: plain,
                args: Box::new([]),
                outer: None,
            }
        );
        assert_eq!(plain_ty.nullability(db), nullability);

        let never_ty = class_type(db, nothing, Box::new([]), None, nullability);
        assert_eq!(never_ty.kind(db), &TypeKind::Never);
        assert_eq!(never_ty.nullability(db), nullability);
    }
}

#[test]
fn enclosing_class_type_param_covers_java_and_kotlin_inner_vs_nested_boundaries() {
    let mut db = TestDb::new();
    let (_, java_file) = db.add_java(
        "package j;\n\
         class Outer<A, X> {\n\
             class Mid<B, X> {\n\
                 class Deep {}\n\
             }\n\
             static class StaticNested {}\n\
         }\n",
    );
    let (_, kotlin_file) = db.add_kotlin(
        "package k\n\
         class KOuter<A> {\n\
             inner class KMid<B> {\n\
                 inner class KDeep\n\
                 class KPlainInMid\n\
             }\n\
             class KNested<C> {\n\
                 inner class KInnerOfNested\n\
             }\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();

    let jview = ClassViewKey::of_file(db, java_file);
    let j_outer = resolve_type_id_in_view(db, jview, "j", "Outer").unwrap();
    let j_mid = declared_nested_type_id_in(db, jview, j_outer, "Mid").unwrap();
    let j_deep = declared_nested_type_id_in(db, jview, j_mid, "Deep").unwrap();
    let j_static = declared_nested_type_id_in(db, jview, j_outer, "StaticNested").unwrap();

    // Top-level has no enclosing class.
    assert_eq!(
        enclosing_class_type_param(db, jview, j_outer, "A", Nullability::NotNull),
        None
    );
    // Doubly-nested Java inner sees grandparent A, parent B, and shadowed X from Mid (not Outer).
    assert_eq!(
        enclosing_class_type_param(db, jview, j_deep, "A", Nullability::Unknown),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: j_outer,
                index: 0,
            },
            Nullability::Unknown,
        ))
    );
    assert_eq!(
        enclosing_class_type_param(db, jview, j_deep, "B", Nullability::Nullable),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: j_mid,
                index: 0,
            },
            Nullability::Nullable,
        ))
    );
    assert_eq!(
        enclosing_class_type_param(db, jview, j_deep, "X", Nullability::NotNull),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: j_mid,
                index: 1,
            },
            Nullability::NotNull,
        ))
    );
    // Java lexical lookup (`TypeParameterScope::All`) still finds outer A from static nested class.
    assert_eq!(
        enclosing_class_type_param(db, jview, j_static, "A", Nullability::NotNull),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: j_outer,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );
    assert_eq!(
        enclosing_class_type_param(db, jview, j_deep, "Missing", Nullability::NotNull),
        None
    );

    // Kotlin capture boundaries: `inner class` captures, plain `class` blocks outer type params.
    let kview = ClassViewKey::of_file(db, kotlin_file);
    let k_outer = resolve_type_id_in_view(db, kview, "k", "KOuter").unwrap();
    let k_mid = declared_nested_type_id_in(db, kview, k_outer, "KMid").unwrap();
    let k_deep = declared_nested_type_id_in(db, kview, k_mid, "KDeep").unwrap();
    let k_plain_in_mid = declared_nested_type_id_in(db, kview, k_mid, "KPlainInMid").unwrap();
    let k_nested = declared_nested_type_id_in(db, kview, k_outer, "KNested").unwrap();
    let k_inner_of_nested =
        declared_nested_type_id_in(db, kview, k_nested, "KInnerOfNested").unwrap();

    // KDeep (inner inside inner): sees both KMid.B and KOuter.A.
    assert_eq!(
        enclosing_class_type_param(db, kview, k_deep, "B", Nullability::NotNull),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: k_mid,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );
    assert_eq!(
        enclosing_class_type_param(db, kview, k_deep, "A", Nullability::NotNull),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: k_outer,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );

    // Plain nested class KPlainInMid does NOT capture KMid.B or KOuter.A.
    assert_eq!(
        enclosing_class_type_param(db, kview, k_plain_in_mid, "B", Nullability::NotNull),
        None
    );
    assert_eq!(
        enclosing_class_type_param(db, kview, k_plain_in_mid, "A", Nullability::NotNull),
        None
    );

    // Plain nested KNested does NOT capture KOuter.A.
    assert_eq!(
        enclosing_class_type_param(db, kview, k_nested, "A", Nullability::NotNull),
        None
    );

    // KInnerOfNested (inner inside plain nested KNested): sees KNested.C, does NOT see KOuter.A.
    assert_eq!(
        enclosing_class_type_param(db, kview, k_inner_of_nested, "C", Nullability::NotNull),
        Some(Type::new(
            db,
            TypeKind::TypeParam {
                owner: k_nested,
                index: 0,
            },
            Nullability::NotNull,
        ))
    );
    assert_eq!(
        enclosing_class_type_param(db, kview, k_inner_of_nested, "A", Nullability::NotNull),
        None
    );
}

#[test]
fn enclosing_class_type_param_blocks_kotlin_objects_and_companions() {
    let (mut db, sf) = TestDb::single_kotlin(
        "package k\n\
         class Outer<T> {\n\
             companion object {\n\
                 class InsideCompanion\n\
             }\n\
             object NamedObj\n\
         }\n",
    );
    db.seal_workspace();
    let db = db.db();
    let view = ClassViewKey::of_file(db, sf.file_id(db));
    let outer = resolve_type_id_in_view(db, view, "k", "Outer").unwrap();
    let companion = declared_nested_type_id_in(db, view, outer, "Companion").unwrap();
    let inside_comp = declared_nested_type_id_in(db, view, companion, "InsideCompanion").unwrap();
    let named_obj = declared_nested_type_id_in(db, view, outer, "NamedObj").unwrap();

    for tid in [companion, inside_comp, named_obj] {
        assert_eq!(
            enclosing_class_type_param(db, view, tid, "T", Nullability::NotNull),
            None,
            "Kotlin object/companion {tid:?} must not capture outer T"
        );
    }
}
