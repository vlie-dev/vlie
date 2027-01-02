// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Ordering;

use smol_str::SmolStr;
use vlie_binary_declarations::{
    AnnotationEnumConstant, ArrayParamElement, ClassKind, ClassStub, ConstantValue, Deprecation,
    JavaTypeAnnotation, KotlinClassInfo, KotlinClassKind, KotlinVisibility, MemberKind,
    MemberNullability, MemberSignature, MemberStub, Modality, Nullability, PreviewApi,
    ProcessorSupport, ReadNotes, RequiresIdentity, TypeArg, TypeParam, TypeRef, UnreadableClass,
    Visibility, is_signature_polymorphic,
};

#[test]
fn type_ref_constructors_preserve_inner_and_generic_shapes() {
    assert_eq!(
        TypeRef::simple("java.lang.String"),
        TypeRef::Single(SmolStr::new("java.lang.String"))
    );
    assert_eq!(
        TypeRef::array(TypeRef::simple("int"), 2),
        TypeRef::Array {
            inner: Box::new(TypeRef::Single(SmolStr::new("int"))),
            dims: 2,
        }
    );
    assert_eq!(
        TypeRef::generic(
            "java.util.List",
            vec![TypeArg::Type(TypeRef::simple("java.lang.String"))]
        ),
        TypeRef::Generic {
            base: SmolStr::new("java.util.List"),
            args: vec![TypeArg::Type(TypeRef::simple("java.lang.String"))],
            outer: None,
        }
    );

    // `TypeRef::inner` collapses to `Single` when neither `outer` nor `args` is present.
    assert_eq!(
        TypeRef::inner("p.Outer$Plain", Vec::new(), None),
        TypeRef::Single(SmolStr::new("p.Outer$Plain"))
    );
    // Without `outer`, non-empty `args` yields a plain `Generic`.
    assert_eq!(
        TypeRef::inner("p.Outer$Gen", vec![TypeArg::Wildcard { bound: None }], None),
        TypeRef::Generic {
            base: SmolStr::new("p.Outer$Gen"),
            args: vec![TypeArg::Wildcard { bound: None }],
            outer: None,
        }
    );
    // With `outer`, empty `args` still yields `Generic` carrying the enclosing type.
    let outer = TypeRef::generic(
        "p.Outer",
        vec![TypeArg::Type(TypeRef::TypeVariable("T".into()))],
    );
    assert_eq!(
        TypeRef::inner("p.Outer$Inner", Vec::new(), Some(outer.clone())),
        TypeRef::Generic {
            base: SmolStr::new("p.Outer$Inner"),
            args: Vec::new(),
            outer: Some(Box::new(outer.clone())),
        }
    );
    // With both `outer` and `args`, enclosing arguments stay separate from inner `args`.
    assert_eq!(
        TypeRef::inner(
            "p.Outer$Inner",
            vec![TypeArg::SuperWildcard {
                bound: TypeRef::TypeVariable("U".into()),
            }],
            Some(outer.clone())
        ),
        TypeRef::Generic {
            base: SmolStr::new("p.Outer$Inner"),
            args: vec![TypeArg::SuperWildcard {
                bound: TypeRef::TypeVariable("U".into()),
            }],
            outer: Some(Box::new(outer)),
        }
    );
}

#[test]
fn test_helper_display_name_formats_every_type_ref_and_arg_variant() {
    assert_eq!(
        crate::display_name(&TypeRef::simple("java.lang.String")),
        "java.lang.String"
    );
    assert_eq!(crate::display_name(&TypeRef::TypeVariable("T".into())), "T");
    assert_eq!(
        crate::display_name(&TypeRef::array(TypeRef::simple("int"), 2)),
        "int[][]"
    );
    assert_eq!(
        crate::display_name(&TypeRef::Generic {
            base: SmolStr::new("p.Outer$Inner"),
            args: Vec::new(),
            outer: Some(Box::new(TypeRef::simple("p.Outer"))),
        }),
        "p.Outer$Inner"
    );
    let complex = TypeRef::generic(
        "java.util.Map",
        vec![
            TypeArg::Type(TypeRef::simple("java.lang.String")),
            TypeArg::Wildcard { bound: None },
            TypeArg::Wildcard {
                bound: Some(TypeRef::simple("java.lang.Number")),
            },
            TypeArg::SuperWildcard {
                bound: TypeRef::simple("java.lang.Integer"),
            },
        ],
    );
    assert_eq!(
        crate::display_name(&complex),
        "java.util.Map<java.lang.String, ?, ? extends java.lang.Number, ? super java.lang.Integer>"
    );
}

