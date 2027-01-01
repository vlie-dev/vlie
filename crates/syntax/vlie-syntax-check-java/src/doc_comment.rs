// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J28001 to J28018 — the syntax problems javac's `-Xdoclint` reports in a
//! documentation comment (SPC-1828).
//!
//! javac reads the comment of each declaration `-Xdoclint` checks, so a
//! comment that documents nothing, or one on a local class, is never read.

use rustc_hash::FxHashSet;
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_doc_comment;
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

/// Every syntax problem of a documentation comment.
pub(super) struct DocCommentSyntax;

const CODES: &[DiagnosticKind] = &[
    DiagnosticKind::DocBadEntity,
    DiagnosticKind::DocBadInlineTag,
    DiagnosticKind::DocGtExpected,
    DiagnosticKind::DocIdentifierExpected,
    DiagnosticKind::DocInvalidHtml,
    DiagnosticKind::DocMalformedHtml,
    DiagnosticKind::DocMissingSemicolon,
    DiagnosticKind::DocNoContent,
    DiagnosticKind::DocNoTagName,
    DiagnosticKind::DocNoTitle,
    DiagnosticKind::DocNoUrl,
    DiagnosticKind::DocRefAnnotationsNotAllowed,
    DiagnosticKind::DocRefBadParens,
    DiagnosticKind::DocRefSyntaxError,
    DiagnosticKind::DocRefUnexpectedInput,
    DiagnosticKind::DocUnexpectedContent,
    DiagnosticKind::DocUnterminatedInlineTag,
    DiagnosticKind::DocUnterminatedSignature,
];

impl SyntaxCheck for DocCommentSyntax {
    fn codes(&self) -> &'static [DiagnosticKind] {
        CODES
    }

    fn name(&self) -> &'static str {
        "JavaDocCommentSyntax"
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
        if node.kind() != SyntaxKind::SOURCE_FILE {
            return;
        }
        for code in CODES {
            vlie_runtime::counters::record_check(*code);
        }
        let mut read = FxHashSet::default();
        for decl in vlie_doc_comment::documented_declarations(node) {
            let Some(attached) = vlie_doc_comment::attached_comment(&decl) else {
                continue;
            };
            let Some(token) = attached.first_token() else {
                continue;
            };
            let start = token.text_range().start();
            // The variables of one field declaration share its comment,
            // which javac reports once.
            if !read.insert(start) {
                continue;
            }
            let Some(comment) = attached.parse() else {
                continue;
            };
            for problem in comment.problems {
                out.push(Diagnostic::new(problem.kind, problem.range + start));
            }
        }
    }
}
