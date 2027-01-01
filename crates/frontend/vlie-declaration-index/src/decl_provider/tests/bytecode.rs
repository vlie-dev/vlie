// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode class-file, JAR archive, and Kotlin metadata tests for
//! [`super::super::BytecodeTypeDecl`] and [`super::super::TypeDecl`].

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinAnnotation, KotlinAnnotationValue, KotlinClassifier,
    KotlinFunction, KotlinMemberInfo, KotlinMemberKind, KotlinModality, KotlinModifiers,
    KotlinProperty, KotlinType, KotlinTypeParameter, KotlinTypeProjection, KotlinVariance,
    KotlinVisibility,
};
use vlie_binary_declarations::{ClassKind as StubClassKind, ClassStub, KotlinClassInfo, MemberKind, MemberSignature, MemberStub, TypeParam, TypeRef as StubTypeRef};
use vlie_library_index::ClassLocation;

use vlie_item_tree::item_tree::{Name, Nullability, TypeRef, Visibility};

use super::super::bytecode::BytecodeTypeDecl;
use vlie_declaration_types::bytecode_mapping::named_type_ref;
use super::super::kotlin_types;
use super::super::{
    CompanionFact, DeclKind, DeclProvider, SYNTHETIC_ENUM_ENTRIES_INDEX, SupertypeTypeArg,
    TypeDecl, kotlin_metadata_type_ref, stub_type_ref_to_def_type_ref,
};
use super::{bytecode_decl_for, setup_fixture_jar};

#[test]
fn null_marked_bytecode_preserves_flexible_fields_and_results() {
    let mut stub = ClassStub::new("api.Api".into());
    stub.nullability_default = vlie_binary_declarations::Nullability::NonNull;
    stub.nullability_scope_annotations = vec!["org.jspecify.annotations.NullMarked".into()];
    for kind in [
        MemberKind::Field {
            is_static: false,
            is_volatile: false,
        },
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        },
    ] {
        for annotation in [
            None,
            Some(("javax.annotation.Nonnull", Some("UNKNOWN"))),
            Some(("org.jspecify.annotations.NullnessUnspecified", None)),
        ] {
            stub.members.push(MemberStub {
                kind: kind.clone(),
                signature: MemberSignature {
                    return_type: Some(StubTypeRef::simple("java.lang.String")),
                    ..Default::default()
                },
                type_annotations: annotation
                    .map(|(fqn, when)| vlie_binary_declarations::JavaTypeAnnotation {
                        fqn: fqn.into(),
                        when: when.map(Into::into),
                    })
                    .into_iter()
                    .collect(),
                ..Default::default()
            });
        }
    }
    let decl = BytecodeTypeDecl::new(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "api/Api.class".into(),
        },
    );
    let db = TestDb::new();
    for (index, member) in decl.stub.members.iter().enumerate() {
        let expected = if member.type_annotations.is_empty() {
            Nullability::NotNull
        } else {
            Nullability::Unknown
        };
        assert!(
            matches!(
                decl.member_type_ref(db.db(), index as u32),
                Some(TypeRef::Named { nullable, .. }) if nullable == expected
            ),
            "{member:?}"
        );
    }
}

