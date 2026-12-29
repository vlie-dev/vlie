// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-level dispatch and the module import and package checks.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_parser::queries::full_cst;
use vlie_salsa::{Db, SourceFile};

use super::availability::module_exists;
use super::descriptor_diagnostics::emit_module_info_diagnostics;
use super::placement_checks::{emit_unnamed_package, file_not_on_source_path, outside_module_source_path, placement};
use super::warnings::{emit_missing_explicit_ctor, emit_module_warnings};
use super::{PackageDir, exports_leaks, file_package, membership, projection, visibility};

/// The diagnostics the module graph reports. Each one's check inspects one
/// compilation unit, so it counts once per Java file (REQ-3916).
const MODULE_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::CyclicRequires,
    DiagnosticKind::DuplicateModuleOnSourcePath,
    DiagnosticKind::EmptyOrMissingExportedPackage,
    DiagnosticKind::ModuleInfoNotAtModuleRoot,
    DiagnosticKind::ModuleInfoWithoutModule,
    DiagnosticKind::NotInModuleOnModuleSourcePath,
    DiagnosticKind::FileNotOnSourcePath,
    DiagnosticKind::ProviderMethodReturnNotService,
    DiagnosticKind::TooManyModules,
    DiagnosticKind::ExportedApiTypeNotAccessible,
    DiagnosticKind::ExportedApiTypeNotExported,
    DiagnosticKind::ExportedApiTypeNotRequiredTransitive,
    DiagnosticKind::ExportedApiTypeQualifiedExport,
    DiagnosticKind::ImportModuleDoesNotRead,
    DiagnosticKind::ImportModuleDoesNotReadUnnamed,
    DiagnosticKind::ImportModuleNotFound,
    DiagnosticKind::InvalidServiceImplementation,
    DiagnosticKind::ModuleNameMismatch,
    DiagnosticKind::ModuleNotFound,
    DiagnosticKind::PackageClashFromRequires,
    DiagnosticKind::PackageInOtherModule,
    DiagnosticKind::PackageNotVisible,
    DiagnosticKind::PackageNotReadFromUnnamed,
    DiagnosticKind::PackageNotExportedToUnnamed,
    DiagnosticKind::MemberOfUnreadModule,
    DiagnosticKind::SignatureClassNotFound,
    DiagnosticKind::TypeNotVisibleAcrossModule,
    DiagnosticKind::UnnamedPackageInNamedModule,
    DiagnosticKind::ServiceIsEnum,
    DiagnosticKind::ServiceImplementationNotInModule,
    DiagnosticKind::ServiceImplementationWithoutNoArgsConstructor,
    DiagnosticKind::ServiceImplementationConstructorNotPublic,
    DiagnosticKind::ServiceImplementationIsInner,
    DiagnosticKind::ServiceImplementationNotPublic,
    DiagnosticKind::UnresolvedQualifierSegment,
    DiagnosticKind::UnresolvedTypeRef,
];

/// Cross-module diagnostics for a single compilation unit `file`.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn module_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    Arc::from(module_diagnostics_inner(db, file))
}

/// Sizes the memo of [`module_diagnostics`] to `cap` files.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    module_diagnostics::set_lru_capacity(db, cap);
}

