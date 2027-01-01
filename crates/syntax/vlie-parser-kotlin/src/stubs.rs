// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Local expansion of Kotlin diet stubs that can contain declarations.

use vlie_diagnostics::DiagnosticKind;
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::parser::core::Parser;
use vlie_syntax::parser::{Entry, ParseMode, SyntaxNode};

use super::{expressions, statements};
use crate::parse_kotlin_from_raw;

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
    let lexed = vlie_lexing::lexer::kotlin::token_stream(&text).into();
    let entry = Entry {
        grammar: parse,
        unread: Some(DiagnosticKind::KUnexpectedInDeclaration),
    };
    let parsed = parse_kotlin_from_raw(&text, &lexed, ParseMode::Full, entry);
    Some(parsed.cst())
}
