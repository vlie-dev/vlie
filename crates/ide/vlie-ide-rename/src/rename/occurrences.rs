// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use super::*;

/// Limit textual matches to files that already participate in the semantic
/// rename. For a local, require the binding to be visible in the expression.
pub fn text_occurrences<'db>(
    db: &'db dyn Db,
    source: SourceFile,
    symbol: &DefKind<'db>,
    old: &str,
    new: &str,
    edited: &mut FxHashSet<(FileId, TextRange)>,
    transaction: &mut RefactoringTransaction,
) -> Result<(), RenameError> {
    let root = vlie_parse_queries::queries::full_cst(db, source).cst();
    let local = match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            // A local's other files name it only as an argument's label.
            if source.file_id(db) != body_owner.file(db) {
                return Ok(());
            }
            let body = vlie_hir_queries::function_body(db, *body_owner);
            let body_base = vlie_hir_queries::body_base_offset(db, *body_owner);
            let name = body.source_map.binding_name_range_at(*binding, body_base);
            let doc = parameter_doc(&root, &body, *binding, body_base);
            let scopes = expression_scopes(&body, body_base);
            Some((body, *binding, doc, name, scopes))
        }
        _ => None,
    };
    for token in root
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
    {
        if !matches!(
            token.kind(),
            SyntaxKind::DOC_COMMENT
                | SyntaxKind::LINE_COMMENT
                | SyntaxKind::BLOCK_COMMENT
                | SyntaxKind::STRING_LITERAL
                | SyntaxKind::STRING_TEMPLATE_PART
                | SyntaxKind::TEXT_BLOCK
        ) {
            continue;
        }
        let text = token.text();
        let mut words = crate::text_search::whole_word_matches(text, old).peekable();
        if words.peek().is_none() {
            continue;
        }
        let doc = token.kind() == SyntaxKind::DOC_COMMENT;
        let comment = matches!(
            token.kind(),
            SyntaxKind::DOC_COMMENT | SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT
        );
        if let Some((body, binding, parameter_doc, name, scopes)) = &local
            && parameter_doc.as_ref() != Some(&token)
        {
            let at = token.text_range();
            let visible = name.is_some_and(|name| name.end() <= at.start())
                && scopes
                    .enclosing(at)
                    .next()
                    .is_some_and(|&scope| in_scope(body, *binding, scope));
            if !visible {
                continue;
            }
        }
        let escaped = !comment && !(source.language(db) != Language::Java && raw_string(&token));
        let mut escapes = text.match_indices('\\').map(|(i, _)| i).peekable();
        let mut escape_end = 0;
        for (start, _) in words {
            if escaped {
                while let Some(backslash) = escapes.next_if(|&i| i < start + old.len()) {
                    if backslash >= escape_end {
                        escape_end = backslash + escape_length(&text[backslash..]);
                    }
                }
            }
            if start < escape_end || doc && text[..start].ends_with('@') {
                continue;
            }
            let range = TextRange::at(
                token.text_range().start() + TextSize::of(&text[..start]),
                TextSize::of(old),
            );
            if !edited.insert((source.file_id(db), range)) {
                continue;
            }
            transaction
                .edit(db, source.file_id(db), range, new)
                .map_err(RenameError::Edit)?;
        }
    }
    Ok(())
}

fn parameter_doc<'db>(
    root: &SyntaxNode,
    body: &vlie_hir_queries::BodyWithSourceMap<'db>,
    binding: vlie_hir_queries::BindingId<'db>,
    body_base: rowan::TextSize,
) -> Option<SyntaxToken> {
    if !body.body.params.iter().any(
        |&id| matches!(body.body.pats[id], vlie_hir_queries::Pat::Bind { binding: b, .. } if b == binding),
    ) {
        return None;
    }
    let range = body.source_map.binding_name_range_at(binding, body_base)?;
    let owner = vlie_parse_queries::positioning::token_at_offset(root, range.start())
        .right_biased()?
        .parent_ancestors()
        .find(|n| {
            matches!(
                n.kind(),
                SyntaxKind::METHOD_DECL
                    | SyntaxKind::CONSTRUCTOR_DECL
                    | SyntaxKind::KT_FUN_DECL
                    | SyntaxKind::KT_PRIMARY_CONSTRUCTOR
                    | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            )
        })?;
    crate::hover::doc_token(&owner)
}

fn raw_string(token: &SyntaxToken) -> bool {
    token.text().starts_with("\"\"\"")
        || token.kind() == SyntaxKind::STRING_TEMPLATE_PART
            && token
                .parent()
                .and_then(|n| {
                    n.children_with_tokens()
                        .filter_map(rowan::NodeOrToken::into_token)
                        .find(|t| !t.kind().is_trivia())
                })
                .is_some_and(|t| t.text().starts_with("\"\"\""))
}

/// Width in bytes including the backslash. Consume escaped backslashes in
/// pairs so the following word in "\\name" is still ordinary string text.
fn escape_length(text: &str) -> usize {
    let rest = &text[1..];
    let digits = rest.trim_start_matches('u');
    if digits.len() < rest.len()
        && digits
            .as_bytes()
            .get(..4)
            .is_some_and(|bytes| bytes.iter().all(u8::is_ascii_hexdigit))
    {
        return text.len() - digits.len() + 4;
    }
    1 + rest.chars().next().map_or(0, char::len_utf8)
}
