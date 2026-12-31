// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit and regression tests for [`super::TypeDecl`] and [`super::DeclProvider`].

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use smol_str::SmolStr;
use vlie_salsa::{
    Compilation, CompilationId, Db, DeclOrigin, FileCompilations, FqName, TestDb, TypeId,
};

use crate::decl_queries::{ClassViewKey, type_decl, type_decl_in, workspace_type_index};
use crate::item_tree::{Item, Name, Nullability, TypeRef, Visibility};
use crate::queries::item_tree;

use super::bytecode::BytecodeTypeDecl;
use super::bytecode_mapping::named_type_ref;
use super::kotlin_types;
use super::{
    CompanionFact, DeclKind, DeclProvider, MemberDeclKind, SYNTHETIC_ENUM_ENTRIES_INDEX,
    SinceKotlinVersion, SupertypeTypeArg, TypeDecl, kotlin_builtin_type_id,
    kotlin_metadata_type_ref, source_property_api_availability, stub_type_ref_to_def_type_ref,
};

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
        decl.members_named_in(db, vlie_common::Language::Java, &entries_name)
            .iter()
            .count(),
        0
    );
    // Kotlin callers see one immutable synthetic static property with real identity.
    let kt_members: Vec<_> = decl
        .members_named_in(db, vlie_common::Language::Kotlin, &entries_name)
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

/// A classpath field's constant comes from its `ConstantValue`, typed as
/// the field is, and a field that isn't a constant variable has none
/// (JLS 4.12.4, REQ-9772).
#[test]
fn classpath_field_constant_comes_from_constant_value() {
    use vlie_types::constant::Constant as C;
    let jar = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-stubs/tests/fixtures/java-fixtures.jar");
    let bytes = vlie_stubs::JarReader::from_path(&jar)
        .unwrap()
        .read_class_bytes("com/example/Consts.class")
        .unwrap();
    let stub = Arc::new(vlie_stubs::parse_class_from_bytes(&bytes).unwrap());
    let decl = BytecodeTypeDecl::new(
        stub.clone(),
        DeclOrigin::Error,
        vlie_stubs::ClassLocation {
            jar_index: 0,
            class_path: "com/example/Consts.class".into(),
        },
    );
    let db = TestDb::new();
    let constant = |name: &str| {
        let index = stub.members.iter().position(|m| m.name == name).unwrap();
        decl.member_constant(db.db(), index as u32)
    };
    assert_eq!(constant("I"), Some(C::Int(7)));
    assert_eq!(constant("B"), Some(C::Byte(-3)));
    assert_eq!(constant("C"), Some(C::Char(u16::from(b'x'))));
    assert_eq!(constant("Z"), Some(C::Boolean(true)));
    assert_eq!(constant("L"), Some(C::Long(1 << 40)));
    assert_eq!(constant("F"), Some(C::Float(0.1)));
    assert_eq!(constant("D"), Some(C::Double(1e7)));
    assert_eq!(constant("S"), Some(C::String("a1".into())));
    assert_eq!(constant("instance"), Some(C::Int(5)));
    assert_eq!(constant("NOT_CONSTANT"), None);
    assert_eq!(constant("notFinal"), None);
}

