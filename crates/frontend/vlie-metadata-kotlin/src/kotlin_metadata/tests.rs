// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::reconcile::{
    DiscardedJvmMethod, descriptor_arity, enrich_constructors, jvm_accessor_names,
};
use super::*;
use vlie_binary_declarations::class_stub::{
    MemberKind, MemberNullability, MemberSignature, MemberStub, TypeRef, Visibility,
};
use vlie_binary_declarations::kotlin_model::{
    JvmMemberSignature, JvmPropertySignature, KotlinAccessor, KotlinAnnotation,
    KotlinAnnotationValue, KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinMemberKind,
    KotlinModality, KotlinModifiers, KotlinProperty, KotlinPropertyRole, KotlinType,
    KotlinValueParameter, KotlinVisibility,
};

fn enrich_members(
    stub: &mut ClassStub,
    functions: &[KotlinFunction],
    props: &[KotlinProperty],
    package: bool,
) {
    super::reconcile::enrich_members(stub, functions, props, package, &[]);
}

#[test]
fn utf8_mode_marker_is_stripped() {
    let s = "\u{0000}\u{0008}\u{0066}".to_string();
    let bytes = decode_proto_bytes(&[s]);
    assert_eq!(bytes, vec![0x08, 0x66]);
}

#[test]
fn decode_proto_bytes_empty() {
    assert!(decode_proto_bytes(&[]).is_empty());
}

#[test]
fn a_truncated_eight_to_seven_payload_does_not_panic() {
    for len in 0..20 {
        let s: String = std::iter::repeat_n('\u{7f}', len).collect();
        let _ = decode_proto_bytes(&[s]);
    }
}

#[test]
fn class_ids_convert_to_the_stub_convention() {
    assert_eq!(
        class_id_to_stub("kotlin/collections/Map.Entry"),
        "kotlin.collections.Map$Entry"
    );
    assert_eq!(class_id_to_stub("Foo"), "Foo");
    assert_eq!(class_id_to_stub("a/B.C.D"), "a.B$C$D");
}

fn record(msg: &mut Vec<u8>, fields: &[(u32, u64)]) {
    let mut body = Vec::new();
    for (f, v) in fields {
        body.push((f << 3) as u8);
        body.push(*v as u8);
    }
    msg.push(0x0a);
    msg.push(body.len() as u8);
    msg.extend(body);
}

/// A predefined index names a core class without a pool entry, and
/// `INTERNAL_TO_CLASS_ID` turns `$` into `.`; a range repeats one record.
#[test]
fn the_jvm_name_resolver_applies_records() {
    let mut types = Vec::new();
    record(&mut types, &[(2, 8)]); // predefined kotlin/Int
    record(&mut types, &[(1, 2), (3, 1)]); // range 2, INTERNAL_TO_CLASS_ID
    let pool = vec![
        String::new(),
        "a/Outer$Inner".to_string(),
        "b/X$Y".to_string(),
    ];
    let names = JvmNames::parse(&types, &pool).unwrap();
    assert_eq!(names.class_name(0).as_deref(), Some("kotlin.Int"));
    assert_eq!(names.class_name(1).as_deref(), Some("a.Outer$Inner"));
    assert_eq!(names.class_name(2).as_deref(), Some("b.X$Y"));
    let mut transforms = Vec::new();
    record(&mut transforms, &[(4, 1), (4, 8), (5, 58), (5, 47), (3, 2)]);
    let pool2 = vec!["!La:B$C;!".to_owned()];
    let transformed = JvmNames::parse(&transforms, &pool2).unwrap();
    assert_eq!(transformed.class_name(0).as_deref(), Some("a.B$C"));
    let plain = JvmNames::parse(&[], &pool).unwrap();
    assert_eq!(plain.string(2).as_deref(), Some("b/X$Y"));
}

#[test]
fn metadata_substring_budget_counts_the_source() {
    fn varint(mut v: usize, out: &mut Vec<u8>) {
        while v >= 128 {
            out.push((v as u8) | 128);
            v >>= 7;
        }
        out.push(v as u8);
    }

    let size = 1 << 16;
    let count = MAX_RESOLVED_NAME_BYTES / size + 1;
    let mut record = vec![8];
    varint(count, &mut record);
    record.extend([32, 0, 32, 0, 50]); // substring [0, 0], literal string
    varint(size, &mut record);
    record.extend(std::iter::repeat_n(b'a', size));
    let mut types = vec![10];
    varint(record.len(), &mut types);
    types.extend(record);
    let mut data = vec![0];
    varint(types.len(), &mut data);
    data.extend(types);
    let mut nested = Vec::new();
    for i in 0..count {
        varint(i, &mut nested);
    }
    data.push(58);
    varint(nested.len(), &mut data);
    data.extend(nested);
    let meta = MetadataAnnotation {
        kind: 1,
        data1: vec![data.into_iter().map(char::from).collect()],
        ..Default::default()
    };
    assert!(matches!(
        decode_payload(&meta),
        Err(ProtoError::NamesTooLarge)
    ));
}

