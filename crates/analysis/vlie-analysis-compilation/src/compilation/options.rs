// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The diagnostics javac's option handling reports before it reads a file.

use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, Db, JavacOptions, is_java_name};

use super::levels::{OBSOLETE_LEVEL, level_number, source_level, source_target_conflict};
use super::module_options::diagnose_module_options;
use super::{CompilationDiagnostic, Decided, add_finding};

/// What the option checks read beside a compilation's options.
pub(super) struct OptionFacts<'a> {
    /// The files the options compile, whose configuration turns the checks on
    /// and gives their findings a level.
    pub(super) files: CheckedFiles<'a>,
    /// The compilation's language level.
    pub(super) versions: Option<&'a vlie_core::TargetVersions>,
    /// The build specifies compatibility without identifying the compiler.
    pub(super) unpinned: bool,
    /// Whether the compilation compiles a named module: it holds a
    /// `module-info.java`, has a module source path or patches a module.
    pub(super) compiles_named: bool,
    /// The modules a file of the workspace is placed in on a module source
    /// path.
    pub(super) placed: &'a BTreeSet<SmolStr>,
    /// The named modules the compilation compiles.
    pub(super) compiled: &'a FxHashSet<SmolStr>,
    /// The JDK platform archive the compilation reads, `None` for the
    /// workspace's.
    pub(super) platform: Option<&'a vlie_salsa::PlatformArchive>,
    /// Whether a class output location is known to be present or absent.
    pub(super) class_output_present: Option<bool>,
}

/// The codes the option checks report.
const OPTION_KINDS: &[DiagnosticKind] = &[
    DiagnosticKind::IllegalArgumentForOption,
    DiagnosticKind::OutputDirRequiredWithModule,
    DiagnosticKind::ModuleSourcePathRequiredWithModule,
    DiagnosticKind::ModuleNotFoundInModuleSourcePath,
    DiagnosticKind::OptionRemovedSource,
    DiagnosticKind::OptionRemovedTarget,
    DiagnosticKind::SourceTargetConflict,
    DiagnosticKind::PathElementNotFound,
    DiagnosticKind::ProcessorPathWithProcessorModulePath,
    DiagnosticKind::AddOpensIgnored,
    DiagnosticKind::BadModuleNameForOption,
    DiagnosticKind::BadNameForOptionIgnored,
    DiagnosticKind::AddExportsWithRelease,
    DiagnosticKind::AddReadsWithRelease,
    DiagnosticKind::ModuleForOptionNotFound,
    DiagnosticKind::ModuleNotFound,
    DiagnosticKind::AllModulePathInvalid,
    DiagnosticKind::PackageClashFromRequires,
    DiagnosticKind::PackageClashFromRequiresInUnnamed,
    DiagnosticKind::PluginNotFound,
    DiagnosticKind::ProcessorWrongType,
    DiagnosticKind::ProcessorCantInstantiate,
    DiagnosticKind::ProcessorBadConfigFile,
    DiagnosticKind::ProcOnlyWithoutProcessors,
    DiagnosticKind::ProcessorIncompatibleSourceVersion,
    DiagnosticKind::ProcessorRedundantTypesWithWildcard,
    DiagnosticKind::ProcessorMalformedSupportedString,
    DiagnosticKind::ProcessorUnmatchedOptions,
    DiagnosticKind::ProcClassNamesWithoutProcessing,
    DiagnosticKind::ProcCantFindClass,
    DiagnosticKind::ProcPackageDoesNotExist,
    DiagnosticKind::GeneratedClassFileUnreadable,
];

/// The option diagnostics that need nothing but the options, each reported at
/// the level `level` gives its code.
pub fn diagnose(
    module: &Option<SmolStr>,
    javac: &JavacOptions,
    patched: Option<&BTreeSet<SmolStr>>,
    stopped: bool,
    level: impl Fn(DiagnosticKind) -> Option<Severity>,
    out: &mut Vec<CompilationDiagnostic>,
) {
    let mut push = |diagnostic: Diagnostic| {
        out.extend(
            level(diagnostic.kind)
                .map(|severity| CompilationDiagnostic::new(module.clone(), diagnostic, severity)),
        );
    };
    // REQ-6901: javac's `BaseFileManager.decode` asks `Charset.forName`.
    if let Some(encoding) = &javac.encoding
        && vlie_core::java_charset(encoding).is_none()
    {
        push(Diagnostic::of_compilation(
            DiagnosticKind::UnsupportedEncoding,
            [encoding.clone()],
        ));
    }
    // The checks below run after `Arguments.validate`, which a stopped
    // compilation never passes.
    if stopped {
        return;
    }
    // REQ-6903: with no boot class path entry, javac's
    // `TypeEnter.implicitImports` finds no `java.lang`.
    if javac.boot_class_path.as_ref().is_some_and(Vec::is_empty) {
        push(Diagnostic::of_compilation(DiagnosticKind::NoJavaLang, []));
    }
    // REQ-6904: javac's `Modules.singleModuleOverride` compiles one module
    // without a module source path, so files of two patched modules can't
    // be compiled together.
    if javac.module_source_path.is_none()
        && let Some(patched) = patched.filter(|p| p.len() > 1)
    {
        let names: Vec<&str> = patched.iter().map(SmolStr::as_str).collect();
        push(Diagnostic::of_compilation(
            DiagnosticKind::TooManyPatchedModules,
            [SmolStr::from(names.join(", "))],
        ));
    }
}

