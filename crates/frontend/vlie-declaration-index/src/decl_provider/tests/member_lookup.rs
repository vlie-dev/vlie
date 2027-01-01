// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member lookup, `MemberIndex`, and language-view tests for [`super::super::TypeDecl`].

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_salsa::{DeclOrigin, TestDb};
use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinFunction, KotlinMemberInfo, KotlinMemberKind, KotlinModality,
    KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType, KotlinVisibility,
};
use vlie_binary_declarations::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};

use crate::decl_queries::type_decl;
use vlie_item_tree::item_tree::Name;

use super::super::{MemberDeclKind, SYNTHETIC_ENUM_ENTRIES_INDEX, TypeDecl};
use super::decl_for;

#[test]
fn java_enum_entries_is_kotlin_only_and_read_only() {
    let mut db = TestDb::new();
    let (file, _) = db.add_java("package p;\npublic enum Color { RED, BLUE; }\n");
    db.seal_workspace();
    let db = db.db();
    let tid = crate::resolve_type_id(db, "p", "Color").expect("Color enum");
    let decl = type_decl(db, tid);
    let entries_name = Name::new("entries");
    // Java callers must not see Kotlin's synthetic `entries` property.
    assert_eq!(
        decl.members_named_in(db, Language::Java, &entries_name)
            .iter()
            .count(),
        0
    );
    // Kotlin callers see one immutable synthetic static property with real identity.
    let kt_members: Vec<_> = decl
        .members_named_in(db, Language::Kotlin, &entries_name)
        .iter()
        .cloned()
        .collect();
    assert_eq!(kt_members.len(), 1);
    assert_eq!(kt_members[0].member_index, SYNTHETIC_ENUM_ENTRIES_INDEX);
    assert!(matches!(
        kt_members[0].kind,
        MemberDeclKind::Property { is_var: false, .. }
    ));
    assert!(decl.member(db, SYNTHETIC_ENUM_ENTRIES_INDEX).is_some());
    assert!(
        decl.member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX)
            .is_some()
    );
    let _ = file;
}

#[test]
fn bytecode_jvm_view_excludes_kotlin_only_members() {
    let db = TestDb::new();
    let mut stub = ClassStub::new("pkg.C".into());
    stub.kotlin_info = Some(KotlinClassInfo::default());
    stub.members.push(MemberStub {
        name: "old".into(),
        kotlin_only: true,
        ..Default::default()
    });
    stub.members.push(MemberStub {
        name: "current".into(),
        ..Default::default()
    });
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_library_index::ClassLocation {
            jar_index: 0,
            class_path: "pkg/C.class".into(),
        },
    ));
    assert_eq!(decl.members(db.db()).len(), 2);
    assert!(
        decl.members_named_in(db.db(), Language::Java, &Name::new("old"))
            .is_empty()
    );
    assert_eq!(
        decl.members_named_in(db.db(), Language::Kotlin, &Name::new("old"))
            .len(),
        1
    );
    assert_eq!(
        decl.members_named_in(db.db(), Language::Java, &Name::new("current"))
            .len(),
        1
    );
    assert!(
        decl.members_named_in(db.db(), Language::Kotlin, &Name::new("current"))
            .is_empty()
    );
    let java = decl.with_jvm_view();
    assert_eq!(java.members(db.db()).len(), 1);
    assert_eq!(java.members(db.db())[0].member_index, 1);
    assert!(java.member(db.db(), 0).is_none());
    assert_eq!(java.member(db.db(), 1).unwrap().name, Name::new("current"));
    assert!(Arc::ptr_eq(&java, &decl.with_jvm_view()));
}

#[test]
fn member_index_accounts_for_a_preceding_nested_type() {
    let mut db = TestDb::new();
    db.add_java(
        r#"class C {
            class Nested {}
            void m() {}
        }"#,
    );
    db.seal_workspace();

    let c = decl_for(db.db(), "C");
    assert_eq!(&*c.nested_types(db.db()), &[0]);
    let m = c
        .members_by_name(db.db(), &Name::new("m"))
        .first()
        .cloned()
        .expect("m must be found");
    assert_eq!(
        m.member_index, 1,
        "m's member_index must be its raw position (1), not a nested-type-skipping rank (0)"
    );
}

