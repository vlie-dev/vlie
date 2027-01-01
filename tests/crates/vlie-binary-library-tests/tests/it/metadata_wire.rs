// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin protobuf decoding through complete package and class fragments.

use vlie_binary_declarations::class_stub::ClassStub;
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotationValue, KotlinClassifier, KotlinEffectKind, KotlinFunction, KotlinModifiers,
    KotlinProperty, KotlinTypeProjection, KotlinVariance, KotlinVisibility,
};
use vlie_metadata_kotlin::kotlin_builtins::{Fragment, parse_fragment};
use vlie_metadata_kotlin::kotlin_proto::{Flavor, ProtoError};

fn varint(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}

fn field_varint(field: u32, v: u64, out: &mut Vec<u8>) {
    varint(u64::from(field) << 3, out);
    varint(v, out);
}

fn field_msg(field: u32, msg: &[u8], out: &mut Vec<u8>) {
    varint((u64::from(field) << 3) | 2, out);
    varint(msg.len() as u64, out);
    out.extend_from_slice(msg);
}

/// The fields of one qualified-name record: its parent, short string index,
/// and kind (class or package).
type QName = (i32, u32, u32);

fn fragment(
    strings: &[&str],
    qnames: &[QName],
    package: Option<&[u8]>,
    classes: &[&[u8]],
) -> Vec<u8> {
    let mut string_table = Vec::new();
    for string in strings {
        field_msg(1, string.as_bytes(), &mut string_table);
    }
    let mut qname_table = Vec::new();
    for &(parent, short, kind) in qnames {
        let mut entry = Vec::new();
        if parent != -1 {
            field_varint(1, parent as i64 as u64, &mut entry);
        }
        field_varint(2, u64::from(short), &mut entry);
        field_varint(3, u64::from(kind), &mut entry);
        field_msg(1, &entry, &mut qname_table);
    }
    let mut out = Vec::new();
    field_msg(1, &string_table, &mut out);
    field_msg(2, &qname_table, &mut out);
    if let Some(package) = package {
        field_msg(3, package, &mut out);
    }
    for class in classes {
        field_msg(4, class, &mut out);
    }
    out
}

/// Give the fixture's original strings and class spellings the same indices.
/// Extra strings and qualified parent records encode their package prefixes.
fn named_fragment(names: &[&str], package: Option<&[u8]>, classes: &[&[u8]]) -> Vec<u8> {
    let mut strings = names.to_vec();
    let mut qnames = vec![(-1, 0, 0); names.len()];
    for (index, name) in names.iter().enumerate() {
        let mut parent = -1;
        let mut segments = name.split('.').peekable();
        while let Some(segment) = segments.next() {
            let short = strings.len() as u32;
            strings.push(segment);
            if segments.peek().is_some() {
                let next = qnames.len() as i32;
                qnames.push((parent, short, 1));
                parent = next;
            } else {
                qnames[index] = (parent, short, 0);
            }
        }
    }
    fragment(&strings, &qnames, package, classes)
}

fn package(names: &[&str], payload: &[u8], flavor: Flavor) -> Result<Fragment, ProtoError> {
    parse_fragment(
        &named_fragment(names, Some(payload), &[]),
        flavor,
        Some("p.FKt"),
    )
}

fn class_type(index: u64) -> Vec<u8> {
    let mut ty = Vec::new();
    field_varint(6, index, &mut ty);
    ty
}

fn function_message(name: u64, ret: &[u8]) -> Vec<u8> {
    let mut function = Vec::new();
    field_varint(2, name, &mut function);
    field_msg(3, ret, &mut function);
    function
}

fn package_function(names: &[&str], function: &[u8], flavor: Flavor) -> ClassStub {
    let mut payload = Vec::new();
    field_msg(3, function, &mut payload);
    package(names, &payload, flavor).unwrap().facade.unwrap()
}

fn function<'a>(stub: &'a ClassStub, name: &str) -> &'a KotlinFunction {
    stub.members
        .iter()
        .find_map(|member| {
            member
                .kotlin_info
                .as_ref()?
                .function()
                .filter(|f| f.name == name)
        })
        .expect("decoded function")
}

fn property<'a>(stub: &'a ClassStub, name: &str) -> &'a KotlinProperty {
    stub.members
        .iter()
        .find_map(|member| {
            member
                .kotlin_info
                .as_ref()?
                .property()
                .filter(|p| p.name == name)
        })
        .expect("decoded property")
}

