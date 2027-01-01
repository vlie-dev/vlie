// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::Language;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::{AstNode, ParseMode};

fn root(text: &str, language: Language) -> SyntaxNode {
    match language {
        Language::Java => vlie_parse_queries::parse_java(text, ParseMode::Diet)
            .tree()
            .syntax()
            .clone(),
        _ => vlie_parse_queries::parse_kotlin(text, ParseMode::Diet)
            .tree()
            .syntax()
            .clone(),
    }
}

#[test]
fn java_type_annotations_belong_to_the_nested_type() {
    let source = "class C { List<@NonNull String> items; }";
    let annotations = vlie_item_tree::collector::type_annotations(&root(source, Language::Java));
    let [(range, annotation)] = annotations.as_ref() else {
        panic!("one type annotation: {annotations:?}");
    };
    assert_eq!(annotation.name.as_str(), "NonNull");
    assert!(source[*range].ends_with("String"));
}
