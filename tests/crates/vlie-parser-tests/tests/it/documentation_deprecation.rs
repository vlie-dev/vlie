// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_documentation_comment::{deprecated_by_doc_comment, has_deprecated_tag};
use vlie_parser_java::parse_java_raw as parse_java;
use vlie_syntax::parser::ParseMode;
use vlie_syntax_kind::SyntaxKind;

/// Only a doc comment before the declaration's first token marks it, as
/// javac's `modifiersOpt` reads `deprecatedFlag` there alone.
#[test]
fn the_doc_comment_before_the_first_token_deprecates() {
    let source = "package p;\n\n/** @deprecated x */\n@Deprecated\nclass A {}\n\n@SuppressWarnings(\"all\")\n/** @deprecated x */\nclass B {}\n";
    let root = vlie_syntax::parser::SyntaxNode::new_root(
        parse_java(source, ParseMode::Full).green().clone(),
    );
    let marked: Vec<bool> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
        .map(|n| deprecated_by_doc_comment(&n))
        .collect();
    assert_eq!(marked, [true, false]);
}

#[test]
fn a_block_tag_deprecates_and_a_mention_does_not() {
    assert!(has_deprecated_tag("/** @deprecated */"));
    assert!(has_deprecated_tag("/**\n *@deprecated*/"));
    assert!(has_deprecated_tag("/**\n * Text.\n * @deprecated old\n */"));
    assert!(!has_deprecated_tag("/** mentions @deprecated inline */"));
    assert!(!has_deprecated_tag("/** {@deprecated} */"));
    assert!(!has_deprecated_tag("/**\n * @deprecatedX */"));
}
