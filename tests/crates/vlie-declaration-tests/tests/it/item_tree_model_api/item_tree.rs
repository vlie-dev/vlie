// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the records of an item tree answer about themselves.

use vlie_core::Language;
use vlie_item_tree::item_tree::Nullability::NotNull;
use vlie_item_tree::{
    Annotation, AnnotationArgument, ClassItem, ClassKind, ClassParameterRole, Item, MemberItem,
    Modifiers, Name, PropertyItem, TypeRef,
};

use super::{names, simple, tree_of};

/// Each flag has a bit of its own, so none reads as another.
#[test]
fn every_modifier_has_a_bit_of_its_own() {
    let all = [
        Modifiers::ABSTRACT,
        Modifiers::FINAL,
        Modifiers::STATIC,
        Modifiers::SEALED,
        Modifiers::DATA,
        Modifiers::INLINE,
        Modifiers::VALUE,
        Modifiers::OPEN,
        Modifiers::OVERRIDE,
        Modifiers::LATEINIT,
        Modifiers::SUSPEND,
        Modifiers::OPERATOR,
        Modifiers::INFIX,
        Modifiers::EXTERNAL,
        Modifiers::TAILREC,
        Modifiers::CROSSINLINE,
        Modifiers::NOINLINE,
        Modifiers::VARARG,
        Modifiers::CONST,
        Modifiers::EXPECT,
        Modifiers::ACTUAL,
        Modifiers::INNER,
        Modifiers::COMPANION,
        Modifiers::ANNOTATION,
        Modifiers::ENUM,
        Modifiers::NATIVE,
        Modifiers::SYNCHRONIZED,
        Modifiers::TRANSIENT,
        Modifiers::VOLATILE,
        Modifiers::STRICTFP,
        Modifiers::DEFAULT,
        Modifiers::FUN,
        Modifiers::NON_SEALED,
        Modifiers::TRANSITIVE,
        Modifiers::REIFIED,
        Modifiers::IMPLICIT,
        Modifiers::DEPRECATED_BY_DOC,
        Modifiers::INHERITED_VISIBILITY,
        Modifiers::SYNTHETIC,
        Modifiers::IMPLICIT_DEFAULT,
        Modifiers::PRIMARY,
    ];
    let mut seen = Modifiers::default();
    assert!(seen.is_empty());
    for (index, flag) in all.into_iter().enumerate() {
        assert_eq!(flag.0.count_ones(), 1, "flag {index}");
        assert!(!seen.contains(flag), "flag {index}");
        seen |= flag;
    }
    assert!(all.into_iter().all(|flag| seen.contains(flag)));
}

/// `inline class` is the older spelling of `value class`.
#[test]
fn a_value_class_is_written_value_or_inline() {
    for (text, expected) in [
        ("@JvmInline value class V(val x: Int)", true),
        ("inline class V(val x: Int)", true),
        ("data class V(val x: Int)", false),
        ("class V(val x: Int)", false),
    ] {
        let tree = tree_of(text, Language::Kotlin);
        assert_eq!(
            class(&tree.items[0]).modifiers.is_value_class(),
            expected,
            "{text}"
        );
    }
}

fn class(item: &Item) -> &ClassItem {
    let Item::Class(class) = item else {
        panic!("no class: {item:?}");
    };
    class
}

fn argument(text: Option<&str>) -> AnnotationArgument {
    AnnotationArgument {
        name: None,
        class_literal: None,
        enum_constant: None,
        boolean: None,
        number: None,
        string_value: text.map(Into::into),
        elements: None,
        annotation: None,
    }
}

#[test]
fn an_annotation_is_matched_by_its_simple_name_and_target() {
    let annotation = |qualifier: &[&str], use_site: Option<&str>| Annotation {
        name: Name::new("JvmName"),
        qualifier: (!qualifier.is_empty()).then(|| names(qualifier)),
        arguments: Box::default(),
        use_site: use_site.map(Name::new),
    };
    for qualifier in [&[][..], &["kotlin", "jvm"]] {
        let annotation = annotation(qualifier, None);
        assert!(annotation.simple_name_is("JvmName"), "{qualifier:?}");
        assert!(!annotation.simple_name_is("kotlin.jvm.JvmName"));
        assert!(!annotation.simple_name_is("jvmName"));
        assert!(!annotation.targets("get"));
    }
    let getter = annotation(&[], Some("get"));
    assert!(getter.targets("get"));
    assert!(!getter.targets("set"));
}

