// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The members the compiler gives an enum class and a data class.

use vlie_core::{FileId, Language};
use vlie_item_tree::{
    ClassItem, FunctionItem, Item, MemberItem, Modifiers, PropertyItem, TypeRef, Visibility,
    declaration_nodes,
};
use vlie_parse_queries::ParseMode;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use super::{class, parse, property_text, signature, tree};

fn generated(class: &ClassItem) -> Vec<&FunctionItem> {
    class
        .members
        .iter()
        .filter(|member| member.is_generated())
        .filter_map(|member| match member {
            MemberItem::Method(method) => Some(method),
            _ => None,
        })
        .collect()
}

fn signatures(text: &str) -> Vec<String> {
    generated(&class(text)).into_iter().map(signature).collect()
}

/// The generated property of `class`, which only an enum class has.
fn entries(class: &ClassItem) -> Option<&PropertyItem> {
    class.members.iter().find_map(|member| match member {
        MemberItem::Property(property) if member.is_generated() => Some(property),
        _ => None,
    })
}

#[test]
fn an_enum_class_has_its_static_members() {
    for text in [
        "enum class E { A, B }",
        "enum class E",
        "enum class E(val x: Int) { A(1) { fun f() {} }; fun g() {} }",
    ] {
        let item = class(text);
        let methods = generated(&item);
        let written: Vec<_> = methods.iter().map(|method| signature(method)).collect();
        assert_eq!(
            written,
            [
                "fun values(): kotlin.Array<E>",
                "fun valueOf(value: kotlin.String): E",
            ],
            "{text}"
        );
        let entries = entries(&item).unwrap();
        assert_eq!(
            property_text(entries),
            "val entries: kotlin.enums.EnumEntries<E>",
            "{text}"
        );
        let of_property = [(entries.visibility, entries.modifiers, entries.ast_id)];
        for (visibility, modifiers, cause) in methods
            .iter()
            .map(|method| (method.visibility, method.modifiers, method.ast_id))
            .chain(of_property)
        {
            assert_eq!(visibility, Visibility::Public, "{text}");
            assert_eq!(modifiers, Modifiers::STATIC | Modifiers::SYNTHETIC);
            assert_eq!(cause, item.ast_id, "{text}: the class causes it");
        }
    }
    for text in ["class E { }", "sealed class E", "object E", "interface E"] {
        let item = class(text);
        assert!(generated(&item).is_empty(), "{text}");
        assert_eq!(entries(&item), None, "{text}");
    }
    // A class without a name has no type to write in them.
    assert!(generated(&class("enum class { A }")).is_empty());
}

#[test]
fn a_data_class_has_a_component_for_each_property() {
    assert_eq!(
        signatures("data class D(val x: Int, var y: List<String>?)"),
        [
            "fun component1(): Int",
            "fun component2(): List<String>?",
            "fun copy(x: Int = ..., y: List<String>? = ...): D",
        ]
    );
    // A written default is the constructor's, and `copy` has its own.
    assert_eq!(
        signatures("data class D(val x: Int = 1)"),
        ["fun component1(): Int", "fun copy(x: Int = ...): D"]
    );
    assert_eq!(
        signatures("class D(val x: Int)"),
        Vec::<String>::new(),
        "only a data class has them"
    );
    assert_eq!(signatures("data object D"), Vec::<String>::new());
    for text in ["data class D()", "data class D"] {
        let members = signatures(text);
        assert!(
            !members.iter().any(|member| member.contains("component")),
            "{text}: {members:?}"
        );
    }
}

#[test]
fn a_generic_data_class_copies_to_its_own_type() {
    let item = class("data class D<A, out B : Any>(val a: A, val b: B)");
    let copy = generated(&item).pop().unwrap();
    assert_eq!(signature(copy), "fun copy(a: A = ..., b: B = ...): D<A, B>");
    let Some(TypeRef::Named { nullable, .. }) = &copy.return_type else {
        panic!("{copy:?}");
    };
    assert_eq!(*nullable, Nullability::NotNull);
}