#[test]
fn bytecode_jvm_view_excludes_kotlin_only_members() {
    let db = TestDb::new();
    let mut stub = vlie_stubs::ClassStub::new("pkg.C".into());
    stub.kotlin_info = Some(vlie_stubs::KotlinClassInfo::default());
    stub.members.push(vlie_stubs::MemberStub {
        name: "old".into(),
        kotlin_only: true,
        ..Default::default()
    });
    stub.members.push(vlie_stubs::MemberStub {
        name: "current".into(),
        ..Default::default()
    });
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        vlie_stubs::ClassLocation {
            jar_index: 0,
            class_path: "pkg/C.class".into(),
        },
    ));
    assert_eq!(decl.members(db.db()).len(), 2);
    assert!(
        decl.members_named_in(db.db(), vlie_common::Language::Java, &Name::new("old"))
            .is_empty()
    );
    assert_eq!(
        decl.members_named_in(db.db(), vlie_common::Language::Kotlin, &Name::new("old"))
            .len(),
        1
    );
    assert_eq!(
        decl.members_named_in(db.db(), vlie_common::Language::Java, &Name::new("current"))
            .len(),
        1
    );
    assert!(
        decl.members_named_in(
            db.db(),
            vlie_common::Language::Kotlin,
            &Name::new("current")
        )
        .is_empty()
    );
    let java = decl.with_jvm_view();
    assert_eq!(java.members(db.db()).len(), 1);
    assert_eq!(java.members(db.db())[0].member_index, 1);
    assert!(java.member(db.db(), 0).is_none());
    assert_eq!(java.member(db.db(), 1).unwrap().name, Name::new("current"));
    assert!(Arc::ptr_eq(&java, &decl.with_jvm_view()));
}

/// A readable class file with no `@Metadata` is a Java class and proves
/// it has no companion; Kotlin metadata that is missing from a class, did
/// not decode, or sits in an unreadable class file proves nothing.
#[test]
fn bytecode_companion_fact_separates_absence_from_missing_metadata() {
    use vlie_stubs::KotlinClassInfo;
    let fact = |mutate: &dyn Fn(&mut vlie_stubs::ClassStub)| {
        let mut stub = vlie_stubs::ClassStub::new("pkg.C".into());
        mutate(&mut stub);
        let decl = BytecodeTypeDecl::new(
            Arc::new(stub),
            DeclOrigin::Error,
            vlie_stubs::ClassLocation {
                jar_index: 0,
                class_path: "pkg/C.class".into(),
            },
        );
        decl.companion_fact(TestDb::new().db())
    };
    let kotlin = |info: KotlinClassInfo| {
        move |stub: &mut vlie_stubs::ClassStub| {
            stub.kotlin_info = Some(info.clone());
        }
    };
    assert_eq!(fact(&|_| {}), CompanionFact::Absent, "Java class file");
    assert_eq!(
        fact(&kotlin(KotlinClassInfo::default())),
        CompanionFact::Absent,
        "Kotlin class without a companion"
    );
    assert_eq!(
        fact(&kotlin(KotlinClassInfo {
            companion_object_name: Some("Named".into()),
            ..KotlinClassInfo::default()
        })),
        CompanionFact::Declared(Name::new("Named")),
    );
    assert_eq!(
        fact(&kotlin(KotlinClassInfo {
            metadata_undecoded: true,
            ..KotlinClassInfo::default()
        })),
        CompanionFact::Unknown,
        "undecodable metadata"
    );
    assert_eq!(
        fact(&|stub| {
            stub.unreadable = Some(vlie_stubs::UnreadableClass::Rejected(
                "class file version".into(),
            ));
        }),
        CompanionFact::Unknown,
        "unreadable class file"
    );
}

#[test]
fn named_type_ref_splits_nested_binary_name_into_qualifier_segments() {
    let type_ref = named_type_ref(
        "io.prometheus.client.Collector$MetricFamilySamples",
        Box::new([]),
        Nullability::Unknown,
    );
    match type_ref {
        TypeRef::Named {
            qualifier, name, ..
        } => {
            assert_eq!(
                qualifier.iter().map(|n| n.as_str()).collect::<Vec<_>>(),
                ["io", "prometheus", "client", "Collector"]
            );
            assert_eq!(name.as_str(), "MetricFamilySamples");
        }
        other => panic!("expected TypeRef::Named, got {other:?}"),
    }
}