/// Kotlin member lookup on a compiled Kotlin class resolves metadata
/// names and excludes JVM-only property accessors/backing fields
/// (`PropertyPart`), `$default` bridges (`DefaultBridge`), and JVM-only
/// names of renamed functions (`@JvmName`, value-class mangling), while
/// Java lookup still sees the class file's JVM members.
#[test]
fn kotlin_member_lookup_hides_jvm_property_parts_bridges_and_renamed_names() {
    let make_fn = |name: &str| KotlinFunction {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Unit"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let make_prop = |name: &str, is_var: bool| KotlinProperty {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0).with(KotlinModifiers::VAR, is_var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.String"),
        getter: None,
        setter: None,
        setter_parameter: None,
        getter_contract: None,
        jvm: JvmPropertySignature::default(),
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let method_kind = MemberKind::Method {
        is_static: false,
        is_default: false,
        is_vararg: false,
    };

    let mut stub = ClassStub::new("pkg.Sample".into());
    stub.members = vec![
        // 0: getter of `val simpleName`
        MemberStub {
            name: "getSimpleName".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "simpleName".into(),
                role: KotlinPropertyRole::Getter,
            }),
            ..MemberStub::default()
        },
        // 1: backing field of `val simpleName`
        MemberStub {
            name: "simpleName".into(),
            kind: MemberKind::Field {
                is_static: false,
                is_volatile: false,
            },
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "simpleName".into(),
                role: KotlinPropertyRole::BackingField,
            }),
            ..MemberStub::default()
        },
        // 2: `val simpleName` property
        MemberStub {
            name: "simpleName".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: Some("getSimpleName".into()),
                setter: None,
                backing_field: Some("simpleName".into()),
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                "simpleName",
                false,
            )))),
            ..MemberStub::default()
        },
        // 3: getter of `var isOpen` (same JVM name as property)
        MemberStub {
            name: "isOpen".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "isOpen".into(),
                role: KotlinPropertyRole::Getter,
            }),
            ..MemberStub::default()
        },
        // 4: setter of `var isOpen`
        MemberStub {
            name: "setOpen".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "isOpen".into(),
                role: KotlinPropertyRole::Setter,
            }),
            ..MemberStub::default()
        },
        // 5: `var isOpen` property
        MemberStub {
            name: "isOpen".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: true,
                is_const: false,
                is_lateinit: false,
                getter: Some("isOpen".into()),
                setter: Some("setOpen".into()),
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                "isOpen", true,
            )))),
            ..MemberStub::default()
        },
        // 6: getter of `val first`
        MemberStub {
            name: "getFirst".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::PropertyPart {
                property: "first".into(),
                role: KotlinPropertyRole::Getter,
            }),
            ..MemberStub::default()
        },
        // 7: explicit Kotlin method also named `getFirst`
        MemberStub {
            name: "getFirst".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("getFirst")))),
            ..MemberStub::default()
        },
        // 8: `$default` bridge
        MemberStub {
            name: "greet$default".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::DefaultBridge { of: "greet".into() }),
            ..MemberStub::default()
        },
        // 9: `@JvmName("jvmOnly") fun ktOnly()`
        MemberStub {
            name: "jvmOnly".into(),
            kind: method_kind.clone(),
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("ktOnly")))),
            ..MemberStub::default()
        },
        // 10: value-class mangled `fun plus()`
        MemberStub {
            name: "plus-LRDsOJo".into(),
            kind: method_kind,
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn("plus")))),
            ..MemberStub::default()
        },
    ];

    let decl = TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_library_index::ClassLocation {
            jar_index: 0,
            class_path: "pkg/Sample.class".into(),
        },
    );
    let db = TestDb::new();
    let indices = |lang: Language, name: &str| -> Vec<u32> {
        decl.members_named_in(db.db(), lang, &Name::new(name))
            .iter()
            .map(|m| m.member_index)
            .collect()
    };

    // Kotlin hides property getters, setters, backing fields, `$default`
    // bridges, and JVM-only names of renamed functions.
    assert_eq!(
        indices(Language::Kotlin, "getSimpleName"),
        Vec::<u32>::new()
    );
    assert_eq!(indices(Language::Kotlin, "simpleName"), vec![2]);
    assert_eq!(indices(Language::Kotlin, "isOpen"), vec![5]);
    assert_eq!(indices(Language::Kotlin, "setOpen"), Vec::<u32>::new());
    assert_eq!(indices(Language::Kotlin, "getFirst"), vec![7]);
    assert_eq!(
        indices(Language::Kotlin, "greet$default"),
        Vec::<u32>::new()
    );
    assert_eq!(indices(Language::Kotlin, "jvmOnly"), Vec::<u32>::new());
    assert_eq!(indices(Language::Kotlin, "ktOnly"), vec![9]);
    assert_eq!(indices(Language::Kotlin, "plus-LRDsOJo"), Vec::<u32>::new());
    assert_eq!(indices(Language::Kotlin, "plus"), vec![10]);

    // Java still sees the class file's JVM members.
    assert_eq!(indices(Language::Java, "getSimpleName"), vec![0]);
    assert_eq!(indices(Language::Java, "simpleName"), vec![1, 2]);
    assert_eq!(indices(Language::Java, "isOpen"), vec![3, 5]);
    assert_eq!(indices(Language::Java, "setOpen"), vec![4]);
    assert_eq!(indices(Language::Java, "getFirst"), vec![6, 7]);
    assert_eq!(indices(Language::Java, "greet$default"), vec![8]);
    assert_eq!(indices(Language::Java, "jvmOnly"), vec![9]);
    assert_eq!(indices(Language::Java, "ktOnly"), Vec::<u32>::new());
    assert_eq!(indices(Language::Java, "plus-LRDsOJo"), vec![10]);
    assert_eq!(indices(Language::Java, "plus"), Vec::<u32>::new());
}

