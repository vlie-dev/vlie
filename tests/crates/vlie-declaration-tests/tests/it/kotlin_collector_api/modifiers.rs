// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The modifiers and the visibility of a Kotlin declaration.

use vlie_item_tree::{ClassKind, Modifiers, Visibility};

use super::{class, constructors, function, method, property};

/// Each modifier word with the flag it sets.
const WORDS: [(&str, Modifiers); 24] = [
    ("abstract", Modifiers::ABSTRACT),
    ("final", Modifiers::FINAL),
    ("open", Modifiers::OPEN),
    ("lateinit", Modifiers::LATEINIT),
    ("tailrec", Modifiers::TAILREC),
    ("inline", Modifiers::INLINE),
    ("noinline", Modifiers::NOINLINE),
    ("crossinline", Modifiers::CROSSINLINE),
    ("reified", Modifiers::REIFIED),
    ("suspend", Modifiers::SUSPEND),
    ("external", Modifiers::EXTERNAL),
    ("actual", Modifiers::ACTUAL),
    ("expect", Modifiers::EXPECT),
    ("inner", Modifiers::INNER),
    ("const", Modifiers::CONST),
    ("vararg", Modifiers::VARARG),
    ("operator", Modifiers::OPERATOR),
    ("infix", Modifiers::INFIX),
    ("data", Modifiers::DATA),
    ("sealed", Modifiers::SEALED),
    ("value", Modifiers::VALUE),
    ("annotation", Modifiers::ANNOTATION),
    ("enum", Modifiers::ENUM),
    ("companion", Modifiers::COMPANION),
];

#[test]
fn each_word_sets_its_flag_alone() {
    for (word, flag) in WORDS {
        let f = function(&format!("{word} fun f() {{}}"));
        assert_eq!(f.modifiers, flag, "{word}");
        assert_eq!(f.visibility, Visibility::Public, "{word}");
        // The same word elsewhere in the declaration is a name.
        let f = function(&format!("fun {word}({word}: Int) {{}}"));
        assert_eq!(f.modifiers, Modifiers::EMPTY, "{word}");
        assert_eq!(f.params[0].modifiers, Modifiers::EMPTY, "{word}");
        assert_eq!(f.name.as_str(), word);
    }
}

#[test]
fn modifiers_join_in_any_order_and_across_annotations() {
    let joined = Modifiers::SUSPEND | Modifiers::INLINE | Modifiers::OPERATOR;
    for written in [
        "suspend inline operator",
        "operator suspend inline",
        "suspend @A inline @B(1) operator",
        "suspend /* a */ inline // b\n operator",
        "suspend suspend inline operator",
    ] {
        let f = function(&format!("{written} fun f() {{}}"));
        assert_eq!(f.modifiers, joined, "{written}");
    }
}

#[test]
fn a_visibility_word_sets_the_visibility() {
    for (word, visibility) in [
        ("public", Visibility::Public),
        ("private", Visibility::Private),
        ("protected", Visibility::Protected),
        ("internal", Visibility::Internal),
    ] {
        let item = class(&format!(
            "{word} class C {word} constructor({word} val x: Int) {{\n\
             {word} constructor() : this(1)\n {word} fun f() {{}}\n\
             {word} class N\n {word} companion object }}"
        ));
        assert_eq!(item.visibility, visibility, "{word}");
        for constructor in constructors(&item) {
            assert_eq!(constructor.visibility, visibility, "{word}");
        }
        assert_eq!(method(&item, "f").visibility, visibility, "{word}");
        let p = property(&format!("{word} val p = 1"));
        assert_eq!((p.visibility, p.setter_visibility), (visibility, None));
        assert!(p.modifiers.is_empty(), "{word}");
    }
}

#[test]
fn an_override_without_a_visibility_inherits_one() {
    let inherited = Modifiers::OVERRIDE | Modifiers::INHERITED_VISIBILITY;
    for (written, modifiers, visibility) in [
        ("override", inherited, Visibility::Public),
        (
            "final override",
            inherited | Modifiers::FINAL,
            Visibility::Public,
        ),
        ("override public", Modifiers::OVERRIDE, Visibility::Public),
        ("public override", Modifiers::OVERRIDE, Visibility::Public),
        (
            "protected override",
            Modifiers::OVERRIDE,
            Visibility::Protected,
        ),
        (
            "internal override",
            Modifiers::OVERRIDE,
            Visibility::Internal,
        ),
        ("", Modifiers::EMPTY, Visibility::Public),
    ] {
        let item = class(&format!(
            "class C({written} val x: Int) {{ {written} fun f() {{}} }}"
        ));
        let f = method(&item, "f");
        assert_eq!(
            (f.modifiers, f.visibility),
            (modifiers, visibility),
            "{written}"
        );
        let Some(vlie_item_tree::MemberItem::Property(x)) = item.members.get(1) else {
            panic!("{item:?}");
        };
        assert_eq!(
            (x.modifiers, x.visibility),
            (modifiers, visibility),
            "{written}"
        );
    }
}

#[test]
fn modifiers_stand_on_both_sides_of_a_context_clause() {
    for written in [
        "private context(a: A) inline fun f() {}",
        "context(a: A) private inline fun f() {}",
        "private inline context(a: A) fun f() {}",
    ] {
        let f = function(written);
        assert_eq!(
            (f.visibility, f.modifiers, f.context_params.len()),
            (Visibility::Private, Modifiers::INLINE, 1),
            "{written}"
        );
    }
}

#[test]
fn the_modifiers_of_a_type_are_not_the_declarations() {
    let p = property("val p: suspend () -> Unit = {}");
    assert_eq!(p.modifiers, Modifiers::EMPTY);
    let f = function("fun f(x: suspend () -> Unit): Array<out Int> = y");
    assert_eq!(f.modifiers, Modifiers::EMPTY);
    assert_eq!(f.params[0].modifiers, Modifiers::EMPTY);
    let f = function("inline fun f(noinline x: suspend () -> Unit, crossinline y: () -> Unit) {}");
    assert_eq!(f.modifiers, Modifiers::INLINE);
    assert_eq!(f.params[0].modifiers, Modifiers::NOINLINE);
    assert_eq!(f.params[1].modifiers, Modifiers::CROSSINLINE);
}

#[test]
fn a_functional_interface_has_the_modifier_fun() {
    let item = class("fun interface F { fun run() }");
    assert_eq!(
        (item.kind, item.modifiers),
        (ClassKind::Interface, Modifiers::FUN)
    );
    let item = class("interface F { fun run() }");
    assert_eq!(item.modifiers, Modifiers::EMPTY);
    // Every interface is abstract, so writing it changes nothing.
    let item = class("abstract interface F");
    assert_eq!(item.modifiers, Modifiers::EMPTY);
    let item = class("sealed abstract class F");
    assert_eq!(item.modifiers, Modifiers::SEALED | Modifiers::ABSTRACT);
}
