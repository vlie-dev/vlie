// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-compilation checks of Java module declarations.

use rustc_hash::FxHashSet;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_syntax_kind::SyntaxKind;

use super::availability::{assumed_platform_module, classpath_module_deprecation, module_exists};
use super::build::module_root_dir;
use super::membership::{FileModules, NamedOwner};
use super::module_path::ModuleLimit;
use super::placement_checks::{
    declared_earlier_on_source_path, placement, second_module_of_compilation,
};
use super::services::emit_service_diagnostics;
use super::syntax::{
    directive_has_modifier, directive_operands, first_operand_range, module_keyword_range,
    module_name, qualified_targets,
};
use super::visible_packages::VisibleExports;
use super::{
    Deprecation, ModuleGraph, RequiresDir, archive_module_named, visibility, warning_runs,
};

pub(super) fn emit_module_info_diagnostics<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    module_decl: &SyntaxNode,
    modules: &FileModules<'_>,
    inaccessible: &visibility::ReportedVisibility<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let graph = modules.graph;
    let this_name = module_name(module_decl);
    // The whole qualified name, which holds the last `.` javac reports a
    // mismatch at.
    let mut components = module_decl
        .children()
        .take_while(|c| c.kind() != SyntaxKind::MODULE_BODY)
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .map(|n| n.text_range());
    let name_range = components
        .next()
        .map(|first| components.fold(first, |range, next| range.cover(next)))
        .unwrap_or_else(|| module_decl.text_range());
    let keyword_range = module_keyword_range(module_decl);

    // A descriptor in a module's directory on a module source path declares
    // the module that directory names (J25006), from the directory itself
    // (J25037), and once in the module source path (J25036).
    if let Some(vlie_salsa::ModulePlacement::SourcePath { name, root }) = placement(db, file) {
        if module_root_dir(file.path(db)) != root {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ModuleInfoNotAtModuleRoot,
                keyword_range,
                [name],
            ));
        } else if !this_name.is_empty() && this_name != name {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ModuleNameMismatch,
                name_range,
                [this_name.clone(), name],
            ));
        }
        if declared_earlier_on_source_path(db, graph, &this_name, file) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::DuplicateModuleOnSourcePath,
                keyword_range,
                [this_name.clone()],
            ));
        }
    } else if second_module_of_compilation(db, graph, file) {
        // J25038 — without a module source path javac compiles one module,
        // so a second descriptor in one compilation is too many.
        out.push(Diagnostic::new(
            DiagnosticKind::TooManyModules,
            keyword_range,
        ));
    }

    let Some(body) = module_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODULE_BODY)
    else {
        return;
    };

    // J25001 ModuleNotFound + collect required module names for later rules.
    let limit = ModuleLimit::new(graph, &modules.options, &modules.path, &this_name);
    let mut required = Vec::new();
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() == Some("requires")
            && let Some(name) = operands.first()
        {
            required.push(RequiresDir {
                name: name.clone(),
                transitive: directive_has_modifier(&directive, "transitive"),
            });
            if !module_exists(db, graph, file, name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ModuleNotFound,
                    directive.text_range(),
                    [name.clone()],
                ));
            } else if limit.hides(name) {
                // javac finds the module and doesn't resolve it, which it
                // reports at the declaration and so once for all of them.
                out.push(
                    Diagnostic::with_args(
                        DiagnosticKind::ModuleNotFound,
                        directive.text_range(),
                        [name.clone()],
                    )
                    .with_reported_at(keyword_range.start()),
                );
            }
        }
    }

    // J25002 CyclicRequires — a `requires` of this descriptor names a module
    // whose own `requires` lead back to this one, reported at that name.
    // Past the first edge the walk reads each module's main descriptors, as
    // readability does (REQ-2856).
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() == Some("requires")
            && let Some(target) = operands.first()
            && reaches(graph, target, &this_name)
            && let Some(at) = first_operand_range(&directive)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::CyclicRequires,
                at,
                [target.clone()],
            ));
        }
    }

    // J25007 — two concretely read modules export the same package
    // to this descriptor, including transitive and archive reads.
    let own = NamedOwner {
        name: this_name.clone(),
        requires: required,
    };
    if modules.has_module_system() {
        for (package, first, second) in VisibleExports::named(db, file, modules, &own).clashes() {
            out.push(Diagnostic::with_args(
                DiagnosticKind::PackageClashFromRequires,
                keyword_range,
                [package, first, second, own.name.clone()],
            ));
        }
    }

    // J25034 — a qualified `exports` or `opens` names a target module that
    // neither the compilation nor the module path holds.
    if warning_runs(db, file, DiagnosticKind::QualifiedTargetModuleNotFound) {
        for directive in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        {
            let (kw, _) = directive_operands(&directive);
            if !matches!(kw.as_deref(), Some("exports" | "opens")) {
                continue;
            }
            for (target, at) in qualified_targets(&directive) {
                if !module_exists(db, graph, file, &target) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::QualifiedTargetModuleNotFound,
                        at,
                        [target],
                    ));
                }
            }
        }
    }

    // J25042, J25043 — a `requires` names an automatic module; J25040,
    // J25041 — it names a deprecated source module.
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() != Some("requires") {
            continue;
        }
        let Some(target) = operands.first() else {
            continue;
        };
        if limit.hides(target) {
            continue;
        }
        let Some(at) = first_operand_range(&directive) else {
            continue;
        };
        let automatic_kind = if directive_has_modifier(&directive, "transitive") {
            DiagnosticKind::RequiresTransitiveAutomaticModule
        } else {
            DiagnosticKind::RequiresAutomaticModule
        };
        if warning_runs(db, file, automatic_kind)
            && !graph.contains(target)
            && !assumed_platform_module(graph, target)
            && archive_module_named(db, file.file_id(db), target)
                .is_some_and(|module| module.descriptor.is_none())
        {
            out.push(Diagnostic::with_args(automatic_kind, at, [target.clone()]));
        }
        // A source module's own declaration, else the `module-info` class of
        // a JDK module or of an explicit module on the class path, whose
        // annotations javac's `ClassReader` reads.
        let deprecation = match graph.by_name(target) {
            Some(module) => module.deprecation,
            None => graph
                .jdk_module(target)
                .and_then(|m| m.deprecation)
                .or_else(|| classpath_module_deprecation(db, file.file_id(db), target)),
        };
        for (kind, rule) in [
            (
                DiagnosticKind::RequiresDeprecatedModule,
                Deprecation::Deprecated,
            ),
            (
                DiagnosticKind::RequiresModuleDeprecatedForRemoval,
                Deprecation::ForRemoval,
            ),
        ] {
            if warning_runs(db, file, kind) && deprecation == Some(rule) {
                out.push(Diagnostic::with_args(kind, at, [target.clone()]));
            }
        }
    }

    emit_service_diagnostics(db, file, &body, graph, inaccessible, out);
}

/// Whether module `from` is `name` or reaches it through `requires`, each
/// module read through its main descriptors.
fn reaches(graph: &ModuleGraph, from: &str, name: &str) -> bool {
    let mut stack: Vec<&str> = vec![from];
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    while let Some(current) = stack.pop() {
        if current == name {
            return true;
        }
        if !seen.insert(current) {
            continue;
        }
        if let Some(node) = graph.by_name(current) {
            stack.extend(node.requires.iter().map(|r| r.name.as_str()));
        }
    }
    false
}