#[test]
fn metadata_repeated_jvm_names_share_storage() {
    let pool = vec!["com/example/".to_owned() + &"N".repeat(256)];
    let names = JvmNames::parse(&[], &pool).unwrap();
    let first = names.class_name(0).unwrap();
    let second = names.class_name(0).unwrap();
    assert_eq!(first.as_ptr(), second.as_ptr());
    let value = names.string(0).unwrap();
    assert_eq!(value.as_ptr(), names.string(0).unwrap().as_ptr());
    let names = JvmNames::parse(&[], &pool).unwrap();
    names.resolved.borrow_mut().bytes = MAX_RESOLVED_NAME_BYTES - pool[0].len();
    assert!(names.string(0).is_some());
    assert_eq!(names.class_name(0), None);
}

#[test]
fn metadata_substrings_count_utf16_code_units() {
    let mut types = Vec::new();
    record(&mut types, &[(4, 2), (4, 5)]);
    let pool = vec!["𐐀p/C!".to_string()];
    let names = JvmNames::parse(&types, &pool).unwrap();
    assert_eq!(names.class_name(0).as_deref(), Some("p.C"));
}

#[test]
fn a_hostile_range_is_rejected() {
    let mut types = vec![0x0a, 0x06, 0x08, 0xff, 0xff, 0xff, 0xff, 0x0f];
    types.truncate(8);
    let pool: Vec<String> = Vec::new();
    assert!(JvmNames::parse(&types, &pool).is_err());
}

#[test]
fn jvm_accessor_names_follow_kotlin_naming() {
    assert_eq!(jvm_accessor_names("ßeta").0, "getßeta");
    assert_eq!(jvm_accessor_names("isüber").0, "isüber");
    assert_eq!(
        jvm_accessor_names("size"),
        ("getSize".into(), "setSize".into())
    );
    assert_eq!(
        jvm_accessor_names("isOpen"),
        ("isOpen".into(), "setOpen".into())
    );
    assert_eq!(
        jvm_accessor_names("island"),
        ("getIsland".into(), "setIsland".into())
    );
}