#[test]
fn class_stub_new_and_defaults_are_well_defined() {
    let stub = ClassStub::new(SmolStr::from("java.lang.String"));
    assert_eq!(stub.fqn.as_str(), "java.lang.String");
    assert_eq!(stub.kind, ClassKind::Class);
    assert_eq!(stub.visibility, Visibility::Public);
    assert_eq!(stub.modality, Modality::Concrete);
    assert_eq!(stub.nullability_default, Nullability::Unknown);
    assert_eq!(stub.deprecation, Deprecation::None);
    assert_eq!(stub.preview, PreviewApi::None);
    assert!(!stub.is_inner);
    assert!(!stub.is_anonymous);
    assert!(!stub.value_based);
    assert!(!stub.documented);
    assert!(stub.members.is_empty());
    assert!(stub.enclosing_class.is_none());
    assert!(stub.unreadable.is_none());
    assert_eq!(
        MemberKind::default(),
        MemberKind::Method {
            is_static: false,
            is_default: false,
            is_vararg: false,
        }
    );
    assert_eq!(MemberNullability::default(), MemberNullability::Unknown);
    assert_eq!(KotlinClassKind::default(), KotlinClassKind::Class);
}

#[test]
fn visibility_from_kotlin_and_ordering_preserve_internal() {
    let ordered = [
        Visibility::Public,
        Visibility::Internal,
        Visibility::Protected,
        Visibility::Package,
        Visibility::Private,
    ];
    for (i, &left) in ordered.iter().enumerate() {
        for (j, &right) in ordered.iter().enumerate() {
            let expected = i.cmp(&j);
            assert_eq!(
                left.cmp(&right),
                expected,
                "cmp({left:?}, {right:?}) should be {expected:?}"
            );
            assert_eq!(
                left.partial_cmp(&right),
                Some(expected),
                "partial_cmp({left:?}, {right:?}) should be Some({expected:?})"
            );
        }
    }

    let mappings = [
        (KotlinVisibility::Public, Visibility::Public),
        (KotlinVisibility::Internal, Visibility::Internal),
        (KotlinVisibility::Protected, Visibility::Protected),
        (KotlinVisibility::Private, Visibility::Private),
        (KotlinVisibility::PrivateToThis, Visibility::Private),
        (KotlinVisibility::Local, Visibility::Private),
    ];
    for (kotlin, expected) in mappings {
        assert_eq!(
            Visibility::from_kotlin(kotlin),
            expected,
            "from_kotlin({kotlin:?})"
        );
    }
    assert_eq!(
        Visibility::from_kotlin(KotlinVisibility::Internal).cmp(&Visibility::Package),
        Ordering::Less
    );
}

#[test]
fn unreadable_class_and_ambiguous_member_predicates() {
    let mut stub = ClassStub::new(SmolStr::new("p.Sample"));
    assert!(!stub.parse_failed());

    let parse_err = UnreadableClass::ParseFailed(SmolStr::new("truncated pool"));
    assert_eq!(parse_err.reason(), "truncated pool");
    stub.unreadable = Some(parse_err);
    assert!(stub.parse_failed());

    let rejected = UnreadableClass::Rejected(SmolStr::new("bad constant value"));
    assert_eq!(rejected.reason(), "bad constant value");
    stub.unreadable = Some(rejected);
    assert!(!stub.parse_failed());

    // Sorted binary search over ambiguous Kotlin function indices.
    stub.ambiguous_kotlin_function_members = vec![1, 4, 9, 42];
    for idx in [1, 4, 9, 42] {
        assert!(
            stub.is_ambiguous_kotlin_function_member(idx),
            "expected index {idx} to be ambiguous"
        );
    }
    for idx in [0, 2, 3, 5, 10, 41, 43, u32::MAX] {
        assert!(
            !stub.is_ambiguous_kotlin_function_member(idx),
            "expected index {idx} not to be ambiguous"
        );
    }
}

