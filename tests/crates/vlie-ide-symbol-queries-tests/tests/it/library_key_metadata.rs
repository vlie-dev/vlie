// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinClassifier, KotlinConstructor, KotlinFunction,
    KotlinMemberInfo, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
    KotlinPropertyRole, KotlinType, KotlinTypeParameter, KotlinTypeProjection,
    KotlinValueParameter, KotlinVariance, KotlinVisibility,
};
use vlie_binary_declarations::{
    ClassStub, MemberKind, MemberNullability, MemberSignature, MemberStub, TypeArg, TypeParam,
    TypeRef,
};
use vlie_ide_symbol_queries::symbol::library_key::keys;

fn signature(name: &str, desc: &str) -> JvmMemberSignature {
    JvmMemberSignature {
        name: name.into(),
        desc: desc.into(),
    }
}

fn parameter(name: &str, ty: KotlinType) -> KotlinValueParameter {
    KotlinValueParameter {
        name: name.into(),
        ty,
        vararg_element_type: None,
        declares_default: false,
        crossinline: false,
        noinline: false,
        annotations: Vec::new(),
    }
}

fn property(name: &str, ty: KotlinType, jvm: JvmPropertySignature) -> KotlinProperty {
    KotlinProperty {
        name: name.into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: ty,
        getter: None,
        setter: None,
        setter_parameter: None,
        getter_contract: None,
        jvm,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn property_stub(
    name: &str,
    ty: KotlinType,
    jvm: JvmPropertySignature,
    getter: Option<&str>,
    setter: Option<&str>,
    field: Option<&str>,
) -> MemberStub {
    MemberStub {
        name: name.into(),
        kind: MemberKind::Property {
            is_static: false,
            is_var: setter.is_some(),
            is_const: false,
            is_lateinit: false,
            getter: getter.map(Into::into),
            setter: setter.map(Into::into),
            backing_field: field.map(Into::into),
        },
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(property(
            name, ty, jvm,
        )))),
        ..Default::default()
    }
}

fn part(property: &str, name: &str, descriptor: &str, role: KotlinPropertyRole) -> MemberStub {
    MemberStub {
        name: name.into(),
        jvm_descriptor: descriptor.into(),
        kotlin_info: Some(KotlinMemberInfo::PropertyPart {
            property: property.into(),
            role,
        }),
        ..Default::default()
    }
}

fn function(name: &str, params: Vec<KotlinValueParameter>, ret: KotlinType) -> KotlinFunction {
    KotlinFunction {
        name: name.into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers(0),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: params,
        return_type: ret,
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn function_stub(function: KotlinFunction) -> MemberStub {
    MemberStub {
        name: function.name.clone(),
        kotlin_info: Some(KotlinMemberInfo::Function(Box::new(function))),
        ..Default::default()
    }
}

fn variable(id: u32) -> KotlinType {
    KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id,
            name: format!("T{id}").into(),
        },
        ..KotlinType::class("kotlin.Any")
    }
}

fn type_parameter(id: u32, bound: KotlinType) -> KotlinTypeParameter {
    KotlinTypeParameter {
        id,
        name: format!("T{id}").into(),
        variance: KotlinVariance::Invariant,
        reified: false,
        upper_bounds: vec![bound],
        annotations: Vec::new(),
    }
}

fn key(stub: &ClassStub, owner: &str, index: u32) -> (String, Option<String>) {
    let (key, usage) = keys(stub, owner, index).unwrap();
    (key.to_string(), usage.map(|usage| usage.to_string()))
}

#[test]
fn matching_property_accessor_signatures_share_the_getter_usage_identity() {
    let property = property_stub(
        "size",
        KotlinType::class("kotlin.Int"),
        JvmPropertySignature {
            getter: Some(signature("getSize", "()I")),
            setter: Some(signature("setSize", "(I)V")),
            field: Some(signature("size", "I")),
            ..Default::default()
        },
        Some("getSize"),
        Some("setSize"),
        Some("size"),
    );
    let stub = ClassStub {
        fqn: "p.Box".into(),
        members: vec![
            property,
            part("size", "getSize", "()I", KotlinPropertyRole::Getter),
            part("size", "setSize", "(I)V", KotlinPropertyRole::Setter),
            part("size", "size", "I", KotlinPropertyRole::BackingField),
            part("size", "getSize", "()J", KotlinPropertyRole::Getter),
        ],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0),
        (
            "p/Box#size:property:getSize:()I".into(),
            Some("p/Box#getSize:()I".into())
        )
    );
    assert_eq!(key(&stub, "p/Box", 1), ("p/Box#getSize:()I".into(), None));
    assert_eq!(
        key(&stub, "p/Box", 2),
        (
            "p/Box#setSize:(I)V".into(),
            Some("p/Box#getSize:()I".into())
        )
    );
    assert_eq!(
        key(&stub, "p/Box", 3),
        ("p/Box#size:I".into(), Some("p/Box#getSize:()I".into()))
    );
    assert_eq!(key(&stub, "p/Box", 4), ("p/Box#getSize:()J".into(), None));
    assert!(keys(&stub, "p/Box", 5).is_none());
}

