// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Bytecode metadata reconciliation across package relocations.

use std::io::Read;
use std::path::Path;
use vlie_binary_declarations::class_stub::{ClassStub, MemberKind};
use vlie_binary_declarations::kotlin_model::{
    KotlinAnnotationValue, KotlinMemberInfo, KotlinProperty,
};
use vlie_class_file::parse_class_from_bytes;

fn read_jar_class(jar_name: &str, entry_path: &str) -> ClassStub {
    let jar_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(jar_name);
    let file = std::fs::File::open(&jar_path).expect("fixture jar");
    let mut archive = zip::ZipArchive::new(file).expect("zip archive");
    let mut entry = archive.by_name(entry_path).expect("class entry");
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).expect("read class bytes");
    parse_class_from_bytes(&bytes).expect("parse class stub")
}

fn tag_ids<'a>(
    anns: &'a [vlie_binary_declarations::kotlin_model::KotlinAnnotation],
    class: &str,
) -> Vec<&'a str> {
    anns.iter()
        .filter(|a| a.class == class)
        .filter_map(|a| {
            a.arguments.iter().find_map(|(k, v)| {
                (k == "id").then_some(v).and_then(|v| match v {
                    KotlinAnnotationValue::String(s) => Some(s.as_str()),
                    _ => None,
                })
            })
        })
        .collect()
}

/// The annotations on the getter of `property` (`@get:`).
fn getter_annotations(
    property: &KotlinProperty,
) -> &[vlie_binary_declarations::kotlin_model::KotlinAnnotation] {
    property
        .getter
        .as_ref()
        .map_or(&[][..], |getter| &getter.annotations[..])
}

/// Compiled replacement-relocated JAR (`orig/ann/` -> `shaded/ann/`) reconciles
/// every method, constructor, property, and binary annotation (`@Tag` on
/// constructor, function, property getter, field, and `$annotations` synthetic
/// method) without duplicating any member.
#[test]
fn compiled_relocated_jar_preserves_members_and_binary_annotations() {
    let holder = read_jar_class(
        "relocated-annotations.jar",
        "shaded/ann/AnnotatedHolder.class",
    );

    // No duplicated functions under replacement relocation, including primitive
    // bound, class+interface bound, Array<in Foo>, and value-class param.
    for name in ["take", "primBound", "multiBound", "contraArray"] {
        let matches: Vec<_> = holder.members.iter().filter(|m| m.name == name).collect();
        assert_eq!(
            matches.len(),
            1,
            "method {name} must not be duplicated under replacement relocation"
        );
        assert!(matches[0].kotlin_info.is_some());
    }
    let value_param_methods: Vec<_> = holder
        .members
        .iter()
        .filter(|m| {
            matches!(
                &m.kotlin_info,
                Some(KotlinMemberInfo::Function(f)) if f.name == "valueParam"
            )
        })
        .collect();
    assert_eq!(value_param_methods.len(), 1);
    assert!(
        !value_param_methods[0].jvm_descriptor.is_empty(),
        "value-class method must pair with its mangled bytecode method"
    );

    // Binary annotations on relocated constructor, function, property
    // getter/field, and extension property `$annotations` synthetic method.
    let ctor = holder
        .members
        .iter()
        .find_map(|m| match &m.kotlin_info {
            Some(KotlinMemberInfo::Constructor(c)) => Some(c),
            _ => None,
        })
        .expect("reconciled constructor");
    assert_eq!(tag_ids(&ctor.annotations, "shaded.ann.Tag"), vec!["ctor"]);
    assert_eq!(
        ctor.jvm_signature.as_ref().map(|s| s.desc.as_str()),
        Some("(Lshaded/ann/Foo;)V")
    );

    let take = holder
        .members
        .iter()
        .find_map(|m| match &m.kotlin_info {
            Some(KotlinMemberInfo::Function(f)) if f.name == "take" => Some(f),
            _ => None,
        })
        .expect("reconciled take");
    assert_eq!(tag_ids(&take.annotations, "shaded.ann.Tag"), vec!["fn"]);
    assert_eq!(
        take.jvm_signature.as_ref().map(|s| s.desc.as_str()),
        Some("(Lshaded/ann/Foo;)Lshaded/ann/Foo;")
    );

    let prop = holder
        .members
        .iter()
        .find_map(|m| match &m.kotlin_info {
            Some(KotlinMemberInfo::Property(p)) if p.name == "prop" => Some(p),
            _ => None,
        })
        .expect("reconciled prop");
    assert_eq!(
        tag_ids(getter_annotations(prop), "shaded.ann.Tag"),
        vec!["getter"]
    );
    assert_eq!(
        tag_ids(&prop.annotations, "shaded.ann.FieldTag"),
        vec!["field"]
    );
    assert_eq!(
        prop.jvm.getter.as_ref().map(|s| s.desc.as_str()),
        Some("()Lshaded/ann/Foo;")
    );
    assert_eq!(
        prop.jvm.setter.as_ref().map(|s| s.desc.as_str()),
        Some("(Lshaded/ann/Foo;)V")
    );

    let ext = holder
        .members
        .iter()
        .find_map(|m| match &m.kotlin_info {
            Some(KotlinMemberInfo::Property(p)) if p.name == "ext" => Some(p),
            _ => None,
        })
        .expect("reconciled ext");
    assert_eq!(
        tag_ids(&ext.annotations, "shaded.ann.Tag"),
        vec!["ext-prop"],
        "relocated synthetic annotation method getExt$annotations must retain @Tag"
    );
    assert_eq!(
        ext.jvm.synthetic_method.as_ref().map(|s| s.desc.as_str()),
        Some("(Lshaded/ann/Foo;)V")
    );

    // Inner class constructor and outer-type-parameter member reconcile cleanly.
    let inner = read_jar_class(
        "relocated-annotations.jar",
        "shaded/ann/AnnotatedHolder$Inner.class",
    );
    let outer_bound: Vec<_> = inner
        .members
        .iter()
        .filter(|m| m.name == "outerBound")
        .collect();
    assert_eq!(outer_bound.len(), 1);
    assert!(outer_bound[0].kotlin_info.is_some());
    let inner_ctors: Vec<_> = inner
        .members
        .iter()
        .filter(|m| matches!(m.kind, MemberKind::Constructor { .. }))
        .collect();
    assert_eq!(inner_ctors.len(), 1);
    assert!(matches!(
        &inner_ctors[0].kotlin_info,
        Some(KotlinMemberInfo::Constructor(c))
            if c.jvm_signature.as_ref().is_some_and(|s| s.desc == "(Lshaded/ann/AnnotatedHolder;Lshaded/ann/Foo;)V")
    ));
}

