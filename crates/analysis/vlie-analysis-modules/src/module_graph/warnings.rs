// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Configurable module and exported API warnings.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::syntax::{directive_operands, first_operand_range, module_name};
use super::{ModuleGraph, file_package, placement};

/// Whether the configurable module warning `kind` runs, counting one
/// execution when it does (REQ-3915).
pub(super) fn warning_runs(db: &dyn Db, file: SourceFile, kind: DiagnosticKind) -> bool {
    let enabled = vlie_salsa::check_enabled(db, file.file_id(db), kind);
    if enabled {
        vlie_runtime::counters::record_check(kind);
    }
    enabled
}

/// `J24010` — a class that clients of its module can see, in a package the
/// file's descriptor exports to every module, declares no constructor, so its default
/// constructor (JLS 8.8.9) becomes API nobody wrote. A class is visible
/// outside when it and every class enclosing it are `public` or
/// `protected`, or are members of an interface; a local class, an enum and
/// a record are never checked, nor is a package exported only `to` named
/// modules.
pub(super) fn emit_missing_explicit_ctor(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    graph: &ModuleGraph,
    out: &mut Vec<Diagnostic>,
) {
    if !warning_runs(db, file, DiagnosticKind::MissingExplicitConstructor) {
        return;
    }
    // The file's own descriptor decides, because a test root with its own
    // `module-info.java` is compiled against it and not the main one
    // (REQ-2856).
    let Some((module, descriptor)) = graph.owning_descriptor(db, file) else {
        return;
    };
    let Some(package) = file_package(root) else {
        return;
    };
    if !descriptor
        .exports
        .iter()
        .any(|e| e.package == package && e.targets.is_empty())
    {
        return;
    }
    for class in root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
    {
        if !visible_outside_package(&class) {
            continue;
        }
        let declares_constructor = class
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .flat_map(|body| body.children())
            .any(|m| m.kind() == SyntaxKind::CONSTRUCTOR_DECL);
        if declares_constructor {
            continue;
        }
        // javac reports at the `class` keyword.
        let keyword = class
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::CLASS_KW);
        let name = class
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| {
                n.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
            });
        let (Some(keyword), Some(name)) = (keyword, name) else {
            continue;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::MissingExplicitConstructor,
            keyword.text_range(),
            [
                SmolStr::new(name.text()),
                package.clone(),
                module.name.clone(),
            ],
        ));
    }
}

/// Whether a type declaration and every type declaration enclosing it are
/// `public`, `protected` or interface members, with no body between them.
pub(super) fn visible_outside_package(class: &SyntaxNode) -> bool {
    let is_type = |k: SyntaxKind| {
        matches!(
            k,
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        )
    };
    let mut decl = class.clone();
    loop {
        let parent = decl.parent();
        let enclosing = parent.as_ref().and_then(|p| match p.kind() {
            SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY => {
                p.parent().filter(|g| is_type(g.kind()))
            }
            _ => None,
        });
        let interface_member = enclosing.as_ref().is_some_and(|e| {
            matches!(
                e.kind(),
                SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
            )
        });
        let accessible = interface_member
            || decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .flat_map(|m| m.children_with_tokens())
                .any(|t| matches!(t.kind(), SyntaxKind::PUBLIC_KW | SyntaxKind::PROTECTED_KW));
        if !accessible {
            return false;
        }
        match (parent.map(|p| p.kind()), enclosing) {
            (Some(SyntaxKind::SOURCE_FILE), _) => return true,
            (_, Some(e)) => decl = e,
            _ => return false,
        }
    }
}