#[test]
fn linked_accessors_need_a_unique_descriptor_before_sharing_an_identity() {
    let property = property_stub(
        "size",
        KotlinType::class("kotlin.Int"),
        JvmPropertySignature::default(),
        Some("getSize"),
        None,
        None,
    );
    let mut stub = ClassStub {
        fqn: "p.Box".into(),
        members: vec![
            property,
            part("size", "getSize", "()I", KotlinPropertyRole::Getter),
        ],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0).1.as_deref(),
        Some("p/Box#getSize:()I")
    );
    stub.members
        .push(part("size", "getSize", "()J", KotlinPropertyRole::Getter));
    let ambiguous = key(&stub, "p/Box", 0);
    assert_eq!(ambiguous.0, "p/Box#size:property:()I");
    assert!(ambiguous.1.is_none());
    assert_eq!(
        key(&stub, "p/Box", 1).1.as_deref(),
        Some(ambiguous.0.as_str())
    );
}

#[test]
fn kotlin_builtin_members_map_to_jvm_special_names_without_losing_archive_keys() {
    for (owner, name, descriptor, expected) in [
        (
            "kotlin/String",
            "get",
            "(I)C",
            "java/lang/String#charAt:(I)C",
        ),
        (
            "kotlin/CharSequence",
            "get",
            "(I)C",
            "java/lang/CharSequence#charAt:(I)C",
        ),
        (
            "kotlin/collections/MutableList",
            "removeAt",
            "(I)Ljava/lang/Object;",
            "java/util/List#remove:(I)Ljava/lang/Object;",
        ),
        (
            "kotlin/Number",
            "toByte",
            "()B",
            "java/lang/Number#byteValue:()B",
        ),
        (
            "kotlin/Number",
            "toShort",
            "()S",
            "java/lang/Number#shortValue:()S",
        ),
        (
            "kotlin/Number",
            "toInt",
            "()I",
            "java/lang/Number#intValue:()I",
        ),
        (
            "kotlin/Number",
            "toLong",
            "()J",
            "java/lang/Number#longValue:()J",
        ),
        (
            "kotlin/Number",
            "toFloat",
            "()F",
            "java/lang/Number#floatValue:()F",
        ),
        (
            "kotlin/Number",
            "toDouble",
            "()D",
            "java/lang/Number#doubleValue:()D",
        ),
    ] {
        let stub = ClassStub {
            members: vec![MemberStub {
                name: name.into(),
                jvm_descriptor: descriptor.into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let (actual, usage) = key(&stub, owner, 0);
        assert_eq!(actual, format!("{owner}#{name}:{descriptor}"));
        assert_eq!(usage.as_deref(), Some(expected), "{owner}#{name}");
    }
}

#[test]
fn builtin_map_properties_choose_jvm_key_and_entry_set_names() {
    for (owner, name, expected) in [
        (
            "kotlin/collections/Map$Entry",
            "key",
            "java/util/Map$Entry#getKey:()Ljava/lang/Object;",
        ),
        (
            "kotlin/collections/Map$Entry",
            "value",
            "java/util/Map$Entry#getValue:()Ljava/lang/Object;",
        ),
        (
            "kotlin/collections/Map",
            "keys",
            "java/util/Map#keySet:()Ljava/lang/Object;",
        ),
        (
            "kotlin/collections/Map",
            "entries",
            "java/util/Map#entrySet:()Ljava/lang/Object;",
        ),
    ] {
        let property = property_stub(
            name,
            KotlinType::class("kotlin.Any"),
            JvmPropertySignature::default(),
            None,
            None,
            None,
        );
        let stub = ClassStub {
            members: vec![property],
            ..Default::default()
        };
        let (archive, usage) = key(&stub, owner, 0);
        assert!(archive.starts_with(&format!("{owner}#{name}:property:")));
        assert_eq!(usage.as_deref(), Some(expected));
    }
}

#[test]
fn inline_metadata_names_preserve_both_kotlin_and_jvm_identities() {
    let mut function = function(
        "sourceName",
        vec![parameter("value", KotlinType::class("kotlin.Int"))],
        KotlinType::class("kotlin.Unit"),
    );
    function.jvm_signature = Some(signature("jvmName", "(I)V"));
    let mut stub = ClassStub {
        members: vec![function_stub(function)],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0),
        (
            "p/Box#sourceName:metadata:jvmName:(I)V".into(),
            Some("p/Box#jvmName:(I)V".into())
        )
    );
    stub.members[0].jvm_descriptor = "(J)V".into();
    assert_eq!(
        key(&stub, "p/Box", 0),
        ("p/Box#sourceName:(J)V".into(), None)
    );
}

#[test]
fn metadata_erasure_uses_member_bounds_and_boxes_array_elements() {
    let mut array = KotlinType::class("kotlin.Array");
    array.arguments.push(KotlinTypeProjection::Type {
        variance: KotlinVariance::Out,
        ty: KotlinType::class("kotlin.Int"),
    });
    let mut unknown_array = KotlinType::class("kotlin.Array");
    unknown_array.arguments.push(KotlinTypeProjection::Type {
        variance: KotlinVariance::In,
        ty: KotlinType::class("kotlin.Int"),
    });
    let mut function = function(
        "take",
        vec![
            parameter("bound", variable(1)),
            parameter("array", array),
            parameter("unknown", unknown_array),
        ],
        KotlinType::class("kotlin.Unit"),
    );
    function.type_parameters = vec![type_parameter(1, KotlinType::class("p.Bound"))];
    function.context_receivers = vec![KotlinType::class("kotlin.Long")];
    function.receiver = Some(KotlinType::class("p.Receiver"));
    let stub = ClassStub {
        members: vec![function_stub(function)],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0).0,
        "p/Box#take:(JLp/Receiver;Lp/Bound;[Ljava/lang/Integer;[Ljava/lang/Object;)V"
    );
}

#[test]
fn metadata_type_variable_cycles_and_missing_parameters_erase_to_object() {
    let mut function = function(
        "take",
        vec![
            parameter("cyclic", variable(1)),
            parameter("unbound", variable(3)),
        ],
        KotlinType::class("kotlin.Unit"),
    );
    function.type_parameters = vec![
        type_parameter(1, variable(2)),
        type_parameter(2, variable(1)),
    ];
    let stub = ClassStub {
        members: vec![function_stub(function)],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0).0,
        "p/Box#take:(Ljava/lang/Object;Ljava/lang/Object;)V"
    );
}