/// In an ordinary non-relocated class with same-named member and extension
/// properties (`val String.x` beside `private val x`, and `private val y`
/// beside `val String.y`), binary annotations stay attached only to the
/// property whose own JVM signature owns that getter or backing field.
#[test]
fn non_relocated_same_named_properties_do_not_bleed_annotations() {
    let priv_cls = read_jar_class("relocated-annotations.jar", "plain/ann/Priv.class");

    let props: Vec<&KotlinProperty> = priv_cls
        .members
        .iter()
        .filter_map(|m| match &m.kotlin_info {
            Some(KotlinMemberInfo::Property(p)) => Some(p.as_ref()),
            _ => None,
        })
        .collect();

    let ext_x = props
        .iter()
        .find(|p| p.name == "x" && p.receiver.is_some())
        .expect("String.x");
    let priv_x = props
        .iter()
        .find(|p| p.name == "x" && p.receiver.is_none())
        .expect("private val x");
    assert_eq!(
        tag_ids(getter_annotations(ext_x), "plain.ann.PlainTag"),
        vec!["ext-getter"]
    );
    assert!(
        tag_ids(&priv_x.annotations, "plain.ann.PlainTag").is_empty()
            && tag_ids(getter_annotations(priv_x), "plain.ann.PlainTag").is_empty(),
        "private val x must not inherit @get:PlainTag from String.x"
    );

    let priv_y = props
        .iter()
        .find(|p| p.name == "y" && p.receiver.is_none())
        .expect("private val y");
    let ext_y = props
        .iter()
        .find(|p| p.name == "y" && p.receiver.is_some())
        .expect("String.y");
    assert_eq!(
        tag_ids(&priv_y.annotations, "plain.ann.PlainTag"),
        vec!["priv-field"]
    );
    assert!(
        tag_ids(&ext_y.annotations, "plain.ann.PlainTag").is_empty(),
        "String.y must not inherit @field:PlainTag from private val y"
    );
}
