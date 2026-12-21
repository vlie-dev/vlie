// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J50001 `UnusedImport` (SPC-1850, REQ-9918): a single-type or
//! single-static import whose simple name no identifier of the file spells
//! outside its import and package declarations, the package's annotations
//! aside, and no comment spells.
//!
//! The check reads names, not resolutions, so it errs toward "used": a local
//! that happens to share an import's name keeps the import. A comment counts,
//! so an import only a Javadoc `{@link}` reads stays.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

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
        Box::new(UnusedImportVisitor::default())
    }
}

#[derive(Default)]
struct UnusedImportVisitor {
    /// Each single-type or single-static import: its node, its dotted path
    /// and the simple name it brings.
    imports: Vec<(SyntaxNode, SmolStr, SmolStr)>,
}

impl SemanticVisitor for UnusedImportVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::IMPORT_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, _out: &mut Vec<Diagnostic>) {
        let tokens: Vec<_> = node
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .collect();
        // An on-demand import brings names no token check can see.
        if tokens.iter().any(|t| t.text() == "*") {
            return;
        }
        let names: Vec<&str> = tokens
            .iter()
            .filter(|t| t.kind() == SyntaxKind::IDENT)
            .map(|t| t.text())
            .collect();
        let Some(simple) = names.last() else {
            return;
        };
        self.imports.push((
            node.clone(),
            SmolStr::new(names.join(".")),
            SmolStr::new(simple),
        ));
    }

    fn finish(&mut self, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if self.imports.is_empty() || !cx.check_enabled(DiagnosticKind::UnusedImport) {
            return;
        }
        vlie_common::counters::record_check(DiagnosticKind::UnusedImport);
        let spelled = spelled_names(&cx.cst_root());
        let imports = cx.import_map();
        // An import whose name doesn't resolve already reports an error,
        // which removing it as unused would hide.
        let resolves = |simple: &str| {
            imports.explicit.get(simple).is_some_and(|targets| {
                targets
                    .iter()
                    .any(|t| !matches!(t, vlie_resolve::ImportTarget::Unresolved))
            })
        };
        for (node, path, simple) in self.imports.drain(..) {
            if !spelled.contains(simple.as_str()) && resolves(&simple) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::UnusedImport,
                    node.text_range(),
                    [path],
                ));
            }
        }
    }
}

/// Every name the file spells outside its import and package declarations,
/// the package declaration's annotations included: each identifier, and each
/// word of each comment. A `package-info.java` names its package's
/// annotations inside the package declaration.
fn spelled_names(root: &SyntaxNode) -> FxHashSet<SmolStr> {
    let mut names = FxHashSet::default();
    let mut walk = root.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(node) => match node.kind() {
                SyntaxKind::IMPORT_DECL => walk.skip_subtree(),
                SyntaxKind::PACKAGE_DECL => {
                    walk.skip_subtree();
                    names.extend(
                        node.descendants()
                            .filter(|child| child.kind() == SyntaxKind::ANNOTATION)
                            .flat_map(|annotation| spelled_names(&annotation)),
                    );
                }
                _ => {}
            },
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => {
                names.insert(SmolStr::new(token.text()));
            }
            rowan::NodeOrToken::Token(token) if token.kind().is_trivia() => {
                for word in token
                    .text()
                    .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
                    .filter(|w| !w.is_empty())
                {
                    names.insert(SmolStr::new(word));
                }
            }
            rowan::NodeOrToken::Token(_) => {}
        }
    }
    names
}