/// The warnings javac reports over a module declaration (JLS 7.7):
/// `J25017` for each name component ending in a digit, `J25018` for an
/// `opens` of a package the module holds no compilation unit of, and
/// `J25019` for a service of the module's own that it provides but neither
/// exports nor uses.
pub(super) fn emit_module_warnings(
    db: &dyn Db,
    file: SourceFile,
    module_decl: &SyntaxNode,
    graph: &ModuleGraph,
    out: &mut Vec<Diagnostic>,
) {
    if warning_runs(db, file, DiagnosticKind::ModuleNameTerminalDigits) {
        let components = module_decl
            .children()
            .take_while(|c| c.kind() != SyntaxKind::MODULE_BODY)
            .filter(|c| c.kind() == SyntaxKind::NAME_REF);
        for component in components {
            let Some(ident) = component
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
            else {
                continue;
            };
            if ident.text().ends_with(|c: char| c.is_ascii_digit()) {
                // A later component is selected from the name before it, so
                // its range takes in the `.` javac reports it at.
                let dot = std::iter::successors(component.prev_sibling_or_token(), |e| {
                    e.prev_sibling_or_token()
                })
                .find(|e| !e.kind().is_trivia())
                .filter(|e| e.kind() == SyntaxKind::DOT);
                let start = dot.map_or(ident.text_range().start(), |d| d.text_range().start());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ModuleNameTerminalDigits,
                    rowan::TextRange::new(start, ident.text_range().end()),
                    [SmolStr::new(ident.text())],
                ));
            }
        }
    }

    let Some(body) = module_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODULE_BODY)
    else {
        return;
    };
    // The packages are known only once the module's sources are attributed
    // to it, so a module with none attributed reports neither rule below,
    // unless its descriptor sits in its directory on a module source path,
    // which holds every source of the module. The packages are the
    // module's, patched roots included; the exports are this descriptor's
    // own (REQ-2856).
    let on_source_path = matches!(
        placement(db, file),
        Some(vlie_salsa::ModulePlacement::SourcePath { .. })
    );
    let Some((node, descriptor)) = graph.owning_descriptor(db, file).filter(|(m, _)| {
        m.name == module_name(module_decl) && (on_source_path || !m.packages.is_empty())
    }) else {
        return;
    };
    let directives: Vec<SyntaxNode> = body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        .collect();

    // J25035 for an `exports`, J25018 for an `opens`, of a package no
    // compilation unit of the module declares.
    for directive in &directives {
        let (kw, operands) = directive_operands(directive);
        let kind = match kw.as_deref() {
            Some("exports") => DiagnosticKind::EmptyOrMissingExportedPackage,
            Some("opens") => DiagnosticKind::EmptyOrMissingOpenedPackage,
            _ => continue,
        };
        if let Some(package) = operands.first()
            && !node.packages.contains(package)
            && (kind == DiagnosticKind::EmptyOrMissingExportedPackage
                || warning_runs(db, file, kind))
            && let Some(at) = first_operand_range(directive)
        {
            out.push(Diagnostic::with_args(kind, at, [package.clone()]));
        }
    }

    if warning_runs(db, file, DiagnosticKind::ProvidedServiceNotExportedOrUsed) {
        let used: Vec<SmolStr> = directives
            .iter()
            .filter_map(|d| match directive_operands(d) {
                (Some(kw), operands) if kw == "uses" => operands.first().cloned(),
                _ => None,
            })
            .collect();
        for directive in &directives {
            let (kw, operands) = directive_operands(directive);
            if kw.as_deref() != Some("provides") {
                continue;
            }
            let Some(service) = operands.first() else {
                continue;
            };
            // The service's package is the longest package of this module
            // its qualified name starts with; a service of another module,
            // or one named through an import, is no concern here.
            let Some(package) = node
                .packages
                .iter()
                .filter(|p| {
                    service
                        .strip_prefix(p.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
                })
                .max_by_key(|p| p.len())
            else {
                continue;
            };
            let simple = service.rsplit('.').next().unwrap_or(service);
            let exported = descriptor.exports.iter().any(|e| &e.package == package);
            let used = used
                .iter()
                .any(|u| u == service || u.rsplit('.').next() == Some(simple));
            if !exported && !used {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ProvidedServiceNotExportedOrUsed,
                    directive.text_range(),
                    [service.clone()],
                ));
            }
        }
    }
}