fn method(name: &str, desc: &str, params: Vec<TypeRef>) -> MemberStub {
    MemberStub {
        name: name.into(),
        visibility: Visibility::Public,
        jvm_descriptor: desc.into(),
        signature: MemberSignature {
            param_types: params,
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    }
}

fn function(
    name: &str,
    vis: KotlinVisibility,
    desc: Option<&str>,
    params: usize,
) -> KotlinFunction {
    KotlinFunction {
        name: name.into(),
        visibility: vis,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default(),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: (0..params)
            .map(|i| KotlinValueParameter {
                name: format_smolstr!("p{i}"),
                ty: KotlinType::class("kotlin.Int"),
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
            name: name.into(),
            desc: d.into(),
        }),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

#[test]
fn metadata_overloads_parse_descriptors_once() {
    let mut stub = ClassStub::new("p.K".into());
    let mut functions = Vec::new();
    let mut discarded = Vec::new();
    for i in 0..32 {
        stub.members.push(method(
            "call",
            &format!("(Lq/T{i};)V"),
            vec![TypeRef::simple("T")],
        ));
        discarded.push(DiscardedJvmMethod {
            name: "call".into(),
            jvm_descriptor: format_smolstr!("(Lq/Hidden{i};)V"),
            deprecated: true,
            annotations: Vec::new(),
        });
        functions.push(function(
            "call",
            KotlinVisibility::Public,
            Some(&format!("(Lp/T{i};)V")),
            1,
        ));
    }
    descriptors::PARSES.set(0);
    super::reconcile::enrich_members(&mut stub, &functions, &[], false, &discarded);
    assert_eq!(stub.members.len(), functions.len());
    assert!(
        stub.members
            .iter()
            .all(|member| member.kotlin_info.is_some())
    );
    assert!(descriptors::PARSES.get() <= 3 * functions.len());
}

#[test]
fn metadata_discarded_annotations_are_linked_once() {
    let mut stub = ClassStub::new("p.K".into());
    let discarded = [DiscardedJvmMethod {
        name: "call".into(),
        jvm_descriptor: "()V".into(),
        deprecated: true,
        annotations: vec![KotlinAnnotation {
            class: "kotlin.Deprecated".into(),
            arguments: Vec::new(),
        }],
    }];
    let f = function("call", KotlinVisibility::Public, Some("()V"), 0);
    super::reconcile::enrich_members(&mut stub, &[f.clone(), f], &[], false, &discarded);
    assert_eq!(stub.members.len(), 1);
}

#[test]
fn metadata_unique_arity_records_the_structural_signature() {
    let mut stub = ClassStub::new("p.K".into());
    stub.members
        .push(method("call", "(I)V", vec![TypeRef::simple("int")]));
    let f = function("call", KotlinVisibility::Public, None, 1);
    enrich_members(&mut stub, &[f], &[], false);
    let function = stub.members[0]
        .kotlin_info
        .as_ref()
        .unwrap()
        .function()
        .unwrap();
    assert_eq!(
        function.jvm_signature.as_ref(),
        Some(&JvmMemberSignature {
            name: "call".into(),
            desc: "(I)V".into(),
        })
    );
    let mut stub = ClassStub::new("p.P".into());
    stub.members.push(method("getSize", "()I", Vec::new()));
    enrich_members(&mut stub, &[], &[property("size", false, None)], false);
    let property = stub.members[1]
        .kotlin_info
        .as_ref()
        .unwrap()
        .property()
        .unwrap();
    assert_eq!(property.jvm.getter.as_ref().unwrap().desc, "()I");
}

#[test]
fn a_default_argument_links_its_bridge() {
    let mut stub = ClassStub::new("p.K".into());
    stub.members
        .push(method("call$default", "(IILjava/lang/Object;)V", vec![]));
    let mut f = function("call", KotlinVisibility::Public, Some("(I)V"), 1);
    f.value_parameters[0].declares_default = true;
    enrich_members(&mut stub, &[f], &[], true);
    assert!(
        matches!(&stub.members[0].kotlin_info, Some(KotlinMemberInfo::DefaultBridge { of }) if of=="call")
    );
}

/// Each metadata function sets the visibility of its own overload, read
/// by its JVM descriptor: okhttp's public `start(int)` stays public beside
/// the private `start(InetSocketAddress)`.
#[test]
fn a_function_marks_its_own_overload_by_descriptor() {
    let mut stub = ClassStub::new(SmolStr::from("test.Server"));
    stub.members
        .push(method("start", "(I)V", vec![TypeRef::simple("int")]));
    stub.members.push(method(
        "start",
        "(Ljava/net/InetSocketAddress;)V",
        vec![TypeRef::simple("java.net.InetSocketAddress")],
    ));
    let functions = vec![
        function("start", KotlinVisibility::Public, Some("(I)V"), 1),
        function(
            "start",
            KotlinVisibility::Private,
            Some("(Ljava/net/InetSocketAddress;)V"),
            1,
        ),
    ];
    enrich_members(&mut stub, &functions, &[], false);
    assert_eq!(stub.members[0].visibility, Visibility::Public);
    assert_eq!(stub.members[1].visibility, Visibility::Private);
    assert_eq!(stub.members.len(), 2, "no member is added");
}

/// An `internal` function keeps Kotlin's `internal`, which the JVM
/// writes `public` under a mangled name.
#[test]
fn an_internal_function_is_internal_under_its_mangled_name() {
    let mut stub = ClassStub::new(SmolStr::from("test.Box"));
    stub.members.push(method("open$lib", "()V", Vec::new()));
    let mut f = function("open", KotlinVisibility::Internal, Some("()V"), 0);
    f.jvm_signature = Some(JvmMemberSignature {
        name: "open$lib".into(),
        desc: "()V".into(),
    });
    enrich_members(&mut stub, &[f], &[], false);
    assert_eq!(stub.members[0].visibility, Visibility::Internal);
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f)) if f.name == "open"
    ));
}

/// Two overloads of one arity with no descriptor are not guessed.
#[test]
fn ambiguous_arity_claims_nothing() {
    let mut stub = ClassStub::new(SmolStr::from("test.S"));
    stub.members
        .push(method("f", "(I)V", vec![TypeRef::simple("int")]));
    stub.members
        .push(method("f", "(J)V", vec![TypeRef::simple("long")]));
    stub.members.push(method("f", "()V", vec![]));
    stub.members
        .push(method("forwarder", "(I)V", vec![TypeRef::simple("int")]));
    enrich_members(
        &mut stub,
        &[function("f", KotlinVisibility::Internal, None, 1)],
        &[],
        true,
    );
    assert_eq!(stub.members.len(), 4);
    assert_eq!(stub.ambiguous_kotlin_function_members, vec![0, 1]);
    assert!(stub.members[0].kotlin_info.is_none());
    assert!(stub.members[1].kotlin_info.is_none());
}

/// A `DeprecationLevel.HIDDEN` overload whose JVM method was skipped as
/// `ACC_SYNTHETIC` must not claim a visible same-arity overload with a
/// different descriptor. Its metadata-only declaration keeps the annotation
/// facts for Kotlin lookup, independently of the Java member view.
#[test]
fn hidden_overload_does_not_claim_visible_sibling() {
    let mut stub = ClassStub::new(SmolStr::from("test.EventSources"));
    stub.members.push(method(
        "createFactory",
        "(Ltest/Call$Factory;)V",
        vec![TypeRef::simple("test.Call$Factory")],
    ));
    let mut hidden = function(
        "createFactory",
        KotlinVisibility::Public,
        Some("(Ltest/Client;)V"),
        1,
    );
    hidden.annotations.push(KotlinAnnotation {
        class: "kotlin.Deprecated".into(),
        arguments: vec![(
            "level".into(),
            KotlinAnnotationValue::Enum {
                class: "kotlin.DeprecationLevel".into(),
                entry: "HIDDEN".into(),
            },
        )],
    });
    let visible = function(
        "createFactory",
        KotlinVisibility::Public,
        Some("(Ltest/Call$Factory;)V"),
        1,
    );
    enrich_members(&mut stub, &[hidden, visible], &[], false);
    assert_eq!(stub.members.len(), 2);
    assert!(stub.members[1].kotlin_only);
    assert!(
        matches!(&stub.members[1].kotlin_info, Some(KotlinMemberInfo::Function(f)) if f.annotations.iter().any(|a| a.class == "kotlin.Deprecated"))
    );
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Ltest/Call$Factory;)V")
    ));
}