/// A classpath field's constant comes from its `ConstantValue`, typed as
/// the field is, and a field that isn't a constant variable has none
/// (JLS 4.12.4, REQ-9772).
#[test]
fn classpath_field_constant_comes_from_constant_value() {
    use vlie_type_model::constant::Constant as C;
    let jar = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let bytes = vlie_binary_archives::JarReader::from_path(&jar)
        .unwrap()
        .read_class_bytes("com/example/Consts.class")
        .unwrap();
    let stub = Arc::new(vlie_class_file::parse_class_from_bytes(&bytes).unwrap());
    let decl = BytecodeTypeDecl::new(
        stub.clone(),
        DeclOrigin::Error,
        ClassLocation {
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

/// A readable class file with no `@Metadata` is a Java class and proves
/// it has no companion; Kotlin metadata that is missing from a class, did
/// not decode, or sits in an unreadable class file proves nothing.
#[test]
fn bytecode_companion_fact_separates_absence_from_missing_metadata() {
    let fact = |mutate: &dyn Fn(&mut ClassStub)| {
        let mut stub = ClassStub::new("pkg.C".into());
        mutate(&mut stub);
        let decl = BytecodeTypeDecl::new(
            Arc::new(stub),
            DeclOrigin::Error,
            ClassLocation {
                jar_index: 0,
                class_path: "pkg/C.class".into(),
            },
        );
        decl.companion_fact(TestDb::new().db())
    };
    let kotlin = |info: KotlinClassInfo| {
        move |stub: &mut ClassStub| {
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
            stub.unreadable = Some(vlie_binary_declarations::UnreadableClass::Rejected(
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
    let two_d_int_array = StubTypeRef::Array {
        inner: Box::new(StubTypeRef::Single("int".into())),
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

#[test]
fn bytecode_type_param_bound_vars_reports_sibling_bounds() {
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
    // Large parameter list (> 8) with multiple type-variable bounds exercises indexed path.
    let mut wide_stub = ClassStub::new("p.Wide".into());
    wide_stub.type_params = (0..10)
        .map(|i| TypeParam {
            name: SmolStr::new(format!("P{i}")),
            bounds: if i == 9 {
                vec![
                    StubTypeRef::TypeVariable("P0".into()),
                    StubTypeRef::TypeVariable("P5".into()),
                    StubTypeRef::TypeVariable("P8".into()),
                ]
            } else {
                vec![StubTypeRef::Single("java.lang.Object".into())]
            },
        })
        .collect();
    wide_stub.kotlin_info = Some(KotlinClassInfo {
        type_parameters: (0..10)
            .map(|i| KotlinTypeParameter {
                id: i as u32,
                name: SmolStr::new(format!("P{i}")),
                variance: if i == 9 {
                    KotlinVariance::Out
                } else {
                    KotlinVariance::Invariant
                },
                reified: false,
                upper_bounds: Vec::new(),
                annotations: if i == 9 {
                    vec![KotlinAnnotation {
                        class: "kotlin.internal.OnlyInputTypes".into(),
                        arguments: Vec::new(),
                    }]
                } else {
                    Vec::new()
                },
            })
            .collect(),
        ..KotlinClassInfo::default()
    });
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
    let copy = ClassLocation {
        jar_index: 0,
        class_path: "p/Box.class".into(),
    };

    let class_decl = TypeDecl::bytecode(Arc::clone(&stub), DeclOrigin::Bytecode, copy.clone());
    assert!(class_decl.type_param_bound_vars(db.db(), 0).is_empty());
    assert_eq!(&*class_decl.type_param_bound_vars(db.db(), 1), &[0]);
    assert!(class_decl.type_param_bound_vars(db.db(), 2).is_empty());

    let wide_decl = TypeDecl::bytecode(
        Arc::new(wide_stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Wide.class".into(),
        },
    );
    assert!(wide_decl.type_param_bound_vars(db.db(), 0).is_empty());
    assert_eq!(&*wide_decl.type_param_bound_vars(db.db(), 9), &[0, 5, 8]);
    let wide_tps = wide_decl.type_params(db.db());
    assert_eq!(wide_tps[9].variance, vlie_item_tree::Variance::Covariant);
    assert!(wide_tps[9].is_only_input_types);
    assert!(!wide_tps[0].is_only_input_types);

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
fn kotlin_metadata_type_ref_preserves_dollar_identifiers_and_type_params() {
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
        TypeId::new(
            db,
            DeclOrigin::Bytecode,
            FqName::from_segments(package, &[name]),
        )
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
fn bytecode_synthetic_enum_entries_checks_enum_kind_and_kotlin_guard() {
    let db = TestDb::new();
    let db = db.db();

    let plain = TypeDecl::bytecode(
        Arc::new(ClassStub::new("p.Plain".into())),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Plain.class".into(),
        },
    );
    assert_eq!(
        plain.member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX),
        None
    );

    // Kotlin enum must not receive Java's synthetic entries fallback.
    let mut kt_enum_stub = ClassStub::new("p.KtColor".into());
    kt_enum_stub.kind = StubClassKind::Enum;
    kt_enum_stub.kotlin_info = Some(KotlinClassInfo {
        kind: vlie_binary_declarations::KotlinClassKind::EnumClass,
        ..KotlinClassInfo::default()
    });
    let kt_enum = TypeDecl::bytecode(
        Arc::new(kt_enum_stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/KtColor.class".into(),
        },
    );
    assert_eq!(
        kt_enum.member_type_ref(db, SYNTHETIC_ENUM_ENTRIES_INDEX),
        None
    );

    // Nested Java enum (`enclosing_class = Some(...)`) splits owner into `p.Outer.Color`.
    let mut nested_enum_stub = ClassStub::new("p.Outer$Color".into());
    nested_enum_stub.kind = StubClassKind::Enum;
    nested_enum_stub.enclosing_class = Some("p.Outer".into());
    let nested_enum = TypeDecl::bytecode(
        Arc::new(nested_enum_stub),
        DeclOrigin::Bytecode,
        ClassLocation {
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
fn bytecode_member_declares_type_params_checks_jvm_signature_and_kotlin_info() {
    let db = TestDb::new();
    let db = db.db();

    let kt_tp = KotlinTypeParameter {
        id: 0,
        name: "T".into(),
        variance: KotlinVariance::Invariant,
        reified: false,
        upper_bounds: Vec::new(),
        annotations: Vec::new(),
    };
    let make_fn = |name: &str, tps: Vec<KotlinTypeParameter>| KotlinFunction {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: tps,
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
    let make_prop = |name: &str, tps: Vec<KotlinTypeParameter>| KotlinProperty {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: tps,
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

    let mut stub = ClassStub::new("p.Members".into());
    stub.members = vec![
        // 0: plain Java method
        MemberStub {
            name: "plain".into(),
            ..Default::default()
        },
        // 1: generic Java method (JVM signature)
        MemberStub {
            name: "javaGeneric".into(),
            signature: MemberSignature {
                type_params: vec![TypeParam {
                    name: "E".into(),
                    bounds: Vec::new(),
                }],
                ..Default::default()
            },
            ..Default::default()
        },
        // 2: generic Java constructor (JVM signature)
        MemberStub {
            name: "<init>".into(),
            kind: MemberKind::Constructor { is_vararg: false },
            signature: MemberSignature {
                type_params: vec![TypeParam {
                    name: "C".into(),
                    bounds: Vec::new(),
                }],
                ..Default::default()
            },
            ..Default::default()
        },
        // 3: Kotlin function with type_parameters only in kotlin_info
        MemberStub {
            name: "ktGenericFn".into(),
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn(
                "ktGenericFn",
                vec![kt_tp.clone()],
            )))),
            ..Default::default()
        },
        // 4: Kotlin non-generic function
        MemberStub {
            name: "ktPlainFn".into(),
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(make_fn(
                "ktPlainFn",
                Vec::new(),
            )))),
            ..Default::default()
        },
        // 5: Kotlin generic extension property (type_parameters in kotlin_info)
        MemberStub {
            name: "ktGenericProp".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: None,
                setter: None,
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                "ktGenericProp",
                vec![kt_tp],
            )))),
            ..Default::default()
        },
        // 6: Kotlin non-generic property
        MemberStub {
            name: "ktPlainProp".into(),
            kind: MemberKind::Property {
                is_static: false,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: None,
                setter: None,
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(make_prop(
                "ktPlainProp",
                Vec::new(),
            )))),
            ..Default::default()
        },
    ];

    let decl = TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Members.class".into(),
        },
    );

    assert!(!decl.member_declares_type_params(db, 0));
    assert!(decl.member_declares_type_params(db, 1));
    assert!(decl.member_declares_type_params(db, 2));
    assert!(decl.member_declares_type_params(db, 3));
    assert!(!decl.member_declares_type_params(db, 4));
    assert!(decl.member_declares_type_params(db, 5));
    assert!(!decl.member_declares_type_params(db, 6));
    assert!(!decl.member_declares_type_params(db, 99));
}

#[test]
fn bytecode_type_param_bound_vars_is_linear_and_cached() {
    const P: usize = 64;
    let db = TestDb::new();
    let mut stub = ClassStub::new("p.Chain".into());
    stub.type_params = (0..P)
        .map(|i| TypeParam {
            name: SmolStr::new(format!("T{i}")),
            bounds: if i == 0 {
                vec![StubTypeRef::Single("java.lang.Object".into())]
            } else {
                vec![StubTypeRef::TypeVariable(SmolStr::new(format!(
                    "T{}",
                    i - 1
                )))]
            },
        })
        .collect();
    stub.kotlin_info = Some(KotlinClassInfo {
        container: 1,
        visibility: KotlinVisibility::Internal,
        ..KotlinClassInfo::default()
    });
    let decl = Arc::new(TypeDecl::bytecode(
        Arc::new(stub),
        DeclOrigin::Bytecode,
        ClassLocation {
            jar_index: 0,
            class_path: "p/Chain.class".into(),
        },
    ));

    super::super::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db.db(), i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    let first_pass = super::super::bound_var_work();
    assert!(
        first_pass > 0 && first_pass <= 4 * P,
        "expected linear O(P + B) work <= {}, got {first_pass}",
        4 * P
    );

    super::super::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db.db(), i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    assert_eq!(
        super::super::bound_var_work(),
        0,
        "second pass must hit the cached table with zero work"
    );

    // Derived JVM view shares the cached table with zero additional work.
    let jvm = decl.with_jvm_view();
    assert_eq!(
        &*jvm.type_param_bound_vars(db.db(), P - 1),
        &[(P - 2) as u16]
    );
    assert_eq!(super::super::bound_var_work(), 0);
}

#[test]
fn bytecode_kotlin_class_visibility_differs_from_jvm_view() {
    let db = TestDb::new();
    let db = db.db();

    let make = |fqn: &str, jvm_vis: vlie_binary_declarations::Visibility, info: KotlinClassInfo| {
        let mut stub = ClassStub::new(fqn.into());
        stub.visibility = jvm_vis;
        stub.kotlin_info = Some(info);
        Arc::new(TypeDecl::bytecode(
            Arc::new(stub),
            DeclOrigin::Bytecode,
            ClassLocation {
                jar_index: 0,
                class_path: format!("{}.class", fqn.replace('.', "/")).into(),
            },
        ))
    };

    // Compiled Kotlin `internal` class: ACC_PUBLIC in bytecode, Internal in metadata.
    let internal = make(
        "p.InternalBox",
        vlie_binary_declarations::Visibility::Public,
        KotlinClassInfo {
            container: 1,
            visibility: KotlinVisibility::Internal,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(internal.visibility(db), Visibility::Internal);
    assert_eq!(internal.with_jvm_view().visibility(db), Visibility::Public);

    // Compiled Kotlin top-level `private` class: package-private in bytecode, Private in metadata.
    let top_private = make(
        "p.PrivateBox",
        vlie_binary_declarations::Visibility::Package,
        KotlinClassInfo {
            container: 1,
            visibility: KotlinVisibility::Private,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(top_private.visibility(db), Visibility::Private);
    assert_eq!(
        top_private.with_jvm_view().visibility(db),
        Visibility::PackagePrivate
    );

    // Synthetic class (`k = 3`) carries no class-level visibility and keeps `stub.visibility`.
    let synthetic = make(
        "p.Synth$1",
        vlie_binary_declarations::Visibility::Package,
        KotlinClassInfo {
            container: 3,
            visibility: KotlinVisibility::Public,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(synthetic.visibility(db), Visibility::PackagePrivate);
    assert_eq!(
        synthetic.with_jvm_view().visibility(db),
        Visibility::PackagePrivate
    );

    // File facade (`k = 2`) keeps `stub.visibility`.
    let facade = make(
        "p.FileKt",
        vlie_binary_declarations::Visibility::Public,
        KotlinClassInfo {
            container: 2,
            is_file_facade: true,
            visibility: KotlinVisibility::Internal,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(facade.visibility(db), Visibility::Public);
    assert_eq!(facade.with_jvm_view().visibility(db), Visibility::Public);

    // Undecoded metadata keeps `stub.visibility`.
    let undecoded = make(
        "p.Undecoded",
        vlie_binary_declarations::Visibility::Public,
        KotlinClassInfo {
            container: 1,
            metadata_undecoded: true,
            visibility: KotlinVisibility::Internal,
            ..KotlinClassInfo::default()
        },
    );
    assert_eq!(undecoded.visibility(db), Visibility::Public);
    assert_eq!(undecoded.with_jvm_view().visibility(db), Visibility::Public);
}
