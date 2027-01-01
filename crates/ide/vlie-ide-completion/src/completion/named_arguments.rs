// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin named arguments: `name = ` for each parameter the call's
//! candidates take and the call doesn't pass yet.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_parse_queries::positioning::significant_token_before;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use super::items::parameter_texts;
use super::{CompletionItem, CompletionKind, simple_item};
use crate::access::Access;

/// The named arguments to offer at `replace`, when an argument starts there
/// in a Kotlin argument list.
pub(super) fn items(
    access: &Access<'_>,
    root: &SyntaxNode,
    replace: TextRange,
) -> Vec<CompletionItem> {
    let Some(before) = significant_token_before(root, replace.start()) else {
        return Vec::new();
    };
    let Some(list) = before
        .parent()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
        .filter(|_| matches!(before.text(), "(" | ","))
    else {
        return Vec::new();
    };
    let Some(call) = crate::signature::call_of(&list) else {
        return Vec::new();
    };
    let Some(crate::signature::Call::Members(found)) =
        crate::signature::call_resolution(access, call.text_range())
    else {
        return Vec::new();
    };
    // The argument being typed, with the name it may already have.
    let typed = list
        .children()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
        .map(|n| n.text_range())
        .find(|range| range.contains_range(replace))
        .unwrap_or(replace);
    let db = access.db;
    let members = found.overloads;
    let candidates: Vec<_> = members.iter().map(|m| (m.owner, m.index)).collect();
    let (func, expr) = found.site;
    let Some(open) =
        vlie_inference_bodies::kotlin_nameable_parameters(db, func, expr, &candidates, typed)
    else {
        return Vec::new();
    };
    let named = vlie_inference_bodies::kotlin_value_parameters(db, func, &members);
    let written = equals_follows(root, replace.end());
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    for ((member, open), named) in members.into_iter().zip(open).zip(named) {
        let mut params =
            vlie_ide_declaration_rendering::render::call_parameters(db, access.view, member, true)
                .1;
        vlie_ide_declaration_rendering::render::take_kotlin_names(
            &mut params,
            &named.unwrap_or_default(),
        );
        let texts = parameter_texts(db, access.view, member, &params, true);
        for index in open {
            let (Some((Some(name), _)), Some(declared)) = (params.get(index), texts.get(index))
            else {
                continue;
            };
            if !seen.insert(name.clone()) {
                continue;
            }
            let quoted = crate::rename::kotlin_name(name);
            let text = if written {
                quoted.into_owned()
            } else {
                format!("{quoted} = ")
            };
            out.push(CompletionItem {
                detail: Some(declared.clone()),
                insert: Some(text),
                score: 70,
                ..simple_item(format!("{name} ="), CompletionKind::Parameter)
            });
        }
    }
    out
}

/// Whether the next token after `at` is the `=` of a name being retyped.
fn equals_follows(root: &SyntaxNode, at: TextSize) -> bool {
    vlie_parse_queries::positioning::token_at_offset(root, at)
        .right_biased()
        .into_iter()
        .flat_map(|first| std::iter::successors(Some(first), SyntaxToken::next_token))
        .filter(|t| t.text_range().start() >= at)
        .find(|t| !t.kind().is_trivia())
        .is_some_and(|t| t.kind() == SyntaxKind::EQ)
}