#[test]
fn metadata_qualified_names_require_valid_parent_indices() {
    let bytes = fragment(
        &["a", "B"],
        &[(-2, 0, 0), (-1, 1, 0)],
        None,
        &[&[24, 0], &[24, 1]],
    );
    let decoded = parse_fragment(&bytes, Flavor::Builtins, None).unwrap();
    assert_eq!(decoded.classes.len(), 1);
    assert_eq!(decoded.classes[0].fqn, "B");
}

#[test]
fn a_cyclic_qualified_name_chain_fails() {
    let bytes = fragment(
        &["a", "B"],
        &[(0, 0, 0), (-1, 1, 0)],
        None,
        &[&[24, 0], &[24, 1]],
    );
    let decoded = parse_fragment(&bytes, Flavor::Builtins, None).unwrap();
    assert_eq!(decoded.classes.len(), 1);
    assert_eq!(decoded.classes[0].fqn, "B");
}

#[test]
fn qualified_names_keep_package_and_nesting_apart() {
    let bytes = fragment(
        &["kotlin", "collections", "Map", "Entry"],
        &[(-1, 0, 1), (0, 1, 1), (1, 2, 0), (2, 3, 0)],
        None,
        &[&[24, 3]],
    );
    let decoded = parse_fragment(&bytes, Flavor::Builtins, None).unwrap();
    assert_eq!(decoded.classes[0].fqn, "kotlin.collections.Map$Entry");
}

#[test]
fn metadata_field_counts_are_bounded() {
    let mut message = [16, 0].repeat(1 << 20);
    assert!(package(&[], &message, Flavor::Klib).is_ok());
    message.extend_from_slice(&[16, 0]);
    assert_eq!(
        package(&[], &message, Flavor::Klib).unwrap_err(),
        ProtoError::TooManyFields
    );

    let mut class = vec![24, 0];
    field_msg(7, &vec![0; 1 << 20], &mut class);
    field_msg(7, &[0], &mut class);
    let bytes = named_fragment(&["p.C"], None, &[&class]);
    assert_eq!(
        parse_fragment(&bytes, Flavor::Klib, None).unwrap_err(),
        ProtoError::TooManyFields
    );
}

#[test]
fn metadata_rejects_out_of_range_field_numbers() {
    for field in [0, 1 << 29] {
        let mut message = Vec::new();
        field_varint(field, 3, &mut message);
        assert_eq!(
            package(&[], &message, Flavor::Klib).unwrap_err(),
            ProtoError::InvalidField(u64::from(field))
        );
    }
    let mut message = Vec::new();
    field_varint((1 << 29) - 1, 3, &mut message);
    let decoded = package(&[], &message, Flavor::Klib).unwrap();
    assert!(decoded.classes.is_empty() && decoded.facade.is_none());
}

#[test]
fn a_truncated_length_is_an_error() {
    assert_eq!(
        parse_fragment(&[0x0a, 0x05, 0x01], Flavor::Klib, None).unwrap_err(),
        ProtoError::Truncated
    );
}

#[test]
fn an_overlong_varint_is_an_error() {
    assert_eq!(
        parse_fragment(&[0xff; 12], Flavor::Klib, None).unwrap_err(),
        ProtoError::VarintOverflow
    );
}

#[test]
fn a_ten_byte_varint_cannot_exceed_u64() {
    let mut bytes = [0xff; 10];
    bytes[9] = 1;
    // The full unsigned zigzag value is representable as a signed Long.
    let mut value = vec![8, 4, 16];
    value.extend(bytes);
    let mut argument = vec![8, 1];
    field_msg(2, &value, &mut argument);
    let mut annotation = vec![8, 0];
    field_msg(2, &argument, &mut annotation);
    let mut class = vec![24, 0];
    field_msg(25, &annotation, &mut class);
    let decoded = parse_fragment(
        &named_fragment(&["p.C", "value"], None, &[&class]),
        Flavor::Klib,
        None,
    )
    .unwrap();
    let info = decoded.classes[0].kotlin_info.as_ref().unwrap();
    assert_eq!(
        info.annotations[0].arguments[0].1,
        KotlinAnnotationValue::Long(i64::MIN)
    );

    bytes[9] = 2;
    assert_eq!(
        parse_fragment(&bytes, Flavor::Klib, None).unwrap_err(),
        ProtoError::VarintOverflow
    );
    bytes[..9].fill(0x80);
    let mut length = vec![0x0a];
    length.extend(bytes);
    assert_eq!(
        parse_fragment(&length, Flavor::Klib, None).unwrap_err(),
        ProtoError::VarintOverflow
    );
}

