// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Real-archive (JAR) incremental nullability scope and canonical FQN tests
//! for public bytecode declarations.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_library_index::ClassLocation;
use vlie_salsa::{ClasspathInput, DeclOrigin, FqName, JarEntry};
use vlie_test_mocks::TestDb;

use vlie_item_tree::item_tree::{Name, Nullability, TypeRef};

use super::{MinimalClassSpec, build_minimal_class_bytes, write_test_jar};
use vlie_declaration_index::TypeDecl;
use vlie_declaration_types::SYNTHETIC_ENUM_ENTRIES_INDEX;

/// Real-archive incremental test for Salsa-tracked `jar_class_scope_defaults`:
/// updating `package-info.class` or enclosing `Outer.class` in the JAR updates
/// `Outer$Inner`'s resolved member nullability even when `Outer$Inner.class`
/// itself is byte-for-byte identical.
#[test]
fn jar_scope_defaults_update_incrementally_when_package_or_outer_changes() {
    let dir = tempfile::tempdir().unwrap();
    let inner_bytes = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer$Inner",
        super_internal: "java/lang/Object",
        access_flags: 0x0021,
        enclosing: Some(("p/Outer", "Inner", 0x0009)),
        annotation_desc: None,
        signature: None,
        methods: &[("get", "()Ljava/lang/String;", None)],
    });
    let plain_outer = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer",
        super_internal: "java/lang/Object",
        access_flags: 0x0021,
        enclosing: None,
        annotation_desc: None,
        signature: None,
        methods: &[],
    });
    let plain_pkg_info = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/package-info",
        super_internal: "java/lang/Object",
        access_flags: 0x1600,
        enclosing: None,
        annotation_desc: None,
        signature: None,
        methods: &[],
    });
    let null_marked_pkg_info = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/package-info",
        super_internal: "java/lang/Object",
        access_flags: 0x1600,
        enclosing: None,
        annotation_desc: Some("Lorg/jspecify/annotations/NullMarked;"),
        signature: None,
        methods: &[],
    });
    let null_unmarked_outer = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer",
        super_internal: "java/lang/Object",
        access_flags: 0x0021,
        enclosing: None,
        annotation_desc: Some("Lorg/jspecify/annotations/NullUnmarked;"),
        signature: None,
        methods: &[],
    });

    let mut fixture = TestDb::new();
    fixture.seal_workspace();

    let set_jar = |fixture: &mut TestDb, entry: JarEntry| {
        let cp = ClasspathInput::new(fixture.db(), Arc::from([entry]));
        fixture.db_mut().set_classpath(cp);
    };

    let read_inner_nullability = |db: &vlie_salsa::VlieDatabase| {
        let outer = vlie_declaration_index::classpath_type_id(db, "p", "Outer").expect("p.Outer");
        let inner = vlie_declaration_index::declared_nested_type_id_in(
            db,
            vlie_declaration_index::ClassViewKey::POOL,
            outer,
            "Inner",
        )
        .expect("p.Outer.Inner");
        let decl = vlie_declaration_index::type_decl(db, inner);
        let get_idx = decl
            .members_by_name(db, &Name::new("get"))
            .first()
            .expect("get method")
            .member_index;
        let ret_nullability = match decl.member_type_ref(db, get_idx).expect("return type") {
            TypeRef::Named { nullable, .. } => nullable,
            other => panic!("expected Named, got {other:?}"),
        };
        let info = decl
            .java_member_nullability_info(db, get_idx)
            .expect("nullability info");
        (ret_nullability, info.scopes.annotations)
    };

    // 1. Unmarked package + unmarked outer -> Unknown nullability.
    let jar1 = write_test_jar(
        dir.path(),
        "lib.jar",
        &[
            ("p/package-info.class", &plain_pkg_info),
            ("p/Outer.class", &plain_outer),
            ("p/Outer$Inner.class", &inner_bytes),
        ],
    );
    set_jar(&mut fixture, jar1);
    assert_eq!(
        read_inner_nullability(fixture.db()),
        (Nullability::Unknown, Vec::new())
    );

    // 2. Modify ONLY `package-info.class` to `@NullMarked`; `Outer$Inner.class` is unchanged.
    let jar2 = write_test_jar(
        dir.path(),
        "lib.jar",
        &[
            ("p/package-info.class", &null_marked_pkg_info),
            ("p/Outer.class", &plain_outer),
            ("p/Outer$Inner.class", &inner_bytes),
        ],
    );
    set_jar(&mut fixture, jar2);
    assert_eq!(
        read_inner_nullability(fixture.db()),
        (
            Nullability::NotNull,
            vec![vec![SmolStr::new_static(
                "org.jspecify.annotations.NullMarked"
            )]],
        )
    );

    // 3. Modify ONLY `Outer.class` to `@NullUnmarked`; `Outer$Inner.class` is still unchanged.
    let jar3 = write_test_jar(
        dir.path(),
        "lib.jar",
        &[
            ("p/package-info.class", &null_marked_pkg_info),
            ("p/Outer.class", &null_unmarked_outer),
            ("p/Outer$Inner.class", &inner_bytes),
        ],
    );
    set_jar(&mut fixture, jar3);
    assert_eq!(
        read_inner_nullability(fixture.db()),
        (
            Nullability::Unknown,
            vec![
                vec![SmolStr::new_static("org.jspecify.annotations.NullMarked")],
                vec![SmolStr::new_static("org.jspecify.annotations.NullUnmarked")],
            ],
        )
    );
}

