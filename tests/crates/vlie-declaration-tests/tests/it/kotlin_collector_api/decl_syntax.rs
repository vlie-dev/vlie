// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The syntax found again from a Kotlin declaration's node, the same text in
//! a full parse and in a diet one.

use vlie_core::Language;
use vlie_item_tree::decl_syntax::{
    KotlinBody, annotation_nodes, class_parameter_annotation_nodes, default_value_node,
    default_value_nodes, kotlin_body, kotlin_node_annotations, kt_expression_body_range,
    parameter_nodes,
};
use vlie_item_tree::{ClassParameterRole, declaration_nodes};
use vlie_parse_queries::{ParseMode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{MODES, annotations_text, parse};

const KOTLIN: [Language; 2] = [Language::Kotlin, Language::KotlinScript];

/// The first declaration of `text` whose node is of `kind`.
fn declaration(text: &str, kind: SyntaxKind, mode: ParseMode) -> SyntaxNode {
    declaration_nodes(&parse(text, mode), Language::Kotlin)
        .into_iter()
        .find(|node| node.kind() == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {text:?}"))
}

fn texts(nodes: &[SyntaxNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|node| node.text().to_string().trim().to_owned())
        .collect()
}

/// The source of the first function's expression body in `text`, or the form
/// of its body.
fn body(text: &str) -> String {
    let [full, diet] = MODES.map(|mode| {
        let node = declaration(text, SyntaxKind::KT_FUN_DECL, mode);
        let found = kotlin_body(&node);
        let range = kt_expression_body_range(&node);
        match found {
            Some(KotlinBody::Expression(body)) => {
                assert_eq!(range, Some(body), "{text}");
                text[body].to_owned()
            }
            Some(KotlinBody::Block) => {
                assert_eq!(range, None, "{text}");
                "block".to_owned()
            }
            None => {
                assert_eq!(range, None, "{text}");
                "none".to_owned()
            }
        }
    });
    assert_eq!(full, diet, "the parse modes disagree for {text:?}");
    full
}

#[test]
fn a_body_is_found_past_whatever_the_signature_writes() {
    for (text, found) in [
        ("fun f() {}", "block"),
        ("fun f()", "none"),
        ("fun f(): Int", "none"),
        ("fun f() { val x = 1 }", "block"),
        ("fun f(a: Int = 1) {}", "block"),
        ("fun f(a: Int = 1)", "none"),
        ("fun f(a: Int = 1) = a", " = a"),
        ("fun <T> f() where T : A = 1", " = 1"),
        (
            "fun <T> T.f(x: () -> Unit): (Int) -> Unit = { y -> x() }",
            " = { y -> x() }",
        ),
        ("@A(x = 1) private fun f() = 2", " = 2"),
        (
            "context(c: C) fun f() = object : I { val x = 1 }",
            " = object : I { val x = 1 }",
        ),
        ("fun f() = { }\nfun g() = 2", " = { }"),
        (
            "fun f() = if (a == b) 1 else 2\nval x = 3",
            " = if (a == b) 1 else 2",
        ),
        ("fun f() = g { x -> x }\nval y = 1", " = g { x -> x }"),
    ] {
        assert_eq!(body(text), found, "{text}");
    }
}

#[test]
fn a_bodys_range_counts_bytes_and_keeps_the_trivia_before_it() {
    for (text, found) in [
        ("fun é() = \"ü😀\"", " = \"ü😀\""),
        ("/* 😀 */ fun `名`(x: 型)=x", "=x"),
        ("fun f() // why é\n    = 1", " // why é\n    = 1"),
        ("fun f()\r\n\t= 1\r\nfun g() {}", "\r\n\t= 1"),
        ("fun f() /* a */ /* b */ = 1", " /* a */ /* b */ = 1"),
        ("fun f() =\n\n  // c\n  1", " =\n\n  // c\n  1"),
    ] {
        assert_eq!(body(text), found, "{text:?}");
    }
}

#[test]
fn an_unfinished_expression_body_is_still_one() {
    for text in ["fun f() =", "fun f() = ", "fun f() =\nfun g() {}"] {
        for mode in MODES {
            let node = declaration(text, SyntaxKind::KT_FUN_DECL, mode);
            let range = kt_expression_body_range(&node).unwrap();
            assert!(text[range].trim_end().ends_with('='), "{text:?} {mode:?}");
        }
    }
}

#[test]
fn parameters_keep_their_text_through_trivia_and_any_script() {
    let text = "class C( /* 😀 */ val é : Int = 1 , // after\n  `b c`: 型,) {\n\
                fun f(\n  x: Int = g(1, \"ü,\"), vararg y: A<B, C>) {}\n\
                constructor(z: () -> Unit = {}) : this(1, 2) }";
    for mode in MODES {
        for language in KOTLIN {
            let of = |kind, parameter_kind| {
                let nodes = parameter_nodes(&declaration(text, kind, mode), language);
                assert!(nodes.iter().all(|node| node.kind() == parameter_kind));
                texts(&nodes)
            };
            let primary = SyntaxKind::KT_PRIMARY_CONSTRUCTOR;
            let found = of(primary, SyntaxKind::KT_CLASS_PARAM);
            assert_eq!(found.len(), 2, "{found:?}");
            assert!(found[0].ends_with("val é : Int = 1"), "{found:?}");
            assert!(found[1].ends_with("`b c`: 型"), "{found:?}");
            assert_eq!(
                of(SyntaxKind::KT_FUN_DECL, SyntaxKind::KT_PARAM),
                ["x: Int = g(1, \"ü,\")", "vararg y: A<B, C>"]
            );
            assert_eq!(
                of(SyntaxKind::KT_SECONDARY_CONSTRUCTOR, SyntaxKind::KT_PARAM),
                ["z: () -> Unit = {}"]
            );
        }
    }
}

#[test]
fn a_declaration_without_a_list_has_no_parameters() {
    for (text, kind) in [
        ("class C", SyntaxKind::KT_CLASS_DECL),
        ("class C(x: Int)", SyntaxKind::KT_CLASS_DECL),
        ("class C()", SyntaxKind::KT_PRIMARY_CONSTRUCTOR),
        ("class C constructor", SyntaxKind::KT_PRIMARY_CONSTRUCTOR),
        ("val p: (Int) -> Unit = f", SyntaxKind::KT_PROPERTY_DECL),
        ("fun f() {}", SyntaxKind::KT_FUN_DECL),
        ("fun f", SyntaxKind::KT_FUN_DECL),
    ] {
        for mode in MODES {
            let node = declaration(text, kind, mode);
            assert!(
                parameter_nodes(&node, Language::Kotlin).is_empty(),
                "{text}"
            );
        }
    }
}

#[test]
fn a_default_is_the_expression_after_the_equals_sign() {
    for (written, found) in [
        ("x: Int", None),
        ("x: Int = 1", Some("1")),
        ("x: Int = 1 + 2 /* a */", Some("1 + 2")),
        ("x: () -> Unit = { a = b }", Some("{ a = b }")),
        ("x: A<B> = A<B>()", Some("A<B>()")),
        ("@N(y = 1) x: Int", None),
        ("@N(y = 1) x: Int = 2", Some("2")),
        // An unfinished default is still one, so a call can leave it out.
        ("x: Int =", Some("")),
    ] {
        let text = format!("fun f({written}) {{}}");
        for mode in MODES {
            let node = declaration(&text, SyntaxKind::KT_FUN_DECL, mode);
            let parameter = parameter_nodes(&node, Language::Kotlin).remove(0);
            for language in KOTLIN {
                let value = default_value_node(&parameter, language);
                let value = value.map(|node| texts(&[node]).concat());
                assert_eq!(value.as_deref(), found, "{written}");
                let values = default_value_nodes(&parameter, language);
                assert_eq!(texts(&values), Vec::from_iter(found), "{written}");
            }
        }
    }
}

#[test]
fn a_recovered_parameter_keeps_the_default_it_has() {
    for (text, found) in [
        ("fun f(x = 1, y: Int = 2) {}", [Some("1"), Some("2")]),
        ("fun f(x: = 1, y: Int) {}", [Some("1"), None]),
        ("fun f(: Int = 1, y: Int = 2) {}", [Some("1"), Some("2")]),
        ("fun f(x: Int = , y: Int = 2) {}", [Some(""), Some("2")]),
    ] {
        for mode in MODES {
            let node = declaration(text, SyntaxKind::KT_FUN_DECL, mode);
            let defaults: Vec<_> = parameter_nodes(&node, Language::Kotlin)
                .iter()
                .map(|parameter| default_value_node(parameter, Language::Kotlin))
                .map(|value| value.map(|node| texts(&[node]).concat()))
                .collect();
            let defaults: Vec<_> = defaults.iter().map(Option::as_deref).collect();
            assert_eq!(defaults, found, "{text} {mode:?}");
        }
    }
}

#[test]
fn another_language_has_none_of_the_kotlin_syntax() {
    let text = "@A fun f(@B x: Int = 1) {}";
    let node = declaration(text, SyntaxKind::KT_FUN_DECL, ParseMode::Full);
    let parameter = parameter_nodes(&node, Language::Kotlin).remove(0);
    for language in [
        Language::Unknown,
        Language::Groovy,
        Language::Scala,
        Language::Clojure,
    ] {
        assert!(annotation_nodes(&node, language).is_empty());
        assert!(parameter_nodes(&node, language).is_empty());
        assert!(default_value_nodes(&parameter, language).is_empty());
        assert!(default_value_node(&parameter, language).is_none());
    }
    for language in KOTLIN {
        assert_eq!(texts(&annotation_nodes(&node, language)), ["A"]);
    }
}

#[test]
fn a_constructor_propertys_annotation_nodes_divide_by_target() {
    let text = "class C(@A @param:[B C] @get:D @all:E @field:F(1) val x: Int)";
    for mode in MODES {
        let primary = declaration(text, SyntaxKind::KT_PRIMARY_CONSTRUCTOR, mode);
        let parameter = parameter_nodes(&primary, Language::Kotlin).remove(0);
        let of = |role| texts(&class_parameter_annotation_nodes(&parameter, role));
        assert_eq!(of(ClassParameterRole::Parameter), ["A", "B", "C", "E"]);
        assert_eq!(of(ClassParameterRole::Property), ["A", "D", "E", "F(1)"]);
        let all = annotation_nodes(&parameter, Language::Kotlin);
        assert_eq!(texts(&all), ["A", "B", "C", "D", "E", "F(1)"]);
    }
}

#[test]
fn a_statement_and_an_expression_have_annotations_of_their_own() {
    let text = "fun f() {\n @A @[B C(1)] g()\n @D val x = @E 1\n @F fun h() {}\n h() }";
    let root = parse(text, ParseMode::Full);
    let of = |kind| -> Vec<String> {
        root.descendants()
            .filter(|node| node.kind() == kind)
            .map(|node| annotations_text(&kotlin_node_annotations(&node)))
            .collect()
    };
    assert_eq!(of(SyntaxKind::KT_ANNOTATED_EXPR), ["@A @B @C(1)", "@E"]);
    assert_eq!(of(SyntaxKind::KT_PROPERTY_DECL), ["@D"]);
    assert_eq!(of(SyntaxKind::KT_FUN_DECL), ["", "@F"]);
}
