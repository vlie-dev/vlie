// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_parser_kotlin::{expand_kotlin_declaration_stub, parse_kotlin_raw};
use vlie_syntax::parser::ParseMode;
use vlie_syntax_kind::SyntaxKind;

#[test]
fn expanding_kotlin_stubs_preserves_fragment_text_and_nested_bodies() {
    for source in [
        "val x = object { fun f() {} }",
        "val x by lazy { object { fun f() {} } }",
        "val x: Int\n get() { fun f() {}\n return 1 }",
        "val x = object { fun f() {",
    ] {
        let diet = parse_kotlin_raw(source, ParseMode::Diet).cst();
        let stub = diet
            .descendants()
            .find(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::EXPRESSION_BODY_STUB | SyntaxKind::BLOCK_STUB
                )
            })
            .unwrap();
        let fragment = expand_kotlin_declaration_stub(&stub).unwrap();
        assert_eq!(
            fragment.text().to_string(),
            stub.text().to_string(),
            "{source}"
        );
        assert!(
            fragment.descendants().any(|node| {
                node.kind() == SyntaxKind::KT_BLOCK
                    && node
                        .parent()
                        .is_some_and(|parent| parent.kind() == SyntaxKind::KT_FUN_DECL)
            }),
            "{source}"
        );
    }
}

#[test]
fn stubs_without_hash_relevant_declarations_need_no_expansion() {
    for source in [
        "val x = 1",
        "val x: Int\n get() { return 1 }",
        "fun f() { fun local() {} }",
    ] {
        let diet = parse_kotlin_raw(source, ParseMode::Diet).cst();
        let stub = diet
            .descendants()
            .find(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::EXPRESSION_BODY_STUB | SyntaxKind::BLOCK_STUB
                )
            })
            .unwrap();
        assert!(expand_kotlin_declaration_stub(&stub).is_none(), "{source}");
    }
}
