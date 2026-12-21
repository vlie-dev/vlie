// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module-declaration semantic checks (theme `EJ25`).
//!
//! Structural rules within a single `module-info` compilation unit: duplicate
//! directives, a stray `package` declaration, and multiple module declarations.
//! The cross-module diagnostics of this theme (module resolution, `requires`
//! cycles, read-edge checks) need a module graph across compilation units, which
//! the single-file gold harness does not model; those remain reserved.

use smol_str::SmolStr;
use std::collections::BTreeSet;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The leading directive keyword (`requires` / `exports` / …) and the dotted
/// target name that follows it (up to a `to` / `with` clause).
fn directive_parts(node: &SyntaxNode) -> (Option<SmolStr>, Option<SmolStr>) {
    let mut keyword: Option<SmolStr> = None;
    let mut segments: Vec<SmolStr> = Vec::new();
    let mut stop = false;
    for child in node.children_with_tokens() {
        if let Some(t) = child.as_token() {
            if t.kind() == SyntaxKind::IDENT {
                if keyword.is_none() {
                    keyword = Some(SmolStr::new(t.text()));
                } else if t.text() == "to" || t.text() == "with" {
                    stop = true;
                }
            }
        } else if let Some(n) = child.as_node()
            && n.kind() == SyntaxKind::NAME_REF
            && !stop
            && let Some(id) = n
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        {
            segments.push(SmolStr::new(id.text()));
        }
    }
    let target = if segments.is_empty() {
        None
    } else {
        Some(SmolStr::new(segments.join(".")))
    };
    (keyword, target)
}

/// The names a directive lists after its `to` or `with`, each with its
/// range: `exports p to a, b.c` lists `a` and `b.c`.
fn listed_names(directive: &SyntaxNode) -> Vec<(SmolStr, rowan::TextRange)> {
    let mut names = Vec::new();
    let mut listing = false;
    let mut current: Option<(Vec<SmolStr>, rowan::TextRange)> = None;
    let mut flush = |current: &mut Option<(Vec<SmolStr>, rowan::TextRange)>| {
        if let Some((segments, range)) = current.take() {
            names.push((SmolStr::new(segments.join(".")), range));
        }
    };
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                if matches!(t.text(), "to" | "with") {
                    listing = true;
                }
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA => flush(&mut current),
            rowan::NodeOrToken::Node(n) if listing && n.kind() == SyntaxKind::NAME_REF => {
                let Some(id) = n
                    .children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                else {
                    continue;
                };
                match &mut current {
                    Some((segments, range)) => {
                        segments.push(SmolStr::new(id.text()));
                        *range = range.cover(n.text_range());
                    }
                    None => current = Some((vec![SmolStr::new(id.text())], n.text_range())),
                }
            }
            _ => {}
        }
    }
    flush(&mut current);
    names
}

/// The rules on one directive's own operands (JLS 7.7): no module named
/// twice after an `exports ... to` or `opens ... to` (J25024), no
/// implementation named twice after `provides ... with` (J25025), no
/// `opens` in an `open` module (J25026), and no `static` on `requires
/// java.base` (J25027).
pub struct ModuleDirectiveOperandCheck;

impl SemanticCheck for ModuleDirectiveOperandCheck {
    fn name(&self) -> &'static str {
        "ModuleDirectiveOperandCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateQualifiedTarget,
            DiagnosticKind::DuplicateServiceImplementation,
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
        &[SyntaxKind::MODULE_DIRECTIVE]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let (Some(keyword), Some(target)) = directive_parts(node) else {
            return;
        };
        match keyword.as_str() {
            "exports" | "opens" | "provides" => {
                let kind = if keyword == "provides" {
                    DiagnosticKind::DuplicateServiceImplementation
                } else {
                    DiagnosticKind::DuplicateQualifiedTarget
                };
                let names = listed_names(node);
                for (i, (name, range)) in names.iter().enumerate() {
                    if names[..i].iter().any(|(earlier, _)| earlier == name) {
                        out.push(Diagnostic::with_args(
                            kind,
                            *range,
                            [name.clone(), target.clone()],
                        ));
                    }
                }
                let open_module = node
                    .ancestors()
                    .find(|a| a.kind() == SyntaxKind::MODULE_DECL)
                    .is_some_and(|decl| {
                        decl.children_with_tokens()
                            .filter_map(|e| e.into_token())
                            .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "open")
                    });
                if keyword == "opens" && open_module {
                    out.push(Diagnostic::new(
                        DiagnosticKind::OpensInOpenModule,
                        node.text_range(),
                    ));
                }
            }
            "requires" if target == "java.base" => {
                let is_static = node
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .any(|t| t.kind() == SyntaxKind::STATIC_KW || t.text() == "static");
                if is_static {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::ModifierOnRequiresJavaBase,
                        node.text_range(),
                        [SmolStr::new_static("static")],
                    ));
                }
            }
            _ => {}
        }
    }
}

/// J25003/2504/2505/2508/2509 — duplicate `requires`/`exports`/`opens`/`uses`/
/// `provides` directives within one module declaration.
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
            DiagnosticKind::DuplicateUses,
            DiagnosticKind::RepeatedProvidesForService,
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
    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut seen_requires: BTreeSet<SmolStr> = BTreeSet::new();
        let mut seen_exports: BTreeSet<SmolStr> = BTreeSet::new();
        let mut seen_opens: BTreeSet<SmolStr> = BTreeSet::new();
        let mut seen_uses: BTreeSet<SmolStr> = BTreeSet::new();
        let mut seen_provides: BTreeSet<SmolStr> = BTreeSet::new();

        for directive in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        {
            let (Some(kw), Some(target)) = directive_parts(&directive) else {
                continue;
            };
            let (set, kind) = match kw.as_str() {
                "requires" => (&mut seen_requires, DiagnosticKind::DuplicateRequires),
                "exports" => (&mut seen_exports, DiagnosticKind::ConflictingExports),
                "opens" => (&mut seen_opens, DiagnosticKind::ConflictingOpens),
                "uses" => (&mut seen_uses, DiagnosticKind::DuplicateUses),
                "provides" => (
                    &mut seen_provides,
                    DiagnosticKind::RepeatedProvidesForService,
                ),
                _ => continue,
            };
            if !set.insert(target.clone()) {
                out.push(Diagnostic::with_args(
                    kind,
                    directive.text_range(),
                    [target],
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
                    vlie_parser::positioning::declaration_header(node),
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
    let path = cx.file().path(cx.db());
    path == "module-info.java" || path.ends_with("/module-info.java")
}

impl SemanticVisitor for PackageInModuleInfoVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PACKAGE_DECL, SyntaxKind::MODULE_DECL]
    }
    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::MODULE_DECL {
            // A second module declaration fails javac's parse, which then
            // reports no file name rule (J25015).
            let single = node.parent().is_some_and(|p| {
                p.children()
                    .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
                    .count()
                    == 1
            });
            if single && !is_module_info_file(cx) {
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