#[test]
fn read_notes_preview_flag_checks_exact_sentinel() {
    let notes = |minor| ReadNotes {
        major: 69,
        minor,
        ..ReadNotes::default()
    };
    assert!(notes(ReadNotes::PREVIEW_MINOR).is_preview());
    assert!(!notes(0).is_preview());
    assert!(!notes(1).is_preview());
    assert!(!notes(0xFFFE).is_preview());
}

/// REQ-9472: a class file's version is judged against the javac that
/// reads it, unreadable stubs are rejected at every level, and invalid
/// modified UTF-8 is accepted through Java 21 and rejected from Java 22.
#[test]
fn rejected_at_combines_version_unreadable_and_utf8_rules() {
    let at = |java: u8, java_compiler: u8, major: u16, minor: u16| {
        let versions = vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(java),
            java_compiler: vlie_core::JavaVersion(java_compiler),
            ..Default::default()
        };
        ClassStub {
            read_notes: ReadNotes {
                major,
                minor,
                ..ReadNotes::default()
            },
            ..ClassStub::new(SmolStr::new("a.B"))
        }
        .rejected_at(&versions)
    };
    // Exact boundary around MIN = (45, 3).
    assert_eq!(
        at(25, 25, 45, 2).as_deref(),
        Some("class file has wrong version 45.2, should be 69.0")
    );
    assert_eq!(at(25, 25, 45, 3), None);
    assert!(at(25, 25, 44, 65535).is_some());
    // Max and max + 1 without/with preview.
    assert_eq!(at(25, 25, 69, 0), None);
    assert_eq!(at(25, 25, 69, ReadNotes::PREVIEW_MINOR), None);
    assert_eq!(at(25, 25, 70, 0), None);
    assert_eq!(
        at(25, 25, 70, ReadNotes::PREVIEW_MINOR).as_deref(),
        Some("class file has wrong version 70.65535, should be 69.0")
    );
    assert_eq!(
        at(25, 25, 71, 0).as_deref(),
        Some("class file has wrong version 71.0, should be 69.0")
    );
    assert_eq!(at(27, 27, 71, 0), None);
    assert_eq!(at(27, 27, 72, 0), None);
    assert!(at(27, 27, 72, ReadNotes::PREVIEW_MINOR).is_some());
    assert!(at(27, 27, 73, 0).is_some());
    // Synthetic stub without a class file version (`major == 0`) is never version-rejected.
    assert_eq!(at(25, 25, 0, 0), None);
    assert_eq!(at(25, 25, 0, ReadNotes::PREVIEW_MINOR), None);

    // Priority order: version rejection beats `unreadable`, which beats `invalid_utf8`.
    let java_22 = vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(22),
        java_compiler: vlie_core::JavaVersion(25),
        ..Default::default()
    };
    let java_21 = vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(21),
        java_compiler: vlie_core::JavaVersion(25),
        ..Default::default()
    };
    let mut stub = ClassStub::new(SmolStr::new("a.C"));
    stub.read_notes.major = 71;
    stub.read_notes.invalid_utf8 = true;
    stub.unreadable = Some(UnreadableClass::Rejected(SmolStr::new("bad attr")));
    assert_eq!(
        stub.rejected_at(&java_22).as_deref(),
        Some("class file has wrong version 71.0, should be 69.0")
    );

    stub.read_notes.major = 69;
    assert_eq!(stub.rejected_at(&java_21).as_deref(), Some("bad attr"));
    assert_eq!(stub.rejected_at(&java_22).as_deref(), Some("bad attr"));

    stub.unreadable = Some(UnreadableClass::ParseFailed(SmolStr::new("bad magic")));
    assert_eq!(stub.rejected_at(&java_21).as_deref(), Some("bad magic"));

    stub.unreadable = None;
    assert_eq!(stub.rejected_at(&java_21), None);
    assert_eq!(
        stub.rejected_at(&java_22).as_deref(),
        Some("bad UTF-8 byte sequence")
    );

    stub.read_notes.invalid_utf8 = false;
    assert_eq!(stub.rejected_at(&java_22), None);
}

