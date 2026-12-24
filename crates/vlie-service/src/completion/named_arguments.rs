// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin named arguments: `name = ` for each parameter the call's
//! candidates take and the call doesn't pass yet.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use vlie_common::{Language, SyntaxKind};
use vlie_hir::MemberId;
use vlie_parser::positioning::significant_token_before;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::DeclOrigin;

use super::{CompletionItem, CompletionKind, simple_item};
use crate::access::Access;
use crate::navigation::type_decl;
use crate::render::param_text;

/// Whether Kotlin declares `member`: Java parameters have no names to pass.
fn declared_in_kotlin<'db>(access: &Access<'db>, member: MemberId<'db>) -> bool {
    let db = access.db;
    match member.owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Local { file, .. }
        | DeclOrigin::Anonymous { file, .. } => db
            .lookup_file(file)
            .is_some_and(|file| file.language(db) != Language::Java),
        _ => type_decl(db, access.view, member.owner)
            .kotlin_value_parameter_names(member.index)
            .is_some(),
    }
}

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
    let members: Vec<MemberId<'_>> = found
        .overloads
        .iter()
        .copied()
        .filter(|&member| declared_in_kotlin(access, member))
        .collect();
    let candidates: Vec<_> = members.iter().map(|m| (m.owner, m.index)).collect();
    let (func, expr) = found.site;
    let Some(open) = vlie_infer::kotlin_nameable_parameters(db, func, expr, &candidates, typed)
    else {
        return Vec::new();
    };
    let written = equals_follows(root, replace.end());
    let mut seen = FxHashSet::default();
    let mut out = Vec::new();
    for (member, open) in members.into_iter().zip(open) {
        let params = crate::signature::call_parameters(db, access.view, member, true).1;
        for (name, ty) in open.into_iter().filter_map(|index| params.get(index)) {
            let Some(name) = name else { continue };
            if !seen.insert(name.clone()) {
                continue;
            }
            let quoted = crate::rename::kotlin_quoted(name).unwrap_or_else(|| name.clone());
            let text = if written {
                quoted
            } else {
                format!("{quoted} = ")
            };
            out.push(CompletionItem {
                detail: Some(param_text(Some(name), ty, true)),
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
    vlie_parser::positioning::token_at_offset(root, at)
        .right_biased()
        .into_iter()
        .flat_map(|first| std::iter::successors(Some(first), SyntaxToken::next_token))
        .filter(|t| t.text_range().start() >= at)
        .find(|t| !t.kind().is_trivia())
        .is_some_and(|t| t.kind() == SyntaxKind::EQ)
}