fn module_diagnostics_inner(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    if file.language(db) != Language::Java {
        return Vec::new();
    }
    let _span =
        vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::SemanticChecks);
    vlie_common::counters::record_stage(MODULE_CODES, 1);
    let graph = projection::file_graph(db, file);
    let modules = membership::FileModules::new(db, file, &graph);
    let root = full_cst(db, file).cst();
    let mut out = Vec::new();

    let module_decls: Vec<SyntaxNode> = root
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
        .collect();

    // J25047 — javac's single-module mode, given a source path, compiles a
    // named module's files only from it (`Modules.checkSourceLocation`).
    if file_not_on_source_path(db, file, &graph)
        && let Some(first) = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia())
    {
        out.push(Diagnostic::new(
            DiagnosticKind::FileNotOnSourcePath,
            first.text_range(),
        ));
    }

    // J25011/J25012 — `import module M;` existence and readability. Applies to
    // any Java compilation unit (source file or `module-info`).
    emit_module_import_diagnostics(db, file, &modules, &mut out);

    // J04002, J04003, J04009–J04012 — what the file names and reaches across
    // modules.
    let inaccessible = visibility::emit_visibility(db, file, &root, &modules, &mut out);

    if module_decls.is_empty() && vlie_parser::is_java_module_info_path(file.path(db)) {
        // J25044 — javac enters each descriptor of a module source path as
        // its directory's module, and one that declares none is an error
        // there, reported at its first declaration or, with none, at its end
        // (`Modules.enterModule`). Compiling a single module, javac reads
        // such a file as an ordinary compilation unit.
        if matches!(
            placement(db, file),
            Some(vlie_salsa::ModulePlacement::SourcePath { .. })
        ) {
            let kind = DiagnosticKind::ModuleInfoWithoutModule;
            out.push(match root.children().next() {
                Some(first) => Diagnostic::new(kind, first.text_range()),
                None => Diagnostic::at_point(kind, root.text_range().end()),
            });
        }
        return out;
    }

    if module_decls.is_empty() && outside_module_source_path(db, file, &graph) {
        // J25046 — javac's multi-module mode compiles a file only from a
        // module's directory on the module source path, and reports one
        // outside every such directory at its first token
        // (`Modules.setCompilationUnitModules`); a file of comments alone
        // has no definitions and joins the unnamed module unreported.
        if let Some(first) = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia() && t.kind() != SyntaxKind::EOF)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::NotInModuleOnModuleSourcePath,
                first.text_range(),
            ));
        }
        return out;
    }

    if module_decls.is_empty() {
        // A source file: J25014 — no package in a named module.
        emit_unnamed_package(db, file, &root, &mut out);
        // J25016 — the file's package is also owned by another module.
        emit_package_in_other_module(&root, &modules, &mut out);
        emit_missing_explicit_ctor(db, file, &root, &graph, &mut out);
        // J25020–J25023 — the exported API names a type clients can't use.
        exports_leaks::emit_exports_leaks(db, file, &root, &graph, &mut out);
        return out;
    }

    for module_decl in &module_decls {
        emit_module_info_diagnostics(db, file, module_decl, &graph, &inaccessible, &mut out);
        emit_module_warnings(db, file, module_decl, &graph, &mut out);
    }
    out
}

/// J25011 / J25012 — `import module M;` (JEP 511) existence and readability.
///
/// Gated to Java 25+. `ImportModuleNotFound` fires when `M` is neither a named
/// module in the graph nor a known platform module. `ImportModuleDoesNotRead`
/// fires when `M` exists but the importing file's own **named** module does not
/// read it (directly or transitively). The unnamed module uses its resolved
/// system and module-path modules for J25045.
fn emit_module_import_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    modules: &membership::FileModules<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let versions = db
        .language_versions()
        .map(|lv| lv.resolve(db, file.file_id(db)))
        .unwrap_or_default();
    if versions.java < vlie_common::JavaVersion::V25 {
        return;
    }

    let graph = modules.graph;
    let tree = vlie_def::queries::item_tree(db, file);
    // The file reads what its own descriptor or `--patch-module` target
    // requires (REQ-2856) and what its `--add-reads` adds.
    let own_module = match &modules.membership {
        membership::Membership::Named(own) => Some(own),
        _ => None,
    };
    // A file of the unnamed module reads the modules javac resolves for it
    // (`TypeEnter.doModuleImport` asks `readModules`); `None` where the file
    // isn't known to be in the unnamed module or the JDK's modules are
    // unread, both missing facts.
    let unnamed_reads = (matches!(modules.membership, membership::Membership::Unnamed)
        && modules.knows_modules())
    .then(|| {
        let observable: FxHashSet<SmolStr> = graph
            .jdk_modules
            .iter()
            .map(|m| m.name.clone())
            .chain(modules.path.in_order().map(|m| m.name.clone()))
            .collect();
        (modules.unnamed_resolved(), observable)
    });

    // Read from the parse only when an import reports.
    let spans = vlie_def::LazyImportSpans::new(db, file);
    for (position, import) in tree.imports.iter().enumerate() {
        let vlie_def::ImportItem::Module { name } = import else {
            continue;
        };
        let span = || spans.get(position).span;
        let mod_name = SmolStr::new(
            name.iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join("."),
        );
        if mod_name.is_empty() {
            continue;
        }
        if !module_exists(db, graph, file, &mod_name) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ImportModuleNotFound,
                span(),
                [mod_name],
            ));
            continue;
        }
        // The module exists; check that the importing module reads it. The
        // unnamed module reads the modules javac resolves from its root set
        // and the module options: a JDK module or a module-path module
        // outside that set is J25045. A module only the class path holds is
        // no module to javac there, and is left alone.
        if let Some((resolved, observable)) = &unnamed_reads {
            if observable.contains(&mod_name) && !resolved.contains(&mod_name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ImportModuleDoesNotReadUnnamed,
                    span(),
                    [mod_name],
                ));
            }
            continue;
        }
        if let Some(own) = own_module
            && !modules.reads(own, &mod_name)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ImportModuleDoesNotRead,
                span(),
                [mod_name],
            ));
        }
    }
}