/// Real-archive (JAR) tests for `BytecodeTypeDecl::canonical_fqn`:
/// (a) real nested `p.Outer$Inner` with `enclosing_class = Some("p.Outer")`,
/// (b) top-level literal `$` `p.Outer$Helper` and `p.Outer$Color` (`enclosing_class = None`)
///     alongside a real `p.Outer` in the JAR AND a shadowing workspace source class.
#[test]
fn real_archive_canonical_fqn_distinguishes_nested_and_literal_dollar_without_source_shadowing() {
    let dir = tempfile::tempdir().unwrap();
    let outer_bytes = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer",
        super_internal: "java/lang/Object",
        access_flags: 0x0021,
        enclosing: None,
        annotation_desc: None,
        signature: None,
        methods: &[],
    });
    let nested_inner_bytes = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer$Inner",
        super_internal: "java/lang/Object",
        access_flags: 0x0021,
        enclosing: Some(("p/Outer", "Inner", 0x0009)),
        annotation_desc: None,
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        methods: &[(
            "id",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            Some("<U:Ljava/lang/Object;>(TU;)TU;"),
        )],
    });
    let literal_helper_bytes = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer$Helper",
        super_internal: "java/lang/Object",
        access_flags: 0x0021,
        enclosing: None,
        annotation_desc: None,
        signature: Some("<T:Ljava/lang/Object;>Ljava/lang/Object;"),
        methods: &[(
            "id",
            "(Ljava/lang/Object;)Ljava/lang/Object;",
            Some("<U:Ljava/lang/Object;>(TU;)TU;"),
        )],
    });
    let literal_enum_bytes = build_minimal_class_bytes(&MinimalClassSpec {
        internal_name: "p/Outer$Color",
        super_internal: "java/lang/Enum",
        access_flags: 0x4031,
        enclosing: None,
        annotation_desc: None,
        signature: None,
        methods: &[],
    });

    let jar = write_test_jar(
        dir.path(),
        "dollar.jar",
        &[
            ("p/Outer.class", &outer_bytes),
            ("p/Outer$Inner.class", &nested_inner_bytes),
            ("p/Outer$Helper.class", &literal_helper_bytes),
            ("p/Outer$Color.class", &literal_enum_bytes),
        ],
    );

    let mut fixture = TestDb::new();
    // Add shadowing workspace source classes with the exact same names.
    fixture.add_java("package p;\npublic class Outer { public static class Inner<S> {} }\n");
    fixture.add_java("package p;\npublic class Outer$Helper<S> {}\n");
    let cp = ClasspathInput::new(fixture.db(), Arc::from([jar]));
    fixture.db_mut().set_classpath(cp);
    fixture.seal_workspace();
    let db = fixture.db();

    // (a) Real nested `p.Outer$Inner` from the JAR: `bytecode_method_class_type_params`
    // must keep `DeclOrigin::Bytecode` (never shadowed by workspace `Source`) and split to `["Outer", "Inner"]`.
    let inner_stub =
        Arc::new(vlie_class_file::parse_class_from_bytes(&nested_inner_bytes).unwrap());
    assert_eq!(inner_stub.enclosing_class.as_deref(), Some("p.Outer"));
    let inner_method = TypeDecl::bytecode_method_type_params(
        inner_stub,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Outer$Inner.class".into(),
        },
        0,
        DeclOrigin::BytecodeMethodTypeParams {
            jar_index: 0,
            class_path: "p/Outer$Inner.class".into(),
            member_index: 0,
        },
    );
    let (inner_tid, inner_tps) = inner_method
        .bytecode_method_class_type_params(db)
        .expect("nested method class params");
    assert_eq!(inner_tid.origin(db), DeclOrigin::Bytecode);
    assert_eq!(
        inner_tid.fqn(db),
        FqName::from_segments("p", &["Outer", "Inner"])
    );
    assert_eq!(inner_tps.len(), 1);
    assert_eq!(inner_tps[0].name.as_str(), "T");

    // (b) Top-level literal `$` `p.Outer$Helper` (`enclosing_class = None`) alongside real `p.Outer`:
    // must keep `DeclOrigin::Bytecode` and preserve `["Outer$Helper"]` without splitting `$`.
    let helper_stub =
        Arc::new(vlie_class_file::parse_class_from_bytes(&literal_helper_bytes).unwrap());
    assert_eq!(helper_stub.enclosing_class, None);
    let helper_method = TypeDecl::bytecode_method_type_params(
        helper_stub,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Outer$Helper.class".into(),
        },
        0,
        DeclOrigin::BytecodeMethodTypeParams {
            jar_index: 0,
            class_path: "p/Outer$Helper.class".into(),
            member_index: 0,
        },
    );
    let (helper_tid, helper_tps) = helper_method
        .bytecode_method_class_type_params(db)
        .expect("literal dollar method class params");
    assert_eq!(helper_tid.origin(db), DeclOrigin::Bytecode);
    assert_eq!(
        helper_tid.fqn(db),
        FqName::from_segments("p", &["Outer$Helper"])
    );
    assert_eq!(helper_tps.len(), 1);
    assert_eq!(helper_tps[0].name.as_str(), "T");

    // Top-level literal `$` enum `p.Outer$Color` (`enclosing_class = None`) preserves `Outer$Color`
    // in `kotlin.enums.EnumEntries<p.Outer$Color>`.
    let enum_stub = Arc::new(vlie_class_file::parse_class_from_bytes(&literal_enum_bytes).unwrap());
    assert_eq!(enum_stub.enclosing_class, None);
    let enum_decl = TypeDecl::bytecode(
        enum_stub,
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Outer$Color.class".into(),
        },
    );
    let TypeRef::Named { type_args, .. } = enum_decl
        .member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX)
        .expect("top-level Java enum exposes EnumEntries")
    else {
        panic!("expected EnumEntries TypeRef::Named");
    };
    match &type_args[0] {
        TypeRef::Named {
            qualifier, name, ..
        } => {
            assert_eq!(
                qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
                ["p"]
            );
            assert_eq!(name.as_str(), "Outer$Color");
        }
        other => panic!("expected literal `$` owner TypeRef::Named, got {other:?}"),
    }
}