#[test]
fn null_marking_honors_jspecify_scope_precedence() {
    let marking = |annotations: &[&str]| {
        ClassStub {
            nullability_scope_annotations: annotations.iter().copied().map(SmolStr::new).collect(),
            ..ClassStub::new(SmolStr::new("p.Marked"))
        }
        .null_marking()
    };
    assert_eq!(marking(&[]), None);
    assert_eq!(
        marking(&["javax.annotation.ParametersAreNonnullByDefault"]),
        None
    );
    assert_eq!(
        marking(&["org.jspecify.annotations.NullMarked"]),
        Some(Nullability::NonNull)
    );
    assert_eq!(
        marking(&["org.jspecify.nullness.NullMarked"]),
        Some(Nullability::NonNull)
    );
    assert_eq!(
        marking(&["org.jspecify.annotations.NullUnmarked"]),
        Some(Nullability::Unknown)
    );
    // `@NullUnmarked` overrides `@NullMarked` regardless of order.
    assert_eq!(
        marking(&[
            "org.jspecify.annotations.NullMarked",
            "org.jspecify.annotations.NullUnmarked",
        ]),
        Some(Nullability::Unknown)
    );
    assert_eq!(
        marking(&[
            "org.jspecify.annotations.NullUnmarked",
            "org.jspecify.nullness.NullMarked",
        ]),
        Some(Nullability::Unknown)
    );
    // Legacy `org.jspecify.nullness.NullUnmarked` is not a recognized marking.
    assert_eq!(marking(&["org.jspecify.nullness.NullUnmarked"]), None);
}

#[test]
fn signature_polymorphic_predicate_matches_javac_rule() {
    let positive = [
        (
            "java.lang.invoke",
            "MethodHandle",
            ArrayParamElement::Binary("java.lang.Object"),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            ArrayParamElement::Binary("java.lang.Object"),
        ),
        (
            "java.lang.invoke",
            "MethodHandle",
            ArrayParamElement::Unqualified("Object"),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            ArrayParamElement::Unqualified("Object"),
        ),
        (
            "java.lang.invoke",
            "MethodHandle",
            ArrayParamElement::Qualified(&["java", "lang"], "Object"),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            ArrayParamElement::Qualified(&["java", "lang"], "Object"),
        ),
    ];
    for (pkg, class, elem) in positive {
        assert!(
            is_signature_polymorphic(pkg, class, true, Some(elem)),
            "expected positive for ({pkg}, {class}, {elem:?})"
        );
    }

    let negative: &[(&str, &str, bool, Option<ArrayParamElement<'_>>)] = &[
        (
            "java.lang.invoke",
            "MethodHandle",
            false,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ),
        (
            "java.lang.invoke",
            "MethodHandle$Inner",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ),
        (
            "java.lang.invoke",
            "MethodHandles",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ),
        (
            "com.example",
            "MethodHandle",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ),
        (
            "",
            "MethodHandle",
            true,
            Some(ArrayParamElement::Binary("java.lang.Object")),
        ),
        (
            "java.lang.invoke",
            "MethodHandle",
            true,
            Some(ArrayParamElement::Binary("Object")),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Qualified(&["com", "example"], "Object")),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Qualified(&["java"], "Object")),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Qualified(&["java", "lang"], "String")),
        ),
        (
            "java.lang.invoke",
            "VarHandle",
            true,
            Some(ArrayParamElement::Unqualified("String")),
        ),
        ("java.lang.invoke", "MethodHandle", true, None),
    ];
    for &(pkg, class, is_native, elem) in negative {
        assert!(
            !is_signature_polymorphic(pkg, class, is_native, elem),
            "expected negative for ({pkg}, {class}, native={is_native}, {elem:?})"
        );
    }
}