#[test]
fn a_huge_length_does_not_overflow() {
    let mut data = vec![0x0a];
    varint(u64::MAX, &mut data);
    assert_eq!(
        parse_fragment(&data, Flavor::Klib, None).unwrap_err(),
        ProtoError::Truncated
    );
}

#[test]
fn a_cyclic_type_table_is_bounded() {
    let mut ty = Vec::new();
    field_varint(11, 0, &mut ty);
    let mut table = Vec::new();
    field_msg(1, &ty, &mut table);
    let function = [16, 1, 56, 0];
    let mut payload = Vec::new();
    field_msg(30, &table, &mut payload);
    field_msg(3, &function, &mut payload);
    assert_eq!(
        package(&["a.B", "f"], &payload, Flavor::Jvm).unwrap_err(),
        ProtoError::TooDeep
    );
}

#[test]
fn first_nullable_rejects_a_length_delimited_field() {
    let mut payload = Vec::new();
    field_msg(30, &[0x12, 0], &mut payload);
    assert_eq!(
        package(&[], &payload, Flavor::Jvm).unwrap_err(),
        ProtoError::WireType { field: 2, wire: 2 }
    );
}

#[test]
fn metadata_repeated_type_messages_have_a_byte_limit() {
    let mut ty = vec![48, 0];
    field_msg(1000, &[0; 4096], &mut ty);
    let mut table = Vec::new();
    field_msg(1, &ty, &mut table);
    let mut payload = Vec::new();
    field_msg(30, &table, &mut payload);
    let function = [16, 1, 56, 0];
    field_msg(3, &function, &mut payload);
    assert!(package(&["p.C", "f"], &payload, Flavor::Klib).is_ok());
    for _ in 0..16_384 {
        field_msg(3, &function, &mut payload);
    }
    assert_eq!(
        package(&["p.C", "f"], &payload, Flavor::Klib).unwrap_err(),
        ProtoError::TypeTableTooLarge
    );
}

#[test]
fn first_nullable_marks_the_tail_of_the_table() {
    let ty = class_type(0);
    let mut table = Vec::new();
    field_msg(1, &ty, &mut table);
    field_msg(1, &ty, &mut table);
    field_varint(2, 1, &mut table);
    let mut payload = Vec::new();
    field_msg(30, &table, &mut payload);
    field_msg(3, &[16, 1, 56, 0], &mut payload);
    field_msg(3, &[16, 2, 56, 1], &mut payload);
    let stub = package(&["a.B", "first", "tail"], &payload, Flavor::Jvm)
        .unwrap()
        .facade
        .unwrap();
    assert!(!function(&stub, "first").return_type.nullable);
    assert!(function(&stub, "tail").return_type.nullable);
}

#[test]
fn constructor_flags_follow_the_shared_visibility_field() {
    let mut class = vec![24, 0];
    field_msg(8, &[8, (1 << 4) | (3 << 1)], &mut class);
    field_msg(8, &[8, 0], &mut class);
    let decoded = parse_fragment(
        &named_fragment(&["p.C"], None, &[&class]),
        Flavor::Builtins,
        None,
    )
    .unwrap();
    let ctors: Vec<_> = decoded.classes[0]
        .members
        .iter()
        .filter_map(|m| m.kotlin_info.as_ref()?.constructor())
        .collect();
    assert_eq!(ctors.len(), 2);
    assert!(ctors[0].is_secondary);
    assert_eq!(ctors[0].visibility, KotlinVisibility::Public);
    assert!(!ctors[1].is_secondary);
    assert_eq!(ctors[1].visibility, KotlinVisibility::Internal);
}