/// The diagnostics javac's option handling reports before it reads a file,
/// in `Arguments.validate`, the file manager and `Modules` (ADR-0590).
pub(super) fn diagnose_options(
    db: &dyn Db,
    module: &Option<SmolStr>,
    javac: &JavacOptions,
    facts: &OptionFacts<'_>,
    views: &[vlie_declaration_index::ClassViewKey<'_>],
    out: &mut Vec<CompilationDiagnostic>,
    decided: &mut FxHashSet<Decided>,
) {
    let versions = facts.versions.copied().unwrap_or_default();
    let levels = Levels::of(db, OPTION_KINDS, facts.files, javac, &versions);
    levels.record_checks();
    let mut push = |kind: DiagnosticKind, args: Vec<SmolStr>| {
        out.extend(levels.finding(module, kind, args));
    };
    // REQ-6913: `BaseFileManager.handleOptions` reports a value the
    // location rejects.
    for (option, reason) in &javac.rejected {
        push(
            DiagnosticKind::IllegalArgumentForOption,
            vec![option.clone(), SmolStr::new(reason)],
        );
    }
    // REQ-6960: the file manager's `Locations` reports each element of a
    // path option it doesn't find.
    for element in &javac.missing_path_elements {
        push(
            DiagnosticKind::PathElementNotFound,
            vec![SmolStr::new(element.to_string_lossy())],
        );
    }
    // REQ-6914, REQ-6915, REQ-6970: `Arguments.validate` checks the
    // class output location before the module source path and module lookup.
    if let Some(modules) = &javac.modules_to_compile {
        match facts.class_output_present {
            Some(false) => push(DiagnosticKind::OutputDirRequiredWithModule, Vec::new()),
            Some(true) if javac.module_source_path.is_none() => {
                push(
                    DiagnosticKind::ModuleSourcePathRequiredWithModule,
                    Vec::new(),
                );
            }
            Some(true) => {
                for name in modules.iter().filter(|m| !facts.placed.contains(*m)) {
                    push(
                        DiagnosticKind::ModuleNotFoundInModuleSourcePath,
                        vec![name.clone()],
                    );
                }
            }
            None => {}
        }
    }
    // REQ-6954: `Arguments.validate` returns false on a source and target
    // conflict, and javac checks nothing more.
    if let Some((source, target)) = source_target_conflict(javac, facts.versions) {
        push(DiagnosticKind::SourceTargetConflict, vec![source, target]);
        return;
    }
    // REQ-6916, REQ-6917: a legacy build's compatibility setting alone
    // does not imply it runs the host javac. Use the JDK 8 option floor
    // without changing the JDK whose runtime classes we read.
    let legacy_build = facts.unpinned
        && javac.source.is_none()
        && facts
            .versions
            .is_some_and(|v| !v.java_release && v.java.0 < OBSOLETE_LEVEL.0);
    let min_level = match facts.versions.map(|v| v.java_compiler.0) {
        _ if legacy_build => 3,
        Some(1..=8) => 3,
        Some(9..=11) => 6,
        Some(12..=19) => 7,
        _ => 8,
    };
    let min_label = SmolStr::new(min_level.to_string());
    let below_min = |value: &str| level_number(value).is_some_and(|n| n < min_level);
    // The model's level is the `-source` the build passes. javac's target is
    // `-target`, which the build's own setting puts among the arguments,
    // else `Target.DEFAULT`, raised to the source's `requiredTarget`, which
    // is never below 8; a `-target` below the source's is
    // `source.target.conflict`, not this key (`Arguments.validate`).
    let model_level = facts
        .versions
        .filter(|v| !v.java_release && v.java.0 < OBSOLETE_LEVEL.0)
        .map(|v| smol_str::format_smolstr!("1.{}", v.java.0));
    let source = javac.source.clone().or_else(|| model_level.clone());
    let source_number = source
        .as_deref()
        .and_then(level_number)
        .or_else(|| facts.versions.map(|v| u32::from(v.java.0)));
    if let Some(source) = source.filter(|s| below_min(s)) {
        push(
            DiagnosticKind::OptionRemovedSource,
            vec![source, min_label.clone()],
        );
    }
    let target = javac
        .target
        .clone()
        .filter(|t| level_number(t).is_some_and(|t| source_number.is_none_or(|s| t >= s)));
    if let Some(target) = target.filter(|t| below_min(t)) {
        push(DiagnosticKind::OptionRemovedTarget, vec![target, min_label]);
    }
    // REQ-6918
    if javac.processor_path.is_some() && javac.processor_module_path {
        push(
            DiagnosticKind::ProcessorPathWithProcessorModulePath,
            Vec::new(),
        );
    }
    // REQ-6920, REQ-6921: the module names `Arguments.validateAdd*` check with
    // `SourceVersion.isName`; `--add-modules` and `--limit-modules` fail the
    // compilation, `--add-exports` and `--add-reads` only warn.
    for name in &javac.add_modules {
        if !matches!(name.as_str(), "ALL-SYSTEM" | "ALL-MODULE-PATH") && !is_java_name(name) {
            push(
                DiagnosticKind::BadModuleNameForOption,
                vec![SmolStr::new("--add-modules"), name.clone()],
            );
        }
    }
    for name in javac.limit_modules.iter().flatten() {
        if !is_java_name(name) {
            push(
                DiagnosticKind::BadModuleNameForOption,
                vec![SmolStr::new("--limit-modules"), name.clone()],
            );
        }
    }
    let unnamed_target = |t: &SmolStr| t.is_empty() || t == "ALL-UNNAMED";
    for export in &javac.add_exports {
        let names = [&export.module, &export.package]
            .into_iter()
            .chain(export.targets.iter().filter(|t| !unnamed_target(t)));
        for name in names.filter(|n| !is_java_name(n)) {
            push(
                DiagnosticKind::BadNameForOptionIgnored,
                vec![SmolStr::new("--add-exports"), name.clone()],
            );
        }
    }
    for (source, targets) in &javac.add_reads {
        let names = std::iter::once(source).chain(targets.iter().filter(|t| !unnamed_target(t)));
        for name in names.filter(|n| !is_java_name(n)) {
            push(
                DiagnosticKind::BadNameForOptionIgnored,
                vec![SmolStr::new("--add-reads"), name.clone()],
            );
        }
    }
    // REQ-6919
    if javac.add_opens {
        push(DiagnosticKind::AddOpensIgnored, Vec::new());
    }
    // REQ-6925: `Modules.checkNoAllModulePath`.
    if facts.compiles_named && javac.add_modules.iter().any(|m| m == "ALL-MODULE-PATH") {
        push(DiagnosticKind::AllModulePathInvalid, Vec::new());
    }
    diagnose_module_options(db, javac, facts, &mut push);
    // The checks that read the class path run once per compilation that
    // compiles with these options, each reading the archives and the copies
    // its own class path gives, and the module reports what any of them
    // finds, once (ADR-0622).
    let mut found = Vec::new();
    for (at, &view) in views.iter().enumerate() {
        // A finding of one compilation has the level of that compilation's
        // files, whatever the others that share its options say.
        let own = match facts.files {
            CheckedFiles::Compilations(ids) if ids.len() > 1 => Some(Levels::of(
                db,
                OPTION_KINDS,
                CheckedFiles::Compilations(ids.get(at..=at).unwrap_or(ids)),
                javac,
                &versions,
            )),
            _ => None,
        };
        let levels = own.as_ref().unwrap_or(&levels);
        for (kind, args) in class_path_findings(db, view, javac, facts, module, decided) {
            if let Some(finding) = levels.finding(module, kind, args) {
                add_finding(&mut found, finding);
            }
        }
    }
    out.extend(found);
    let java = source_level(javac, facts.versions)
        .and_then(|level| u8::try_from(level).ok())
        .map_or(vlie_core::JavaVersion::LATEST, vlie_core::JavaVersion);
    // The compilation's compiling JDK, which decides the class-file
    // versions it reads (REQ-9472).
    let versions = vlie_core::TargetVersions {
        java,
        ..facts.versions.copied().unwrap_or_default()
    };
    diagnose_generated_classes(db, module, &versions, &mut |kind, args| {
        out.extend(levels.finding(module, kind, args));
    });
}

/// The checks that run for some compilations, each with the level its
/// findings are reported at.
pub(super) struct Levels(Vec<(DiagnosticKind, Severity)>);

impl Levels {
    pub(super) fn of(
        db: &dyn Db,
        kinds: &[DiagnosticKind],
        files: CheckedFiles<'_>,
        javac: &JavacOptions,
        versions: &vlie_core::TargetVersions,
    ) -> Self {
        let level = |&kind| {
            vlie_salsa::compilation_level(db, files, kind, javac, versions).map(|l| (kind, l))
        };
        Self(kinds.iter().filter_map(level).collect())
    }

    /// Counts one run of each check that is on.
    pub(super) fn record_checks(&self) {
        for (kind, _) in &self.0 {
            vlie_runtime::counters::record_check(*kind);
        }
    }

    /// The finding of `kind` for `module`, or `None` where the check that
    /// reports it is off.
    pub(super) fn finding(
        &self,
        module: &Option<SmolStr>,
        kind: DiagnosticKind,
        args: Vec<SmolStr>,
    ) -> Option<CompilationDiagnostic> {
        let &(_, severity) = self.0.iter().find(|(on, _)| *on == kind)?;
        Some(CompilationDiagnostic::new(
            module.clone(),
            Diagnostic::of_compilation(kind, args),
            severity,
        ))
    }
}

/// What the checks that read the class path find for the compilation
/// `view` names: processor discovery and what each processor supports
/// (ADR-0591), the class names given as operands (ADR-0606), and the
/// plugins `-Xplugin:` names. Each answer decided from class files is
/// added to `decided` for `module`.
fn class_path_findings(
    db: &dyn Db,
    view: vlie_declaration_index::ClassViewKey<'_>,
    javac: &JavacOptions,
    facts: &OptionFacts<'_>,
    module: &Option<SmolStr>,
    decided: &mut FxHashSet<Decided>,
) -> Vec<(DiagnosticKind, Vec<SmolStr>)> {
    // REQ-6935 to REQ-6937: processor discovery, and what each processor
    // javac initializes supports.
    let source = source_level(javac, facts.versions);
    let processing = crate::processing::diagnose(db, view, javac, source);
    let mut out = processing.findings;
    // REQ-6944 to REQ-6946: the class names given as operands.
    out.extend(crate::processing::operand_findings(
        db,
        view,
        javac,
        processing.runs,
    ));
    for (kind, processor) in processing.decided {
        decided.insert((module.clone(), kind.code(), processor));
    }
    // REQ-6927: `BasicJavacTask.initPlugins` starts each provider the
    // processor class loader's service loader finds, on the processor path
    // when one is given and on the class path otherwise
    // (`JavacProcessingEnvironment.getServiceLoader`), whose `getName()` a
    // `-Xplugin:` names, and reports each name no provider answers to. A
    // provider whose name its class file doesn't give could answer to any,
    // so then nothing is reported.
    if !javac.plugins.is_empty()
        && let Some(loader) = crate::processing::Loader::of(db, view, javac)
    {
        let names: Option<FxHashSet<SmolStr>> = loader
            .providers(db, PLUGIN_SERVICE)
            .iter()
            .map(|provider| crate::processing::constant_name(db, &loader, provider))
            .collect();
        if let Some(names) = names {
            for plugin in javac
                .plugins
                .iter()
                .map(|p| &p.name)
                .filter(|p| !names.contains(*p))
            {
                out.push((DiagnosticKind::PluginNotFound, vec![plugin.clone()]));
            }
        }
    }
    out
}

/// The service a javac plugin provides.
const PLUGIN_SERVICE: &str = "com.sun.source.util.Plugin";

/// `cant.access` for a class file a processor of the compilation generated
/// that javac can't read (ADR-0605): `JavacProcessingEnvironment.Round`
/// enters each generated class file as a root of the next round, and
/// `findAnnotationsPresent` completes it, so `ClassReader` rejects a bad one
/// with no source position, at the compilation's `versions`.
fn diagnose_generated_classes(
    db: &dyn Db,
    module: &Option<SmolStr>,
    versions: &vlie_core::TargetVersions,
    push: &mut impl FnMut(DiagnosticKind, Vec<SmolStr>),
) {
    let Some(external) = db.external_diagnostics() else {
        return;
    };
    for generated in external
        .generated_classes(db)
        .iter()
        .filter(|g| g.module == *module)
    {
        let path = vlie_salsa::InternedPath::new(db, generated.class_path.clone());
        let stub = vlie_library_index::lookup_class_stub(db, generated.root.jar_id(db), path);
        if let Some(reason) = stub.and_then(|s| s.rejected_at(versions)) {
            push(
                DiagnosticKind::GeneratedClassFileUnreadable,
                vec![generated.name.clone(), reason],
            );
        }
    }
}