/// Legacy interface defaults produce a JVM instance method in each implementing
/// Kotlin class, but only the interface declares that method in Kotlin metadata.
#[test]
fn kotlin_member_lookup_hides_legacy_interface_forwarders() {
    let db = TestDb::new();
    for (info, hides_forwarder) in [
        (Some(KotlinClassInfo::default()), true),
        (
            Some(KotlinClassInfo {
                metadata_undecoded: true,
                ..KotlinClassInfo::default()
            }),
            false,
        ),
        (None, false),
    ] {
        let mut stub = ClassStub::new("pkg.Build".into());
        stub.kotlin_info = info;
        stub.ambiguous_kotlin_function_members = vec![2, 3];
        stub.members = vec![
            MemberStub {
                name: "plugins".into(),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: "values".into(),
                kind: MemberKind::Method {
                    is_static: true,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: "ambiguous".into(),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: "ambiguous".into(),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: false,
                    is_vararg: false,
                },
                ..MemberStub::default()
            },
        ];
        let decl = TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            vlie_library_index::ClassLocation {
                jar_index: 0,
                class_path: "pkg/Build.class".into(),
            },
        );
        assert_eq!(
            decl.members_named_in(db.db(), Language::Kotlin, &Name::new("plugins"))
                .is_empty(),
            hides_forwarder,
        );
        assert!(
            !decl
                .members_named_in(db.db(), Language::Java, &Name::new("plugins"))
                .is_empty()
        );
        assert!(
            !decl
                .members_named_in(db.db(), Language::Kotlin, &Name::new("values"))
                .is_empty()
        );
        assert_eq!(
            decl.members_named_in(db.db(), Language::Kotlin, &Name::new("ambiguous"))
                .iter()
                .count(),
            2
        );
        assert_eq!(
            decl.members_named_in(db.db(), Language::Java, &Name::new("ambiguous"))
                .iter()
                .count(),
            2
        );
    }
}

