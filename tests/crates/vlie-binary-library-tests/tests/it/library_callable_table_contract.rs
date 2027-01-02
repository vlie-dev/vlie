// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::ClassStub;
use vlie_binary_declarations::class_stub::{KotlinClassInfo, MemberKind, MemberStub};
use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinMemberKind, KotlinModality, KotlinModifiers, KotlinProperty,
};
use vlie_binary_declarations::kotlin_model::{KotlinMemberInfo, KotlinType, KotlinVisibility};
use vlie_library_index::library_callables::*;

fn property(name: &str, receiver: Option<KotlinType>) -> MemberStub {
    MemberStub {
        name: name.into(),
        kind: MemberKind::Property {
            is_static: true,
            is_var: false,
            is_const: false,
            is_lateinit: false,
            getter: None,
            setter: None,
            backing_field: None,
        },
        kotlin_info: Some(KotlinMemberInfo::Property(Box::new(KotlinProperty {
            name: name.into(),
            visibility: KotlinVisibility::Public,
            modality: KotlinModality::Final,
            member_kind: KotlinMemberKind::Declaration,
            modifiers: KotlinModifiers::default(),
            type_parameters: Vec::new(),
            receiver,
            context_receivers: Vec::new(),
            context_parameters: Vec::new(),
            return_type: KotlinType::class("kotlin.Int"),
            getter: None,
            getter_contract: None,
            setter: None,
            setter_parameter: None,
            jvm: JvmPropertySignature::default(),
            annotations: Vec::new(),
            hidden_api_since: None,
        }))),
        ..MemberStub::default()
    }
}

fn facade(fqn: &str, package: Option<&str>, members: Vec<MemberStub>) -> ClassStub {
    let mut stub = ClassStub::new(fqn.into());
    stub.members = members;
    stub.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        package_name: package.map(SmolStr::new),
        ..KotlinClassInfo::default()
    });
    stub
}

fn built(stubs: &[ClassStub]) -> LibraryCallables {
    let mut builder = CallablesBuilder::default();
    for stub in stubs {
        builder.add(&stub.fqn, stub);
    }
    builder.finish()
}

