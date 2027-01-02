// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J50001 `UnusedImport` (SPC-1850, REQ-9918): a single-type or
//! single-static import whose simple name no identifier of the file spells
//! outside its import and package declarations, the package's annotations
//! aside, and no comment spells.
//!
//! The check matches uses by spelling, so it errs toward "used": a local
//! that happens to share an import's name keeps the import. A comment counts,
//! so an import only a Javadoc `{@link}` reads stays.

use rowan::{NodeOrToken, WalkEvent};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::{ImportItem, LazyImportSpans};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The semantic check that reports J50001 `UnusedImport` on each Java
/// import whose simple name the file spells nowhere else.
pub struct UnusedImportCheck;

impl SemanticCheck for UnusedImportCheck {
    fn name(&self) -> &'static str {
        "UnusedImportCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::UnusedImport]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(UnusedImportVisitor)
    }
}

struct UnusedImportVisitor;

impl SemanticVisitor for UnusedImportVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, root: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !cx.check_enabled(DiagnosticKind::UnusedImport) {
            return;
        }
        let imports = cx.import_map();
        if imports.resolved_java_singles.is_empty() {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::UnusedImport);
        let tree = vlie_item_tree::queries::item_tree(cx.db(), cx.file());
        // A namesake can bind a type or an entire overload set while this
        // import itself reports J03001. Only its own binding counts.
        let singles = imports
            .resolved_java_singles
            .iter()
            .filter_map(|&position| {
                let (simple, qualifier) = match tree.imports.get(position)? {
                    ImportItem::Named { path, .. } => path.split_last()?,
                    ImportItem::StaticNamed { path, member, .. } => (member, path.as_ref()),
                    _ => return None,
                };
                Some((position, simple.as_str(), qualifier))
            });
        let mut unused: FxHashSet<_> = singles.clone().map(|(_, name, _)| name).collect();
        remove_used(root, &mut unused);
        let spans = LazyImportSpans::new(cx.db(), cx.file());
        for (position, simple, qualifier) in singles {
            if !unused.contains(simple) {
                continue;
            }
            let mut path = String::new();
            for name in qualifier {
                path.push_str(name.as_str());
                path.push('.');
            }
            path.push_str(simple);
            out.push(Diagnostic::with_args(
                DiagnosticKind::UnusedImport,
                spans.get(position).span,
                [SmolStr::from(path)],
            ));
        }
    }
}

/// Every comment counts, including those inside package and import names.
/// A package annotation also uses the identifiers it names (JLS 7.4.1).
fn remove_used(root: &SyntaxNode, unused: &mut FxHashSet<&str>) {
    let mut declaration = None;
    for event in root.preorder_with_tokens() {
        if unused.is_empty() {
            break;
        }
        match event {
            WalkEvent::Enter(NodeOrToken::Node(node))
                if matches!(
                    node.kind(),
                    SyntaxKind::IMPORT_DECL
                        | SyntaxKind::IMPORT_MODULE_DECL
                        | SyntaxKind::PACKAGE_DECL
                ) =>
            {
                declaration = Some(node.kind());
            }
            WalkEvent::Leave(NodeOrToken::Node(node)) if declaration == Some(node.kind()) => {
                declaration = None;
            }
            WalkEvent::Enter(NodeOrToken::Token(token)) => match token.kind() {
                SyntaxKind::IDENT
                    if declaration.is_none()
                        || (declaration == Some(SyntaxKind::PACKAGE_DECL)
                            && token
                                .parent_ancestors()
                                .any(|a| a.kind() == SyntaxKind::ANNOTATION)) =>
                {
                    unused.remove(vlie_parse_queries::identifier_token_name(&token).as_str());
                }
                SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT => {
                    // Preserve the words of the written comment, and count
                    // the words Java reads after Unicode translation too.
                    let written = token.text();
                    let translated = vlie_parse_queries::lexer::java::java_identifier_name(written);
                    let translated =
                        (translated.as_ref() != written).then_some(translated.as_ref());
                    for text in std::iter::once(written).chain(translated) {
                        for word in
                            text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                        {
                            unused.remove(word);
                        }
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
}