#[test]
fn class_mapper_matches_kotlin() {
    for (name, descriptor) in [
        ("kotlin.Int", "I"),
        ("kotlin.IntArray", "[I"),
        ("kotlin.Unit", "V"),
        ("kotlin.String", "Ljava/lang/String;"),
        ("kotlin.collections.MutableList", "Ljava/util/List;"),
        ("kotlin.collections.Map$Entry", "Ljava/util/Map$Entry;"),
        ("kotlin.Function1", "Lkotlin/jvm/functions/Function1;"),
        (
            "kotlin.Int$Companion",
            "Lkotlin/jvm/internal/IntCompanionObject;",
        ),
        ("a.b.Outer$Inner", "La/b/Outer$Inner;"),
    ] {
        let stub = package_function(
            &[name, "f"],
            &function_message(1, &class_type(0)),
            Flavor::Jvm,
        );
        assert_eq!(
            function(&stub, "f").jvm_signature.as_ref().unwrap().desc,
            format!("(){descriptor}")
        );
    }
}

#[test]
fn a_nullable_type_parameter_type_decodes() {
    let names = ["K", "V", "get", "key", "p.Map"];
    let mut ret = Vec::new();
    field_varint(3, 1, &mut ret); // nullable
    field_varint(7, 1, &mut ret); // type_parameter = V
    let mut key_ty = Vec::new();
    field_varint(7, 0, &mut key_ty);
    let mut param = Vec::new();
    field_varint(2, 3, &mut param);
    field_msg(3, &key_ty, &mut param);
    let mut f = Vec::new();
    field_varint(2, 2, &mut f);
    field_msg(3, &ret, &mut f);
    field_msg(6, &param, &mut f);
    let mut class = vec![24, 4];
    field_msg(5, &[8, 0, 16, 0], &mut class);
    field_msg(5, &[8, 1, 16, 1], &mut class);
    field_msg(9, &f, &mut class);
    let decoded = parse_fragment(
        &named_fragment(&names, None, &[&class]),
        Flavor::Builtins,
        None,
    )
    .unwrap();
    let func = function(&decoded.classes[0], "get");
    assert_eq!(func.name, "get");
    assert!(func.return_type.nullable);
    assert_eq!(
        func.return_type.classifier,
        KotlinClassifier::TypeParameter {
            id: 1,
            name: "V".into()
        }
    );
    assert_eq!(func.value_parameters[0].name, "key");
    assert!(!func.value_parameters[0].ty.nullable);
}

#[test]
fn a_projection_keeps_its_variance() {
    let names = ["kotlin.collections.List", "kotlin.String", "f"];
    let mut inner = Vec::new();
    field_varint(6, 1, &mut inner);
    let mut arg = Vec::new();
    field_varint(1, 1, &mut arg); // OUT
    field_msg(2, &inner, &mut arg);
    let mut star = Vec::new();
    field_varint(1, 3, &mut star);
    let mut ty = Vec::new();
    field_varint(6, 0, &mut ty);
    field_msg(2, &arg, &mut ty);
    field_msg(2, &star, &mut ty);
    let stub = package_function(&names, &function_message(2, &ty), Flavor::Builtins);
    let t = &function(&stub, "f").return_type;
    assert_eq!(t.class_name(), Some("kotlin.collections.List"));
    assert!(matches!(
        &t.arguments[0],
        KotlinTypeProjection::Type { variance: KotlinVariance::Out, ty } if ty.class_name() == Some("kotlin.String")
    ));
    assert_eq!(t.arguments[1], KotlinTypeProjection::Star);
}