/// Ambiguously reconciled facade functions remain in the package name
/// index. JVM artifacts and private recovery candidates stay absent.
#[test]
fn ambiguous_facade_methods_stay_visible_in_index() {
    let method = |name: &str, visibility| MemberStub {
        name: name.into(),
        kind: MemberKind::Method {
            is_static: true,
            is_default: false,
            is_vararg: false,
        },
        visibility,
        ..MemberStub::default()
    };
    let mut stub = facade(
        "p.FKt",
        None,
        vec![
            method("call", vlie_binary_declarations::Visibility::Public),
            method("call", vlie_binary_declarations::Visibility::Public),
            method("forwarder", vlie_binary_declarations::Visibility::Public),
            method("private", vlie_binary_declarations::Visibility::Private),
        ],
    );
    stub.ambiguous_kotlin_function_members = vec![0, 1, 3];
    let table = built(&[stub]);
    assert_eq!(
        table
            .named("call")
            .map(|entry| entry.index)
            .collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(table.named("forwarder").count(), 0);
    assert_eq!(table.named("private").count(), 0);
}

/// The table is the same whatever order the archive lists its classes
/// in, and a declaration's package is the one its metadata names.
#[test]
fn a_table_does_not_depend_on_class_order() {
    let string = || Some(KotlinType::class("kotlin.String"));
    let a = facade("p.AKt", None, vec![property("x", string())]);
    let b = facade("jvm.BKt", Some("q"), vec![property("x", string())]);
    let table = built(&[a.clone(), b.clone()]);
    assert_eq!(table, built(&[b, a]));
    let found: Vec<_> = table
        .named("x")
        .map(|c| (c.facade, c.package, c.receiver))
        .collect();
    assert_eq!(
        found,
        [
            ("jvm.BKt", "q", Some("kotlin.String")),
            ("p.AKt", "p", Some("kotlin.String")),
        ]
    );
    assert_eq!(table.extensions_on("kotlin.String", None).count(), 2);
    assert_eq!(table.extensions_on("kotlin.Strin", None).count(), 0);
    assert_eq!(table.named("").count(), 0);
}

/// A member of a class that is no facade is no top-level declaration.
#[test]
fn only_a_facade_contributes() {
    let mut class = facade("p.Box", None, vec![property("size", None)]);
    if let Some(info) = &mut class.kotlin_info {
        info.is_file_facade = false;
    }
    assert!(built(&[class]).is_empty());
}

/// An extension is found by its receiver and name under the Kotlin key of
/// a JVM class its metadata names, and under no other spelling.
#[test]
fn a_mapped_jvm_receiver_is_filed_under_its_kotlin_key() {
    let on = |class: &str| Some(KotlinType::class(class));
    let table = built(&[facade(
        "p.AKt",
        None,
        vec![
            property("a", on("java.lang.Integer")),
            property("b", on("kotlin.Int")),
            property("c", on("java.util.Map$Entry")),
            property("d", on("kotlin.jvm.functions.Function1")),
        ],
    )]);
    let names = |receiver: &str, name| -> Vec<&str> {
        table
            .extensions_on(receiver, name)
            .map(|c| c.name)
            .collect()
    };
    assert_eq!(names("kotlin.Int", None), ["a", "b"]);
    assert_eq!(names("kotlin.Int", Some("b")), ["b"]);
    assert_eq!(names("kotlin.Int", Some("c")), [""; 0]);
    assert_eq!(names("java.lang.Integer", None), [""; 0]);
    assert_eq!(names("kotlin.collections.Map.Entry", None), ["c"]);
    assert_eq!(names("kotlin.Function1", None), ["d"]);
}

/// A stored table that a binary search could misread is not served: one
/// whose positions point outside it, whose rows are out of order or
/// repeated, or whose extension rows are not its extensions.
#[test]
fn a_malformed_table_is_not_intact() {
    let on = |class: &str| Some(KotlinType::class(class));
    let table = built(&[facade(
        "p.AKt",
        None,
        vec![
            property("x", on("kotlin.String")),
            property("y", on("kotlin.Int")),
            property("z", None),
        ],
    )]);
    assert!(table.is_intact());
    assert!(LibraryCallables::default().is_intact());
    assert!(sample().is_intact());
    let wire = serde_json::to_value(&table).unwrap();
    for (what, tear) in [
        (
            "facades",
            (|v| v["facades"].as_array_mut().unwrap().clear()) as fn(&mut serde_json::Value),
        ),
        ("receivers", |v| {
            v["receivers"].as_array_mut().unwrap().clear();
        }),
        ("entries", |v| {
            v["entries"].as_array_mut().unwrap().clear();
        }),
        ("receiver order", |v| {
            v["receivers"].as_array_mut().unwrap().reverse();
        }),
        ("a repeated receiver", |v| {
            let receivers = v["receivers"].as_array_mut().unwrap();
            receivers[1] = receivers[0].clone();
        }),
        ("entry order", |v| {
            v["entries"].as_array_mut().unwrap().reverse();
        }),
        ("extension order", |v| {
            v["extensions"].as_array_mut().unwrap().reverse();
        }),
        ("a plain declaration", |v| {
            v["extensions"].as_array_mut().unwrap()[1] = serde_json::json!(2);
        }),
        ("a missing extension", |v| {
            v["extensions"].as_array_mut().unwrap().truncate(1);
        }),
        ("a repeated extension", |v| {
            let extensions = v["extensions"].as_array_mut().unwrap();
            extensions[1] = extensions[0].clone();
        }),
    ] {
        let mut torn_wire = wire.clone();
        tear(&mut torn_wire);
        let torn: LibraryCallables = serde_json::from_value(torn_wire).unwrap();
        assert!(!torn.is_intact(), "{what}: {torn:?}");
    }
}

/// A table with every kind of entry, for the test that pins the stored
/// layout.
pub fn sample() -> LibraryCallables {
    serde_json::from_value(serde_json::json!({
        "facades": [
            { "class": "jvm.FooKt", "package": "p" }
        ],
        "receivers": [ANY_RECEIVER],
        "entries": [
            {
                "name": "a",
                "facade": 0,
                "kind": "Function",
                "index": 1,
                "receiver": 0,
                "internal": false
            },
            {
                "name": "b",
                "facade": 0,
                "kind": "Property",
                "index": 1,
                "receiver": null,
                "internal": false
            },
            {
                "name": "c",
                "facade": 0,
                "kind": "TypeAlias",
                "index": 1,
                "receiver": null,
                "internal": false
            }
        ],
        "extensions": [0]
    }))
    .unwrap()
}