#[test]
fn stub_array_type_ref_preserves_all_dimensions() {
    let two_d_int_array = vlie_stubs::TypeRef::Array {
        inner: Box::new(vlie_stubs::TypeRef::Single("int".into())),
        dims: 2,
    };
    let converted = stub_type_ref_to_def_type_ref(&two_d_int_array);
    match converted {
        TypeRef::Array { element, .. } => match *element {
            TypeRef::Array { element: inner, .. } => match *inner {
                TypeRef::Primitive(_) => {}
                other => panic!("expected the innermost element to be `int`, got {other:?}"),
            },
            other => panic!("expected a second `TypeRef::Array` layer, got {other:?}"),
        },
        other => panic!("expected `TypeRef::Array`, got {other:?}"),
    }
}

/// Looks up the `TypeDecl` for the top-level class named `name`
/// via the workspace type index.
fn decl_for(db: &dyn Db, name: &str) -> Arc<TypeDecl> {
    decl_for_in(db, "", name)
}

/// Looks up the `TypeDecl` for the top-level class named `name` in
/// `package` via the workspace type index.
fn decl_for_in(db: &dyn Db, package: &str, name: &str) -> Arc<TypeDecl> {
    let index = workspace_type_index(db);
    let hits = index.types_in_package(package);
    let (_, type_id) = hits
        .iter()
        .find(|(n, _)| n.as_str() == name)
        .unwrap_or_else(|| panic!("type '{name}' not found in package '{package}'"));
    type_decl(db, *type_id)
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

#[test]
fn supertypes_are_the_references_a_declaration_writes() {
    // Neither an import nor an implicit root takes part, and the first
    // supertype of a Kotlin class stands in the superclass's place.
    let mut db = TestDb::new();
    db.add_java("import p.Base; class J extends Base<String> implements q.I, Missing {}");
    db.add_java("class Bare {}");
    db.add_kotlin("class K : I, Base<String>()");
    db.seal_workspace();
    let db = db.db();
    let name = |ty: &TypeRef| match ty {
        TypeRef::Named {
            qualifier, name, ..
        } => qualifier
            .iter()
            .chain([name])
            .map(Name::as_str)
            .collect::<Vec<_>>()
            .join("."),
        other => panic!("{other:?}"),
    };
    let written = |class: &str| {
        let decl = decl_for(db, class);
        assert!(decl.binary_supertypes(db).is_none(), "{class}");
        (
            decl.superclass().as_ref().map(name),
            decl.interfaces().iter().map(name).collect::<Vec<_>>(),
        )
    };
    let some = |name: &str| Some(name.to_owned());
    assert_eq!(
        written("J"),
        (some("Base"), vec!["q.I".to_owned(), "Missing".to_owned()])
    );
    assert_eq!(written("Bare"), (None, vec![]));
    assert_eq!(written("K"), (some("I"), vec!["Base".to_owned()]));
}

// ── BytecodeTypeDecl — fixture JAR tests (#278) ───────────────────────────

fn fixture_jar_path(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-stubs/tests/fixtures")
        .join(name)
}

fn setup_fixture_jar(jar_name: &str) -> vlie_salsa::VlieDatabase {
    use vlie_salsa::{ClasspathInput, FileId, JarEntry, VlieDatabase, Workspace};

    let jar = fixture_jar_path(jar_name);
    let entry = JarEntry::new(jar, [0u8; 16]);
    let jars: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
    let mut db = VlieDatabase::new();
    let cp = ClasspathInput::new(&db, jars);
    db.set_classpath(cp);
    let empty_files: Arc<[FileId]> = Arc::from([]);
    let w = Workspace::new(&db, empty_files);
    db.set_workspace_handle(w);
    db
}

fn bytecode_decl_for(db: &vlie_salsa::VlieDatabase, class_fqn: &str) -> Arc<TypeDecl> {
    let pkg = class_fqn.rsplit_once('.').map(|(p, _)| p).unwrap_or("");
    let simple = class_fqn
        .rsplit_once('.')
        .map(|(_, n)| n)
        .unwrap_or(class_fqn);
    let type_id = crate::classpath_type_id(db, pkg, simple)
        .unwrap_or_else(|| panic!("{class_fqn} not on classpath"));
    type_decl(db, type_id)
}

#[test]
fn bytecode_type_decl_java_interface_kind() {
    let db = setup_fixture_jar("java-fixtures.jar");
    let decl = bytecode_decl_for(&db, "com.example.Swimmer");
    assert_eq!(decl.kind(&db), DeclKind::Interface);
}

#[test]
fn bytecode_type_decl_java_class_has_members() {
    let db = setup_fixture_jar("java-fixtures.jar");
    let decl = bytecode_decl_for(&db, "com.example.Animal");
    let members = decl.members(&db);
    assert!(
        !members.is_empty(),
        "Animal must expose members via BytecodeTypeDecl"
    );
    let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
    assert!(
        names.contains(&"getName"),
        "Animal must expose getName() member"
    );
}

#[test]
fn bytecode_type_decl_java_class_interfaces_resolve() {
    let db = setup_fixture_jar("java-fixtures.jar");
    let decl = bytecode_decl_for(&db, "com.example.Dog");
    let ifaces = decl.binary_supertypes(&db).unwrap().interfaces;
    assert_eq!(
        ifaces.len(),
        1,
        "Dog implements exactly one interface (Swimmer)"
    );
}

#[test]
fn bytecode_type_decl_java_class_superclass_resolves() {
    let db = setup_fixture_jar("java-fixtures.jar");
    let decl = bytecode_decl_for(&db, "com.example.Dog");
    let sc = decl.binary_supertypes(&db).unwrap().superclass;
    assert!(
        sc.is_some(),
        "Dog extends Animal; superclass must resolve to Some(ordinal)"
    );
}

#[test]
fn bytecode_type_decl_visibility_reflects_access_flags() {
    let db = setup_fixture_jar("java-fixtures.jar");
    let decl = bytecode_decl_for(&db, "com.example.Swimmer");
    assert_eq!(decl.visibility(&db), Visibility::Public);
}

// ── Regression tests (#2660) ──────────────────────────────────────────────

#[test]
fn bytecode_type_param_bound_vars_reports_sibling_bounds() {
    use vlie_stubs::{ClassStub, MemberSignature, MemberStub, TypeParam, TypeRef as StubTypeRef};

    let db = TestDb::new();
    let mut stub = ClassStub::new("p.Box".into());
    stub.type_params = vec![
        TypeParam {
            name: "T".into(),
            bounds: vec![StubTypeRef::Single("java.lang.Object".into())],
        },
        TypeParam {
            name: "U".into(),
            bounds: vec![
                StubTypeRef::TypeVariable("T".into()),
                StubTypeRef::Single("java.lang.Comparable".into()),
            ],
        },
    ];
    stub.members.push(MemberStub {
        name: "copy".into(),
        signature: MemberSignature {
            type_params: vec![
                TypeParam {
                    name: "A".into(),
                    bounds: vec![StubTypeRef::Single("java.lang.Object".into())],
                },
                TypeParam {
                    name: "B".into(),
                    bounds: vec![
                        StubTypeRef::TypeVariable("A".into()),
                        // Enclosing class type variable is not a sibling of the method.
                        StubTypeRef::TypeVariable("T".into()),
                    ],
                },
            ],
            ..Default::default()
        },
        ..Default::default()
    });
    let stub = Arc::new(stub);
    let copy = vlie_stubs::ClassLocation {
        jar_index: 0,
        class_path: "p/Box.class".into(),
    };

    let class_decl = TypeDecl::bytecode(Arc::clone(&stub), DeclOrigin::Bytecode, copy.clone());
    assert!(class_decl.type_param_bound_vars(db.db(), 0).is_empty());
    assert_eq!(&*class_decl.type_param_bound_vars(db.db(), 1), &[0]);
    assert!(class_decl.type_param_bound_vars(db.db(), 2).is_empty());

    let method_origin = DeclOrigin::BytecodeMethodTypeParams {
        jar_index: 0,
        class_path: "p/Box.class".into(),
        member_index: 0,
    };
    let method_decl = TypeDecl::bytecode_method_type_params(stub, copy, 0, method_origin);
    assert!(method_decl.type_param_bound_vars(db.db(), 0).is_empty());
    assert_eq!(&*method_decl.type_param_bound_vars(db.db(), 1), &[0]);
    assert!(method_decl.type_param_bound_vars(db.db(), 2).is_empty());
}

#[test]
fn bytecode_method_class_type_params_splits_nested_class_fqn() {
    use vlie_stubs::{ClassStub, MemberStub, TypeParam};

    let mut fixture = TestDb::new();
    fixture.add_java("package p;\npublic class Outer { public static class Inner<T> {} }\n");
    fixture.seal_workspace();
    let db = fixture.db();

    let mut stub = ClassStub::new("p.Outer$Inner".into());
    stub.type_params = vec![TypeParam {
        name: "T".into(),
        bounds: Vec::new(),
    }];
    stub.members.push(MemberStub {
        name: "id".into(),
        ..Default::default()
    });
    let copy = vlie_stubs::ClassLocation {
        jar_index: 0,
        class_path: "p/Outer$Inner.class".into(),
    };
    let origin = DeclOrigin::BytecodeMethodTypeParams {
        jar_index: 0,
        class_path: "p/Outer$Inner.class".into(),
        member_index: 0,
    };
    let decl = TypeDecl::bytecode_method_type_params(Arc::new(stub), copy, 0, origin);
    let (class, tps) = decl
        .bytecode_method_class_type_params(db)
        .expect("method owner has class type params");
    assert_eq!(class.fqn(db), FqName::from_segments("p", &["Outer", "Inner"]));
    assert_eq!(tps.len(), 1);
    assert_eq!(tps[0].name.as_str(), "T");
}

#[test]
fn kotlin_metadata_type_ref_preserves_dollar_identifiers_and_type_params() {
    use vlie_stubs::kotlin_model::{KotlinClassifier, KotlinType};

    let named_parts = |ty: TypeRef| match ty {
        TypeRef::Named {
            qualifier, name, ..
        } => (
            qualifier
                .iter()
                .map(|n| n.as_str().to_owned())
                .collect::<Vec<_>>(),
            name.as_str().to_owned(),
        ),
        other => panic!("expected TypeRef::Named, got {other:?}"),
    };

    let tp = KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id: 0,
            name: "T$0".into(),
        },
        ..KotlinType::class("kotlin.Any")
    };
    assert_eq!(
        named_parts(kotlin_metadata_type_ref(&tp)),
        (Vec::new(), "T$0".to_owned())
    );
    assert_eq!(
        named_parts(kotlin_metadata_type_ref(&KotlinType::class("pkg.Factory$"))),
        (vec!["pkg".to_owned()], "Factory$".to_owned())
    );
    assert_eq!(
        named_parts(kotlin_metadata_type_ref(&KotlinType::class("pkg.$Foo"))),
        (vec!["pkg".to_owned()], "$Foo".to_owned())
    );
    assert_eq!(
        named_parts(kotlin_metadata_type_ref(&KotlinType::class("pkg.A$$B"))),
        (vec!["pkg".to_owned()], "A$$B".to_owned())
    );
    assert_eq!(
        named_parts(kotlin_metadata_type_ref(&KotlinType::class(
            "pkg.Outer$Inner"
        ))),
        (
            vec!["pkg".to_owned(), "Outer".to_owned()],
            "Inner".to_owned()
        )
    );
    let alias = KotlinType {
        classifier: KotlinClassifier::TypeAlias("pkg.Alias$".into()),
        ..KotlinType::class("kotlin.Any")
    };
    assert_eq!(
        named_parts(kotlin_metadata_type_ref(&alias)),
        (vec!["pkg".to_owned()], "Alias$".to_owned())
    );
}