/// Even when `@Metadata` carries no embedded `@Deprecated(level = HIDDEN)`
/// annotation, a metadata function whose JVM method was discarded as
/// `ACC_SYNTHETIC` must neither claim a visible sibling nor resurrect as a
/// metadata-only member.
#[test]
fn discarded_synthetic_method_without_annotation_does_not_claim_or_resurrect() {
    let mut stub = ClassStub::new(SmolStr::from("test.EventSources"));
    stub.members.push(method(
        "createFactory",
        "(Ltest/Call$Factory;)V",
        vec![TypeRef::simple("test.Call$Factory")],
    ));
    let discarded = vec![DiscardedJvmMethod {
        name: "createFactory".into(),
        jvm_descriptor: "(Ltest/Client;)V".into(),
        deprecated: true,
        annotations: Vec::new(),
    }];
    let hidden_without_ann = function(
        "createFactory",
        KotlinVisibility::Public,
        Some("(Ltest/Client;)V"),
        1,
    );
    let visible = function(
        "createFactory",
        KotlinVisibility::Public,
        Some("(Ltest/Call$Factory;)V"),
        1,
    );
    super::reconcile::enrich_members(
        &mut stub,
        &[hidden_without_ann, visible],
        &[],
        false,
        &discarded,
    );
    assert_eq!(
        stub.members.len(),
        1,
        "discarded synthetic overload must not resurrect as a metadata-only member"
    );
    assert!(matches!(
        &stub.members[0].kotlin_info,
        Some(KotlinMemberInfo::Function(f))
            if f.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Ltest/Call$Factory;)V")
    ));
}

#[test]
fn discarded_deprecated_method_keeps_versioned_kotlin_annotations() {
    let mut stub = ClassStub::new("test.Extrema".into());
    stub.members
        .push(method("extremeNew", "(I)V", vec![TypeRef::simple("int")]));
    let old = function("extreme", KotlinVisibility::Public, Some("(I)V"), 1);
    let mut new = function("extreme", KotlinVisibility::Public, Some("(I)V"), 1);
    new.jvm_signature.as_mut().unwrap().name = "extremeNew".into();
    let annotations = vec![
        KotlinAnnotation {
            class: "kotlin.Deprecated".into(),
            arguments: Vec::new(),
        },
        KotlinAnnotation {
            class: "kotlin.DeprecatedSinceKotlin".into(),
            arguments: vec![(
                "hiddenSince".into(),
                KotlinAnnotationValue::String("1.6".into()),
            )],
        },
    ];
    let discarded = [DiscardedJvmMethod {
        name: "extreme".into(),
        jvm_descriptor: "(I)V".into(),
        deprecated: true,
        annotations: annotations.clone(),
    }];
    super::reconcile::enrich_members(&mut stub, &[old, new], &[], true, &discarded);
    assert_eq!(stub.members.len(), 2);
    assert!(!stub.members[0].kotlin_only);
    assert!(stub.members[1].kotlin_only);
    assert_eq!(
        stub.members[1]
            .kotlin_info
            .as_ref()
            .unwrap()
            .function()
            .unwrap()
            .annotations,
        annotations
    );
    assert_eq!(
        stub.members[0]
            .kotlin_info
            .as_ref()
            .unwrap()
            .function()
            .unwrap()
            .jvm_signature
            .as_ref()
            .unwrap()
            .name,
        "extremeNew"
    );
}

/// A non-deprecated `ACC_SYNTHETIC` JVM method — such as an `inline fun
/// <reified T>` declaration like `Collection<T>.toTypedArray()` — must stay
/// available to Kotlin callers as a metadata-only member.
#[test]
fn non_deprecated_synthetic_reified_inline_remains_callable() {
    let mut stub = ClassStub::new(SmolStr::from("test.ArraysKt"));
    let discarded = vec![DiscardedJvmMethod {
        name: "toTypedArray".into(),
        jvm_descriptor: "(Ljava/util/Collection;)[Ljava/lang/Object;".into(),
        deprecated: false,
        annotations: Vec::new(),
    }];
    let reified_inline = function(
        "toTypedArray",
        KotlinVisibility::Public,
        Some("(Ljava/util/Collection;)[Ljava/lang/Object;"),
        1,
    );
    super::reconcile::enrich_members(&mut stub, &[reified_inline], &[], true, &discarded);
    assert_eq!(stub.members.len(), 1);
    assert_eq!(stub.members[0].name.as_str(), "toTypedArray");
    assert!(stub.members[0].kotlin_info.is_some());
}

