// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J29001 — EmptyIfBody
//! J32003 — ExplicitCloseOfTryResource
//!
//! javac's lint warnings that the tree alone decides.

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::parser::SyntaxNode;

/// An `if` whose statement is the empty statement `;` and which has no
/// `else`, which javac reports in its `empty` category, off by default
/// (JLS 14.9). With an `else`, the empty branch reads as intended.
pub(super) struct EmptyIfBody;

impl SyntaxCheck for EmptyIfBody {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::EmptyIfBody]
    }

    fn name(&self) -> &'static str {
        "JEmptyIfBody"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::IF_STMT {
            return;
        }
        vlie_common::counters::record_check(DiagnosticKind::EmptyIfBody);
        let mut branches = node.children().skip(1);
        let then_branch = branches.next();
        let has_else = node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::ELSE_KW);
        if let Some(then_branch) = then_branch
            && then_branch.kind() == SyntaxKind::EMPTY_STMT
            && !has_else
            && let Some(semicolon) = then_branch
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::SEMICOLON)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::EmptyIfBody,
                semicolon.text_range(),
            ));
        }
    }
}

/// The identifier a `NAME`, `NAME_REF` or `NAME_EXPR` holds, which leaves
/// out the trivia, comments included, that the node carries before it.
fn ident_of(node: &SyntaxNode) -> Option<crate::parser::SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// A resource a try-with-resources declares, as its name and its range.
fn declared_resources(try_stmt: &SyntaxNode) -> Vec<(String, rowan::TextRange)> {
    try_stmt
        .children()
        .filter(|c| c.kind() == SyntaxKind::RESOURCE_LIST)
        .flat_map(|list| {
            list.children()
                .filter(|c| c.kind() == SyntaxKind::LOCAL_VAR_DECL)
        })
        .filter_map(|decl| {
            let name = decl
                .children()
                .find(|c| c.kind() == SyntaxKind::DECLARATOR)?
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)?;
            let ident = name
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)?;
            (ident.text() != "_").then(|| (ident.text().to_string(), ident.text_range()))
        })
        .collect()
}

/// The `try` block of a try-with-resources.
fn try_block(try_stmt: &SyntaxNode) -> Option<SyntaxNode> {
    try_stmt.children().find(|c| c.kind() == SyntaxKind::BLOCK)
}

/// A call of `close()` on a resource inside its own try-with-resources
/// block, which the statement already closes, which javac reports in its
/// `try` category, off by default (JLS 14.20.3).
pub(super) struct ExplicitCloseOfTryResource;

impl SyntaxCheck for ExplicitCloseOfTryResource {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::ExplicitCloseOfTryResource]
    }

    fn name(&self) -> &'static str {
        "JExplicitCloseOfTryResource"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::TRY_STMT {
            return;
        }
        vlie_common::counters::record_check(DiagnosticKind::ExplicitCloseOfTryResource);
        let resources = declared_resources(node);
        let Some(block) = try_block(node) else {
            return;
        };
        for call in block
            .descendants()
            .filter(|d| d.kind() == SyntaxKind::CALL_EXPR)
        {
            let no_arguments = call
                .children()
                .find(|c| c.kind() == SyntaxKind::ARG_LIST)
                .is_some_and(|args| args.children().next().is_none());
            let Some(callee) = call
                .children()
                .find(|c| c.kind() == SyntaxKind::FIELD_ACCESS_EXPR)
            else {
                continue;
            };
            let receiver = callee
                .children()
                .next()
                .filter(|r| r.kind() == SyntaxKind::NAME_EXPR)
                .and_then(|r| ident_of(&r));
            let method = callee
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .last()
                .and_then(|m| ident_of(&m));
            if no_arguments
                && let Some(receiver) = receiver
                && resources.iter().any(|(name, _)| name == receiver.text())
                && let Some(method) = method
                && method.text() == "close"
            {
                let root = call.ancestors().last().unwrap_or_else(|| call.clone());
                out.push(Diagnostic::new(
                    DiagnosticKind::ExplicitCloseOfTryResource,
                    crate::positioning::member_selection(&root, method.text_range()),
                ));
            }
        }
    }
}