#[test]
fn kotlin_metadata_type_ref_decodes_context_function_type_params() {
    use vlie_stubs::kotlin_model::{
        KotlinAnnotation, KotlinAnnotationValue, KotlinType, KotlinTypeProjection, KotlinVariance,
    };

    let invariant = |ty| KotlinTypeProjection::Type {
        variance: KotlinVariance::Invariant,
        ty,
    };
    let mut fn_ty = KotlinType::class("kotlin.Function3");
    fn_ty.annotations.push(KotlinAnnotation {
        class: "kotlin.ContextFunctionTypeParams".into(),
        arguments: vec![("count".into(), KotlinAnnotationValue::Int(1))],
    });
    fn_ty.annotations.push(KotlinAnnotation {
        class: "kotlin.ExtensionFunctionType".into(),
        arguments: Vec::new(),
    });
    fn_ty.arguments = vec![
        invariant(KotlinType::class("p.Ctx")),
        invariant(KotlinType::class("p.Recv")),
        invariant(KotlinType::class("kotlin.Int")),
        invariant(KotlinType::class("kotlin.String")),
    ];

    let TypeRef::Function {
        context,
        receiver,
        params,
        ret,
        suspend,
        nullable,
    } = kotlin_metadata_type_ref(&fn_ty)
    else {
        panic!("expected TypeRef::Function");
    };
    assert!(!suspend);
    assert_eq!(nullable, Nullability::NotNull);
    assert_eq!(
        context.as_ref(),
        &[kotlin_metadata_type_ref(&KotlinType::class("p.Ctx"))]
    );
    assert_eq!(
        receiver.as_deref(),
        Some(&kotlin_metadata_type_ref(&KotlinType::class("p.Recv")))
    );
    assert_eq!(
        params.as_ref(),
        &[kotlin_metadata_type_ref(&KotlinType::class("kotlin.Int"))]
    );
    assert_eq!(
        *ret,
        kotlin_metadata_type_ref(&KotlinType::class("kotlin.String"))
    );

    // Supertype lowering also drains context parameters before taking the receiver.
    let db = TestDb::new();
    let db = db.db();
    let class = |package: &str, name: &str| {
        TypeId::new(db, DeclOrigin::Bytecode, FqName::from_segments(package, &[name]))
    };
    let ctx_arg = SupertypeTypeArg::Concrete(class("p", "Ctx"), Arc::from([]), None);
    let recv_arg = SupertypeTypeArg::Concrete(class("p", "Recv"), Arc::from([]), None);
    let int_arg = SupertypeTypeArg::Concrete(class("java.lang", "Integer"), Arc::from([]), None);
    let str_arg = SupertypeTypeArg::Concrete(class("java.lang", "String"), Arc::from([]), None);
    let jvm_fn = SupertypeTypeArg::Concrete(
        class("kotlin.jvm.functions", "Function3"),
        Arc::from([
            SupertypeTypeArg::Super(Arc::new(ctx_arg.clone())),
            SupertypeTypeArg::Super(Arc::new(recv_arg.clone())),
            SupertypeTypeArg::Super(Arc::new(int_arg.clone())),
            SupertypeTypeArg::Extends(Arc::new(str_arg.clone())),
        ]),
        None,
    );
    assert_eq!(
        kotlin_types::state_nullness(db, jvm_fn, &invariant(fn_ty)),
        SupertypeTypeArg::Function {
            receiver: Some(Arc::new(recv_arg.stated(false))),
            params: Arc::from([ctx_arg.stated(false), int_arg.stated(false)]),
            ret: Arc::new(str_arg.stated(false)),
            suspend: false,
        }
        .stated(false)
    );
}