#[test]
fn declaration_types_parameters_and_flags_survive_decoding() {
    let names = ["p.T", "p.Child", "f"];
    let ty = [48, 0];
    let mut ret = vec![8, 2, 48, 0];
    field_msg(5, &ty, &mut ret);
    field_msg(13, &[96, 1], &mut ret);
    let mut param = vec![8, 6, 16, 1];
    field_msg(3, &ty, &mut param);
    let mut f = vec![16, 2];
    field_varint(9, 6 | (1 << 9) | (1 << 11) | (1 << 12) | (1 << 14), &mut f);
    field_msg(3, &ret, &mut f);
    field_msg(4, &[8, 0, 16, 0, 24, 1], &mut f);
    field_msg(10, &ty, &mut f);
    field_msg(13, &param, &mut f);
    field_msg(6, &param, &mut f);
    param[1] = 8;
    field_msg(4, &ty, &mut param);
    field_msg(6, &param, &mut f);
    let mut argument = vec![8, 1];
    field_msg(2, &[16, 10], &mut argument);
    let mut annotation = vec![8, 0];
    field_msg(2, &argument, &mut annotation);
    field_msg(12, &annotation, &mut f);
    let mut payload = Vec::new();
    field_msg(3, &f, &mut payload);
    field_msg(5, &[16, 1, 50, 2, 48, 0], &mut payload);
    let mut class = vec![24, 0];
    field_varint(16, 1, &mut class);
    let bytes = named_fragment(&names, Some(&payload), &[&class]);
    let decoded = parse_fragment(&bytes, Flavor::Jvm, Some("p.FKt")).unwrap();
    let facade = decoded.facade.as_ref().unwrap();
    let fun = function(facade, "f");
    assert_eq!(
        fun.annotations[0].arguments[0].1,
        KotlinAnnotationValue::Byte(5)
    );
    for flag in [
        KotlinModifiers::INFIX,
        KotlinModifiers::TAILREC,
        KotlinModifiers::EXTERNAL,
        KotlinModifiers::EXPECT,
    ] {
        assert!(fun.modifiers.contains(flag));
    }
    assert!(fun.type_parameters[0].reified);
    assert!(fun.context_receivers.is_empty());
    assert!(fun.value_parameters[0].crossinline && fun.value_parameters[0].declares_default);
    assert!(
        fun.value_parameters[1].noinline && fun.value_parameters[1].vararg_element_type.is_some()
    );
    assert!(fun.return_type.definitely_non_null);
    assert!(fun.return_type.flexible_upper_bound.is_some());
    assert!(matches!(
        fun.return_type.abbreviation.as_ref().unwrap().classifier,
        KotlinClassifier::TypeAlias(_)
    ));
    let alias = &facade.kotlin_info.as_ref().unwrap().type_aliases[0];
    assert_eq!(
        alias.expanded_type.as_ref().unwrap(),
        &fun.context_parameters[0].ty
    );
    assert_eq!(
        decoded.classes[0]
            .kotlin_info
            .as_ref()
            .unwrap()
            .sealed_subclasses,
        ["p.Child"]
    );
}

#[test]
fn non_conclusion_effect_condition_kind_maps_to_other() {
    let read = |effect: &[u8]| {
        let mut contract = Vec::new();
        field_msg(1, effect, &mut contract);
        let mut message = function_message(1, &class_type(0));
        field_msg(32, &contract, &mut message);
        let stub = package_function(&["kotlin.Unit", "f"], &message, Flavor::Jvm);
        function(&stub, "f").contract.as_ref().unwrap().effects[0].kind
    };
    let mut cond = Vec::new();
    field_varint(1, 3, &mut cond); // negated | is_null_predicate
    field_varint(2, 1, &mut cond); // param 0 != null

    let mut standard = Vec::new();
    field_varint(1, 2, &mut standard); // RETURNS_NOT_NULL
    field_msg(3, &cond, &mut standard);
    assert_eq!(read(&standard), KotlinEffectKind::ReturnsNotNull);

    let mut reversed = standard;
    field_varint(5, 1, &mut reversed); // RETURNS_CONDITION
    assert_eq!(read(&reversed), KotlinEffectKind::Other(1));
}