/// Only the first argument gives a name as `@JvmName("title")` does.
#[test]
fn a_string_argument_is_read_from_the_first_place_alone() {
    for (arguments, expected) in [
        (vec![], None),
        (vec![argument(Some("title"))], Some("title")),
        (vec![argument(Some("a")), argument(Some("b"))], Some("a")),
        (vec![argument(None), argument(Some("b"))], None),
        (vec![argument(Some(""))], Some("")),
    ] {
        let annotation = Annotation {
            name: Name::new("JvmName"),
            qualifier: None,
            arguments: arguments.into(),
            use_site: None,
        };
        assert_eq!(annotation.first_string_arg(), expected, "{annotation:?}");
    }
}

/// kotlinc 2.4.20 writes `@A`, `@param:A` and `@all:A` on the constructor's
/// parameter, and every one but `@param:A` on the property or one of its
/// parts.
#[test]
fn a_class_parameters_annotation_is_on_what_its_target_names() {
    for (use_site, on_parameter, on_property) in [
        (None, true, true),
        (Some("param"), true, false),
        (Some("all"), true, true),
        (Some("property"), false, true),
        (Some("field"), false, true),
        (Some("get"), false, true),
        (Some("set"), false, true),
        (Some("setparam"), false, true),
    ] {
        assert_eq!(
            [
                ClassParameterRole::Parameter.has(use_site),
                ClassParameterRole::Property.has(use_site)
            ],
            [on_parameter, on_property],
            "{use_site:?}"
        );
        let target = use_site.map_or_else(String::new, |target| format!("{target}:"));
        let text = format!("class C(@{target}A var x: Int)");
        let tree = tree_of(&text, Language::Kotlin);
        let [
            MemberItem::Constructor(constructor),
            MemberItem::Property(property),
        ] = &*class(&tree.items[0]).members
        else {
            panic!("no constructor and property: {text}");
        };
        assert_eq!(
            [
                constructor.params[0].annotations.len(),
                property.annotations.len()
            ],
            [usize::from(on_parameter), usize::from(on_property)],
            "{text}"
        );
    }
}

/// JLS 9.3, 9.4, 9.5 and 9.6 for what an interface declares, and 8.5.1, 8.9
/// and 8.10 for the member types that are static wherever they stand.
#[test]
fn a_kind_of_type_decides_what_is_implicit() {
    for (kind, public_members, static_member, static_member_types) in [
        (ClassKind::Class, false, false, false),
        (ClassKind::Interface, true, true, true),
        (ClassKind::Enum, false, true, false),
        (ClassKind::Record, false, true, false),
        (ClassKind::AnnotationDecl, true, true, true),
        (ClassKind::Object, false, false, false),
        (ClassKind::CompanionObject, false, false, false),
    ] {
        assert_eq!(
            [
                kind.members_are_implicitly_public(),
                kind.is_implicitly_static_as_member(),
                kind.member_types_are_implicitly_static()
            ],
            [public_members, static_member, static_member_types],
            "{kind:?}"
        );
    }
}

/// JLS 8.9: an enum is implicitly sealed when one of its constants has a
/// class body, and final otherwise.
#[test]
fn an_enum_is_sealed_by_a_constant_with_a_body() {
    for (text, expected) in [
        ("enum E { A { void f() {} } }", true),
        ("enum E { A, B {} }", true),
        ("enum E { A, B }", false),
        ("enum E { A; void f() {} }", false),
        ("enum E { A; enum F { B {} } }", false),
        ("class C { enum F { B {} } }", false),
    ] {
        let tree = tree_of(text, Language::Java);
        assert_eq!(
            class(&tree.items[0]).is_implicitly_sealed_enum(),
            expected,
            "{text}"
        );
    }
}