#[test]
fn bytecode_synthetic_enum_entries_checks_enum_kind_and_splits_nested_owner() {
    use vlie_stubs::{ClassKind as StubClassKind, ClassStub};

    let db = TestDb::new();
    let db = db.db();

    let plain = TypeDecl::bytecode(
        Arc::new(ClassStub::new("p.Plain".into())),
        DeclOrigin::Bytecode,
        vlie_stubs::ClassLocation {
            jar_index: 0,
            class_path: "p/Plain.class".into(),
        },
    );
    assert_eq!(plain.member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX), None);

    let mut nested_enum_stub = ClassStub::new("p.Outer$Color".into());
    nested_enum_stub.kind = StubClassKind::Enum;
    let nested_enum = TypeDecl::bytecode(
        Arc::new(nested_enum_stub),
        DeclOrigin::Bytecode,
        vlie_stubs::ClassLocation {
            jar_index: 0,
            class_path: "p/Outer$Color.class".into(),
        },
    );
    let TypeRef::Named {
        qualifier,
        name,
        type_args,
        nullable,
        ..
    } = nested_enum
        .member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX)
        .expect("enum exposes EnumEntries")
    else {
        panic!("expected EnumEntries TypeRef::Named");
    };
    assert_eq!(
        qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
        ["kotlin", "enums"]
    );
    assert_eq!(name.as_str(), "EnumEntries");
    assert_eq!(nullable, Nullability::NotNull);
    match &type_args[0] {
        TypeRef::Named {
            qualifier,
            name,
            nullable,
            ..
        } => {
            assert_eq!(
                qualifier.iter().map(Name::as_str).collect::<Vec<_>>(),
                ["p", "Outer"]
            );
            assert_eq!(name.as_str(), "Color");
            assert_eq!(*nullable, Nullability::NotNull);
        }
        other => panic!("expected split nested owner TypeRef::Named, got {other:?}"),
    }
}