/// J25016 — a source file declares a package that a module its own module
/// reads also exports to it (JLS 7.4.3): two modules may hold one package
/// as long as no module reads both through it, so a package two modules
/// keep to themselves is no error. A file of a named module reads what its
/// descriptor's `requires` reach, and a file patched into a module what
/// that module requires; a file of the unnamed module reads the JDK modules
/// javac resolves for it (ADR-0535).
fn emit_package_in_other_module(
    root: &SyntaxNode,
    modules: &membership::FileModules<'_>,
    out: &mut Vec<Diagnostic>,
) {
    // JPMS modules were introduced in Java 9 (JLS §7.4.3); pre-9 targets have
    // no module system and cannot conflict with a JDK module's exports.
    if !modules.has_module_system() {
        return;
    }
    let graph = modules.graph;
    let Some(pkg) = file_package(root) else {
        return;
    };
    let exports_to = |exports: &[PackageDir], reader: Option<&str>| {
        exports.iter().any(|e| {
            e.package == pkg
                && (e.targets.is_empty()
                    || reader.is_some_and(|r| e.targets.iter().any(|t| t == r)))
        })
    };
    // Another module that `own`, reading through its `requires` and the
    // file's `--add-reads`, reads and that exports the package to it.
    let read_exporter = |own: &membership::NamedOwner| {
        let reads = |name: &str| {
            name != own.name && graph.requires_of(name).is_some() && modules.reads(own, name)
        };
        graph
            .modules
            .iter()
            .filter(|m| exports_to(&m.exports, Some(&own.name)) && reads(&m.name))
            .map(|m| m.name.clone())
            .chain(
                graph
                    .jdk_modules
                    .iter()
                    .filter(|m| exports_to(&m.exports, Some(&own.name)) && reads(&m.name))
                    .map(|m| m.name.clone()),
            )
            .next()
    };
    let other: Option<SmolStr> = match &modules.membership {
        // A file of a named module, its own or the one `--patch-module`
        // compiles it into, reads what that module requires.
        membership::Membership::Named(own) => read_exporter(own),
        membership::Membership::Unnamed => {
            let resolved = modules.unnamed_resolved();
            graph
                .jdk_modules
                .iter()
                .filter(|m| resolved.contains(&m.name))
                .find(|m| exports_to(&m.exports, None))
                .map(|m| m.name.clone())
        }
        // What a file of an unknown module reads isn't known (REQ-9784).
        membership::Membership::Unknown => None,
    };
    let Some(other) = other else {
        return;
    };
    let Some(pkg_decl) = root
        .children()
        .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)
    else {
        return;
    };
    out.push(Diagnostic::with_args(
        DiagnosticKind::PackageInOtherModule,
        pkg_decl.text_range(),
        [pkg, other],
    ));
}
