// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whole Kotlin builtins fragments and synthesized function classes.

use std::io::Read;
use vlie_binary_declarations::class_stub::{
    ClassKind, ClassStub, MemberKind, MemberStub, Modality, TypeRef,
};
use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinModifiers, KotlinType, KotlinTypeProjection, KotlinVariance,
};
use vlie_metadata_kotlin::kotlin_builtins::{parse_builtins_classes, synthetic_function_classes};

fn stdlib_resource(name: &str) -> Option<Vec<u8>> {
    let Some(jar_path) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return None;
    };
    let file = std::fs::File::open(&jar_path).expect("open stdlib jar");
    let mut archive = zip::ZipArchive::new(file).expect("read stdlib jar");
    let mut entry = archive.by_name(name).expect("resource present");
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).unwrap();
    Some(bytes)
}

fn class<'a>(classes: &'a [ClassStub], fqn: &str) -> &'a ClassStub {
    classes
        .iter()
        .find(|c| c.fqn == fqn)
        .unwrap_or_else(|| panic!("{fqn} must be declared"))
}

fn member<'a>(class: &'a ClassStub, name: &str) -> &'a MemberStub {
    class
        .members
        .iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("{}.{name} must be decoded", class.fqn))
}

#[test]
fn package_functions_survive_without_a_jvm_facade() {
    // A fragment with no classes and one function p.f(): p.C.
    let bytes = [
        0, 0, 0, 1, 0, 0, 0, 1, // BinaryVersion
        10, 9, 10, 1, b'p', 10, 1, b'C', 10, 1, b'f', // strings
        18, 12, 10, 2, 16, 0, 10, 6, 8, 0, 16, 1, 24, 0, // p, p.C
        26, 11, 0xb8, 9, 0, 26, 6, 16, 2, 26, 2, 48, 1, // package and function
    ];
    let stubs = parse_builtins_classes(&bytes);
    let [facade] = stubs.as_slice() else {
        panic!("expected one package facade, got {stubs:?}");
    };
    assert!(facade.fqn.starts_with("p."));
    assert!(facade.kotlin_info.as_ref().unwrap().is_file_facade);
    let info = member(facade, "f").kotlin_info.as_ref().unwrap();
    assert_eq!(
        info.function().unwrap().return_type.class_name(),
        Some("p.C")
    );
}

#[test]
fn enum_entries_follow_fragment_metadata_flag() {
    // One package and class, with/without hasEnumEntries (bit 15).
    let decode = |class: &[u8]| {
        let mut fragment = vec![
            0,
            0,
            0,
            1,
            0,
            0,
            0,
            1, // BinaryVersion
            10,
            10,
            10,
            1,
            b'p',
            10,
            5,
            b'C',
            b'o',
            b'l',
            b'o',
            b'r', // strings
            18,
            12,
            10,
            2,
            16,
            0,
            10,
            6,
            8,
            0,
            16,
            1,
            24,
            0, // p, p.Color
            34,
            u8::try_from(class.len()).unwrap(),
        ];
        fragment.extend_from_slice(class);
        let mut classes = parse_builtins_classes(&fragment);
        assert_eq!(classes.len(), 1);
        classes.pop().unwrap()
    };
    let with_entries = decode(&[8, 0x86, 0x81, 0x02, 24, 1]);
    let without_entries = decode(&[8, 0x86, 0x01, 24, 1]);
    let entries = member(&with_entries, "entries");
    assert!(matches!(
        entries.kind,
        MemberKind::Property {
            is_static: true,
            is_var: false,
            ..
        }
    ));
    let property = entries.kotlin_info.as_ref().unwrap().property().unwrap();
    assert_eq!(
        property.return_type.class_name(),
        Some("kotlin.enums.EnumEntries")
    );
    assert_eq!(
        property.return_type.arguments,
        [KotlinTypeProjection::Type {
            variance: KotlinVariance::Invariant,
            ty: KotlinType::class("p.Color"),
        }]
    );
    assert!(!without_entries.members.iter().any(|m| m.name == "entries"));
}

#[test]
fn empty_and_truncated_inputs_are_safe() {
    assert!(parse_builtins_classes(&[]).is_empty());
    assert!(parse_builtins_classes(&[0, 0, 0, 9]).is_empty());
    assert!(parse_builtins_classes(&[0, 0, 0, 0, 0x22, 0x7f, 0x01]).is_empty());
}