#[test]
fn hidden_api_version_requirements_decode_from_table() {
    let names = [
        "kotlin.Unit",
        "newFn",
        "otherFn",
        "newProp",
        "NewAlias",
        "p.MyClass",
    ];
    // Entry 0: compact version 2.0.20 (2 | (0 << 3) | (20 << 7)), HIDDEN (2), API_VERSION (2).
    let mut req_compact_patch = Vec::new();
    field_varint(1, 2 | (20 << 7), &mut req_compact_patch);
    field_varint(3, 2, &mut req_compact_patch);
    field_varint(6, 2, &mut req_compact_patch);
    // Entry 1: ERROR (1), API_VERSION (2) — not hidden.
    let mut req_error_api = Vec::new();
    field_varint(1, (2 << 3) | 2, &mut req_error_api);
    field_varint(3, 1, &mut req_error_api);
    field_varint(6, 2, &mut req_error_api);
    // Entry 2: full version 2.4.1 (2 | (4 << 8) | (1 << 16)), HIDDEN (2), API_VERSION (2).
    let mut req_full_patch = Vec::new();
    field_varint(2, 2 | (4 << 8) | (1 << 16), &mut req_full_patch);
    field_varint(3, 2, &mut req_full_patch);
    field_varint(6, 2, &mut req_full_patch);

    let mut req_table = Vec::new();
    field_msg(1, &req_compact_patch, &mut req_table);
    field_msg(1, &req_error_api, &mut req_table);
    field_msg(1, &req_full_patch, &mut req_table);

    let mut ret = Vec::new();
    field_varint(6, 0, &mut ret);
    let mut fn_new = Vec::new();
    field_varint(2, 1, &mut fn_new);
    field_msg(3, &ret, &mut fn_new);
    field_varint(31, 0, &mut fn_new);
    field_varint(31, 2, &mut fn_new);
    let mut fn_other = Vec::new();
    field_varint(2, 2, &mut fn_other);
    field_msg(3, &ret, &mut fn_other);
    field_varint(31, 1, &mut fn_other);

    let mut prop_new = Vec::new();
    field_varint(2, 3, &mut prop_new);
    field_msg(3, &ret, &mut prop_new);
    field_varint(31, 0, &mut prop_new);

    let mut alias_new = Vec::new();
    field_varint(2, 4, &mut alias_new);
    field_msg(4, &ret, &mut alias_new);
    field_msg(6, &ret, &mut alias_new);
    field_varint(31, 2, &mut alias_new);

    let mut pkg = Vec::new();
    field_msg(3, &fn_new, &mut pkg);
    field_msg(3, &fn_other, &mut pkg);
    field_msg(4, &prop_new, &mut pkg);
    field_msg(5, &alias_new, &mut pkg);
    field_msg(32, &req_table, &mut pkg);

    let decoded = package(&names, &pkg, Flavor::Jvm).unwrap().facade.unwrap();
    assert_eq!(
        function(&decoded, names[1]).hidden_api_since,
        Some((2, 4, 1))
    );
    assert_eq!(function(&decoded, names[2]).hidden_api_since, None);
    assert_eq!(
        property(&decoded, names[3]).hidden_api_since,
        Some((2, 0, 20))
    );
    assert_eq!(
        decoded.kotlin_info.as_ref().unwrap().type_aliases[0].hidden_api_since,
        Some((2, 4, 1))
    );

    // Class and constructor `version_requirement` fields.
    let mut ctor = Vec::new();
    field_varint(31, 0, &mut ctor);
    let mut cls = Vec::new();
    field_varint(3, 5, &mut cls);
    field_msg(8, &ctor, &mut cls);
    field_varint(31, 2, &mut cls);
    field_msg(32, &req_table, &mut cls);
    let decoded =
        parse_fragment(&named_fragment(&names, None, &[&cls]), Flavor::Jvm, None).unwrap();
    let decoded_cls = &decoded.classes[0];
    assert_eq!(
        decoded_cls.kotlin_info.as_ref().unwrap().hidden_api_since,
        Some((2, 4, 1))
    );
    let ctor = decoded_cls
        .members
        .iter()
        .find_map(|m| m.kotlin_info.as_ref()?.constructor())
        .unwrap();
    assert_eq!(ctor.hidden_api_since, Some((2, 0, 20)));
}

#[test]
fn property_accessor_annotations_decode_across_flavors() {
    let names = ["kotlin.Int", "prop", "kotlin.SinceKotlin", "version", "2.1"];
    let mut val_msg = Vec::new();
    field_varint(1, 8, &mut val_msg); // STRING
    field_varint(5, 4, &mut val_msg); // "2.1"
    let mut arg_msg = Vec::new();
    field_varint(1, 3, &mut arg_msg); // "version"
    field_msg(2, &val_msg, &mut arg_msg);
    let mut ann = Vec::new();
    field_varint(1, 2, &mut ann); // "kotlin/SinceKotlin"
    field_msg(2, &arg_msg, &mut ann);

    let mut ret = Vec::new();
    field_varint(6, 0, &mut ret);

    for (flavor, getter_field, setter_field) in [
        (Flavor::Jvm, 15, 16),
        (Flavor::Builtins, 152, 153),
        (Flavor::Klib, 177, 178),
    ] {
        let mut prop = Vec::new();
        // Modern Property flags (field 11): IS_VAR (bit 8) | HAS_GETTER (bit 9) | HAS_SETTER (bit 10).
        field_varint(11, (1 << 8) | (1 << 9) | (1 << 10), &mut prop);
        field_varint(2, 1, &mut prop);
        field_msg(3, &ret, &mut prop);
        field_msg(getter_field, &ann, &mut prop);
        field_msg(setter_field, &ann, &mut prop);

        let mut pkg = Vec::new();
        field_msg(4, &prop, &mut pkg);

        let decoded = package(&names, &pkg, flavor).unwrap().facade.unwrap();
        let p = property(&decoded, "prop");
        let getter = p.getter.as_ref().unwrap();
        let setter = p.setter.as_ref().unwrap();
        assert_eq!(getter.annotations.len(), 1, "{flavor:?}");
        assert_eq!(getter.annotations[0].class, "kotlin.SinceKotlin");
        assert_eq!(setter.annotations.len(), 1, "{flavor:?}");
        assert_eq!(setter.annotations[0].class, "kotlin.SinceKotlin");
    }
}