#[test]
fn metadata_suspending_function_and_constructor_parameters_have_jvm_shapes() {
    let mut suspended = function(
        "load",
        vec![parameter("value", KotlinType::class("kotlin.Int"))],
        KotlinType::class("kotlin.String"),
    );
    suspended.modifiers = KotlinModifiers(0).with(KotlinModifiers::SUSPEND, true);
    let ctor = MemberStub {
        name: "<init>".into(),
        kind: MemberKind::Constructor { is_vararg: false },
        kotlin_info: Some(KotlinMemberInfo::Constructor(Box::new(KotlinConstructor {
            visibility: KotlinVisibility::Public,
            is_secondary: false,
            value_parameters: vec![parameter("value", KotlinType::class("kotlin.IntArray"))],
            jvm_signature: None,
            annotations: Vec::new(),
            hidden_api_since: None,
        }))),
        ..Default::default()
    };
    let stub = ClassStub {
        members: vec![function_stub(suspended), ctor],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0).0,
        "p/Box#load:(ILkotlin/coroutines/Continuation;)Ljava/lang/Object;"
    );
    assert_eq!(key(&stub, "p/Box", 1).0, "p/Box#<init>:([I)V");
}

#[test]
fn jvm_signature_fallback_handles_generic_arrays_and_bound_chains() {
    let member = MemberStub {
        name: "take".into(),
        param_nullability: vec![MemberNullability::Nullable],
        signature: MemberSignature {
            type_params: vec![
                TypeParam {
                    name: "X".into(),
                    bounds: vec![TypeRef::TypeVariable("Y".into())],
                },
                TypeParam {
                    name: "Y".into(),
                    bounds: vec![TypeRef::Single("p.Bound".into())],
                },
            ],
            param_types: vec![
                TypeRef::Single("kotlin.Int".into()),
                TypeRef::Array {
                    inner: Box::new(TypeRef::TypeVariable("X".into())),
                    dims: 2,
                },
                TypeRef::generic(
                    "kotlin.Array",
                    vec![TypeArg::Type(TypeRef::Single("kotlin.Int".into()))],
                ),
            ],
            return_type: Some(TypeRef::Single("kotlin.Unit".into())),
            ..Default::default()
        },
        ..Default::default()
    };
    let stub = ClassStub {
        members: vec![member],
        ..Default::default()
    };
    assert_eq!(
        key(&stub, "p/Box", 0).0,
        "p/Box#take:(Ljava/lang/Integer;[[Lp/Bound;[Ljava/lang/Integer;)V"
    );
}