/// Every core Kotlin type is extracted from the real stdlib's
/// `.kotlin_builtins` resources: the soundness guarantee for `K06001`.
#[test]
fn all_core_builtins_are_extracted() {
    let Some(jar) = vlie_binary_archives::detect_kotlin_stdlib() else {
        vlie_test_support::lacks("the Kotlin standard library jar", false);
        return;
    };
    let file = std::fs::File::open(&jar).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let resources: Vec<String> = (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().unwrap().into_owned())
        .filter(|n| n.ends_with(".kotlin_builtins"))
        .collect();
    let mut all = Vec::new();
    for name in resources {
        let mut bytes = Vec::new();
        archive
            .by_name(&name)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        all.extend(
            parse_builtins_classes(&bytes)
                .into_iter()
                .map(|stub| stub.fqn),
        );
    }
    for core in [
        "kotlin.Any",
        "kotlin.Int",
        "kotlin.String",
        "kotlin.Boolean",
        "kotlin.Unit",
        "kotlin.Nothing",
        "kotlin.Array",
        "kotlin.Number",
        "kotlin.Comparable",
        "kotlin.CharSequence",
        "kotlin.Enum",
        "kotlin.Throwable",
        "kotlin.Annotation",
        "kotlin.collections.List",
        "kotlin.collections.Map",
        "kotlin.collections.Map$Entry",
        "kotlin.collections.MutableList",
        "kotlin.ranges.IntRange",
    ] {
        assert!(
            all.iter().any(|n| n == core),
            "core builtin {core} missing: {all:?}"
        );
    }
}

/// `String <: Comparable<String>, CharSequence`, `Int <: Number`,
/// `Comparable` an interface and `Enum` abstract.
#[test]
fn core_supertypes_and_kinds() {
    let Some(bytes) = stdlib_resource("kotlin/kotlin.kotlin_builtins") else {
        return;
    };
    let classes = parse_builtins_classes(&bytes);
    let supers = |fqn: &str| -> Vec<String> {
        class(&classes, fqn)
            .interfaces
            .iter()
            .map(|t| match t {
                TypeRef::Generic { base, .. } => base.to_string(),
                other => crate::display_name(other),
            })
            .collect()
    };
    assert!(
        supers("kotlin.String")
            .iter()
            .any(|s| s == "kotlin.Comparable")
    );
    assert!(
        supers("kotlin.String")
            .iter()
            .any(|s| s == "kotlin.CharSequence")
    );
    assert!(supers("kotlin.Int").iter().any(|s| s == "kotlin.Number"));
    assert_eq!(
        class(&classes, "kotlin.Comparable").kind,
        ClassKind::Interface
    );
    assert_eq!(class(&classes, "kotlin.Enum").modality, Modality::Abstract);
    assert_eq!(class(&classes, "kotlin.String").modality, Modality::Final);
    // `Comparable<in T>`.
    let comparable = class(&classes, "kotlin.Comparable")
        .kotlin_info
        .as_ref()
        .unwrap();
    assert_eq!(comparable.type_parameters[0].variance, KotlinVariance::In);
}

/// `String.length` is a real property member, so
/// `member_is_kotlin_property` holds for it (REQ-9890).
#[test]
fn string_length_is_a_property() {
    let Some(bytes) = stdlib_resource("kotlin/kotlin.kotlin_builtins") else {
        return;
    };
    let classes = parse_builtins_classes(&bytes);
    let string = class(&classes, "kotlin.String");
    let length = string
        .members
        .iter()
        .find(|m| m.name == "length" && matches!(m.kind, MemberKind::Property { .. }))
        .expect("String.length must be a property");
    assert!(
        matches!(&length.kind, MemberKind::Property { is_var: false, getter: Some(g), .. } if g == "getLength")
    );
    assert!(
        length
            .kotlin_info
            .as_ref()
            .is_some_and(|k| k.property().is_some())
    );
    // `String`'s constructor is decoded.
    assert!(
        string
            .members
            .iter()
            .any(|m| matches!(m.kind, MemberKind::Constructor { .. }))
    );
}