fn argument_type(class: u64, variance: u64, element: &[u8]) -> Vec<u8> {
    let mut ty = class_type(class);
    let mut arg = Vec::new();
    field_varint(1, variance, &mut arg);
    if variance != 3 {
        field_msg(2, element, &mut arg);
    }
    field_msg(2, &arg, &mut ty);
    ty
}

fn value_parameter(name: u64, ty: &[u8], function: &mut Vec<u8>) {
    let mut parameter = Vec::new();
    field_varint(2, name, &mut parameter);
    field_msg(3, ty, &mut parameter);
    field_msg(6, &parameter, function);
}

#[test]
fn metadata_uses_reference_array_elements_and_nonvoid_fields() {
    let names = [
        "kotlin.Int",
        "kotlin.Array",
        "kotlin.IntArray",
        "kotlin.Unit",
        "f",
        "unit",
        "a",
        "b",
        "c",
        "d",
    ];
    let int = class_type(0);
    let ints = argument_type(1, 2, &int);
    let projected = argument_type(1, 0, &int);
    let primitive = class_type(2);
    let stars = argument_type(1, 3, &[]);
    let mut f = function_message(4, &ints);
    for (name, ty) in (6..).zip([&ints, &primitive, &projected, &stars]) {
        value_parameter(name, ty, &mut f);
    }
    let stub = package_function(&names, &f, Flavor::Jvm);
    assert_eq!(
        function(&stub, "f").jvm_signature.as_ref().unwrap().desc,
        "([Ljava/lang/Integer;[I[Ljava/lang/Object;[Ljava/lang/Object;)[Ljava/lang/Integer;"
    );
    let mut prop = vec![16, 5];
    field_msg(3, &class_type(3), &mut prop);
    field_msg(100, &[10, 0], &mut prop);
    let mut payload = Vec::new();
    field_msg(4, &prop, &mut payload);
    let stub = package(&names, &payload, Flavor::Jvm)
        .unwrap()
        .facade
        .unwrap();
    assert_eq!(
        property(&stub, "unit").jvm.field.as_ref().unwrap().desc,
        "Lkotlin/Unit;"
    );
}

#[test]
fn default_method_desc_handles_suspend_nullable_primitives_and_arrays() {
    let names = [
        "kotlin.Int",
        "kotlin.String",
        "kotlin.Array",
        "kotlin.Unit",
        "kotlin.coroutines.SuspendFunction1",
        "f",
        "a",
        "b",
        "c",
        "d",
        "e",
    ];
    let mut nullable_int = class_type(0);
    field_varint(3, 1, &mut nullable_int);
    let string = class_type(1);
    let string_array = argument_type(2, 2, &string);
    let unit = class_type(3);
    let suspend = class_type(4);
    let mut f = function_message(5, &string);
    field_varint(9, 6 | (1 << 13), &mut f);
    for (name, ty) in (6..).zip([&string, &nullable_int, &string_array, &unit, &suspend]) {
        value_parameter(name, ty, &mut f);
    }
    let stub = package_function(&names, &f, Flavor::Jvm);
    assert_eq!(
        function(&stub, "f").jvm_signature.as_ref().unwrap().desc,
        "(Ljava/lang/String;Ljava/lang/Integer;[Ljava/lang/String;Lkotlin/Unit;Lkotlin/jvm/functions/Function2;Lkotlin/coroutines/Continuation;)Ljava/lang/Object;"
    );
    let mut f = function_message(5, &unit);
    value_parameter(6, &string, &mut f);
    let stub = package_function(&names, &f, Flavor::Jvm);
    assert_eq!(
        function(&stub, "f").jvm_signature.as_ref().unwrap().desc,
        "(Ljava/lang/String;)V"
    );
}

