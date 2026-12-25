// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The semantic tokens of locals and parameters (SPC-0320).

use rowan::TextRange;
use rustc_hash::FxHashMap;
use vlie_common::{Language, SyntaxKind};
use vlie_hir::{BindingId, FunctionLoc};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};

use super::{SemanticToken, TokenType, modifier, overlaps};

/// Marks the declaration of every local and parameter of `file`, with what
/// its uses carry: `readonly` or `mutable` (REQ-9943, REQ-9946).
pub(super) fn declarations(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    within: Option<TextRange>,
    tokens: &mut FxHashMap<TextRange, SemanticToken>,
) {
    for body_owner in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, body_owner);
        let named_here = body
            .source_map
            .binding_names
            .iter()
            .filter(|(_, range)| overlaps(within, **range));
        for (binding, &range) in named_here {
            let Some((kind, bits)) = class(db, body_owner, binding, root) else {
                continue;
            };
            let token = tokens.entry(range).or_insert(SemanticToken {
                range,
                kind,
                modifiers: 0,
            });
            // A record component's or constructor property's name keeps the
            // class of the property it declares.
            if matches!(
                token.kind,
                TokenType::Parameter | TokenType::Variable | TokenType::Function
            ) && token.kind == kind
            {
                token.modifiers |= modifier::DECLARATION | modifier::DEFINITION | bits;
            }
        }
    }
}

/// The class of the local or parameter `binding` of `body_owner`, declared
/// in the tree `root`.
pub(super) fn class<'db>(
    db: &'db dyn Db,
    body_owner: FunctionLoc<'db>,
    binding: BindingId<'db>,
    root: &SyntaxNode,
) -> Option<(TokenType, u32)> {
    let body = vlie_hir::function_body(db, body_owner);
    let java = db
        .lookup_file(body_owner.file(db))
        .is_some_and(|file| file.language(db) == Language::Java);
    // A Java binding lowered from a raw token, such as a for-each variable,
    // has no syntax pointer. A Kotlin one whose pointer names no node, as a
    // destructured lambda parameter's names a token, gets no class at its uses.
    let node = body
        .source_map
        .binding_map_back
        .get(binding)
        .and_then(|ptr| ptr.as_ref())
        .and_then(|ptr| ptr.to_node(root));
    if node.is_none() && !java {
        return None;
    }
    if body.source_map.is_kotlin_local_function(binding) {
        return Some((
            TokenType::Function,
            node.map_or(0, |node| function_bits(&node)),
        ));
    }
    let parameter = node.is_some_and(|node| {
        matches!(
            node.kind(),
            SyntaxKind::PARAM | SyntaxKind::KT_PARAM | SyntaxKind::KT_LAMBDA_PARAM
        ) && node
            .parent()
            // A `for` loop's variable is a local, not a parameter.
            .is_none_or(|p| p.kind() != SyntaxKind::KT_FOR_STMT)
    });
    let kind = if parameter {
        TokenType::Parameter
    } else {
        TokenType::Variable
    };
    // A Java local nothing reassigns is as read-only as a `final` one
    // (JLS 4.12.4). In Kotlin only the declaration says.
    let readonly = !body.body.bindings[binding].is_mutable
        || java && !vlie_cfg::not_effectively_final_locals(db, body_owner).contains(&binding);
    let bits = if readonly {
        modifier::READONLY
    } else {
        modifier::MUTABLE
    };
    Some((kind, bits))
}

/// The `async` and `extension` bits of a function or property declaration,
/// from what it writes.
pub(super) fn function_bits(declaration: &SyntaxNode) -> u32 {
    let mut bits = 0;
    for child in declaration.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Node(node) if node.kind() == SyntaxKind::KT_MODIFIER_LIST => {
                if node
                    .descendants_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .any(|t| t.text() == "suspend")
                {
                    bits |= modifier::ASYNC;
                }
            }
            // The `.` between a receiver type and the name.
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::DOT => {
                bits |= modifier::EXTENSION;
            }
            _ => {}
        }
    }
    bits
}