/// `List<out E>` keeps its declaration-site variance, `Map.get` returns
/// `V?`, and collection members keep their type parameters.
#[test]
fn collection_members_carry_variance_and_nullability() {
    let Some(bytes) = stdlib_resource("kotlin/collections/collections.kotlin_builtins") else {
        return;
    };
    let classes = parse_builtins_classes(&bytes);
    let list = class(&classes, "kotlin.collections.List");
    assert_eq!(
        list.type_params
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        vec!["E"]
    );
    assert_eq!(
        list.kotlin_info.as_ref().unwrap().type_parameters[0].variance,
        KotlinVariance::Out
    );
    let get = member(list, "get");
    assert_eq!(
        get.signature.return_type,
        Some(TypeRef::TypeVariable("E".into()))
    );
    assert_eq!(
        get.signature.param_types,
        vec![TypeRef::simple("kotlin.Int")]
    );
    let size = list
        .members
        .iter()
        .find(|m| m.name == "size" && matches!(m.kind, MemberKind::Property { .. }))
        .expect("List.size must be a property");
    assert!(size.kotlin_info.as_ref().unwrap().property().is_some());
    assert!(list.members.iter().any(|m| m.name == "getSize"));
    assert!(list.interfaces.iter().any(|t| matches!(
        t,
        TypeRef::Generic { base, args, .. } if base == "kotlin.collections.Collection" && args.len() == 1
    )));
    assert_eq!(
        list.nullability_default,
        vlie_binary_declarations::class_stub::Nullability::NonNull
    );

    let map = class(&classes, "kotlin.collections.Map");
    let get = member(map, "get");
    let f = get.kotlin_info.as_ref().unwrap().function().unwrap();
    assert!(f.return_type.nullable, "Map.get returns V?");
    assert!(
        matches!(&f.return_type.classifier, KotlinClassifier::TypeParameter { name, .. } if name == "V")
    );
    assert!(
        map.kotlin_info
            .as_ref()
            .unwrap()
            .nested_classes
            .iter()
            .any(|n| n == "Entry")
    );

    // `MutableList.add` is an `abstract` member of an interface.
    let mutable = class(&classes, "kotlin.collections.MutableList");
    assert_eq!(member(mutable, "add").modality, Modality::Abstract);
}

/// A `var` builtin property has a setter: `MutableMap.MutableEntry`
/// has none, but `IntArray`'s `size` is a `val`.
#[test]
fn a_val_has_no_setter() {
    let Some(bytes) = stdlib_resource("kotlin/kotlin.kotlin_builtins") else {
        return;
    };
    let classes = parse_builtins_classes(&bytes);
    let array = class(&classes, "kotlin.IntArray");
    let size = array
        .members
        .iter()
        .find(|m| m.name == "size" && matches!(m.kind, MemberKind::Property { .. }))
        .unwrap();
    assert!(matches!(
        &size.kind,
        MemberKind::Property {
            is_var: false,
            setter: None,
            ..
        }
    ));
}

#[test]
fn function_classes_are_synthesized_past_jvm_arity() {
    let classes = synthetic_function_classes();
    let f23 = class(&classes, "kotlin.Function23");
    assert_eq!(f23.type_params.len(), 24);
    assert_eq!(f23.kind, ClassKind::Interface);
    let invoke = member(f23, "invoke");
    let f = invoke.kotlin_info.as_ref().unwrap().function().unwrap();
    assert_eq!(f.value_parameters.len(), 23);
    assert!(f.modifiers.contains(KotlinModifiers::OPERATOR));
    let s2 = class(&classes, "kotlin.coroutines.SuspendFunction2");
    let f = member(s2, "invoke")
        .kotlin_info
        .as_ref()
        .unwrap()
        .function()
        .unwrap();
    assert!(f.modifiers.contains(KotlinModifiers::SUSPEND));
}

#[test]
fn a_callable_reference_type_is_the_function_class_of_its_arity() {
    let classes = synthetic_function_classes();
    let supertypes = |name| -> Vec<_> {
        let info = class(&classes, name).kotlin_info.as_ref().unwrap();
        let name_of = |ty: &KotlinType| match &ty.classifier {
            KotlinClassifier::Class(name) => name.to_string(),
            other => panic!("no class: {other:?}"),
        };
        info.supertypes
            .iter()
            .map(|ty| (name_of(ty), ty.arguments.len()))
            .collect()
    };
    let named = |name: &str, arguments| (name.to_string(), arguments);
    assert_eq!(
        supertypes("kotlin.reflect.KFunction2"),
        [
            named("kotlin.reflect.KFunction", 1),
            named("kotlin.Function2", 3)
        ]
    );
    assert_eq!(
        supertypes("kotlin.reflect.KSuspendFunction0"),
        [
            named("kotlin.reflect.KFunction", 1),
            named("kotlin.coroutines.SuspendFunction0", 1)
        ]
    );
}
