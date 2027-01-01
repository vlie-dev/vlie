// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic tokens of the Kotlin operators that call a function by
//! convention (SPC-0320).

use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::positioning::token_at_offset;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::Db;
use vlie_syntax_kind::SyntaxKind;

use super::{SemanticToken, TokenType};

/// Classifies as `operator` what the source writes to call `symbol` at
/// `range`: the operator token, both brackets of an index, or the
/// parentheses of a call that calls a value's `invoke`. A name there keeps
/// its own class.
pub(super) fn classify<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    root: &SyntaxNode,
    range: TextRange,
    modifiers: u32,
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
) {
    let mut operator = |token: &SyntaxToken| {
        let range = token.text_range();
        // `a[0] += 1` calls `get` and `set` at the same brackets, in no
        // fixed order, so the token carries what both declare.
        let earlier = tokens
            .get(&range)
            .filter(|t| t.kind == TokenType::Operator)
            .map_or(0, |t| t.modifiers);
        tokens.insert(
            range,
            SemanticToken {
                range,
                kind: TokenType::Operator,
                modifiers: earlier | modifiers,
            },
        );
    };
    let token = token_at_offset(root, range.start()).right_biased();
    if let Some(token) = token
        && token.text_range() == range
        && vlie_ide_symbol_queries::spelling::is_operator_use(&token)
    {
        operator(&token);
        if token.kind() == SyntaxKind::L_BRACKET
            && let Some(close) = token.parent().and_then(|node| {
                node.children_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .find(|t| t.kind() == SyntaxKind::R_BRACKET)
            })
        {
            operator(&close);
        }
        return;
    }
    // `value()` calls `invoke` and writes only its parentheses.
    if vlie_ide_symbol_queries::navigation::def_name(db, view, symbol)
        .is_none_or(|name| name != "invoke")
    {
        return;
    }
    let call = root.covering_element(range).ancestors().find(|node| {
        node.kind() == SyntaxKind::KT_CALL_EXPR
            && node
                .first_child()
                .is_some_and(|callee| callee.text_range().contains_range(range))
    });
    let arguments = call.and_then(|call| {
        call.children()
            .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
    });
    for token in arguments
        .iter()
        .flat_map(SyntaxNode::children_with_tokens)
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| matches!(t.kind(), SyntaxKind::L_PAREN | SyntaxKind::R_PAREN))
    {
        operator(&token);
    }
}
