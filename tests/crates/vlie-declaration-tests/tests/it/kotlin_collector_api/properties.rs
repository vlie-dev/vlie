// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A property with its accessors, its delegate and its backing field.

use vlie_item_tree::{Modifiers, PropertyItem, Visibility};

use super::{annotations_text, items, property, property_text, script, tree, ty};

/// Each accessor of `property`: `get` or `set`, its type, and whether it has
/// a body.
fn accessors(property: &PropertyItem) -> Vec<(&'static str, Option<String>, bool)> {
    property
        .accessors
        .iter()
        .map(|accessor| {
            let name = if accessor.setter { "set" } else { "get" };
            let written = accessor.return_type.as_ref().map(ty);
            (name, written, accessor.has_body)
        })
        .collect()
}

#[test]
fn a_property_keeps_what_gives_it_a_value() {
    for (text, initializer, delegate) in [
        ("val p = 1", true, false),
        ("val p: Int = 1", true, false),
        ("val p by lazy { 1 }", false, true),
        ("val p: Int by d", false, true),
        ("val p: Int", false, false),
        ("lateinit var p: A", false, false),
        ("val p: Int get() = 1", false, false),
        ("val p: Int\n get() { return 1 }", false, false),
        (
            "var p: Int = 1\n get() = field\n set(v) { field = v }",
            true,
            false,
        ),
    ] {
        let p = property(text);
        assert_eq!((p.has_initializer, p.has_delegate), (initializer, delegate));
        assert_eq!(p.has_value(), initializer || delegate, "{text}");
        assert_eq!(p.is_var, text.contains("var "), "{text}");
        assert_eq!(p.has_setter, p.is_var, "{text}");
        assert_eq!(p.explicit_field, None, "{text}");
        assert_eq!(p.stored_type_ref(), p.type_ref.as_ref(), "{text}");
    }
}

#[test]
fn accessors_keep_their_order_body_and_type() {
    let text = |t: &str| Some(t.to_owned());
    for (written, kept) in [
        ("val p = 1", vec![]),
        ("val p: Int get() = 1", vec![("get", None, true)]),
        ("val p: Int get() { return 1 }", vec![("get", None, true)]),
        (
            "val p: Int get(): A<B> = x",
            vec![("get", text("A<B>"), true)],
        ),
        ("val p = 1\n private get", vec![("get", None, false)]),
        ("var p = 1\n private set", vec![("set", None, false)]),
        (
            "var p = 1\n get\n set",
            vec![("get", None, false), ("set", None, false)],
        ),
        (
            "var p = 1\n set(v) { }\n get() = field",
            vec![("set", None, true), ("get", None, true)],
        ),
        ("var p = 1\n set(v: Int) { }", vec![("set", None, true)]),
        ("var p = 1; private set", vec![("set", None, false)]),
    ] {
        let p = property(written);
        assert_eq!(accessors(&p), kept, "{written}");
        let getter = kept.iter().any(|(name, ..)| *name == "get");
        assert_eq!(p.has_getter, getter, "{written}");
    }
}

#[test]
fn a_getters_type_is_the_propertys_when_nothing_else_gives_one() {
    for (text, kept) in [
        ("val p get(): Int = 1", Some("Int")),
        ("val p get(): List<A>? { return null }", Some("List<A>?")),
        // A written type comes first, and then the one the value infers.
        ("val p: Long get(): Int = 1", Some("Long")),
        ("val p = 1L\n get(): Int = 1", None),
        ("val p by d\n get(): Int = 1", None),
        ("val p get() = 1", None),
        ("val p = 1", None),
        ("val p\n field: A = a\n get(): B = b", None),
        ("val p\n field: A\n get(): B = b", Some("B")),
    ] {
        let p = property(text);
        assert_eq!(p.type_ref.as_ref().map(ty).as_deref(), kept, "{text}");
    }
}