#[test]
fn kotlin_builtin_supertype_type_args_requires_kotlin_package() {
    let db = TestDb::new();
    let db = db.db();

    let mutable_list = kotlin_builtin_type_id(db, "MutableList").expect("MutableList builtin");
    let decl = type_decl(db, mutable_list);

    let foreign_list = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("com.example", &["List"]),
    );
    let nested_list = TypeId::new(
        db,
        DeclOrigin::Error,
        FqName::from_segments("kotlin.collections", &["Outer", "List"]),
    );
    let real_list = kotlin_builtin_type_id(db, "List").expect("List builtin");

    assert!(decl.supertype_type_args(db, foreign_list).is_empty());
    assert!(decl.supertype_type_args(db, nested_list).is_empty());
    assert_eq!(
        *decl.supertype_type_args(db, real_list),
        [SupertypeTypeArg::OwnTypeParam(0)]
    );
}

#[test]
fn source_enum_supertype_type_args_canonicalizes_own_type_id() {
    let mut fixture = TestDb::new();
    let (_, common_file) = fixture.add_kotlin("package p\nexpect enum class Color { RED }\n");
    let (_, jvm_file) = fixture.add_kotlin("package p\nactual enum class Color { RED }\n");
    fixture.seal_workspace();

    let common_id = CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new_static("commonMain"),
    };
    let jvm_id = CompilationId {
        module: SmolStr::new_static("app"),
        name: SmolStr::new_static("jvmMain"),
    };
    let table = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(common_file, common_id.clone()), (jvm_file, jvm_id.clone())]),
        BTreeMap::from([
            (common_id.clone(), Compilation::default()),
            (
                jvm_id.clone(),
                Compilation {
                    kmp_depends_on: vec![common_id],
                    ..Compilation::default()
                },
            ),
        ]),
    );
    fixture.db_mut().set_file_compilations(table);

    let db = fixture.db();
    let jvm_view = ClassViewKey::of_compilation(db, jvm_id);
    let expect_tid = TypeId::new(
        db,
        DeclOrigin::Source(common_file),
        FqName::from_segments("p", &["Color"]),
    );
    let actual_tid = TypeId::new(
        db,
        DeclOrigin::Source(jvm_file),
        FqName::from_segments("p", &["Color"]),
    );
    let enum_super = kotlin_builtin_type_id(db, "Enum").expect("kotlin.Enum builtin");

    let decl = type_decl_in(db, jvm_view, expect_tid);
    assert_eq!(
        *decl.supertype_type_args(db, enum_super),
        [SupertypeTypeArg::Concrete(actual_tid, Arc::from([]), None)]
    );
}

