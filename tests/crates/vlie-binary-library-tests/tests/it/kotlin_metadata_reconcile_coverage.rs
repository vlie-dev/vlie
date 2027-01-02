// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::class_stub::{
    ClassStub, Deprecation, MemberKind, MemberNullability, MemberSignature, MemberStub, TypeRef,
    Visibility,
};
use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinConstructor, KotlinFunction,
    KotlinMemberInfo, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
    KotlinPropertyRole, KotlinType, KotlinValueParameter, KotlinVisibility,
};
use vlie_metadata_kotlin::kotlin_metadata::DiscardedJvmMethod;
use vlie_metadata_kotlin::kotlin_metadata::descriptors::RelocationMap;
use vlie_metadata_kotlin::kotlin_metadata::reconcile::{
    enrich_constructors_with_relocations, enrich_members_with_relocations,
};

fn make_method(name: &str, desc: &str, params: Vec<TypeRef>, is_static: bool) -> MemberStub {
    MemberStub {
        name: SmolStr::new(name),
        kind: MemberKind::Method {
            is_static,
            is_default: false,
            is_vararg: false,
        },
        visibility: Visibility::Public,
        jvm_descriptor: SmolStr::new(desc),
        signature: MemberSignature {
            param_types: params,
            return_type: Some(TypeRef::simple("void")),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    }
}

fn make_function(name: &str, desc: Option<&str>, params: Vec<KotlinType>) -> KotlinFunction {
    KotlinFunction {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: params
            .into_iter()
            .enumerate()
            .map(|(i, ty)| KotlinValueParameter {
                name: SmolStr::from(format!("p{i}")),
                ty,
                vararg_element_type: None,
                declares_default: false,
                crossinline: false,
                noinline: false,
                annotations: Vec::new(),
            })
            .collect(),
        return_type: KotlinType::class("kotlin.Unit"),
        contract: None,
        jvm_signature: desc.map(|d| JvmMemberSignature {
            name: SmolStr::new(name),
            desc: SmolStr::new(d),
        }),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn make_property(name: &str, ty: KotlinType, is_var: bool) -> KotlinProperty {
    KotlinProperty {
        name: SmolStr::new(name),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default().with(KotlinModifiers::VAR, is_var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: ty,
        getter: None,
        getter_contract: None,
        setter: None,
        setter_parameter: None,
        jvm: JvmPropertySignature::default(),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

#[test]
fn descriptor_parser_rejects_malformed_and_oversized_inputs() {
    let mut relocations = RelocationMap::default();
    // Valid boundary: 255 parameters and JDK vs non-JDK shapes.
    let params_255 = format!("({})V", "I".repeat(255));
    let parsed_255 = relocations
        .method(&SmolStr::new(&params_255))
        .expect("255 params is the JVM maximum");
    assert_eq!(parsed_255.arity, 255);

    let params_256 = format!("({})V", "I".repeat(256));
    assert!(relocations.method(&SmolStr::new(&params_256)).is_none());

    // Over u16::MAX bytes.
    let oversized = format!("(L{};)V", "a".repeat(usize::from(u16::MAX)));
    assert!(relocations.method(&SmolStr::new(&oversized)).is_none());

    // Regression: void arrays, void parameters, empty class names, trailing bytes, unknown tags.
    for invalid in [
        "([V)V", "()[V", "(V)V", "(L;)V", "()L;", "([L;)V", "()Iextra", "()", "I", "(Q)V", "([Q)V",
        "(La/B)V",
    ] {
        assert!(
            relocations.method(&SmolStr::new(invalid)).is_none(),
            "descriptor {invalid:?} must be rejected"
        );
    }

    // JDK packages stay pinned in shape while non-JDK packages strip to simple class name.
    let jdk = relocations
        .method(&SmolStr::new("(Ljava/lang/String;Lcom/acme/Foo;)V"))
        .expect("valid descriptor");
    assert_eq!(jdk.arity, 2);
    assert_eq!(jdk.shape, "Ljava/lang/String;LFoo;)V");
}

#[test]
fn value_class_impl_reconciliation_and_zero_param_guard() {
    // 1. Value class with static `toString-impl(I)Ljava/lang/String;` AND instance override `toString()Ljava/lang/String;`.
    let mut stub = ClassStub::new(SmolStr::new("p.InlineInt"));
    stub.members.push(make_method(
        "toString-impl",
        "(I)Ljava/lang/String;",
        vec![TypeRef::simple("int")],
        true,
    ));
    stub.members.push(make_method(
        "toString",
        "()Ljava/lang/String;",
        Vec::new(),
        false,
    ));
    let mut func = make_function("toString", None, Vec::new());
    func.return_type = KotlinType::class("kotlin.String");
    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(
        &mut stub,
        vec![func],
        Vec::new(),
        false,
        &[],
        &mut relocations,
    );
    // Links the instance override rather than duplicating a kotlin_only method.
    assert_eq!(stub.members.len(), 2);
    assert!(stub.members[0].kotlin_info.is_none());
    assert!(stub.members[1].kotlin_info.is_some());
    assert!(!stub.members[1].kotlin_only);

    // 2. Malformed `-impl` descriptors (`()V` and `([)V`) must NOT produce a
    //    bogus `(V` descriptor that links onto a synthetic method carrying `(V`.
    //    Give the bogus `(V` methods a non-matching arity (`[int]`) so only
    //    `unboxed_member_signature`'s exact descriptor lookup could ever link them.
    let mut bad_stub = ClassStub::new(SmolStr::new("p.BadInline"));
    bad_stub
        .members
        .push(make_method("f-impl", "()V", Vec::new(), true));
    bad_stub
        .members
        .push(make_method("f", "(V", vec![TypeRef::simple("int")], false));
    bad_stub
        .members
        .push(make_method("g-impl", "([)V", Vec::new(), true));
    bad_stub
        .members
        .push(make_method("g", "(V", vec![TypeRef::simple("int")], false));
    let mut bad_f = make_function("f", None, Vec::new());
    bad_f.jvm_signature = Some(JvmMemberSignature {
        name: SmolStr::new("f-impl"),
        desc: SmolStr::new("()V"),
    });
    let mut bad_g = make_function("g", None, Vec::new());
    bad_g.jvm_signature = Some(JvmMemberSignature {
        name: SmolStr::new("g-impl"),
        desc: SmolStr::new("([)V"),
    });
    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(
        &mut bad_stub,
        vec![bad_f, bad_g],
        Vec::new(),
        false,
        &[],
        &mut relocations,
    );
    assert!(
        bad_stub.members[1].kotlin_info.is_none(),
        "0-param f-impl must not link to bogus `(V` method"
    );
    assert!(
        bad_stub.members[3].kotlin_info.is_none(),
        "malformed `([)V` g-impl must not link to bogus `(V` method"
    );
    assert!(
        bad_stub
            .members
            .iter()
            .any(|m| m.name == "f" && m.kotlin_only)
    );
    assert!(
        bad_stub
            .members
            .iter()
            .any(|m| m.name == "g" && m.kotlin_only)
    );
}

#[test]
fn extension_property_does_not_steal_backing_field_and_keeps_setter_receiver_nullability() {
    let mut stub = ClassStub::new(SmolStr::new("p.Holder"));
    // Backing field belonging to regular member property `tag`.
    stub.members.push(MemberStub {
        name: SmolStr::new("tag"),
        kind: MemberKind::Field {
            is_static: false,
            is_volatile: false,
        },
        jvm_descriptor: SmolStr::new("Ljava/lang/String;"),
        signature: MemberSignature {
            return_type: Some(TypeRef::simple("java.lang.String")),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    });
    // Contextual extension property getter `getTag(Ctx? ctx, String receiver): String?`
    // and setter `setTag(Ctx? ctx, String receiver, String? value): void`.
    stub.members.push(make_method(
        "getTag",
        "(Lp/Ctx;Ljava/lang/String;)Ljava/lang/String;",
        vec![
            TypeRef::simple("p.Ctx"),
            TypeRef::simple("java.lang.String"),
        ],
        false,
    ));
    stub.members.push(make_method(
        "setTag",
        "(Lp/Ctx;Ljava/lang/String;Ljava/lang/String;)V",
        vec![
            TypeRef::simple("p.Ctx"),
            TypeRef::simple("java.lang.String"),
            TypeRef::simple("java.lang.String"),
        ],
        false,
    ));

    let nullable_ctx = KotlinType {
        nullable: true,
        ..KotlinType::class("p.Ctx")
    };
    let nullable_str = KotlinType {
        nullable: true,
        ..KotlinType::class("kotlin.String")
    };
    let mut ext_prop = make_property("tag", nullable_str, true);
    ext_prop.context_receivers = vec![nullable_ctx];
    ext_prop.receiver = Some(KotlinType::class("kotlin.String"));
    ext_prop.getter = Some(KotlinAccessor {
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        is_not_default: true,
        is_external: false,
        is_inline: false,
        annotations: Vec::new(),
    });
    ext_prop.jvm.getter = Some(JvmMemberSignature {
        name: SmolStr::new("getTag"),
        desc: SmolStr::new("(Lp/Ctx;Ljava/lang/String;)Ljava/lang/String;"),
    });
    ext_prop.setter = Some(KotlinAccessor {
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        is_not_default: true,
        is_external: false,
        is_inline: false,
        annotations: Vec::new(),
    });
    ext_prop.jvm.setter = Some(JvmMemberSignature {
        name: SmolStr::new("setTag"),
        desc: SmolStr::new("(Lp/Ctx;Ljava/lang/String;Ljava/lang/String;)V"),
    });

    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(
        &mut stub,
        Vec::new(),
        vec![ext_prop],
        false,
        &[],
        &mut relocations,
    );

    // Backing field `tag` stays unclaimed (extension properties never own a backing field).
    assert!(stub.members[0].kotlin_info.is_none());
    // Getter preserves return nullability AND leading context/receiver parameter nullabilities.
    assert_eq!(stub.members[1].nullability, MemberNullability::Nullable);
    assert_eq!(
        stub.members[1].param_nullability,
        vec![MemberNullability::Nullable, MemberNullability::NonNull]
    );
    // Setter preserves context, receiver, and value parameter nullabilities.
    assert_eq!(
        stub.members[2].param_nullability,
        vec![
            MemberNullability::Nullable,
            MemberNullability::NonNull,
            MemberNullability::Nullable,
        ]
    );
    assert!(matches!(
        &stub.members[2].kotlin_info,
        Some(KotlinMemberInfo::PropertyPart {
            property,
            role: KotlinPropertyRole::Setter
        }) if property == "tag"
    ));
}

#[test]
fn no_descriptor_fallback_respects_arity_and_const_val_copies_field_deprecation() {
    let mut stub = ClassStub::new(SmolStr::new("p.Mixed"));
    // Two descriptor-less members with different arities (0 and 2).
    stub.members.push(make_method("op", "", Vec::new(), false));
    stub.members.push(make_method(
        "op",
        "",
        vec![TypeRef::simple("int"), TypeRef::simple("int")],
        false,
    ));
    // Static deprecated `const val` backing field with no getter.
    stub.members.push(MemberStub {
        name: SmolStr::new("VERSION"),
        kind: MemberKind::Field {
            is_static: true,
            is_volatile: false,
        },
        jvm_descriptor: SmolStr::new("I"),
        signature: MemberSignature {
            return_type: Some(TypeRef::simple("int")),
            ..MemberSignature::default()
        },
        deprecation: Deprecation::Deprecated,
        ..MemberStub::default()
    });

    let func = make_function(
        "op",
        Some("(II)V"),
        vec![
            KotlinType::class("kotlin.Int"),
            KotlinType::class("kotlin.Int"),
        ],
    );
    let mut const_prop = make_property("VERSION", KotlinType::class("kotlin.Int"), false);
    const_prop.modifiers = const_prop.modifiers.with(KotlinModifiers::CONST, true);

    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(
        &mut stub,
        vec![func],
        vec![const_prop],
        false,
        &[],
        &mut relocations,
    );

    // Arity-0 member stays untouched; arity-2 member is uniquely matched.
    assert!(stub.members[0].kotlin_info.is_none());
    assert!(stub.members[1].kotlin_info.is_some());

    // `const val` inherits static, return_type, and deprecation from backing field.
    let prop_member = stub
        .members
        .iter()
        .find(|m| matches!(m.kind, MemberKind::Property { .. }))
        .expect("property member");
    assert_eq!(prop_member.deprecation, Deprecation::Deprecated);
    assert_eq!(
        prop_member.signature.return_type,
        Some(TypeRef::simple("int"))
    );
    assert!(matches!(
        prop_member.kind,
        MemberKind::Property {
            is_static: true,
            is_const: true,
            getter: None,
            backing_field: Some(_),
            ..
        }
    ));
}

#[test]
fn constructor_fallback_synthesizes_metadata_ctor_only_when_class_file_has_none() {
    let mut stub = ClassStub::new(SmolStr::new("p.OnlyMetaCtor"));
    let ctor = KotlinConstructor {
        visibility: KotlinVisibility::Internal,
        is_secondary: false,
        value_parameters: vec![KotlinValueParameter {
            name: SmolStr::new("x"),
            ty: KotlinType::class("kotlin.Int"),
            vararg_element_type: None,
            declares_default: false,
            crossinline: false,
            noinline: false,
            annotations: Vec::new(),
        }],
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    let mut relocations = RelocationMap::default();
    enrich_constructors_with_relocations(&mut stub, vec![ctor], &mut relocations);
    assert_eq!(stub.members.len(), 1);
    assert_eq!(stub.members[0].name, "<init>");
    assert_eq!(stub.members[0].visibility, Visibility::Internal);
    assert!(
        stub.members[0]
            .kotlin_info
            .as_ref()
            .and_then(|k| k.constructor())
            .is_some()
    );
}

#[test]
fn discarded_method_without_kotlin_deprecation_is_not_resurrected_and_ambiguous_set_prunes() {
    let mut stub = ClassStub::new(SmolStr::new("p.Discarded"));
    stub.members.push(make_method(
        "f",
        "(Lp/A;)V",
        vec![TypeRef::simple("p.A")],
        false,
    ));
    stub.members.push(make_method(
        "f",
        "(Lp/B;)V",
        vec![TypeRef::simple("p.B")],
        false,
    ));
    // Discarded deprecated JVM method WITHOUT `@kotlin.Deprecated` annotation.
    let discarded = [DiscardedJvmMethod {
        name: SmolStr::new("gone"),
        jvm_descriptor: SmolStr::new("()V"),
        deprecated: true,
        annotations: Vec::new(),
    }];
    // `ambig` has no descriptor (matches both `f` overloads -> ambiguous {0, 1}),
    // then property `prop` claims index 0 via its getter `f(Lp/A;)V`,
    // pruning 0 out of `ambiguous_kotlin_function_members` and leaving `[1]`!
    let ambig = make_function("f", None, vec![KotlinType::class("kotlin.Any")]);
    let gone = make_function("gone", Some("()V"), Vec::new());
    let mut prop = make_property("prop", KotlinType::class("kotlin.Unit"), false);
    prop.receiver = Some(KotlinType::class("p.A"));
    prop.getter = Some(KotlinAccessor {
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        is_not_default: true,
        is_external: false,
        is_inline: false,
        annotations: Vec::new(),
    });
    prop.jvm.getter = Some(JvmMemberSignature {
        name: SmolStr::new("f"),
        desc: SmolStr::new("(Lp/A;)V"),
    });

    let mut relocations = RelocationMap::default();
    enrich_members_with_relocations(
        &mut stub,
        vec![ambig, gone],
        vec![prop],
        false,
        &discarded,
        &mut relocations,
    );
    assert!(
        !stub.members.iter().any(|m| m.name == "gone"),
        "bare JVM @Deprecated without Kotlin @Deprecated must not be resurrected"
    );
    assert_eq!(stub.ambiguous_kotlin_function_members, vec![1]);
}

#[test]
fn kotlin_module_checks_version_limits_flags_and_merge_boundaries() {
    use vlie_metadata_kotlin::kotlin_module::{
        ModuleMappings, parse_kotlin_module, parse_kotlin_module_with_budget,
    };
    use vlie_metadata_kotlin::kotlin_proto::ProtoError;

    let varint = |mut value: u64, out: &mut Vec<u8>| loop {
        let mut byte = (value & 0x7f) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    };
    let field_varint = |field: u32, value: u64, out: &mut Vec<u8>| {
        varint(u64::from(field) << 3, out);
        varint(value, out);
    };
    let field_bytes = |field: u32, data: &[u8], out: &mut Vec<u8>| {
        varint((u64::from(field) << 3) | 2, out);
        varint(data.len() as u64, out);
        out.extend_from_slice(data);
    };
    let field_str = |field: u32, s: &str, out: &mut Vec<u8>| field_bytes(field, s.as_bytes(), out);

    // 1. Version word count > 16 fails with `TooDeep`.
    let mut too_many = Vec::new();
    too_many.extend_from_slice(&17u32.to_be_bytes());
    too_many.resize(4 + 17 * 4, 0);
    assert!(matches!(
        parse_kotlin_module(&too_many),
        Err(ProtoError::TooDeep)
    ));

    // 2. Version >= 1.4 requires the 4-byte flags word; truncating it fails.
    let mut truncated_flags = Vec::new();
    truncated_flags.extend_from_slice(&2u32.to_be_bytes());
    truncated_flags.extend_from_slice(&1u32.to_be_bytes());
    truncated_flags.extend_from_slice(&4u32.to_be_bytes());
    assert!(matches!(
        parse_kotlin_module(&truncated_flags),
        Err(ProtoError::Truncated)
    ));

    // 3. Single-word version `[2]` also reads the flags word.
    let mut v2_single = Vec::new();
    v2_single.extend_from_slice(&1u32.to_be_bytes());
    v2_single.extend_from_slice(&2u32.to_be_bytes());
    v2_single.extend_from_slice(&0u32.to_be_bytes());
    let parsed_v2 = parse_kotlin_module(&v2_single).expect("valid v2 module");
    assert_eq!(parsed_v2.version, vec![2]);
    assert!(parsed_v2.facade_classes("absent.pkg").is_empty());

    // 4. Empty `ModuleMappings` finishes as `None`.
    assert!(ModuleMappings::default().finish().is_none());

    // 5. Two parts sharing one multifile facade deduplicate the facade in `facade_classes`.
    let mut part_msg = Vec::new();
    field_str(1, "p", &mut part_msg);
    field_str(2, "Part1", &mut part_msg);
    field_str(2, "Part2", &mut part_msg);
    field_varint(3, 1, &mut part_msg);
    field_varint(3, 1, &mut part_msg);
    field_str(4, "MultiKt", &mut part_msg);
    field_varint(99, 123, &mut part_msg);

    let mut module_body = Vec::new();
    field_bytes(1, &part_msg, &mut module_body);
    field_varint(99, 456, &mut module_body);

    let mut full = Vec::new();
    full.extend_from_slice(&3u32.to_be_bytes());
    full.extend_from_slice(&1u32.to_be_bytes());
    full.extend_from_slice(&1u32.to_be_bytes());
    full.extend_from_slice(&0u32.to_be_bytes());
    full.extend_from_slice(&module_body);

    let mapping = parse_kotlin_module(&full).expect("valid pre-1.4 module");
    assert_eq!(
        mapping.facade_classes("p"),
        vec!["p.Part1", "p.MultiKt", "p.Part2"]
    );

    // 6. Tight budget rejects expanded package/part names.
    let mut tiny = 8;
    assert!(matches!(
        parse_kotlin_module_with_budget(&full, &mut tiny),
        Err(ProtoError::ModuleMappingTooLarge)
    ));
}
