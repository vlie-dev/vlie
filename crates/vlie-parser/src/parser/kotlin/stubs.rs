// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local expansion of Kotlin diet stubs that can contain declarations.

use vlie_common::{DiagnosticKind, SyntaxKind};

use crate::parser::core::Parser;
use crate::parser::{AstNode, Entry, ParseMode, SyntaxNode, parse_kotlin_from};

use super::{expressions, statements};

/// Expand a lossless expression stub or accessor block stub that may contain
/// nested declarations with their own block bodies. The returned fragment
/// uses the full grammar for that stub alone, leaving the diet tree intact.
/// Stubs without declaration keywords need no expansion. All tokens in a
/// fragment, including recovery tokens, remain available to the caller.
pub fn expand_kotlin_declaration_stub(stub: &SyntaxNode) -> Option<SyntaxNode> {
    let parse: fn(&mut Parser) = match stub.kind() {
        SyntaxKind::EXPRESSION_BODY_STUB => |p| {
            p.eat(SyntaxKind::EQ);
            expressions::parse_required_expr(p);
        },
        SyntaxKind::BLOCK_STUB
            if stub.parent().is_some_and(|parent| {
                matches!(parent.kind(), SyntaxKind::KT_GETTER | SyntaxKind::KT_SETTER)
            }) =>
        {
            statements::parse_body_block
        }
        _ => return None,
    };
    if !stub
        .children_with_tokens()
        .filter_map(|child| child.into_token())
        .any(|token| {
            matches!(
                token.kind(),
                SyntaxKind::KT_FUN_KW
                    | SyntaxKind::KT_CLASS_KW
                    | SyntaxKind::KT_OBJECT_KW
                    | SyntaxKind::KT_INTERFACE_KW
            )
        })
    {
        return None;
    }
    let text = stub.text().to_string();
    let lexed = crate::lexer::kotlin::token_stream(&text).into();
    let entry = Entry {
        grammar: parse,
        unread: Some(DiagnosticKind::KUnexpectedInDeclaration),
    };
    let parsed = parse_kotlin_from(&text, &lexed, ParseMode::Full, entry);
    Some(parsed.tree().syntax().clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_kotlin;

    #[test]
    fn expanding_kotlin_stubs_preserves_fragment_text_and_nested_bodies() {
        for source in [
            "val x = object { fun f() {} }",
            "val x by lazy { object { fun f() {} } }",
            "val x: Int\n get() { fun f() {}\n return 1 }",
            "val x = object { fun f() {",
        ] {
            let diet = parse_kotlin(source, ParseMode::Diet).tree();
            let stub = diet
                .syntax()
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
            let diet = parse_kotlin(source, ParseMode::Diet).tree();
            let stub = diet
                .syntax()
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
}