/// Shadow-relocated JARs rewrite JVM bytecode descriptors while leaving
/// `@kotlin.Metadata` JVM signatures unrelocated. When the class file has a
/// single same-arity method or constructor with the same name and no discarded
/// synthetic sibling explains the mismatch, reconciliation must pair them
/// instead of appending a duplicate metadata-only method or dropping
/// constructor metadata.
#[test]
fn relocated_jvm_descriptor_reconciles_without_duplicating_member() {
    let mut stub = ClassStub::new(SmolStr::from("com.example.shaded.Parser"));
    stub.members.push(method(
        "listener",
        "()Lcom/example/shaded/Listener;",
        Vec::new(),
    ));
    let mut ctor_stub = MemberStub {
        name: SmolStr::from("<init>"),
        kind: MemberKind::Constructor { is_vararg: false },
        visibility: Visibility::Public,
        modality: vlie_binary_declarations::Modality::Final,
        signature: MemberSignature {
            param_types: vec![
                TypeRef::simple("java.io.InputStream"),
                TypeRef::simple("com.example.shaded.ErrorListener"),
            ],
            ..MemberSignature::default()
        },
        jvm_descriptor: SmolStr::from("(Ljava/io/InputStream;Lcom/example/shaded/ErrorListener;)V"),
        ..MemberStub::default()
    };
    ctor_stub.signature.param_names = Box::new([]);
    stub.members.push(ctor_stub);

    let mut meta_listener = function(
        "listener",
        KotlinVisibility::Public,
        Some("()Lorig/pkg/Listener;"),
        0,
    );
    meta_listener.return_type = KotlinType::class("com.example.shaded.Listener");
    let mut meta_ctor = ctor(
        KotlinVisibility::Public,
        Some("(Ljava/io/InputStream;Lorig/pkg/ErrorListener;)V"),
        2,
    );
    meta_ctor.value_parameters[0].name = SmolStr::from("file");
    meta_ctor.value_parameters[0].ty = KotlinType::class("java.io.InputStream");
    meta_ctor.value_parameters[1].name = SmolStr::from("errorListener");
    meta_ctor.value_parameters[1].ty = KotlinType::class("com.example.shaded.ErrorListener");

    enrich_members(&mut stub, &[meta_listener], &[], false);
    enrich_constructors(&mut stub, vec![meta_ctor]);

    let listeners: Vec<_> = stub
        .members
        .iter()
        .filter(|m| m.name == "listener")
        .collect();
    assert_eq!(
        listeners.len(),
        1,
        "relocated JVM descriptor must not produce a duplicate metadata-only method"
    );
    assert!(
        listeners[0].kotlin_info.is_some(),
        "relocated JVM method must receive its Kotlin metadata"
    );
    let ctors: Vec<_> = stub
        .members
        .iter()
        .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        .collect();
    assert_eq!(ctors.len(), 1);
    assert!(
        ctors[0].kotlin_info.is_some(),
        "relocated JVM constructor must receive its Kotlin metadata"
    );
    assert_eq!(
        ctors[0].signature.param_names.as_ref(),
        &[
            Some(SmolStr::from("file")),
            Some(SmolStr::from("errorListener")),
        ]
    );
}

