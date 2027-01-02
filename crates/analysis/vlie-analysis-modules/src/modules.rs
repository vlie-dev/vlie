// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module-declaration semantic checks (theme `EJ25`).
//!
//! Structural rules within a single `module-info` compilation unit: duplicate
//! directives, a stray `package` declaration, and multiple module declarations.
//! The cross-module diagnostics of this theme (module resolution, `requires`
//! cycles, read-edge checks) read the module graph across compilation units, so
//! `crate::module_graph` reports them.

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::module_graph::{directive_operand_segments, module_exists, projection};
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// A dotted name a directive writes, with its range.
type DirectiveName = (SmolStr, rowan::TextRange);

/// A directive that names what it is about.
struct Directive {
    node: SyntaxNode,
    /// The leading word: `requires`, `exports`, `opens`, `uses`, `provides`.
    keyword: SmolStr,
    /// The module, package or service after the keyword.
    subject: SmolStr,
    /// The names after its `to` or `with`.
    listed: Vec<DirectiveName>,
}

/// The directives of a module `body` in order, without those whose first
/// name is missing.
fn directives(body: &SyntaxNode) -> impl Iterator<Item = Directive> {
    body.children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        .filter_map(|node| {
            let (keyword, operands) = directive_operand_segments(&node);
            let mut names = operands.into_iter().filter_map(|segments| {
                let range = segments.iter().map(|s| s.1).reduce(|a, b| a.cover(b))?;
                let names: Vec<&str> = segments.iter().map(|s| s.0.as_str()).collect();
                Some((SmolStr::new(names.join(".")), range))
            });
            let (subject, _) = names.next()?;
            let listed = names.collect();
            Some(Directive {
                node,
                keyword: keyword?,
                subject,
                listed,
            })
        })
}

/// The rules on a directive's own operands (JLS 7.7): no module named twice
/// after the `to` of a package's `exports` or `opens` (J25024), no `opens`
/// in an `open` module (J25026), and no `static` on `requires java.base`
/// from Java 10 (J25027).
pub struct ModuleDirectiveOperandCheck;

impl SemanticCheck for ModuleDirectiveOperandCheck {
    fn name(&self) -> &'static str {
        "ModuleDirectiveOperandCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateQualifiedTarget,
            DiagnosticKind::OpensInOpenModule,
            DiagnosticKind::ModifierOnRequiresJavaBase,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ModuleDirectiveOperandVisitor)
    }
}

struct ModuleDirectiveOperandVisitor;

impl SemanticVisitor for ModuleDirectiveOperandVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::MODULE_BODY]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let open_module = node.parent().is_some_and(|module| {
            module
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "open")
        });
        // javac adds the targets of each directive to those its package has
        // from the directives before it.
        let mut targets: FxHashMap<(SmolStr, SmolStr), FxHashSet<SmolStr>> = FxHashMap::default();
        let mut requires_java_base = false;
        for directive in directives(node) {
            match directive.keyword.as_str() {
                "exports" | "opens" => {
                    let opens = directive.keyword == "opens";
                    let seen = targets
                        .entry((directive.keyword, directive.subject.clone()))
                        .or_default();
                    for (name, range) in directive.listed {
                        if !seen.insert(name.clone()) {
                            out.push(Diagnostic::with_args(
                                DiagnosticKind::DuplicateQualifiedTarget,
                                range,
                                [name, directive.subject.clone()],
                            ));
                        }
                    }
                    if opens && open_module {
                        out.push(Diagnostic::new(
                            DiagnosticKind::OpensInOpenModule,
                            directive.node.text_range(),
                        ));
                    }
                }
                // javac checks the modifiers of the first `requires` of a
                // module; a second one is the repetition alone.
                "requires"
                    if directive.subject == "java.base"
                        && !std::mem::replace(&mut requires_java_base, true) =>
                {
                    let is_static = directive
                        .node
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::STATIC_KW);
                    let file = cx.file().file_id(cx.db());
                    if is_static
                        && vlie_salsa::resolve_target_versions(cx.db(), file).java
                            >= vlie_core::JavaVersion(10)
                    {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::ModifierOnRequiresJavaBase,
                            directive.node.text_range(),
                            [SmolStr::new_static("static")],
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

/// J25003/J25004/J25005 — duplicate `requires`/`exports`/`opens` directives
/// within one module declaration. As javac compares them, two directives
/// repeat each other when they name one module that exists or one package.
pub struct ModuleDirectiveCheck;

impl SemanticCheck for ModuleDirectiveCheck {
    fn name(&self) -> &'static str {
        "ModuleDirectiveCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateRequires,
            DiagnosticKind::ConflictingExports,
            DiagnosticKind::ConflictingOpens,
        ]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ModuleDirectiveVisitor)
    }
}

