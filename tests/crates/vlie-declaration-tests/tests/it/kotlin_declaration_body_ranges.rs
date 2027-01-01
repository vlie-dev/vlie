// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_item_tree::decl_syntax::{KotlinBody, kotlin_body, kt_expression_body_range};
use vlie_item_tree::declaration_nodes;
use vlie_parse_queries::ParseMode;
use vlie_parse_queries::{AstNode, SyntaxNode};

fn root(text: &str, language: Language, mode: ParseMode) -> SyntaxNode {
    match language {
        Language::Java => vlie_parse_queries::parse_java(text, mode)
            .tree()
            .syntax()
            .clone(),
        _ => vlie_parse_queries::parse_kotlin(text, mode)
            .tree()
            .syntax()
            .clone(),
    }
}

/// A diet and a full parse give an expression body one range, so a
/// diagnostic reported at it does not depend on which tree read it.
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
