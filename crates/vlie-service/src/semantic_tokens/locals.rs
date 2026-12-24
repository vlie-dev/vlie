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

/// Marks the declaration of every local and parameter of the Java `file`,
/// with `readonly` for a final or effectively final one (REQ-9943).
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
            let Some((kind, readonly)) = class(db, body_owner, binding, root) else {
                continue;
            };
            let token = tokens.entry(range).or_insert(SemanticToken {
                range,
                kind,
                modifiers: 0,
            });
            // A record component's name is a property's too, which keeps
            // its own class.
            if matches!(token.kind, TokenType::Parameter | TokenType::Variable) {
                token.modifiers |= modifier::DECLARATION | readonly;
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
        return Some((TokenType::Function, 0));
    }
    let parameter = node.is_some_and(|node| {
        matches!(
            node.kind(),
            SyntaxKind::PARAM | SyntaxKind::KT_PARAM | SyntaxKind::KT_LAMBDA_PARAM
        )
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
    } else if !java && !parameter {
        modifier::MUTABLE
    } else {
        0
    };
    Some((kind, bits))
}