struct ModuleDirectiveVisitor;

impl SemanticVisitor for ModuleDirectiveVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::MODULE_BODY]
    }
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let (db, file) = (cx.db(), cx.file());
        let mut names = FxHashSet::default();
        for directive in directives(node) {
            let Directive {
                keyword, subject, ..
            } = directive;
            let (kind, repeats) = match keyword.as_str() {
                // A `requires` of no module is that error alone, each time.
                "requires" => (
                    DiagnosticKind::DuplicateRequires,
                    !names.insert((keyword, subject.clone()))
                        && module_exists(db, &projection::file_graph(db, file), file, &subject),
                ),
                "exports" => (
                    DiagnosticKind::ConflictingExports,
                    !names.insert((keyword, subject.clone())),
                ),
                "opens" => (
                    DiagnosticKind::ConflictingOpens,
                    !names.insert((keyword, subject.clone())),
                ),
                _ => continue,
            };
            if repeats {
                out.push(Diagnostic::with_args(
                    kind,
                    directive.node.text_range(),
                    [subject],
                ));
            }
        }
    }
}

/// J25015 — more than one module declaration in a compilation unit.
pub struct DuplicateModuleCheck;

impl SemanticCheck for DuplicateModuleCheck {
    fn name(&self) -> &'static str {
        "DuplicateModuleCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::DuplicateModule]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(DuplicateModuleVisitor)
    }
}

struct DuplicateModuleVisitor;

impl SemanticVisitor for DuplicateModuleVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::MODULE_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Flag a module declaration that is preceded by an earlier one.
        let first = node
            .parent()
            .into_iter()
            .flat_map(|p| p.children())
            .take_while(|c| c != node)
            .find(|c| c.kind() == SyntaxKind::MODULE_DECL);
        if let Some(first) = first {
            // javac stops at the end of the first declaration, where it
            // expected the end of the file, so the position past its last
            // token is the one it reports.
            let first_end = first
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| !t.kind().is_trivia())
                .last()
                .map_or(first.text_range().end(), |t| t.text_range().end());
            out.push(
                Diagnostic::new(
                    DiagnosticKind::DuplicateModule,
                    vlie_parse_queries::positioning::declaration_header(node),
                )
                .with_reported_at(first_end),
            );
        }
    }
}

/// Where a module declaration may stand (JLS 7.7): only in a file named
/// `module-info.java` (J25033), which in turn declares no package (J25013).
/// javac judges a module declaration in any other file by the file's name
/// alone, so a `package` before it there is not reported again.
pub struct PackageInModuleInfoCheck;

impl SemanticCheck for PackageInModuleInfoCheck {
    fn name(&self) -> &'static str {
        "PackageInModuleInfoCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PackageDeclarationInModuleInfo,
            DiagnosticKind::ModuleDeclarationOutsideModuleInfo,
        ]
    }
    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(PackageInModuleInfoVisitor)
    }
}

struct PackageInModuleInfoVisitor;

/// Whether the file under analysis is named `module-info.java`.
fn is_module_info_file(cx: &SemanticContext<'_>) -> bool {
    vlie_parse_queries::is_java_module_info_path(cx.file().path(cx.db()))
}

impl SemanticVisitor for PackageInModuleInfoVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PACKAGE_DECL, SyntaxKind::MODULE_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::MODULE_DECL {
            // javac judges the file's name at its first module
            // declaration, also when a second one then fails the parse
            // (J25015).
            let first = !std::iter::successors(node.prev_sibling(), SyntaxNode::prev_sibling)
                .any(|s| s.kind() == SyntaxKind::MODULE_DECL);
            if first && !is_module_info_file(cx) {
                let at = node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "module")
                    .map_or_else(|| node.text_range(), |t| t.text_range());
                out.push(Diagnostic::new(
                    DiagnosticKind::ModuleDeclarationOutsideModuleInfo,
                    at,
                ));
            }
            return;
        }
        let in_module_unit = node
            .parent()
            .into_iter()
            .flat_map(|p| p.children())
            .any(|c| c.kind() == SyntaxKind::MODULE_DECL);
        if in_module_unit && is_module_info_file(cx) {
            out.push(Diagnostic::new(
                DiagnosticKind::PackageDeclarationInModuleInfo,
                node.text_range(),
            ));
        }
    }
}