#[test]
fn value_class_representation_preserves_nullable_bound() {
    let mut fixture = TestDb::new();
    fixture.add_kotlin(
        r#"
        package p
        import other.Token
        @JvmInline value class NullableImported<T : Token>(val value: T?)
        @JvmInline value class NullableChain<T : U, U : Token>(val value: T?)
        @JvmInline value class NullableUnbounded<T : U, U>(val value: T?)
        @JvmInline value class NullableUnresolved<T : Local>(val value: T?)
        @JvmInline value class NonNullImported<T : Token>(val value: T)
        "#,
    );
    fixture.seal_workspace();
    let db = fixture.db();

    let rep = |name: &str| {
        decl_for_in(db, "p", name)
            .value_class_representation(db)
            .expect("value class has representation")
    };
    assert!(matches!(
        rep("NullableImported"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Token"
    ));
    assert!(matches!(
        rep("NullableChain"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Token"
    ));
    assert!(matches!(
        rep("NullableUnbounded"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Object"
    ));
    assert!(matches!(
        rep("NullableUnresolved"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::Nullable,
            ..
        } if name.as_str() == "Local"
    ));
    assert!(matches!(
        rep("NonNullImported"),
        TypeRef::Named {
            ref name,
            nullable: Nullability::NotNull,
            ..
        } if name.as_str() == "Token"
    ));
}

#[test]
fn kotlin_api_availability_reads_header_once_for_many_annotations() {
    use std::fmt::Write as _;

    let header_executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&header_executions);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });

    let mut src = String::from("package p\n");
    for i in 0..40 {
        let _ = writeln!(src, "import dep.pkg{i}.Type{i}");
    }
    src.push_str("import kotlin.SinceKotlin as Since\n");
    for i in 0..32 {
        let _ = writeln!(src, "@Ann{i}");
    }
    src.push_str("@Since(\"2.1\")\n@get:Since(\"2.2\")\nval value: Int = 1\n");

    let (source, file) = fixture.add_kotlin(&src);
    fixture.seal_workspace();
    let db = fixture.db();
    let Some(Item::Property(prop)) = item_tree(db, source).items.first() else {
        panic!("expected top-level property");
    };

    header_executions.store(0, Ordering::Relaxed);
    let avail = source_property_api_availability(db, file, &prop.annotations, &prop.accessors);
    assert_eq!(avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(avail.getter, Some(SinceKotlinVersion::new(2, 2, 0)));
    assert_eq!(
        header_executions.load(Ordering::Relaxed),
        1,
        "availability must read file_header at most once across all annotations and accessors"
    );

    // Qualified-only annotations never even load file_header.
    let qualified_executions = Arc::new(AtomicUsize::new(0));
    let q_counter = Arc::clone(&qualified_executions);
    let mut q_fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            q_counter.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (q_source, q_file) =
        q_fixture.add_kotlin("@kotlin.SinceKotlin(\"2.1\")\nval qualified: Int = 1\n");
    q_fixture.seal_workspace();
    let q_db = q_fixture.db();
    let Some(Item::Property(q_prop)) = item_tree(q_db, q_source).items.first() else {
        panic!("expected qualified property");
    };
    qualified_executions.store(0, Ordering::Relaxed);
    let q_avail =
        source_property_api_availability(q_db, q_file, &q_prop.annotations, &q_prop.accessors);
    assert_eq!(q_avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(qualified_executions.load(Ordering::Relaxed), 0);
}