/// Two same-arity overloaded constructors in a Shadow-relocated JAR differ in
/// their non-relocated parameter (`Path` vs `String`) while sharing a
/// relocated parameter type whose `@kotlin.Metadata` JVM descriptor stayed
/// unrelocated. Reconciliation must still match each constructor to its own
/// bytecode `<init>` using the relocated metadata parameter types.
#[test]
fn relocated_jvm_descriptor_reconciles_overloaded_constructors() {
    let mut stub = ClassStub::new(SmolStr::from("com.example.shaded.Parser"));
    for (first_type, desc) in [
        (
            "java.nio.file.Path",
            "(Ljava/nio/file/Path;Lcom/example/shaded/ErrorListener;)V",
        ),
        (
            "java.lang.String",
            "(Ljava/lang/String;Lcom/example/shaded/ErrorListener;)V",
        ),
    ] {
        stub.members.push(MemberStub {
            name: SmolStr::from("<init>"),
            kind: MemberKind::Constructor { is_vararg: false },
            visibility: Visibility::Public,
            modality: vlie_binary_declarations::Modality::Final,
            signature: MemberSignature {
                param_types: vec![
                    TypeRef::simple(first_type),
                    TypeRef::simple("com.example.shaded.ErrorListener"),
                ],
                ..MemberSignature::default()
            },
            jvm_descriptor: SmolStr::from(desc),
            ..MemberStub::default()
        });
    }

    let mut path_ctor = ctor(
        KotlinVisibility::Public,
        Some("(Ljava/nio/file/Path;Lorig/pkg/ErrorListener;)V"),
        2,
    );
    path_ctor.value_parameters[0].name = SmolStr::from("pathFile");
    path_ctor.value_parameters[0].ty = KotlinType::class("java.nio.file.Path");
    path_ctor.value_parameters[1].name = SmolStr::from("errorListener");
    path_ctor.value_parameters[1].ty = KotlinType::class("com.example.shaded.ErrorListener");

    let mut str_ctor = ctor(
        KotlinVisibility::Public,
        Some("(Ljava/lang/String;Lorig/pkg/ErrorListener;)V"),
        2,
    );
    str_ctor.value_parameters[0].name = SmolStr::from("textFile");
    str_ctor.value_parameters[0].ty = KotlinType::class("kotlin.String");
    str_ctor.value_parameters[1].name = SmolStr::from("errorListener");
    str_ctor.value_parameters[1].ty = KotlinType::class("com.example.shaded.ErrorListener");

    enrich_constructors(&mut stub, vec![path_ctor, str_ctor]);

    assert_eq!(stub.members.len(), 2);
    assert!(stub.members[0].kotlin_info.is_some());
    assert!(stub.members[1].kotlin_info.is_some());
    assert_eq!(
        stub.members[0].signature.param_names.as_ref(),
        &[
            Some(SmolStr::from("pathFile")),
            Some(SmolStr::from("errorListener")),
        ]
    );
    assert_eq!(
        stub.members[1].signature.param_names.as_ref(),
        &[
            Some(SmolStr::from("textFile")),
            Some(SmolStr::from("errorListener")),
        ]
    );
}