fn property(text: &str) -> PropertyItem {
    let tree = tree_of(text, Language::Kotlin);
    let [Item::Property(property)] = &*tree.items else {
        panic!("no single property: {text}");
    };
    property.clone()
}

/// An initializer, a delegate and an explicit field's initializer give a
/// property its value, and the field's own type is the stored one.
#[test]
fn a_property_tells_where_its_value_comes_from() {
    let list = |name: &str| TypeRef::Named {
        qualifier: Box::default(),
        name: Name::new(name),
        type_args: Box::new([simple("Int", NotNull)]),
        qualifier_args: Box::default(),
        nullable: NotNull,
    };
    for (text, has_value, stored) in [
        ("val a: Int = 1", true, Some(simple("Int", NotNull))),
        ("val a = 1", true, None),
        (
            "val a: Int by lazy { 1 }",
            true,
            Some(simple("Int", NotNull)),
        ),
        ("val a: Int get() = 1", false, Some(simple("Int", NotNull))),
        (
            "lateinit var a: String",
            false,
            Some(simple("String", NotNull)),
        ),
        (
            "val a: List<Int>\n    field: MutableList<Int> = mutableListOf()",
            true,
            Some(list("MutableList")),
        ),
        (
            "val a: List<Int>\n    field = mutableListOf<Int>()",
            true,
            None,
        ),
        (
            "val a: List<Int>\n    field: MutableList<Int>",
            false,
            Some(list("MutableList")),
        ),
    ] {
        let property = property(text);
        assert_eq!(property.has_value(), has_value, "{text}");
        assert_eq!(property.stored_type_ref(), stored.as_ref(), "{text}");
    }
}

fn members(text: &str, language: Language) -> Vec<MemberItem> {
    class(&tree_of(text, language).items[0]).members.to_vec()
}

#[test]
fn a_static_field_and_an_enum_constant_are_values_of_the_class() {
    for (text, expected) in [
        ("class C { static int a; }", true),
        ("class C { int a; }", false),
        ("interface I { int A = 1; }", true),
        ("enum E { A }", true),
        ("class C { static void f() {} }", false),
        ("class C { static class N {} }", false),
        ("class C { static {} }", false),
    ] {
        let members = members(text, Language::Java);
        assert_eq!(members[0].is_static_value(), expected, "{text}");
    }
}

/// Of a data class and an enum, kotlinc supplies exactly the members the
/// source doesn't write.
#[test]
fn a_generated_member_has_no_source_body() {
    let generated = |text: &str| -> Vec<String> {
        members(text, Language::Kotlin)
            .iter()
            .filter(|member| member.is_generated())
            .map(|member| match member {
                MemberItem::Method(method) => method.name.to_string(),
                MemberItem::Property(property) => property.name.to_string(),
                other => panic!("generated: {other:?}"),
            })
            .collect()
    };
    assert_eq!(
        generated("data class P(val x: Int, var y: Int) { fun z() = 1 }"),
        ["component1", "component2", "copy"]
    );
    assert_eq!(
        generated("enum class E { A; fun f() {} }"),
        ["values", "valueOf", "entries"]
    );
    assert!(generated("class P(val x: Int) { fun copy() = 1 }").is_empty());
}

/// A constructor declares type parameters too (JLS 8.8.4), under the name no
/// identifier spells.
#[test]
fn a_type_parameters_owner_is_named_by_its_method_or_constructor() {
    for (text, expected) in [
        ("class C { <T> void f(T t) {} }", Some("f")),
        ("class C { <T> C(T t) {} }", Some("<init>")),
        ("class C { int f; }", None),
        ("class C { class f<T> {} }", None),
        ("class C { {} }", None),
        ("enum E { f }", None),
    ] {
        let members = members(text, Language::Java);
        assert_eq!(members[0].type_param_owner_name(), expected, "{text}");
    }
}

#[test]
fn a_package_keeps_its_segments() {
    let tree = tree_of("package com.example.app; class C {}", Language::Java);
    let package = tree.package.expect("the file names a package");
    let segments: Vec<String> = package.segments().iter().map(Name::to_string).collect();
    assert_eq!(segments, ["com", "example", "app"]);
    assert_eq!(tree_of("class C {}", Language::Java).package, None);
}
