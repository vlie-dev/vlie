// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;
use vlie_item_tree::decl_syntax::*;
use vlie_item_tree::declaration_nodes;
use vlie_parse_queries::ParseMode;

fn root(text: &str, language: Language, mode: ParseMode) -> SyntaxNode {
    match language {
        Language::Java => vlie_parse_queries::parse_java(text, mode).tree().syntax().clone(),
        _ => vlie_parse_queries::parse_kotlin(text, mode)
            .tree()
            .syntax()
            .clone(),
    }
}

/// Each node's text without the leading trivia a node owns.
fn texts(nodes: &[SyntaxNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|n| n.text().to_string().trim_start().to_owned())
        .collect()
}

#[test]
fn java_declarations_find_their_annotations_parameters_and_defaults() {
    let java = "@A(1) class C { @B @D(x = 2) void m(C this, @E int p, int q) {} }\n\
                record R(@F int x, @H String @G ... y) {}\n\
                @interface Ann { int v() default 3; String w(); }";
    let root = root(java, Language::Java, ParseMode::Diet);
    let nodes = declaration_nodes(&root, Language::Java);
    let [class, method, record, ann, v, w] = &nodes[..] else {
        panic!("unexpected declarations: {nodes:?}");
    };
    assert_eq!(texts(&annotation_nodes(class, Language::Java)), ["@A(1)"]);
    assert_eq!(
        texts(&annotation_nodes(method, Language::Java)),
        ["@B", "@D(x = 2)"]
    );
    let parameters = parameter_nodes(method, Language::Java);
    assert_eq!(parameters.len(), 2);
    assert_eq!(
        texts(&annotation_nodes(&parameters[0], Language::Java)),
        ["@E"]
    );
    let components = parameter_nodes(record, Language::Java);
    assert_eq!(components.len(), 2);
    assert_eq!(
        texts(&annotation_nodes(&components[0], Language::Java)),
        ["@F"]
    );
    assert_eq!(
        texts(&annotation_nodes(&components[1], Language::Java)),
        ["@H"]
    );
    assert!(parameter_nodes(ann, Language::Java).is_empty());
    let default = default_value_node(v, Language::Java).map(|n| texts(&[n]).concat());
    assert_eq!(default.as_deref(), Some("3"));
    assert!(default_value_node(w, Language::Java).is_none());
    assert!(default_value_node(method, Language::Java).is_none());
}

#[test]
fn kotlin_declarations_find_their_annotations_parameters_and_defaults() {
    let kotlin = "@A class C(@B val a: Int = 1, b: Int) {\n\
                  \x20 @[D E(2)] fun f(x: Int = 3, y: Int) {}\n\
                  }";
    let root = root(kotlin, Language::Kotlin, ParseMode::Diet);
    let nodes = declaration_nodes(&root, Language::Kotlin);
    let [class, primary, property, f] = &nodes[..] else {
        panic!("unexpected declarations: {nodes:?}");
    };
    assert_eq!(property.kind(), SyntaxKind::KT_CLASS_PARAM);
    assert_eq!(texts(&annotation_nodes(class, Language::Kotlin)), ["A"]);
    assert_eq!(texts(&annotation_nodes(f, Language::Kotlin)), ["D", "E(2)"]);
    let parameters = parameter_nodes(primary, Language::Kotlin);
    assert_eq!(parameters.len(), 2);
    assert_eq!(
        texts(&annotation_nodes(&parameters[0], Language::Kotlin)),
        ["B"]
    );
    let default =
        |p: &SyntaxNode| default_value_node(p, Language::Kotlin).map(|n| texts(&[n]).concat());
    assert_eq!(default(&parameters[0]).as_deref(), Some("1"));
    assert_eq!(default(&parameters[1]), None);
    let parameters = parameter_nodes(f, Language::Kotlin);
    assert_eq!(default(&parameters[0]).as_deref(), Some("3"));
    assert_eq!(default(&parameters[1]), None);
}