fn jvm_metadata(names: &[&str], types: &[u8], kind: i32, body: &[u8]) -> ClassStub {
    use vlie_metadata_kotlin::kotlin_metadata::{
        MetadataAnnotation, enrich_class_stub_with_kotlin_metadata_with_discarded,
    };

    let mut data = vec![0]; // UTF8 mode marker.
    varint(types.len() as u64, &mut data);
    data.extend(types);
    data.extend(body);
    let mut stub = ClassStub::new("p.FKt".into());
    enrich_class_stub_with_kotlin_metadata_with_discarded(
        &mut stub,
        MetadataAnnotation {
            kind,
            data1: vec![data.into_iter().map(char::from).collect()],
            data2: names.iter().map(|name| (*name).to_owned()).collect(),
            ..Default::default()
        },
        &[],
    );
    stub
}

fn jvm_function(names: &[&str], types: &[u8], name: u64, ret: &[u8]) -> ClassStub {
    let mut body = Vec::new();
    field_msg(3, &function_message(name, ret), &mut body);
    jvm_metadata(names, types, 2, &body)
}

fn record(out: &mut Vec<u8>, fields: &[(u32, u64)]) {
    let mut body = Vec::new();
    for &(field, value) in fields {
        field_varint(field, value, &mut body);
    }
    field_msg(1, &body, out);
}

#[test]
fn the_jvm_name_resolver_applies_records() {
    let mut types = Vec::new();
    record(&mut types, &[(2, 8)]);
    record(&mut types, &[(1, 2), (3, 1)]);
    let pool = ["", "a/Outer$Inner", "b/X$Y", "f"];
    for (index, expected) in [(0, "kotlin.Int"), (1, "a.Outer$Inner"), (2, "b.X$Y")] {
        let stub = jvm_function(&pool, &types, 3, &class_type(index));
        assert_eq!(
            function(&stub, "f").return_type.class_name(),
            Some(expected)
        );
    }
    let mut transforms = Vec::new();
    record(&mut transforms, &[(4, 1), (4, 8), (5, 58), (5, 47), (3, 2)]);
    let stub = jvm_function(&["!La:B$C;!", "f"], &transforms, 1, &class_type(0));
    assert_eq!(function(&stub, "f").return_type.class_name(), Some("a.B$C"));
    let plain = jvm_function(&pool, &[], 2, &class_type(1));
    assert_eq!(function(&plain, "b/X$Y").name, "b/X$Y");
}

#[test]
fn metadata_substrings_count_utf16_code_units() {
    let mut types = Vec::new();
    record(&mut types, &[(4, 2), (4, 5)]);
    let stub = jvm_function(&["𐐀p/C!", "f"], &types, 1, &class_type(0));
    assert_eq!(function(&stub, "f").return_type.class_name(), Some("p.C"));
}

#[test]
fn a_hostile_range_is_rejected() {
    let types = [0x0a, 0x06, 0x08, 0xff, 0xff, 0xff, 0xff, 0x0f];
    let stub = jvm_metadata(&[], &types, 1, &[]);
    assert!(stub.kotlin_info.as_ref().unwrap().metadata_undecoded);
}

#[test]
fn decode_type_populates_raw_class_id_only_for_dollar_names() {
    let names = ["p/Outer.Inner", "p/Outer$1.Inner$2", "p/Foo$Bar", "f"];
    let ordinary = jvm_function(&names, &[], 3, &class_type(0));
    let ty = &function(&ordinary, "f").return_type;
    assert_eq!(
        ty.classifier,
        KotlinClassifier::Class("p.Outer$Inner".into())
    );
    assert_eq!(ty.raw_class_id(), None);
    assert!(std::mem::size_of::<KotlinTypeProjection>() <= 128);

    let nested = jvm_function(&names, &[], 3, &class_type(1));
    let ty = &function(&nested, "f").return_type;
    assert_eq!(
        ty.classifier,
        KotlinClassifier::Class("p.Outer$1$Inner$2".into())
    );
    assert_eq!(ty.raw_class_id(), Some("p/Outer$1.Inner$2"));

    let alias = jvm_function(&names, &[], 3, &[96, 2]);
    let ty = &function(&alias, "f").return_type;
    assert_eq!(
        ty.classifier,
        KotlinClassifier::TypeAlias("p.Foo$Bar".into())
    );
    assert_eq!(ty.raw_class_id(), Some("p/Foo$Bar"));
}
