// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J01068 — TryWithoutCatchFinally
//! J23009 — InvalidTryResourceExpression
//!
//! Orphaned `catch`/`finally` (J01069/J01070) are parser errors: the
//! statement parser reports them as it reads the orphaned clause.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_ast_java::TryStmt;
use vlie_syntax::parser::{AstNode, SyntaxNode};

pub(super) struct TryWithoutCatchFinally;

impl SyntaxCheck for TryWithoutCatchFinally {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JTryWithoutCatchFinally]
    }

    fn name(&self) -> &'static str {
        "TryWithoutCatchFinally"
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
        let Some(try_stmt) = TryStmt::cast(node.clone()) else {
            return;
        };
        let has_catch = try_stmt.catch_clauses().next().is_some();
        let has_finally = try_stmt.finally_clause().is_some();
        let has_resources = try_stmt.resource_list().is_some();
        if !has_catch && !has_finally && !has_resources {
            out.push(Diagnostic::new(
                DiagnosticKind::JTryWithoutCatchFinally,
                node.text_range(),
            ));
        }
    }
}

/// J23009: a try-with-resources resource that neither declares a variable
/// nor names one, a name or a field access, such as `try (new R())` or
/// `try (open())` (JLS 14.20.3). javac's parser rejects it, so it fails the
/// parse. A field access counts whatever it selects from, as javac's parser
/// takes any selection: checkstyle's `try (new R() { }.wrapper.field)` and
/// `try ((c ? v : w).wrapper.field)` compile.
pub(super) struct InvalidTryResourceExpression;

impl SyntaxCheck for InvalidTryResourceExpression {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::InvalidTryResourceExpression]
    }

    fn name(&self) -> &'static str {
        "InvalidTryResourceExpression"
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
        use vlie_syntax_kind::SyntaxKind::*;
        if node.kind() != RESOURCE_LIST {
            return;
        }
        // A name, `this`, or a field access of any qualifier.
        fn names_variable(n: &SyntaxNode) -> bool {
            matches!(n.kind(), NAME_EXPR | THIS_EXPR | FIELD_ACCESS_EXPR)
        }
        for resource in node.children() {
            if matches!(resource.kind(), LOCAL_VAR_DECL | ERROR) || names_variable(&resource) {
                continue;
            }
            out.push(Diagnostic::new(
                DiagnosticKind::InvalidTryResourceExpression,
                resource.text_range(),
            ));
        }
    }
}