#[test]
fn class_stub_round_trips_through_rkyv_and_serde() {
    use vlie_binary_declarations::kotlin_model::{KotlinAnnotation, KotlinAnnotationValue};

    let outer = TypeRef::generic(
        "p.Outer",
        vec![TypeArg::Type(TypeRef::TypeVariable("T".into()))],
    );
    let inner = TypeRef::inner(
        "p.Outer$Inner",
        vec![
            TypeArg::Wildcard {
                bound: Some(TypeRef::simple("java.lang.Number")),
            },
            TypeArg::SuperWildcard {
                bound: TypeRef::array(TypeRef::simple("java.lang.String"), 1),
            },
        ],
        Some(outer),
    );
    let stub = ClassStub {
        fqn: SmolStr::new("p.Outer$Inner"),
        kind: ClassKind::Interface,
        visibility: Visibility::Internal,
        modality: Modality::Sealed,
        type_params: vec![TypeParam {
            name: SmolStr::new("U"),
            bounds: vec![TypeRef::simple("java.lang.Comparable")],
        }],
        superclass: Some(TypeRef::simple("java.lang.Object")),
        interfaces: vec![inner.clone()],
        permitted_subclasses: vec![TypeRef::simple("p.Sub")],
        field_constants: vec![
            (SmolStr::new("I"), ConstantValue::Int(-7)),
            (SmolStr::new("L"), ConstantValue::Long(i64::MAX)),
            (SmolStr::new("F"), ConstantValue::Float(1.5_f32.to_bits())),
            (SmolStr::new("D"), ConstantValue::Double(f64::NAN.to_bits())),
            (
                SmolStr::new("S"),
                ConstantValue::String(SmolStr::new("hello")),
            ),
        ],
        unreadable: Some(UnreadableClass::Rejected(SmolStr::new("old interface"))),
        record_components: vec![(SmolStr::new("id"), TypeRef::simple("int"))],
        is_inner: true,
        enclosing_class: Some(SmolStr::new("p.Outer")),
        members: vec![
            MemberStub {
                name: SmolStr::new("invoke"),
                kind: MemberKind::Method {
                    is_static: false,
                    is_default: true,
                    is_vararg: true,
                },
                visibility: Visibility::Public,
                modality: Modality::Open,
                signature: MemberSignature {
                    type_params: vec![TypeParam {
                        name: SmolStr::new("E"),
                        bounds: vec![TypeRef::simple("java.lang.Throwable")],
                    }],
                    param_types: vec![inner],
                    param_names: vec![Some(SmolStr::new("arg"))].into_boxed_slice(),
                    return_type: Some(TypeRef::TypeVariable("U".into())),
                    throws: vec![TypeRef::TypeVariable("E".into())],
                },
                nullability: MemberNullability::NonNull,
                param_nullability: vec![MemberNullability::Checked],
                type_annotations: vec![JavaTypeAnnotation {
                    fqn: SmolStr::new("javax.annotation.Nonnull"),
                    when: Some(SmolStr::new("ALWAYS")),
                }],
                param_type_annotations: vec![vec![JavaTypeAnnotation {
                    fqn: SmolStr::new("org.jspecify.annotations.Nullable"),
                    when: None,
                }]],
                jvm_descriptor: SmolStr::new("(Lp/Outer$Inner;)Ljava/lang/Object;"),
                kotlin_only: false,
                kotlin_info: None,
                java_annotations: Vec::new(),
                deprecation: Deprecation::ForRemoval,
                preview: PreviewApi::Reflective,
                restricted: true,
                polymorphic_signature: true,
            },
            MemberStub {
                name: SmolStr::new("prop"),
                kind: MemberKind::Property {
                    is_static: true,
                    is_var: true,
                    is_const: false,
                    is_lateinit: true,
                    getter: Some(SmolStr::new("getProp")),
                    setter: Some(SmolStr::new("setProp")),
                    backing_field: Some(SmolStr::new("prop")),
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: SmolStr::new("<init>"),
                kind: MemberKind::Constructor { is_vararg: true },
                ..MemberStub::default()
            },
            MemberStub {
                name: SmolStr::new("flag"),
                kind: MemberKind::Field {
                    is_static: false,
                    is_volatile: true,
                },
                ..MemberStub::default()
            },
            MemberStub {
                name: SmolStr::new("A"),
                kind: MemberKind::EnumConstant,
                ..MemberStub::default()
            },
        ],
        ambiguous_kotlin_function_members: vec![0],
        nullability_default: Nullability::NonNull,
        nullability_scope_annotations: vec![SmolStr::new("org.jspecify.annotations.NullMarked")],
        kotlin_info: Some(KotlinClassInfo {
            kind: KotlinClassKind::Interface,
            container: 1,
            metadata_version: [2, 1, 0],
            extra_int: 0x30,
            package_name: Some(SmolStr::new("p.kt")),
            module_name: Some(SmolStr::new("mod")),
            hidden_api_since: Some((2, 0, 0)),
            companion_object_name: Some(SmolStr::new("Companion")),
            ..KotlinClassInfo::default()
        }),
        source_file: Some("Outer.java".to_string()),
        deprecation: Deprecation::Deprecated,
        value_based: true,
        preview: PreviewApi::Preview,
        profile: Some(2),
        documented: true,
        annotation_targets: Some(vec![SmolStr::new("TYPE"), SmolStr::new("METHOD")]),
        class_annotations: vec![SmolStr::new("p.Ann")],
        java_annotations: Vec::new(),
        safe_varargs_members: vec![0],
        is_anonymous: false,
        requires_identity: RequiresIdentity {
            type_params: vec![0],
            params: vec![(0, 0)],
            method_type_params: vec![(0, 0)],
        },
        read_notes: ReadNotes {
            major: 69,
            minor: ReadNotes::PREVIEW_MINOR,
            future_attributes: vec![SmolStr::new("FutureAttr")],
            invalid_utf8: true,
            annotation_enum_constants: vec![AnnotationEnumConstant {
                annotation: Some(SmolStr::new("p.Ann")),
                enum_class: SmolStr::new("p.Mode"),
                constant: SmolStr::new("FAST"),
            }],
            annotation_types: vec![SmolStr::new("p.Ann")],
            retention: Some(SmolStr::new("RUNTIME")),
        },
        processor_support: ProcessorSupport {
            source_version: Some(SmolStr::new("RELEASE_21")),
            annotation_types: Some(vec![SmolStr::new("*")]),
            options: Some(vec![SmolStr::new("opt")]),
        },
        constant_name: Some(SmolStr::new("my-plugin")),
        member_classes: vec![SmolStr::new("Child")],
    };

    // A Java declaration carries the argument-bearing annotations directly
    // in the stub. A Kotlin declaration retains them in Kotlin metadata.
    let mut java_stub = stub.clone();
    java_stub.kotlin_info = None;
    java_stub.java_annotations = vec![KotlinAnnotation {
        class: SmolStr::new("p.Ann"),
        arguments: vec![(
            SmolStr::new("mode"),
            KotlinAnnotationValue::Enum {
                class: SmolStr::new("p.Mode"),
                entry: SmolStr::new("FAST"),
            },
        )],
    }];
    java_stub.members[0].java_annotations = vec![KotlinAnnotation {
        class: SmolStr::new("p.MethodAnn"),
        arguments: vec![(
            SmolStr::new("value"),
            KotlinAnnotationValue::Array(vec![
                KotlinAnnotationValue::Class {
                    class: SmolStr::new("p.Outer$Inner"),
                    array_dimensions: 1,
                },
                KotlinAnnotationValue::Annotation(Box::new(KotlinAnnotation {
                    class: SmolStr::new("p.NestedAnn"),
                    arguments: vec![(
                        SmolStr::new("value"),
                        KotlinAnnotationValue::String(SmolStr::new("nested")),
                    )],
                })),
            ]),
        )],
    }];
    for stub in [stub, java_stub] {
        let archived = rkyv::to_bytes::<rkyv::rancor::Error>(&stub).expect("rkyv serialize");
        let decoded: ClassStub = rkyv::from_bytes::<ClassStub, rkyv::rancor::Error>(&archived)
            .expect("rkyv deserialize");
        assert_eq!(decoded, stub);

        let json = serde_json::to_string(&stub).expect("serde serialize");
        let from_json: ClassStub = serde_json::from_str(&json).expect("serde deserialize");
        assert_eq!(from_json, stub);
    }
}