#[test]
fn a_component_is_as_visible_as_its_property() {
    let item = class(
        "data class D private constructor(val a: Int, private val b: Int, \
         internal val c: Int, protected val d: Int, public val e: Int)",
    );
    let members: Vec<_> = generated(&item)
        .into_iter()
        .map(|member| (member.name.as_str(), member.visibility))
        .collect();
    assert_eq!(
        members,
        [
            ("component1", Visibility::Public),
            ("component2", Visibility::Private),
            ("component3", Visibility::Internal),
            ("component4", Visibility::Protected),
            ("component5", Visibility::Public),
            // `copy` stays public whatever the constructor's visibility is.
            ("copy", Visibility::Public),
        ]
    );
}

#[test]
fn components_are_operators_and_copy_is_not() {
    let item = class("data class D(val x: Int)");
    let [component, copy] = generated(&item)[..] else {
        panic!("{item:?}");
    };
    assert_eq!(
        component.modifiers,
        Modifiers::OPERATOR | Modifiers::SYNTHETIC
    );
    assert_eq!(copy.modifiers, Modifiers::SYNTHETIC);
    assert!(!component.has_body && !copy.has_body);
    assert!(!copy.params[0].has_default, "no default is written");
    assert!(
        copy.params[0]
            .modifiers
            .contains(Modifiers::IMPLICIT_DEFAULT)
    );
}

#[test]
fn a_parameter_that_declares_no_property_has_no_component() {
    // The language rejects such a parameter, and the rest keep their numbers
    // among the properties.
    assert_eq!(
        signatures("data class D(val x: Int, y: Int, val z: String)"),
        [
            "fun component1(): Int",
            "fun component2(): String",
            "fun copy(x: Int = ..., z: String = ...): D",
        ]
    );
    // A property of the body is no component either.
    assert_eq!(
        signatures("data class D(val x: Int) { val y = 1; fun f() {} }"),
        ["fun component1(): Int", "fun copy(x: Int = ...): D"]
    );
    assert_eq!(
        signatures("data class D(y: Int) { val y = 1 }"),
        Vec::<String>::new(),
        "a body property with the parameter's name"
    );
}

#[test]
fn a_recovered_property_keeps_its_place() {
    assert_eq!(
        signatures("data class D(val x, val y: Int)"),
        [
            "fun component1(): <error>",
            "fun component2(): Int",
            "fun copy(x: <error> = ..., y: Int = ...): D",
        ]
    );
}

#[test]
fn a_component_leads_to_its_parameter() {
    let text = "class Before(val a: Int)\ndata class D(val x: Int, val y: Int)";
    let tree = tree(text);
    let Some(Item::Class(item)) = tree.items.get(1) else {
        panic!("{tree:?}");
    };
    assert_eq!(tree.file, FileId::new(0));
    let nodes = declaration_nodes(&parse(text, ParseMode::Full), Language::Kotlin);
    let causes: Vec<_> = generated(item)
        .into_iter()
        .map(|member| {
            let node = &nodes[member.ast_id.0 as usize];
            (node.kind(), node.text().to_string().trim().to_owned())
        })
        .collect();
    assert_eq!(
        causes,
        [
            (SyntaxKind::KT_CLASS_PARAM, "val x: Int".to_owned()),
            (SyntaxKind::KT_CLASS_PARAM, "val y: Int".to_owned()),
            (
                SyntaxKind::KT_CLASS_DECL,
                "data class D(val x: Int, val y: Int)".to_owned()
            ),
        ]
    );
}

#[test]
fn a_vararg_property_keeps_its_array_type() {
    // The language rejects a `vararg` in a data class. Its component has the
    // type of the property and not the one of an argument.
    assert_eq!(
        signatures("data class D(vararg val x: Int)")[0],
        "fun component1(): kotlin.IntArray"
    );
}
