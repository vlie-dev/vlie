// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The nodes a Java declaration's annotations, parameters and defaults are
//! written in.

use vlie_core::Language;
use vlie_item_tree::decl_syntax::{
    annotation_nodes, default_value_node, default_value_nodes, is_receiver_parameter,
    parameter_nodes,
};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::{node, root};

/// The one member of `C`, of the kind `kind`.
fn declaration(written: &str, kind: SyntaxKind) -> SyntaxNode {
    let root = root(&format!("@interface C {{ {written} }}"));
    node(&node(&root, SyntaxKind::CLASS_BODY), kind)
}

/// Each node's text without the trivia a node owns before it.
fn texts(nodes: &[SyntaxNode]) -> Vec<String> {
    nodes
        .iter()
        .map(|n| n.text().to_string().trim().to_owned())
        .collect()
}

#[test]
fn a_default_is_every_value_written_after_the_keyword() {
    for (written, expected) in [
        ("int a();", &[][..]),
        ("int a() default 1;", &["1"]),
        ("E a() default p.E.X;", &["p.E.X"]),
        ("int a() default -1;", &["-1"]),
        ("B a() default @B(2);", &["@B(2)"]),
        ("Class<?> a() default C.class;", &["C.class"]),
        ("int[] a() default {};", &[]),
        ("int[] a() default {1};", &["1"]),
        ("int[] a() default {1, 2, };", &["1", "2"]),
        ("default int a() { return 1; }", &[]),
    ] {
        let element = declaration(written, SyntaxKind::METHOD_DECL);
        let found: Vec<String> = texts(&default_value_nodes(&element, Language::Java))
            .into_iter()
            .filter(|text| !text.starts_with('{'))
            .collect();
        assert_eq!(found, expected, "{written}");
    }
    let array = declaration("int[] a() default {1, 2};", SyntaxKind::METHOD_DECL);
    let first = default_value_node(&array, Language::Java).expect("a first element");
    assert_eq!(texts(&[first]), ["1"]);
}

#[test]
fn a_receiver_is_no_formal_parameter() {
    for (written, receiver) in [
        ("C this", true),
        ("@A p.C<T> this", true),
        ("Outer Outer.this", true),
        ("C self", false),
        ("int... a", false),
    ] {
        let method = declaration(&format!("void m({written});"), SyntaxKind::METHOD_DECL);
        let parameter = node(&method, SyntaxKind::PARAM);
        assert_eq!(is_receiver_parameter(&parameter), receiver, "{written}");
        let formal = parameter_nodes(&method, Language::Java);
        assert_eq!(formal.is_empty(), receiver, "{written}");
    }
}

#[test]
fn only_a_declaration_with_a_list_has_parameters() {
    for (written, kind, expected) in [
        ("void m(int a, int b);", SyntaxKind::METHOD_DECL, 2),
        ("void m();", SyntaxKind::METHOD_DECL, 0),
        ("C(int a) {}", SyntaxKind::CONSTRUCTOR_DECL, 1),
        ("record R(int a, int b) {}", SyntaxKind::RECORD_DECL, 2),
        ("record R {}", SyntaxKind::RECORD_DECL, 0),
        ("class D { void m(int a) {} }", SyntaxKind::CLASS_DECL, 0),
        ("int f;", SyntaxKind::FIELD_DECL, 0),
    ] {
        let found = parameter_nodes(&declaration(written, kind), Language::Java);
        assert_eq!(found.len(), expected, "{written}");
    }
}

#[test]
fn an_annotation_inside_a_declaration_is_not_its_own() {
    for (written, kind, expected) in [
        (
            "@A @B(1) int f;",
            SyntaxKind::FIELD_DECL,
            &["@A", "@B(1)"][..],
        ),
        ("p.@A T f;", SyntaxKind::FIELD_DECL, &[]),
        ("int @A [] f;", SyntaxKind::FIELD_DECL, &[]),
        ("int f = m(@A 1);", SyntaxKind::FIELD_DECL, &[]),
        ("@A void m(@B int a);", SyntaxKind::METHOD_DECL, &["@A"]),
        ("class D { @A int f; }", SyntaxKind::CLASS_DECL, &[]),
    ] {
        let found = annotation_nodes(&declaration(written, kind), Language::Java);
        assert_eq!(texts(&found), expected, "{written}");
    }
    // A record component writes its own before its type, with no modifier
    // list, and a type's after it.
    let record = declaration(
        "record R(@A @B p.@C T @D ... a) {}",
        SyntaxKind::RECORD_DECL,
    );
    let component = node(&record, SyntaxKind::RECORD_COMPONENT);
    assert_eq!(
        texts(&annotation_nodes(&component, Language::Java)),
        ["@A", "@B"]
    );
}

#[test]
fn another_language_reads_nothing_from_a_java_node() {
    let method = declaration("@A int m(int a) default 1;", SyntaxKind::METHOD_DECL);
    for language in [Language::Unknown, Language::Groovy] {
        assert!(annotation_nodes(&method, language).is_empty());
        assert!(parameter_nodes(&method, language).is_empty());
        assert!(default_value_nodes(&method, language).is_empty());
        assert!(default_value_node(&method, language).is_none());
    }
}