/// The facade package member query retains structural methods that an
/// ambiguous metadata reconciliation left unmatched, but no forwarder.
#[test]
fn ambiguous_kotlin_facade_package_names_keep_recovery_candidates() {
    let mut stub = ClassStub::new("p.FKt".into());
    stub.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        ..KotlinClassInfo::default()
    });
    stub.members = ["call", "call", "forwarder"]
        .into_iter()
        .map(|name| MemberStub {
            name: name.into(),
            kind: MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            ..MemberStub::default()
        })
        .collect();
    stub.ambiguous_kotlin_function_members = vec![0, 1];
    let decl = TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_library_index::ClassLocation {
            jar_index: 0,
            class_path: "p/FKt.class".into(),
        },
    );
    let db = TestDb::new();
    let members = decl.members(db.db());
    assert_eq!(decl.kotlin_package_member_name(&members[0]), Some("call"));
    assert_eq!(decl.kotlin_package_member_name(&members[1]), Some("call"));
    assert_eq!(decl.kotlin_package_member_name(&members[2]), None);
}

/// Real compiled JARs (`kotlin-fixtures.jar` and `java-fixtures.jar`) go
/// through full `@kotlin.Metadata` reconciliation: Kotlin lookup hides
/// `PropertyPart` getters (`DataPoint.getX`, `KotlinAnimal.getName`) and
/// `DefaultBridge` (`DataPoint.copy$default`) while exposing properties
/// (`x`, `name`) and Java binary getters (`Animal.getName`); Java lookup
/// continues to see the JVM members.
#[test]
fn binary_jar_kotlin_vs_java_member_lookup() {
    let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
    let load = |jar_name: &str, class_path: &str| {
        let bytes = vlie_binary_archives::JarReader::from_path(&fixtures.join(jar_name))
            .unwrap()
            .read_class_bytes(class_path)
            .unwrap();
        let stub = Arc::new(vlie_class_file::parse_class_from_bytes(&bytes).unwrap());
        TypeDecl::bytecode(
            stub,
            DeclOrigin::Bytecode,
            vlie_library_index::ClassLocation {
                jar_index: 0,
                class_path: class_path.into(),
            },
        )
    };

    let db = TestDb::new();
    let data_point = load("kotlin-fixtures.jar", "com/example/DataPoint.class");
    let kt_animal = load("kotlin-fixtures.jar", "com/example/KotlinAnimal.class");
    let java_animal = load("java-fixtures.jar", "com/example/Animal.class");

    // Kotlin hides property getters and `$default` bridges on DataPoint.
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getX"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getLabel"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("copy$default"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("x"))
            .iter()
            .all(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
    );
    assert!(
        !data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("x"))
            .is_empty()
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Kotlin, &Name::new("copy"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );

    // Java still sees the JVM getters on DataPoint.
    assert!(
        data_point
            .members_named_in(db.db(), Language::Java, &Name::new("getX"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
    assert!(
        data_point
            .members_named_in(db.db(), Language::Java, &Name::new("getLabel"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );

    // Kotlin hides `KotlinAnimal.getName`, but keeps Java `Animal.getName`.
    assert!(
        kt_animal
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getName"))
            .is_empty()
    );
    assert!(
        kt_animal
            .members_named_in(db.db(), Language::Kotlin, &Name::new("name"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Property { .. }))
    );
    assert!(
        kt_animal
            .members_named_in(db.db(), Language::Java, &Name::new("getName"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
    assert!(
        java_animal
            .members_named_in(db.db(), Language::Kotlin, &Name::new("getName"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
    assert!(
        java_animal
            .members_named_in(db.db(), Language::Java, &Name::new("getName"))
            .iter()
            .any(|m| matches!(m.kind, MemberDeclKind::Method { .. }))
    );
}