#[test]
fn kotlin_declaration_annotations_exclude_type_modifiers() {
    let kotlin = "typealias A = @Use () -> Unit\n\
                  @Decl typealias B = @Use suspend () -> Unit\n\
                  context(x: Int) @Decl fun f(): @Use () -> Unit = {}";
    for mode in [ParseMode::Diet, ParseMode::Full] {
        let root = root(kotlin, Language::Kotlin, mode);
        let nodes = declaration_nodes(&root, Language::Kotlin);
        let [a, b, f] = &nodes[..] else {
            panic!("unexpected declarations: {nodes:?}");
        };
        assert!(annotation_nodes(a, Language::Kotlin).is_empty());
        assert_eq!(texts(&annotation_nodes(b, Language::Kotlin)), ["Decl"]);
        assert_eq!(texts(&annotation_nodes(f, Language::Kotlin)), ["Decl"]);
    }
}

/// The annotations a node carries itself, in source order. A type's are
/// the type's own, also where they are children of the declaration.
#[test]
fn kotlin_node_annotations_leave_out_those_of_its_type() {
    let names = |node: &SyntaxNode| -> Vec<String> {
        (kotlin_node_annotations(node).iter())
            .map(|annotation| annotation.name.as_str().to_owned())
            .collect()
    };
    let kotlin = "@A context(x: Int) @B val p: @Use Int = 1\n\
                  fun f(@C q: @Use Int, r: List<out @Use Int>) { @D @E q }";
    let root = root(kotlin, Language::Kotlin, ParseMode::Full);
    let find = |kind| root.descendants().filter(move |n| n.kind() == kind);
    let of = |kind| find(kind).map(|n| names(&n)).collect::<Vec<_>>();
    assert_eq!(of(SyntaxKind::KT_PROPERTY_DECL), [["A", "B"]]);
    assert_eq!(of(SyntaxKind::KT_PARAM)[1..], [vec!["C"], vec![]]);
    assert_eq!(of(SyntaxKind::KT_TYPE_PROJECTION), [["Use"]]);
    assert_eq!(of(SyntaxKind::KT_ANNOTATED_EXPR), [["D", "E"]]);
}

/// A diet and a full parse give an expression body one range, so a
/// diagnostic reported at it doesn't depend on which tree read it.
#[test]
fn kotlin_expression_body_range_is_one_range_in_both_parses() {
    let kotlin = "fun a() = listOf(1, 2).sum()\nfun b() { }\nfun c(): Int\n";
    let ranges = |mode| {
        declaration_nodes(&root(kotlin, Language::Kotlin, mode), Language::Kotlin)
            .iter()
            .map(|n| (kotlin_body(n), kt_expression_body_range(n)))
            .collect::<Vec<_>>()
    };
    let diet = ranges(ParseMode::Diet);
    assert_eq!(diet, ranges(ParseMode::Full));
    let [
        (a_body, Some(a)),
        (Some(KotlinBody::Block), None),
        (None, None),
    ] = &diet[..]
    else {
        panic!("unexpected bodies: {diet:?}");
    };
    assert_eq!(*a_body, Some(KotlinBody::Expression(*a)));
    assert_eq!(
        &kotlin[usize::from(a.start())..usize::from(a.end())],
        " = listOf(1, 2).sum()"
    );

    for (source, body) in [
        ("fun f()=1", "=1"),
        ("fun f()   =1", "   =1"),
        ("fun f() /* comment */ =1", " /* comment */ =1"),
        ("fun f(): Τ=1", "=1"),
    ] {
        for mode in [ParseMode::Diet, ParseMode::Full] {
            let root = root(source, Language::Kotlin, mode);
            let nodes = declaration_nodes(&root, Language::Kotlin);
            let range = kt_expression_body_range(&nodes[0]).expect("expression body");
            assert_eq!(
                source.get(usize::from(range.start())..usize::from(range.end())),
                Some(body),
                "{source}, {mode:?}"
            );
        }
    }
}