#[test]
fn a_setter_has_the_visibility_it_writes() {
    let public = Visibility::Public;
    for (text, own, setter, accessor) in [
        ("var p = 1", public, None, None),
        ("var p = 1\n set", public, None, Some(public)),
        (
            "var p = 1\n private set",
            public,
            Some(Visibility::Private),
            Some(Visibility::Private),
        ),
        (
            "protected var p = 1\n @A internal set(v) {}",
            Visibility::Protected,
            Some(Visibility::Internal),
            Some(Visibility::Internal),
        ),
        (
            "internal var p = 1\n protected set",
            Visibility::Internal,
            Some(Visibility::Protected),
            Some(Visibility::Protected),
        ),
        (
            "private var p = 1\n public set",
            Visibility::Private,
            Some(public),
            Some(public),
        ),
        // Another modifier isn't a visibility, so the property's holds.
        (
            "internal var p = 1\n inline set(v) {}",
            Visibility::Internal,
            None,
            Some(Visibility::Internal),
        ),
    ] {
        let p = property(text);
        assert_eq!((p.visibility, p.setter_visibility), (own, setter), "{text}");
        let written = p.accessors.iter().find(|accessor| accessor.setter);
        assert_eq!(written.map(|accessor| accessor.visibility), accessor);
    }
}

#[test]
fn a_getters_modifiers_are_its_own() {
    let p = property("open val p: Int\n @A inline get() = 1");
    assert_eq!(p.modifiers, Modifiers::OPEN);
    let [getter] = &p.accessors[..] else {
        panic!("{p:?}");
    };
    assert_eq!(getter.modifiers, Modifiers::INLINE);
    assert_eq!(annotations_text(&getter.annotations), "@A");
    assert_eq!(p.setter_visibility, None, "a getter is no setter");
}

#[test]
fn an_explicit_backing_field_keeps_its_type_and_value() {
    for (text, field_type, has_initializer) in [
        ("val p: A\n field = B()", None, true),
        ("val p: A\n field: B = b", Some("B"), true),
        ("val p: A\n field: B<C>", Some("B<C>"), false),
    ] {
        let p = property(text);
        let field = p.explicit_field.as_ref().unwrap();
        assert_eq!(field.type_ref.as_ref().map(ty).as_deref(), field_type);
        assert_eq!(field.has_initializer, has_initializer, "{text}");
        assert!(!p.has_initializer, "{text}: the field has it");
        assert_eq!(p.has_value(), has_initializer, "{text}");
        assert_eq!(property_text(&p), "val p: A", "{text}");
        assert_eq!(p.stored_type_ref(), field.type_ref.as_ref(), "{text}");
    }
    // `field` elsewhere is a name.
    assert_eq!(property("val field: A = a").explicit_field, None);
    let p = property("val p: A get() = field");
    assert_eq!(p.explicit_field, None);
}

#[test]
fn an_extension_property_keeps_its_receiver_and_parameters() {
    let p = property("context(c: C) val <K, V : Any> Map<K, V>.p: Int? get() = null");
    assert_eq!(p.receiver_type.as_ref().map(ty).unwrap(), "Map<K, V>");
    assert_eq!(super::list(&p.type_params, super::type_param), "K, V : Any");
    assert_eq!(super::list(&p.context_params, super::param), "c: C");
    assert_eq!(property_text(&p), "val p: Int?");
    let p = property("val Int.p by d");
    assert_eq!(p.receiver_type.as_ref().map(ty).unwrap(), "Int");
    assert_eq!(p.type_ref, None, "the receiver is no type of the property");
}

#[test]
fn a_value_ends_where_the_next_declaration_starts() {
    for text in [
        "val a = 1\nval b: Int = 2\nfun c() = 3",
        "val a = object : I { val inner = 1 }\nval b: Int = 2\nfun c() = 3",
        "val a = run { val inner = 1; inner }\nval b: Int = f { 2 }\nfun c() = 3",
        "val a = if (x) 1 else 2; val b: Int = 2; fun c() = 3",
        "val a by lazy {\n class Inner\n 1 }\nval b: Int = \"\"\"\nval z = 1\n\"\"\".length\nfun c() = 3",
    ] {
        assert_eq!(items(&tree(text)), "val a; val b: Int; fun c()", "{text}");
        assert_eq!(items(&script(text)), "val a; val b: Int; fun c()");
    }
}
