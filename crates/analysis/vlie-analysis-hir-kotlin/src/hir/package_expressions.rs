// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A dotted package name that stands where a value is needed (`K06010`).

use std::cell::OnceCell;
use std::collections::BTreeMap;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::DefKind;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_hir_context::HirFileCheck;
use vlie_analysis_semantic_context::semantic::SemanticContext;

/// K06010 — a bare **package name** stands in expression (value) position, e.g.
/// `val x = java.util`. A dotted path whose every segment forms a real package and
/// which is not the receiver of a further member access, nor a call callee, nor in
/// a type/import/package position, is a package used where a value is required.
pub struct KotlinExpressionExpectedPackageCheck;

impl HirFileCheck for KotlinExpressionExpectedPackageCheck {
    fn name(&self) -> &'static str {
        "KotlinExpressionExpectedPackageCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KExpressionExpectedPackageFound]
    }

    fn check<'db>(&self, cx: &SemanticContext<'db>, out: &mut Vec<Diagnostic>) {
        // A syntactic package path is a cheap prefilter, so files with only
        // ordinary value selections need no body inference for this check.
        let candidates: FxHashSet<_> = cx
            .cst_root()
            .descendants()
            .filter(|node| node.kind() == SyntaxKind::KT_DOT_EXPR)
            .filter(|node| possible_package_value(node, cx))
            .map(|node| node.text_range())
            .collect();
        if candidates.is_empty() {
            return;
        }
        let db = cx.db();
        let mut reported = BTreeMap::new();
        // Read each owning body once. A property's value can be lowered in
        // more than one body; the source range is reported only once.
        for func in crate::navigation::file_bodies(db, cx.file()) {
            let base = vlie_hir_queries::body_base_offset(db, func);
            let body = vlie_hir_queries::function_body(db, func);
            let inferred = OnceCell::new();
            for (ptr, &expr) in body.source_map.expr_sources() {
                let range = ptr.file_range(base);
                if ptr.kind() != SyntaxKind::KT_DOT_EXPR || !candidates.contains(&range) {
                    continue;
                }
                let types = inferred.get_or_init(|| vlie_inference_bodies::inference(db, func));
                if let Some(def) = types.path_resolutions.get(expr)
                    && let DefKind::Package(package) = def.kind
                {
                    reported.insert((range.start(), range.end()), package.text(db));
                }
            }
        }
        for ((start, end), package) in reported {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KExpressionExpectedPackageFound,
                rowan::TextRange::new(start, end),
                [package],
            ));
        }
    }
}

/// The written expression could be a package in a value position. Whether
/// it actually resolves to that package is decided only by name attribution.
fn possible_package_value(node: &SyntaxNode, cx: &SemanticContext<'_>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    if matches!(
        parent.kind(),
        SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_CALL_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
    ) && parent.children().next().as_ref() == Some(node)
    {
        return false;
    }
    let Some(segments) = dotted_name_segments(node) else {
        return false;
    };
    let joined = segments
        .iter()
        .map(|s| s.as_str())
        .collect::<Vec<_>>()
        .join(".");
    vlie_declaration_index::package_exists(cx.db(), cx.language(), &joined)
}

/// Extract a dotted path consisting exclusively of name references. A call, parenthesized expression or other computed
/// receiver is never a package path.
fn dotted_name_segments(node: &SyntaxNode) -> Option<Vec<SmolStr>> {
    fn name(node: &SyntaxNode) -> Option<SmolStr> {
        let reference = match node.kind() {
            SyntaxKind::KT_NAME_REF => node.clone(),
            SyntaxKind::KT_NAME_EXPR => {
                let mut children = node.children();
                let reference = children.next()?;
                if reference.kind() != SyntaxKind::KT_NAME_REF || children.next().is_some() {
                    return None;
                }
                reference
            }
            _ => return None,
        };
        reference
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .find(|token| token.kind() == SyntaxKind::IDENT)
            .map(|token| SmolStr::new(vlie_parse_queries::identifier_name(token.text())))
    }
    let mut reversed = Vec::new();
    let mut current = node.clone();
    while current.kind() == SyntaxKind::KT_DOT_EXPR {
        let mut children = current.children();
        let receiver = children.next()?;
        reversed.push(name(&children.next()?)?);
        if children.next().is_some() {
            return None;
        }
        current = receiver;
    }
    reversed.push(name(&current)?);
    reversed.reverse();
    Some(reversed)
}