fn property(name: &str, var: bool, getter: Option<(&str, &str)>) -> KotlinProperty {
    let accessor = KotlinAccessor {
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        is_not_default: false,
        is_external: false,
        is_inline: false,
        annotations: Vec::new(),
    };
    KotlinProperty {
        name: name.into(),
        visibility: KotlinVisibility::Public,
        modality: KotlinModality::Final,
        member_kind: KotlinMemberKind::Declaration,
        modifiers: KotlinModifiers::default().with(KotlinModifiers::VAR, var),
        type_parameters: Vec::new(),
        receiver: None,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin.Int"),
        getter: Some(accessor.clone()),
        getter_contract: None,
        setter: var.then_some(accessor),
        setter_parameter: None,
        jvm: JvmPropertySignature {
            getter: getter.map(|(n, d)| JvmMemberSignature {
                name: n.into(),
                desc: d.into(),
            }),
            ..JvmPropertySignature::default()
        },
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

/// A decoded property becomes one property member linked to the class
/// file's own getter and backing field, with the getter's type, and adds
/// no synthetic duplicates (REQ-9890).
#[test]
fn decoded_property_links_to_the_class_file_members() {
    let mut stub = ClassStub::new(SmolStr::from("test.Box"));
    let int = TypeRef::simple("int");
    stub.members.push(MemberStub {
        name: "size".into(),
        kind: MemberKind::Field {
            is_static: false,
            is_volatile: false,
        },
        jvm_descriptor: "I".into(),
        signature: MemberSignature {
            return_type: Some(int.clone()),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    });
    stub.members.push(MemberStub {
        name: "getSize".into(),
        jvm_descriptor: "()I".into(),
        signature: MemberSignature {
            return_type: Some(int.clone()),
            ..MemberSignature::default()
        },
        ..MemberStub::default()
    });
    enrich_members(
        &mut stub,
        &[],
        &[property("size", false, Some(("getSize", "()I")))],
        false,
    );
    let properties: Vec<_> = stub
        .members
        .iter()
        .filter(|m| matches!(m.kind, MemberKind::Property { .. }))
        .collect();
    assert_eq!(properties.len(), 1);
    assert!(matches!(
        &properties[0].kind,
        MemberKind::Property { getter: Some(g), setter: None, backing_field: Some(f), is_var: false, .. }
            if g == "getSize" && f == "size"
    ));
    assert_eq!(properties[0].signature.return_type, Some(int));
    assert_eq!(properties[0].nullability, MemberNullability::NonNull);
    assert_eq!(
        stub.members.len(),
        3,
        "no synthetic field or accessor is added"
    );
    assert!(matches!(
        &stub.members[1].kotlin_info,
        Some(KotlinMemberInfo::PropertyPart {
            role: KotlinPropertyRole::Getter,
            ..
        })
    ));
}

/// `var x = 1` reads as a `var` with a setter.
#[test]
fn a_var_property_keeps_its_setter() {
    let mut stub = ClassStub::new(SmolStr::from("test.Box"));
    stub.members.push(method("getX", "()I", Vec::new()));
    stub.members
        .push(method("setX", "(I)V", vec![TypeRef::simple("int")]));
    enrich_members(&mut stub, &[], &[property("x", true, None)], false);
    assert!(matches!(
        &stub.members[2].kind,
        MemberKind::Property { is_var: true, getter: Some(g), setter: Some(s), .. }
            if g == "getX" && s == "setX"
    ));
}

fn ctor(vis: KotlinVisibility, desc: Option<&str>, params: usize) -> KotlinConstructor {
    KotlinConstructor {
        visibility: vis,
        is_secondary: false,
        value_parameters: function("<init>", vis, None, params).value_parameters,
        jvm_signature: desc.map(|d| JvmMemberSignature {
            name: "<init>".into(),
            desc: d.into(),
        }),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn init(desc: &str, params: Vec<TypeRef>) -> MemberStub {
    MemberStub {
        kind: MemberKind::Constructor { is_vararg: false },
        ..method("<init>", desc, params)
    }
}

#[test]
fn kotlin_metadata_constructors_do_not_duplicate_bytecode_init() {
    let mut stub = ClassStub::new(SmolStr::from("test.Box"));
    stub.members
        .push(init("(I)V", vec![TypeRef::simple("int")]));
    enrich_constructors(&mut stub, vec![ctor(KotlinVisibility::Public, None, 0)]);
    let ctors = stub
        .members
        .iter()
        .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        .count();
    assert_eq!(ctors, 1);
}

/// Overloaded constructors of one arity are told apart by descriptor,
/// whatever order the class file lists them in.
#[test]
fn overloaded_constructors_match_by_descriptor() {
    let mut stub = ClassStub::new(SmolStr::from("test.Client"));
    stub.members.push(init(
        "(Ljava/lang/String;)V",
        vec![TypeRef::simple("java.lang.String")],
    ));
    stub.members
        .push(init("(I)V", vec![TypeRef::simple("int")]));
    enrich_constructors(
        &mut stub,
        vec![
            ctor(KotlinVisibility::Internal, Some("(I)V"), 1),
            ctor(KotlinVisibility::Public, Some("(Ljava/lang/String;)V"), 1),
        ],
    );
    assert_eq!(stub.members[0].visibility, Visibility::Public);
    assert_eq!(stub.members[1].visibility, Visibility::Internal);
}

/// An `inner class` constructor's descriptor keeps the enclosing
/// instance, as the class file's own does.
#[test]
fn an_inner_class_constructor_matches_its_descriptor() {
    let mut stub = ClassStub::new(SmolStr::from("test.Outer$Inner"));
    stub.is_inner = true;
    stub.members
        .push(init("(Ltest/Outer;I)V", vec![TypeRef::simple("int")]));
    enrich_constructors(
        &mut stub,
        vec![ctor(
            KotlinVisibility::Internal,
            Some("(Ltest/Outer;I)V"),
            1,
        )],
    );
    assert_eq!(stub.members[0].visibility, Visibility::Internal);
    assert!(stub.members[0].kotlin_info.is_some());
}

#[test]
fn package_members_without_jvm_artifacts_are_static() {
    let mut stub = ClassStub::new("pkg.Part".into());
    enrich_members(
        &mut stub,
        &[function("f", KotlinVisibility::Public, None, 0)],
        &[property("p", false, None)],
        true,
    );
    assert!(matches!(
        stub.members[0].kind,
        MemberKind::Method {
            is_static: true,
            ..
        }
    ));
    assert!(matches!(
        stub.members[1].kind,
        MemberKind::Property {
            is_static: true,
            ..
        }
    ));
}

#[test]
fn enrich_class_stub_basic() {
    let mut stub = ClassStub::new(SmolStr::from("test.Test"));
    enrich_class_stub_with_kotlin_metadata(
        &mut stub,
        MetadataAnnotation {
            kind: 1,
            version: [2, 4, 0],
            ..MetadataAnnotation::default()
        },
    );
    let info = stub.kotlin_info.unwrap();
    assert_eq!(info.kind, KotlinClassKind::Class);
    assert_eq!(info.metadata_version, [2, 4, 0]);
    assert!(!info.is_data);
}

#[test]
fn jvm_enum_without_entries_flag_has_generated_property() {
    let mut stub = ClassStub::new(SmolStr::new("p.Old"));
    stub.kind = vlie_binary_declarations::class_stub::ClassKind::Enum;
    // UTF-8 marker, empty JVM string table, public enum class flags.
    enrich_class_stub_with_kotlin_metadata(
        &mut stub,
        MetadataAnnotation {
            kind: 1,
            data1: vec!["\0\0\u{8}\u{86}\u{1}".into()],
            ..MetadataAnnotation::default()
        },
    );
    let info = stub.kotlin_info.as_ref().unwrap();
    assert_eq!(info.kind, KotlinClassKind::EnumClass);
    assert!(!info.has_enum_entries);
    let [member] = stub.members.as_slice() else {
        panic!("expected one generated property")
    };
    assert_eq!(member.name, "entries");
    assert!(matches!(
        member.kind,
        MemberKind::Property {
            is_static: true,
            getter: None,
            ..
        }
    ));
    let property = member.kotlin_info.as_ref().unwrap().property().unwrap();
    assert_eq!(
        property.return_type.class_name(),
        Some("kotlin.enums.EnumEntries")
    );
    assert!(property.jvm.getter.is_none());
}

/// A class whose `@Metadata` carries no payload or does not decode has
/// lost its class-level facts, so they are recorded as unknown; a file
/// facade has none to lose.
#[test]
fn undecodable_class_metadata_is_recorded() {
    let enriched = |meta: MetadataAnnotation| {
        let mut stub = ClassStub::new(SmolStr::from("test.Test"));
        enrich_class_stub_with_kotlin_metadata(&mut stub, meta);
        stub.kotlin_info.unwrap()
    };
    let empty = enriched(MetadataAnnotation {
        kind: 1,
        ..MetadataAnnotation::default()
    });
    assert!(empty.metadata_undecoded, "empty class payload");
    let garbage = enriched(MetadataAnnotation {
        kind: 1,
        data1: vec!["garbage".into()],
        data2: vec!["Companion".into()],
        ..MetadataAnnotation::default()
    });
    assert!(garbage.metadata_undecoded, "garbage class payload");
    assert_eq!(garbage.companion_object_name, None);
    let facade = enriched(MetadataAnnotation {
        kind: 2,
        ..MetadataAnnotation::default()
    });
    assert!(!facade.metadata_undecoded, "file facade");
}

/// A multi-file facade lists its parts in `d1`, and a part names its
/// facade in `xs`.
#[test]
fn multifile_facades_and_parts_link() {
    let mut facade = ClassStub::new(SmolStr::from("kotlin.collections.CollectionsKt"));
    enrich_class_stub_with_kotlin_metadata(
        &mut facade,
        MetadataAnnotation {
            kind: 4,
            data1: vec!["kotlin/collections/CollectionsKt___CollectionsKt".into()],
            ..MetadataAnnotation::default()
        },
    );
    let info = facade.kotlin_info.unwrap();
    assert!(info.is_file_facade);
    assert_eq!(
        info.multifile_parts,
        vec![SmolStr::new(
            "kotlin.collections.CollectionsKt___CollectionsKt"
        )]
    );
    let mut part = ClassStub::new(SmolStr::from(
        "kotlin.collections.CollectionsKt___CollectionsKt",
    ));
    enrich_class_stub_with_kotlin_metadata(
        &mut part,
        MetadataAnnotation {
            kind: 5,
            extra_string: Some("kotlin/collections/CollectionsKt".into()),
            ..MetadataAnnotation::default()
        },
    );
    assert_eq!(
        part.kotlin_info.unwrap().multifile_facade.as_deref(),
        Some("kotlin.collections.CollectionsKt")
    );
}

/// Garbage `d1` leaves the structural stub as the class file gave it.
#[test]
fn invalid_metadata_leaves_the_structural_stub() {
    let mut stub = ClassStub::new(SmolStr::from("test.Box"));
    stub.members.push(method("f", "()V", Vec::new()));
    let before = stub.members.clone();
    enrich_class_stub_with_kotlin_metadata(
        &mut stub,
        MetadataAnnotation {
            kind: 1,
            data1: vec!["\u{0}\u{ff}\u{ff}\u{ff}".into()],
            ..MetadataAnnotation::default()
        },
    );
    assert_eq!(stub.members, before);
    assert!(stub.kotlin_info.is_some());
}

#[test]
fn descriptor_arity_counts_parameters() {
    assert_eq!(descriptor_arity("()V"), Some(0));
    assert_eq!(descriptor_arity("(I[JLjava/lang/String;[[La/B;)V"), Some(4));
    assert_eq!(descriptor_arity("(Lbroken"), None);
}

#[test]
fn jvm_names_raw_class_name_preserves_literal_dollar_only() {
    use crate::kotlin_proto::NameTable;

    let pool = vec![
        "p/Outer.Inner".to_owned(),
        "p/Foo$Bar".to_owned(),
        "p/Outer$1.Inner$2".to_owned(),
        ".Local$Class".to_owned(),
    ];
    let names = JvmNames::parse(&[], &pool).unwrap();
    assert_eq!(names.class_name(0).as_deref(), Some("p.Outer$Inner"));
    assert_eq!(names.raw_class_name(0), None);
    assert_eq!(names.class_name(1).as_deref(), Some("p.Foo$Bar"));
    assert_eq!(names.raw_class_name(1).as_deref(), Some("p/Foo$Bar"));
    assert_eq!(names.class_name(2).as_deref(), Some("p.Outer$1$Inner$2"));
    assert_eq!(
        names.raw_class_name(2).as_deref(),
        Some("p/Outer$1.Inner$2")
    );
    let bytes = names.resolved.borrow().bytes;
    assert_eq!(
        names.raw_class_name(2).as_deref(),
        Some("p/Outer$1.Inner$2")
    );
    assert_eq!(names.resolved.borrow().bytes, bytes);
    assert_eq!(names.raw_class_name(3).as_deref(), Some("Local$Class"));
}
