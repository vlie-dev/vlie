// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostics of a build module's compilation as a whole, which javac
//! reports with no source position (ADR-0545).
//!
//! [`compilation_diagnostics`] gives the ones the inputs alone decide: it
//! reads build-module options, workspace membership, and installed platform
//! archives. [`werror_diagnostic`] gives `-Werror`'s, which depends on every
//! file's findings, so only a caller that analyzed the whole compilation runs it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_diagnostics::{Counterpart, Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, Db, JavacOptions, OptionsOwner, is_java_name};

use crate::configuration_diagnostics;

/// A diagnostic of one build module's compilation, which has no position in
/// any file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompilationDiagnostic {
    /// The build module or workspace root that owns the descriptor, or `None`
    /// when the compilation finding has no such owner.
    pub module: Option<SmolStr>,
    /// The diagnostic, with an empty range at offset 0.
    pub diagnostic: Diagnostic,
    /// The level it is reported at: the most severe one of the files of the
    /// compilations that found it.
    pub severity: Severity,
    /// The javac lint category that switches the diagnostic in the javac of
    /// the compilation that found it.
    pub lint: Option<&'static str>,
}

impl CompilationDiagnostic {
    /// A finding of `module` whose lint category no javac version changes.
    pub fn new(module: Option<SmolStr>, diagnostic: Diagnostic, severity: Severity) -> Self {
        Self {
            module,
            lint: diagnostic.kind.javac_lint(),
            diagnostic,
            severity,
        }
    }
}

/// Whether `a` and `b` are one finding, at whatever level each compilation
/// that found it gives it.
fn same_finding(a: &CompilationDiagnostic, b: &CompilationDiagnostic) -> bool {
    a.module == b.module && a.diagnostic == b.diagnostic
}

/// Adds `finding` to `reported`, or the level it has to the same finding
/// there: a module reports what several of its compilations find once, at the
/// most severe level one of them gives it.
pub fn add_finding(reported: &mut Vec<CompilationDiagnostic>, finding: CompilationDiagnostic) {
    match reported.iter_mut().find(|r| same_finding(r, &finding)) {
        Some(known) if finding.severity < known.severity => *known = finding,
        Some(_) => {}
        None => reported.push(finding),
    }
}

/// Compilation-level configuration and compiler-option diagnostics, by module.
#[salsa::tracked(returns(clone))]
pub fn compilation_diagnostics(db: &dyn Db) -> Arc<[CompilationDiagnostic]> {
    let Some(options) = db.compiler_options() else {
        // With no options, one compilation compiles every file with javac's
        // defaults, at the level the workspace states.
        let mut out = configuration_diagnostics(db);
        let levels = module_levels(db);
        let defaults = JavacOptions::default();
        let files = CheckedFiles::Default;
        diagnose_level(db, &None, files, &defaults, levels.get(&None), &mut out);
        let compiled = vlie_analysis_modules::module_graph::descriptor_modules(db)
            .into_iter()
            .map(|(_, _, name)| name)
            .collect();
        let facts = OptionFacts {
            files,
            versions: levels.get(&None),
            unpinned: false,
            compiles_named: false,
            placed: &Default::default(),
            compiled: &compiled,
            platform: None,
            class_output_present: Some(false),
        };
        let mut decided = FxHashSet::default();
        let views = [vlie_declaration_index::ClassViewKey::POOL];
        diagnose_options(db, &None, &defaults, &facts, &views, &mut out, &mut decided);
        push_captured(db, &decided, &mut out);
        return out.into();
    };
    // ADR-0615: a build module is any module with options of its own or a
    // compilation with options of its own.
    let modules: BTreeSet<SmolStr> = options
        .by_module(db)
        .keys()
        .cloned()
        .chain(options.by_compilation(db).keys().map(|c| c.module.clone()))
        .collect();
    let patched = patched_modules(db);
    let compilation_patched = patched_compilations(db);
    let levels = module_levels(db);
    let compilation_levels = compilation_levels(db);
    // Each named module by the build module and compilation that compiles its
    // descriptor.
    let descriptors: Vec<(Option<SmolStr>, Option<vlie_salsa::CompilationId>, SmolStr)> =
        vlie_analysis_modules::module_graph::descriptor_modules(db)
            .into_iter()
            .map(|(file, compilation, name)| (options_module(db, file), compilation, name))
            .collect();
    let placed = source_path_modules(db);
    let mut out = configuration_diagnostics(db);
    let mut decided = FxHashSet::default();
    let run = |key: Option<SmolStr>,
               group: &OptionGroup<'_>,
               out: &mut Vec<_>,
               decided: &mut FxHashSet<Decided>| {
        let javac = &*group.javac;
        // What the group's files turn on, or the module's where the model
        // lists no compilation.
        let files = match &key {
            _ if !group.compilations.is_empty() => CheckedFiles::Compilations(&group.compilations),
            Some(module) => CheckedFiles::Module(module),
            None => CheckedFiles::Default,
        };
        let versions = if group.compiled.is_some() {
            group.versions.as_ref()
        } else {
            group.versions.as_ref().or_else(|| levels.get(&key))
        };
        let group_patched = group.patched.as_ref().or_else(|| patched.get(&key));
        // A source and target conflict stops javac in `Arguments.validate`,
        // before its level warnings and before it reads a file.
        let stopped = source_target_conflict(javac, versions).is_some();
        let level = |kind| vlie_salsa::compilation_level_by(db, files, kind, || true);
        diagnose(&key, javac, group_patched, stopped, level, out);
        if !stopped {
            diagnose_level(db, &key, files, javac, versions, out);
        }
        let mut compiled: FxHashSet<SmolStr> = match &group.compiled {
            Some(names) => names.iter().cloned().collect(),
            None => descriptors
                .iter()
                .filter(|(module, _, _)| *module == key)
                .map(|(_, _, name)| name.clone())
                .collect(),
        };
        let compiles_named = !compiled.is_empty()
            || javac.module_source_path.is_some()
            || group_patched.is_some_and(|p| !p.is_empty());
        if javac.module_source_path.is_some() {
            compiled.extend(placed.iter().cloned());
        }
        let facts = OptionFacts {
            files,
            versions,
            unpinned: group.unpinned,
            compiles_named,
            placed: &placed,
            compiled: &compiled,
            platform: group.platform.as_ref(),
            class_output_present: group.class_output_present,
        };
        diagnose_options(db, &key, javac, &facts, &group.views, out, decided);
    };
    if default_compiles_a_file(db, options) {
        let group = OptionGroup {
            javac: Arc::clone(options.default(db)),
            class_output_present: Some(options.default(db).output_dir.is_some()),
            unpinned: false,
            views: vec![vlie_declaration_index::ClassViewKey::POOL],
            compilations: Vec::new(),
            versions: None,
            compiled: None,
            patched: None,
            platform: None,
        };
        run(None, &group, &mut out, &mut decided);
    }
    // ADR-0615, ADR-0622: each compilation's checks read its own options,
    // once for each set of options the module's compilations compile with,
    // and the module reports what any of them finds once, as ADR-0545 shows
    // it on the module's descriptor.
    for module in &modules {
        let mut reported = Vec::new();
        let mut totals = FindingCounts::default();
        for group in option_groups(
            db,
            options,
            module,
            &compilation_levels,
            &descriptors,
            &compilation_patched,
        ) {
            let mut found = Vec::new();
            run(Some(module.clone()), &group, &mut found, &mut decided);
            merge_findings(&mut reported, &mut totals, found);
        }
        out.extend(reported);
    }
    push_captured(db, &decided, &mut out);
    out.into()
}

/// The compilations of one build module that compile with one set of javac
/// options at one language level against one JDK platform: the options, the
/// class views of those compilations, their level, their platform, and —
/// when compilations are recorded — the named modules they compile or patch.
struct OptionGroup<'db> {
    javac: Arc<JavacOptions>,
    class_output_present: Option<bool>,
    unpinned: bool,
    views: Vec<vlie_declaration_index::ClassViewKey<'db>>,
    /// The compilation each of `views` is of, empty for a module the model
    /// lists none for and for the default options.
    compilations: Vec<vlie_salsa::CompilationId>,
    versions: Option<vlie_core::TargetVersions>,
    compiled: Option<BTreeSet<SmolStr>>,
    patched: Option<BTreeSet<SmolStr>>,
    /// The JDK platform archive the compilations read, `None` for the
    /// workspace's.
    platform: Option<vlie_salsa::PlatformArchive>,
}

/// The option groups of the build module `module`, in the order of its
/// compilations: each compilation compiles with its own options where the
/// model records them (ADR-0615), else with the module's. A module the
/// model lists no compilation for compiles with its own options through
/// the pool's view, and a compilation with neither compiles with the
/// default options, which the default's run checks.
fn option_groups<'db>(
    db: &'db dyn Db,
    options: vlie_salsa::CompilerOptions,
    module: &SmolStr,
    compilation_levels: &BTreeMap<vlie_salsa::CompilationId, vlie_core::TargetVersions>,
    descriptors: &[(Option<SmolStr>, Option<vlie_salsa::CompilationId>, SmolStr)],
    compilation_patched: &BTreeMap<vlie_salsa::CompilationId, BTreeSet<SmolStr>>,
) -> Vec<OptionGroup<'db>> {
    let own = options.by_module(db).get(module);
    let ids: Vec<&vlie_salsa::CompilationId> = db
        .file_compilations()
        .map(|fc| {
            fc.compilations(db)
                .keys()
                .filter(|id| id.module == *module)
                .collect()
        })
        .unwrap_or_default();
    if ids.is_empty() {
        return own
            .map(|javac| OptionGroup {
                javac: Arc::clone(javac),
                class_output_present: Some(javac.output_dir.is_some()),
                unpinned: options.unpinned_modules(db).contains(module),
                views: vec![vlie_declaration_index::ClassViewKey::POOL],
                compilations: Vec::new(),
                versions: None,
                compiled: None,
                patched: None,
                platform: None,
            })
            .into_iter()
            .collect();
    }
    let mut groups: Vec<OptionGroup<'db>> = Vec::new();
    for id in ids {
        let Some(javac) = options.by_compilation(db).get(id).or(own) else {
            continue;
        };
        // A compilation with zero Java files (no language level recorded)
        // never invokes `javac` under Maven/Gradle, so skip its option checks
        // and never mix another compilation's level with its flags.
        let Some(&levels) = compilation_levels.get(id) else {
            continue;
        };
        let view = vlie_declaration_index::ClassViewKey::of_compilation(db, id.clone());
        let compiled: Option<BTreeSet<SmolStr>> = Some(
            descriptors
                .iter()
                .filter(|(_, comp, _)| comp.as_ref() == Some(id))
                .map(|(_, _, name)| name.clone())
                .collect(),
        );
        let patched: Option<BTreeSet<SmolStr>> =
            Some(compilation_patched.get(id).cloned().unwrap_or_default());
        // The checks that read the JDK's modules read the platform and
        // release of the group's compilations, so compilations that read
        // another JDK view, by `--release` or toolchain, are a group of
        // their own.
        let compilation = db
            .file_compilations()
            .and_then(|fc| fc.compilations(db).get(id));
        let platform = compilation.and_then(|c| c.platform.clone());
        let class_output_present = if javac.output_dir.is_some() {
            Some(true)
        } else {
            compilation.map_or(Some(false), |c| c.class_output_dir.presence())
        };
        let unpinned = options.unpinned_compilations(db).contains(id);
        match groups.iter_mut().find(|g| {
            g.javac == *javac
                && g.compiled == compiled
                && g.patched == patched
                && g.versions == Some(levels)
                && g.platform == platform
                && g.class_output_present == class_output_present
                && g.unpinned == unpinned
        }) {
            Some(group) => {
                group.views.push(view);
                group.compilations.push(id.clone());
            }
            None => groups.push(OptionGroup {
                javac: Arc::clone(javac),
                class_output_present,
                unpinned,
                views: vec![view],
                compilations: vec![id.clone()],
                versions: Some(levels),
                compiled,
                patched,
                platform,
            }),
        }
    }
    groups
}

/// Positions of live, positionless findings, by code and message arguments.
type FindingCounts = FxHashMap<&'static str, FxHashMap<Box<[SmolStr]>, Vec<usize>>>;

/// Merge each group's findings by multiplicity and discovery order. A
/// diagnostic two option groups both find is reported once, at the most
/// severe level either gives it, and one a single group finds twice keeps
/// both. The occurrence index avoids scanning earlier findings for each
/// new diagnostic.
fn merge_findings(
    reported: &mut Vec<CompilationDiagnostic>,
    totals: &mut FindingCounts,
    found: Vec<CompilationDiagnostic>,
) {
    let mut group_counts = FxHashMap::<(&str, &[SmolStr]), usize>::default();
    let mut next = reported.len();
    let excess: Vec<_> = found
        .iter()
        .map(|finding| {
            let code = finding.diagnostic.code();
            let args = finding.diagnostic.args.as_ref();
            let count = group_counts.entry((code, args)).or_default();
            let slot = *count;
            *count += 1;
            let indices = totals
                .entry(code)
                .or_default()
                .entry(args.into())
                .or_default();
            if let Some(&known) = indices.get(slot) {
                reported[known].severity = reported[known].severity.min(finding.severity);
                false
            } else {
                indices.push(next);
                next += 1;
                true
            }
        })
        .collect();
    drop(group_counts);
    reported.extend(
        found
            .into_iter()
            .zip(excess)
            .filter_map(|(finding, keep)| keep.then_some(finding)),
    );
}

/// A processing answer the live checks decided: the compilation's module,
/// the code, and the processor it is about, `None` for the compilation.
type Decided = (Option<SmolStr>, &'static str, Option<SmolStr>);

/// The compilation-level diagnostics the build's javac reported in the last
/// sync, by the module whose compilation reported them (ADR-0592), but for
/// one a live check decided, which is current where the capture may be
/// stale (ADR-0591).
fn push_captured(db: &dyn Db, decided: &FxHashSet<Decided>, out: &mut Vec<CompilationDiagnostic>) {
    out.extend(
        crate::external::compilation_entries(db)
            .into_iter()
            .filter(|entry| {
                let code = entry.diagnostic.kind.code();
                !decided.contains(&(entry.module.clone(), code, None))
                    && !entry.processor.as_ref().is_some_and(|processor| {
                        decided.contains(&(entry.module.clone(), code, Some(processor.clone())))
                    })
            })
            .map(|entry| {
                CompilationDiagnostic::new(entry.module, entry.diagnostic, entry.severity)
            }),
    );
}

/// What the option checks read beside a compilation's options.
struct OptionFacts<'a> {
    /// The files the options compile, whose configuration turns the checks on
    /// and gives their findings a level.
    files: CheckedFiles<'a>,
    /// The compilation's language level.
    versions: Option<&'a vlie_core::TargetVersions>,
    /// The build specifies compatibility without identifying the compiler.
    unpinned: bool,
    /// Whether the compilation compiles a named module: it holds a
    /// `module-info.java`, has a module source path or patches a module.
    compiles_named: bool,
    /// The modules a file of the workspace is placed in on a module source
    /// path.
    placed: &'a std::collections::BTreeSet<SmolStr>,
    /// The named modules the compilation compiles.
    compiled: &'a FxHashSet<SmolStr>,
    /// The JDK platform archive the compilation reads, `None` for the
    /// workspace's.
    platform: Option<&'a vlie_salsa::PlatformArchive>,
    /// Whether a class output location is known to be present or absent.
    class_output_present: Option<bool>,
}

/// The modules the project model places a file in on a module source path.
fn source_path_modules(db: &dyn Db) -> std::collections::BTreeSet<SmolStr> {
    let Some(placements) = db.module_placements() else {
        return Default::default();
    };
    placements
        .by_file(db)
        .values()
        .filter_map(|placement| match placement {
            vlie_salsa::ModulePlacement::SourcePath { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// The diagnostics javac's option handling reports before it reads a file,
/// in `Arguments.validate`, the file manager and `Modules` (ADR-0590).
fn diagnose_options(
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
    for (kind, _) in &levels.0 {
        vlie_runtime::counters::record_check(*kind);
    }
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
        .map(|v| SmolStr::new(format!("1.{}", v.java.0)));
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
        if !matches!(
            name.as_str(),
            "ALL-SYSTEM" | "ALL-MODULE-PATH" | "ALL-DEFAULT"
        ) && !is_java_name(name)
        {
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
    let java = source_level(javac, facts)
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
struct Levels(Vec<(DiagnosticKind, Severity)>);

impl Levels {
    fn of(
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

    /// The finding of `kind` for `module`, or `None` where the check that
    /// reports it is off.
    fn finding(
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
    let processing = crate::processing::diagnose(db, view, javac, source_level(javac, facts));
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

/// The source level and the `-target` that `Arguments.validate` rejects
/// together (`source.target.conflict`): a `-target` below the source's
/// `requiredTarget`, the source level itself from 8 on. The source is
/// `-source`, else the model's level, which the build passes as `-source`.
/// A `--release` level excludes `-target`, which another check reports.
/// With no source level known, javac's default source decides
/// (`target.default.source.conflict`), but a build that passes `-target`
/// passes its `-source` too, which the model may not hold, so there is no
/// answer then.
fn source_target_conflict(
    javac: &JavacOptions,
    versions: Option<&vlie_core::TargetVersions>,
) -> Option<(SmolStr, SmolStr)> {
    if versions.is_some_and(|v| v.java_release) {
        return None;
    }
    let target = javac.target.as_ref()?;
    let t = level_number(target)?;
    let (written, s) = match &javac.source {
        Some(source) => (source.clone(), level_number(source)?),
        None => {
            let java = versions?.java.0;
            (SmolStr::new(java.to_string()), u32::from(java))
        }
    };
    (s >= 8 && t < s).then(|| (written, target.clone()))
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

/// A numeric source or target option, accepting javac's `1.N` spelling.
fn level_number(value: &str) -> Option<u32> {
    value
        .strip_prefix("1.")
        .unwrap_or(value)
        .parse::<u32>()
        .ok()
}

/// The source level javac compiles at: `-source`, else the level the model
/// gives the compilation, which the build passes as `-source` or
/// `--release`.
fn source_level(javac: &JavacOptions, facts: &OptionFacts<'_>) -> Option<u32> {
    javac
        .source
        .as_deref()
        .and_then(level_number)
        .or_else(|| facts.versions.map(|v| u32::from(v.java.0)))
}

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

/// The service a javac plugin provides.
const PLUGIN_SERVICE: &str = "com.sun.source.util.Plugin";

/// The option checks of javac's `Modules`, which read the modules the
/// compilation observes: an `--add-exports` or `--add-reads` that names a
/// module javac doesn't find, or a system module under `--release`, and a
/// package the unnamed module reads from two modules.
fn diagnose_module_options(
    db: &dyn Db,
    javac: &JavacOptions,
    facts: &OptionFacts<'_>,
    push: &mut impl FnMut(DiagnosticKind, Vec<SmolStr>),
) {
    let mentions_modules = !javac.add_exports.is_empty()
        || !javac.add_reads.is_empty()
        || javac.limit_modules.is_some()
        || !javac.module_path.is_empty();
    if !mentions_modules {
        return;
    }
    let release_number = facts
        .versions
        .filter(|v| v.java_release)
        .map(|v| u16::from(v.java.0));
    let modules = vlie_analysis_modules::module_graph::option_modules(
        db,
        javac,
        facts.compiled,
        facts.platform,
        release_number,
        facts.versions.copied().unwrap_or_default().java,
    );
    // A missing JDK catalog prevents proving an unknown module, but known
    // path exporters can still establish a visible-package conflict.
    let knows_system = modules.knows_system_modules();
    let release = facts.versions.is_some_and(|v| v.java_release);
    let mut unknown_reported: std::collections::BTreeSet<(&str, SmolStr)> = Default::default();
    let mut not_found =
        |option: &'static str,
         name: &SmolStr,
         push: &mut dyn FnMut(DiagnosticKind, Vec<SmolStr>)| {
            if knows_system && unknown_reported.insert((option, name.clone())) {
                push(
                    DiagnosticKind::ModuleForOptionNotFound,
                    vec![SmolStr::new(option), name.clone()],
                );
            }
        };
    // REQ-6922, REQ-6923, REQ-6924: `Modules.initAddExports` and
    // `initAddReads`.
    for export in &javac.add_exports {
        if !is_java_name(&export.module) {
            continue;
        }
        if !modules.observes(&export.module) {
            not_found("--add-exports", &export.module, push);
            continue;
        }
        if !is_java_name(&export.package) {
            continue;
        }
        if release && modules.is_system_module(&export.module) {
            push(
                DiagnosticKind::AddExportsWithRelease,
                vec![export.module.clone()],
            );
            continue;
        }
        for target in &export.targets {
            if target != "ALL-UNNAMED" && is_java_name(target) && !modules.observes(target) {
                not_found("--add-exports", target, push);
            }
        }
    }
    for (source, targets) in &javac.add_reads {
        if !is_java_name(source) {
            continue;
        }
        if !modules.observes(source) {
            not_found("--add-reads", source, push);
            continue;
        }
        if release && modules.is_system_module(source) {
            push(DiagnosticKind::AddReadsWithRelease, vec![source.clone()]);
            continue;
        }
        for target in targets {
            if target != "ALL-UNNAMED" && is_java_name(target) && !modules.observes(target) {
                not_found("--add-reads", target, push);
            }
        }
    }
    // `Modules.setupAllModules`: a limit module outside the observable
    // modules, its own closure, is one javac doesn't find.
    for limit in javac.limit_modules.iter().flatten() {
        if is_java_name(limit) && !modules.observes(limit) {
            not_found("--limit-modules", limit, push);
        }
    }
    // REQ-6926: `Modules.addVisiblePackages` for the unnamed module.
    if !facts.compiles_named {
        for (package, first, second, reader) in modules.automatic_clashes() {
            push(
                DiagnosticKind::PackageClashFromRequires,
                vec![
                    package.clone(),
                    first.clone(),
                    second.clone(),
                    reader.clone(),
                ],
            );
        }
        for (package, first, second) in modules.unnamed_clashes() {
            push(
                DiagnosticKind::PackageClashFromRequiresInUnnamed,
                vec![package.clone(), first.clone(), second.clone()],
            );
        }
    }
}

/// The build module that states the options `file` compiles with, which
/// reports what they decide, or `None` for the default options.
pub fn options_module(db: &dyn Db, file: vlie_core::FileId) -> Option<SmolStr> {
    db.compiler_options()?.owner_of(db, file).into_module()
}

/// The language level each compilation compiles at, by the build module whose
/// options compile it, `None` for the default options: the level of its
/// first file, as every file of one compilation shares it.
fn module_levels(db: &dyn Db) -> BTreeMap<Option<SmolStr>, vlie_core::TargetVersions> {
    let mut levels = BTreeMap::new();
    for file in java_files(db) {
        levels
            .entry(options_module(db, file))
            .or_insert_with(|| vlie_salsa::resolve_target_versions(db, file));
    }
    levels
}

/// The language level each compilation compiles at: the level of its first
/// Java file, as every file of one compilation shares it.
fn compilation_levels(
    db: &dyn Db,
) -> BTreeMap<vlie_salsa::CompilationId, vlie_core::TargetVersions> {
    let mut levels = BTreeMap::new();
    let Some(compilations) = db.file_compilations() else {
        return levels;
    };
    for file in java_files(db) {
        if let Some(id) = compilations.compilation_of(db, file) {
            levels
                .entry(id)
                .or_insert_with(|| vlie_salsa::resolve_target_versions(db, file));
        }
    }
    levels
}

/// The workspace's Java files, in its order.
fn java_files(db: &dyn Db) -> Vec<vlie_core::FileId> {
    let Some(workspace) = db.workspace() else {
        return Vec::new();
    };
    workspace
        .files(db)
        .iter()
        .copied()
        .filter(|&file| {
            db.lookup_file(file)
                .is_some_and(|source| source.language(db) == vlie_core::Language::Java)
        })
        .collect()
}

/// The warnings javac's `Arguments.validate` gives a compilation's source
/// and target level in its `options` lint, which is on unless turned off:
/// the oldest level it accepts, 8 in javac 25, is obsolete, a source level
/// of 8 or older without `--release` or a boot class path compiles against
/// the running JDK's classes, and a source level from 9 below javac's own
/// without `--release` or `--system` compiles against the running JDK's
/// modules. The project model's level supplies the source and, unless
/// overridden by `-target`, the target.
fn diagnose_level(
    db: &dyn Db,
    module: &Option<SmolStr>,
    files: CheckedFiles<'_>,
    javac: &JavacOptions,
    versions: Option<&vlie_core::TargetVersions>,
    out: &mut Vec<CompilationDiagnostic>,
) {
    let Some(versions) = versions else {
        return;
    };
    let level = SmolStr::new(versions.java.0.to_string());
    let kinds = [
        DiagnosticKind::SourceLevelWithoutBootClassPath,
        DiagnosticKind::SourceLevelWithoutSystemModules,
        DiagnosticKind::ObsoleteSourceLevel,
        DiagnosticKind::ObsoleteTargetLevel,
        DiagnosticKind::ObsoleteLevelSuppression,
    ];
    let levels = Levels::of(db, &kinds, files, javac, versions);
    for (kind, _) in &levels.0 {
        vlie_runtime::counters::record_check(*kind);
    }
    let mut push = |kind: DiagnosticKind, args: Vec<SmolStr>| {
        out.extend(levels.finding(module, kind, args));
    };
    if versions.java <= OBSOLETE_LEVEL && !versions.java_release && javac.boot_class_path.is_none()
    {
        push(
            DiagnosticKind::SourceLevelWithoutBootClassPath,
            vec![level.clone()],
        );
    }
    if versions.java > OBSOLETE_LEVEL
        && versions.java < versions.java_compiler
        && !versions.java_release
        && javac.system.is_none()
    {
        push(
            DiagnosticKind::SourceLevelWithoutSystemModules,
            vec![level.clone()],
        );
    }
    let obsolete_source = versions.java == OBSOLETE_LEVEL;
    let obsolete_target = javac.target.as_deref().map_or(obsolete_source, |target| {
        level_number(target) == Some(u32::from(OBSOLETE_LEVEL.0))
    });
    if obsolete_source {
        push(DiagnosticKind::ObsoleteSourceLevel, vec![level]);
    }
    if obsolete_target {
        push(
            DiagnosticKind::ObsoleteTargetLevel,
            vec![SmolStr::new(OBSOLETE_LEVEL.0.to_string())],
        );
    }
    if obsolete_source || obsolete_target {
        push(DiagnosticKind::ObsoleteLevelSuppression, Vec::new());
    }
}

/// javac 25's `Source.MIN` and `Target.MIN`, the oldest level it compiles.
const OBSOLETE_LEVEL: vlie_core::JavaVersion = vlie_core::JavaVersion(8);

/// The modules the files of each compilation are patched into, by the build
/// module whose options compile them, `None` for the default options.
fn patched_modules(db: &dyn Db) -> BTreeMap<Option<SmolStr>, BTreeSet<SmolStr>> {
    let mut patched: BTreeMap<_, BTreeSet<_>> = Default::default();
    let Some(placements) = db.module_placements() else {
        return patched;
    };
    for (&file, placement) in placements.by_file(db) {
        let vlie_salsa::ModulePlacement::Patch { name } = placement else {
            continue;
        };
        patched
            .entry(options_module(db, file))
            .or_default()
            .insert(name.clone());
    }
    patched
}

/// The named modules each compilation patches via `--patch-module`.
fn patched_compilations(db: &dyn Db) -> BTreeMap<vlie_salsa::CompilationId, BTreeSet<SmolStr>> {
    let mut patched: BTreeMap<_, BTreeSet<_>> = Default::default();
    let (Some(placements), Some(compilations)) = (db.module_placements(), db.file_compilations())
    else {
        return patched;
    };
    for (&file, placement) in placements.by_file(db) {
        let vlie_salsa::ModulePlacement::Patch { name } = placement else {
            continue;
        };
        if let Some(compilation) = compilations.compilation_of(db, file) {
            patched.entry(compilation).or_default().insert(name.clone());
        }
    }
    patched
}

/// Whether some workspace file compiles with the default options.
fn default_compiles_a_file(db: &dyn Db, options: vlie_salsa::CompilerOptions) -> bool {
    if options.by_module(db).is_empty() && options.by_compilation(db).is_empty() {
        return true;
    }
    db.workspace().is_some_and(|workspace| {
        workspace
            .files(db)
            .iter()
            .any(|&file| options.owner_of(db, file) == OptionsOwner::Default)
    })
}

/// The option diagnostics that need nothing but the options, each reported at
/// the level `level` gives its code.
fn diagnose(
    module: &Option<SmolStr>,
    javac: &JavacOptions,
    patched: Option<&std::collections::BTreeSet<SmolStr>>,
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
        push(at_start(DiagnosticKind::NoJavaLang));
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

/// `-Werror`'s diagnostic for a compilation whose options are `javac` and
/// whose files reported `findings`, each a kind with the severity it is
/// reported at (REQ-6902): javac's `JavaCompiler.errorCount` reports it when
/// the compilation has a warning and no error. A warning counts only when it
/// mirrors a javac warning, because javac counts its own.
pub fn werror_diagnostic(
    javac: &JavacOptions,
    findings: impl IntoIterator<Item = (DiagnosticKind, Severity)>,
) -> Option<Diagnostic> {
    if !javac.werror {
        return None;
    }
    let mut warned = false;
    for (kind, severity) in findings {
        match severity {
            Severity::Error => return None,
            Severity::Warning if matches!(kind.counterpart(), Counterpart::Javac(_)) => {
                warned = true;
            }
            _ => {}
        }
    }
    warned.then(|| at_start(DiagnosticKind::WarningsWithWerror))
}

fn at_start(kind: DiagnosticKind) -> Diagnostic {
    Diagnostic::of_compilation(kind, [])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> JavacOptions {
        JavacOptions::parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    fn default_level(kind: DiagnosticKind) -> Option<Severity> {
        Some(kind.default_severity())
    }

    /// A compilation with neither options of its own nor its module's compiles
    /// with the default ones, whose run reads the level of its files and
    /// reports for no module, though another compilation of the module has
    /// options.
    #[test]
    fn the_default_options_have_the_level_of_the_files_they_compile() {
        let mut db = vlie_salsa::TestDb::new();
        let [main, test] = ["/w/m/main/A.java", "/w/m/test/B.java"].map(|path| {
            db.add_file_at(path, "class A {}", vlie_core::Language::Java)
                .1
        });
        db.seal_workspace();
        let module = SmolStr::new("m");
        let id = |name: &str| vlie_salsa::CompilationId {
            module: module.clone(),
            name: name.into(),
        };
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(main, module.clone()), (test, module.clone())]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);
        let compilations = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([(main, id("main")), (test, id("test"))]),
            BTreeMap::from([
                (id("main"), vlie_salsa::Compilation::default()),
                (id("test"), vlie_salsa::Compilation::default()),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);
        let level = |java| vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(java),
            ..vlie_core::TargetVersions::default()
        };
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            BTreeMap::from([(main, level(17)), (test, level(8))]),
            vlie_core::TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        let options = vlie_salsa::CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::from([(id("main"), Arc::default())]),
            Arc::default(),
            BTreeMap::new(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
        assert_eq!(options_module(db.db(), main), Some(module));
        assert_eq!(options_module(db.db(), test), None);
        let obsolete: Vec<_> = compilation_diagnostics(db.db())
            .iter()
            .filter(|found| found.diagnostic.kind == DiagnosticKind::ObsoleteSourceLevel)
            .map(|found| found.module.clone())
            .collect();
        assert_eq!(obsolete, [None]);
    }

    #[test]
    fn captured_answers_respect_module_and_processor_scope() {
        let (mut db, _) = vlie_salsa::TestDb::single_java("class A {}");
        db.seal_workspace();
        let version = "compiler.warn.proc.processor.incompatible.source.version";
        let options = "compiler.warn.proc.unmatched.processor.options";
        let captured = |module: &str, processor: &str, key: &str| vlie_salsa::ExternalDiagnostic {
            producer: vlie_salsa::Producer::BuildJavac {
                processor: Some(processor.into()),
            },
            key: key.into(),
            error: false,
            position: None,
            module: Some(module.into()),
            message: processor.into(),
            provenance: "sync".into(),
        };
        let entries = vec![
            captured("app", "P", version),
            captured("app", "Q", version),
            captured("app", "Q", options),
            captured("lib", "P", version),
        ];
        let input =
            vlie_salsa::ExternalDiagnostics::new(db.db_mut(), entries.into(), Arc::default());
        db.db_mut().set_external_diagnostics(input);
        let decided = [
            (
                Some("app".into()),
                DiagnosticKind::ProcessorIncompatibleSourceVersion.code(),
                Some("P".into()),
            ),
            (
                Some("app".into()),
                DiagnosticKind::ProcessorUnmatchedOptions.code(),
                None,
            ),
        ]
        .into_iter()
        .collect();
        let mut out = Vec::new();
        push_captured(db.db(), &decided, &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].module.as_deref(), Some("app"));
        assert!(out[0].diagnostic.args[0].starts_with("Q "));
        assert_eq!(out[1].module.as_deref(), Some("lib"));
        assert!(out[1].diagnostic.args[0].starts_with("P "));
    }

    #[test]
    fn merge_findings_preserves_multiset_maximum_and_discovery_order() {
        let finding = |kind: DiagnosticKind, argument: &str| {
            CompilationDiagnostic::new(
                Some(SmolStr::new(":m")),
                Diagnostic::of_compilation(kind, [SmolStr::new(argument)]),
                kind.default_severity(),
            )
        };
        let path = |argument| finding(DiagnosticKind::PathElementNotFound, argument);
        let elevated = |argument| CompilationDiagnostic {
            severity: Severity::Error,
            ..path(argument)
        };
        let mut reported = Vec::new();
        let mut totals = FindingCounts::default();
        for group in [
            vec![path("x"), path("y"), path("x")],
            vec![
                path("y"),
                path("z"),
                elevated("x"),
                path("y"),
                path("x"),
                path("x"),
                path("z"),
            ],
            vec![path("x"), path("z"), path("y"), path("z"), path("x")],
            vec![finding(DiagnosticKind::PluginNotFound, "x")],
        ] {
            merge_findings(&mut reported, &mut totals, group);
        }
        assert_eq!(
            reported,
            [
                elevated("x"),
                path("y"),
                path("x"),
                path("z"),
                path("y"),
                path("x"),
                path("z"),
                finding(DiagnosticKind::PluginNotFound, "x"),
            ]
        );
    }

    #[test]
    fn werror_needs_a_javac_warning_and_no_error() {
        let werror = options(&["-Werror"]);
        let raw = (DiagnosticKind::UnsupportedEncoding, Severity::Warning);
        assert!(werror_diagnostic(&werror, [raw]).is_some());
        assert!(werror_diagnostic(&werror, [raw, (raw.0, Severity::Error)]).is_none());
        assert!(werror_diagnostic(&werror, []).is_none());
        assert!(werror_diagnostic(&options(&[]), [raw]).is_none());
    }

    #[test]
    fn an_unknown_encoding_and_an_empty_boot_class_path_are_reported() {
        let mut out = Vec::new();
        diagnose(
            &None,
            &options(&["-encoding", "UNSUPPORTED", "-Xbootclasspath:"]),
            None,
            false,
            default_level,
            &mut out,
        );
        let codes: Vec<&str> = out.iter().map(|d| d.diagnostic.code()).collect();
        assert_eq!(codes, ["J33001", "J33003"]);
        out.clear();
        diagnose(
            &None,
            &options(&["-encoding", "cp1252", "-bootclasspath", "a.jar"]),
            None,
            false,
            default_level,
            &mut out,
        );
        assert!(out.is_empty());
    }

    /// A class file of interface `Test` at version `major.0` whose one
    /// method `test()V` has the flags `method_flags`.
    fn interface_class(major: u16, method_flags: u16) -> Vec<u8> {
        named_interface_class("Test", major, method_flags)
    }

    /// [`interface_class`] for an interface named `name`.
    fn named_interface_class(name: &str, major: u16, method_flags: u16) -> Vec<u8> {
        let utf8 = |s: &str| {
            let mut e = vec![1];
            e.extend((s.len() as u16).to_be_bytes());
            e.extend(s.as_bytes());
            e
        };
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
        out.extend(major.to_be_bytes());
        out.extend(7u16.to_be_bytes());
        for entry in [
            utf8(name),
            vec![7, 0, 1],
            utf8("java/lang/Object"),
            vec![7, 0, 3],
            utf8("test"),
            utf8("()V"),
        ] {
            out.extend(entry);
        }
        out.extend(0x0601u16.to_be_bytes());
        out.extend([0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
        out.extend(method_flags.to_be_bytes());
        out.extend([0, 5, 0, 6, 0, 0, 0, 0]);
        out
    }

    /// ADR-0605: a class file a processor generated is a root of javac's
    /// next round, so one javac can't read is `cant.access` for the
    /// compilation; one it reads is nothing.
    /// The `cant.access` arguments a compilation compiled with `args`
    /// reports for the generated class file `bytes`.
    fn generated_class_reports(bytes: &[u8], args: &[&str]) -> Vec<Vec<SmolStr>> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Test.class"), bytes).unwrap();
        let (mut db, _) = vlie_salsa::TestDb::single_java("class Use {}\n");
        db.seal_workspace();
        let hash = *vlie_core::ContentHash::of_bytes(bytes).as_bytes();
        let generated = vlie_salsa::GeneratedClassFile {
            module: None,
            name: SmolStr::new("Test"),
            root: vlie_salsa::JarEntry::new(dir.path().to_path_buf(), hash),
            class_path: SmolStr::new("Test.class"),
        };
        let input = vlie_salsa::ExternalDiagnostics::new(
            db.db_mut(),
            Arc::default(),
            vec![generated].into(),
        );
        db.db_mut().set_external_diagnostics(input);
        let compiler = vlie_salsa::CompilerOptions::new(
            db.db_mut(),
            Default::default(),
            Default::default(),
            Arc::new(options(args)),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(compiler);
        compilation_diagnostics(db.db())
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::GeneratedClassFileUnreadable)
            .map(|d| d.diagnostic.args.to_vec())
            .collect()
    }

    /// From source level 22 javac rejects a generated class file holding a
    /// string that isn't modified UTF-8, as it rejects any class file
    /// (`ClassReader.readName`); below it reads it, with a warning.
    #[test]
    fn a_generated_class_file_with_bad_utf8_is_rejected_from_source_22() {
        let mut bytes = interface_class(52, 0x0001);
        let at = bytes
            .windows(4)
            .position(|w| w == b"test")
            .expect("the method name");
        bytes[at + 2] = 0xFF;
        assert_eq!(
            generated_class_reports(&bytes, &["--source", "22"]),
            [vec![
                SmolStr::new("Test"),
                SmolStr::new("bad UTF-8 byte sequence")
            ]]
        );
        assert!(generated_class_reports(&bytes, &["--source", "21"]).is_empty());
    }

    #[test]
    fn a_generated_class_file_javac_cant_read_is_reported_for_its_compilation() {
        let reported = |bytes: Vec<u8>| generated_class_reports(&bytes, &[]);
        assert_eq!(
            reported(interface_class(51, 0x0001)),
            [vec![
                SmolStr::new("Test"),
                SmolStr::new("default method found in version 51.0 classfile")
            ]]
        );
        assert!(reported(interface_class(52, 0x0001)).is_empty());
        let mut truncated = interface_class(52, 0x0001);
        truncated.truncate(8);
        assert_eq!(
            reported(truncated),
            [vec![
                SmolStr::new("Test"),
                SmolStr::new("class file too small")
            ]]
        );
    }

    #[test]
    fn two_patched_modules_without_a_module_source_path_are_reported() {
        let two: std::collections::BTreeSet<SmolStr> = ["java.compiler", "jdk.compiler"]
            .into_iter()
            .map(SmolStr::new)
            .collect();
        let mut out = Vec::new();
        diagnose(
            &None,
            &options(&[]),
            Some(&two),
            false,
            default_level,
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].diagnostic.code(), "J33004");
        out.clear();
        diagnose(
            &None,
            &options(&["--module-source-path", "src"]),
            Some(&two),
            false,
            default_level,
            &mut out,
        );
        assert!(out.is_empty());
    }

    /// A class directory whose processor service entry names `provider`,
    /// an interface and so no processor, with that interface's class file.
    fn service_directory(root: &std::path::Path, provider: &str) -> vlie_salsa::JarEntry {
        let dir = root.join(provider);
        let services = dir.join("META-INF/services");
        std::fs::create_dir_all(&services).unwrap();
        std::fs::write(
            services.join("javax.annotation.processing.Processor"),
            format!("{provider}\n"),
        )
        .unwrap();
        let bytes = named_interface_class(provider, 52, 0x0001);
        std::fs::write(dir.join(format!("{provider}.class")), &bytes).unwrap();
        let hash =
            *vlie_core::ContentHash::of_bytes(&[provider.as_bytes(), &bytes].concat()).as_bytes();
        vlie_salsa::JarEntry::new(dir, hash)
    }

    /// ADR-0615, ADR-0622: each compilation's processing checks read its
    /// own options, and a processor path replaces the class path as where
    /// javac's `initProcessorLoader` finds processors. `main` compiles with
    /// the module's options and finds the class path's provider; `test`'s
    /// own options name a processor path, whose provider it finds in place
    /// of the class path's. The module reports both, once each.
    #[test]
    fn each_compilation_discovers_processors_with_its_own_options() {
        use vlie_salsa::CompilationId;
        let root = tempfile::tempdir().unwrap();
        let on_class_path = service_directory(root.path(), "OnClassPath");
        let on_processor_path = service_directory(root.path(), "OnProcessorPath");
        let reports = |test_args: Option<Vec<String>>| {
            let mut db = vlie_salsa::TestDb::new();
            let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![on_class_path.clone()]);
            let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
            db.db_mut().set_classpath(classpath);
            let (_, main_file) = db.add_java("class A {}");
            let (_, test_file) = db.add_java("class ATest {}");
            db.seal_workspace();
            let module = SmolStr::new(":m");
            let id = |name: &str| CompilationId {
                module: module.clone(),
                name: name.into(),
            };
            let compilation = vlie_salsa::Compilation {
                archives: Some(Arc::from(vec![on_class_path.path.clone()])),
                depends_on: Vec::new(),
                platform: None,
                patches: Default::default(),
                ..Default::default()
            };
            let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
            let compilations =
                BTreeMap::from([(id("main"), compilation.clone()), (id("test"), compilation)]);
            let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
            db.db_mut().set_file_compilations(input);
            let assignments = vlie_salsa::ModuleAssignments::new(
                db.db(),
                BTreeMap::from([(main_file, module.clone()), (test_file, module.clone())]),
                BTreeMap::new(),
            );
            db.db_mut().set_module_assignments(assignments);
            let by_module = BTreeMap::from([(module.clone(), Arc::new(options(&["-proc:full"])))]);
            let by_compilation: BTreeMap<_, _> = test_args
                .into_iter()
                .map(|args| (id("test"), Arc::new(JavacOptions::parse(&args))))
                .collect();
            let compiler = vlie_salsa::CompilerOptions::new(
                db.db_mut(),
                by_module,
                by_compilation,
                Arc::new(options(&[])),
                Default::default(),
                Arc::from(vec![on_processor_path.clone()]),
            );
            db.db_mut().set_compiler_options(compiler);
            let mut found: Vec<(Option<SmolStr>, SmolStr)> = compilation_diagnostics(db.db())
                .iter()
                .filter(|d| d.diagnostic.kind == DiagnosticKind::ProcessorBadConfigFile)
                .map(|d| (d.module.clone(), d.diagnostic.args[0].clone()))
                .collect();
            found.sort();
            found
        };
        let processor_path = on_processor_path.path.display().to_string();
        let test_args = vec![
            "-proc:full".to_string(),
            "-processorpath".to_string(),
            processor_path,
        ];
        let m = Some(SmolStr::new(":m"));
        assert_eq!(
            reports(Some(test_args)),
            [
                (m.clone(), SmolStr::new("OnClassPath")),
                (m.clone(), SmolStr::new("OnProcessorPath")),
            ]
        );
        // With the module's options alone, both compilations read the
        // class path, and the module reports its provider once.
        assert_eq!(reports(None), [(m, SmolStr::new("OnClassPath"))]);
        // A processor path naming an entry no archive was read from leaves
        // `test`'s discovery unknown.
        let missing = vec![
            "-proc:full".to_string(),
            "-processorpath".to_string(),
            root.path().join("missing.jar").display().to_string(),
        ];
        assert_eq!(
            reports(Some(missing)),
            [(Some(SmolStr::new(":m")), SmolStr::new("OnClassPath"))]
        );
    }

    #[test]
    fn test_compilation_without_module_info_allows_all_module_path() {
        let mut db = vlie_salsa::TestDb::new();
        let (_, main_file) = db.add_file_at(
            "/w/m/src/main/java/module-info.java",
            "module m {}",
            vlie_salsa::Language::Java,
        );
        let (_, test_file) = db.add_file_at(
            "/w/m/src/test/java/MTest.java",
            "class MTest {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();

        let module = SmolStr::new(":m");
        let id = |name: &str| vlie_salsa::CompilationId {
            module: module.clone(),
            name: SmolStr::new(name),
        };
        let compilation = vlie_salsa::Compilation {
            archives: None,
            depends_on: Vec::new(),
            platform: None,
            patches: Arc::default(),
            ..Default::default()
        };
        let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
        let compilations =
            BTreeMap::from([(id("main"), compilation.clone()), (id("test"), compilation)]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(main_file, module.clone()), (test_file, module.clone())]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);

        // `main` compiles `module-info.java` without ALL-MODULE-PATH; `test`
        // compiles the unnamed module with `--add-modules ALL-MODULE-PATH`.
        let by_compilation = BTreeMap::from([
            (id("main"), Arc::new(options(&[]))),
            (
                id("test"),
                Arc::new(options(&["--add-modules", "ALL-MODULE-PATH"])),
            ),
        ]);
        let compiler = vlie_salsa::CompilerOptions::new(
            db.db_mut(),
            BTreeMap::new(),
            by_compilation,
            Arc::new(options(&[])),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(compiler);

        let j33022: Vec<_> = compilation_diagnostics(db.db())
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::AllModulePathInvalid)
            .cloned()
            .collect();
        assert!(
            j33022.is_empty(),
            "test compilation has no module-info.java and must allow ALL-MODULE-PATH, got {j33022:?}"
        );
    }

    #[test]
    fn compiler_minimum_follows_the_compiling_jdk() {
        for (compiler, minimum) in [(8, 3), (9, 6), (11, 6), (12, 7), (19, 7), (20, 8), (25, 8)] {
            for level in [minimum - 1, minimum] {
                let value = format!("1.{level}");
                let reported = removed_levels(
                    Some(compiler),
                    level,
                    &["-source", &value, "-target", &value],
                );
                let expected = if level < minimum {
                    vec![("J33013", minimum), ("J33014", minimum)]
                } else {
                    Vec::new()
                };
                assert_eq!(reported, expected, "JDK {compiler}, level {level}");
            }
        }
        assert!(removed_levels(Some(8), 5, &["-source", "1.5", "-target", "1.5"]).is_empty());
    }

    /// A message names the minimum of the compilation's own javac, not
    /// javac 25's, so a JDK 17 group's reads 7.
    #[test]
    fn removed_level_messages_name_the_compilations_minimum() {
        let messages: Vec<String> =
            removed_diagnostics(Some(17), 6, &["-source", "1.6", "-target", "1.6"])
                .iter()
                .map(|d| d.message().into_owned())
                .collect();
        assert_eq!(
            messages,
            [
                "Source level 1.6 is no longer supported; this compilation's javac compiles \
                 source level 7 or newer. Compile at a newer level.",
                "Target level 1.6 is no longer supported; this compilation's javac compiles \
                 for target 7 or newer. Compile for a newer release.",
            ]
        );
    }

    #[test]
    fn unpinned_build_levels_do_not_override_explicit_source_options() {
        for level in 5..=7 {
            let value = format!("1.{level}");
            let removed = [("J33013", 8), ("J33014", 8)];
            assert!(
                removed_levels(None, level, &["-target", &value]).is_empty(),
                "{level}"
            );
            assert_eq!(
                removed_levels(None, level, &["-source", &value, "-target", &value]),
                removed,
                "{level}"
            );
            assert_eq!(
                removed_levels(Some(25), level, &["-target", &value]),
                removed,
                "{level}"
            );
        }
    }

    fn removed_levels(compiler: Option<u8>, level: u8, args: &[&str]) -> Vec<(&'static str, u8)> {
        removed_diagnostics(compiler, level, args)
            .iter()
            .map(|d| (d.code(), d.args[1].parse().unwrap()))
            .collect()
    }

    /// The J33013 and J33014 a module at `level`, compiled with `args` by
    /// JDK `compiler`, or unpinned where it's `None`, reports.
    fn removed_diagnostics(compiler: Option<u8>, level: u8, args: &[&str]) -> Vec<Diagnostic> {
        let unpinned = compiler.is_none();
        let compiler = compiler.unwrap_or(25);
        let mut db = vlie_salsa::TestDb::new();
        let (_, file) = db.add_file_at(
            "/w/m/src/main/java/A.java",
            "class A {}",
            vlie_salsa::Language::Java,
        );
        db.seal_workspace();

        let versions = vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(level),
            java_compiler: vlie_core::JavaVersion(compiler),
            ..Default::default()
        };
        let lv = vlie_salsa::LanguageVersions::new(
            db.db(),
            BTreeMap::from([(file, versions)]),
            vlie_core::TargetVersions::default(),
        );
        db.db_mut().set_language_versions(lv);

        let module = SmolStr::new(":m");
        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            BTreeMap::from([(file, module.clone())]),
            BTreeMap::new(),
        );
        db.db_mut().set_module_assignments(assignments);

        let by_module = BTreeMap::from([(module.clone(), Arc::new(options(args)))]);
        let compiler = vlie_salsa::CompilerOptions::builder(
            by_module,
            BTreeMap::new(),
            Arc::new(options(&[])),
            Default::default(),
            Arc::default(),
        )
        .unpinned_modules(unpinned.then_some(module).into_iter().collect())
        .new(db.db());
        db.db_mut().set_compiler_options(compiler);
        assert_eq!(
            db.db().language_versions().unwrap().resolve(db.db(), file),
            versions
        );

        compilation_diagnostics(db.db())
            .iter()
            .filter(|d| {
                matches!(
                    d.diagnostic.kind,
                    DiagnosticKind::OptionRemovedSource | DiagnosticKind::OptionRemovedTarget
                )
            })
            .map(|d| d.diagnostic.clone())
            .collect()
    }

    /// The `--limit-modules` names a build module's compilations at one
    /// level don't find, when its compilations compile with one set of
    /// options at `main_release` and `test_release`.
    fn limit_modules_not_found(main_release: u8, test_release: u8) -> Vec<Vec<SmolStr>> {
        let mut db = vlie_salsa::TestDb::new();
        let (_, main_file) = db.add_file_at(
            "/w/m/src/main/java/p/A.java",
            "package p; class A {}",
            vlie_salsa::Language::Java,
        );
        let (_, test_file) = db.add_file_at(
            "/w/m/src/test/java/p/ATest.java",
            "package p; class ATest {}",
            vlie_salsa::Language::Java,
        );
        // The pool holds the runtime image and, as the bootstrap adds it for
        // each release a compilation names, `ct.sym` at both releases.
        let jdk = vlie_binary_archives::jdk_jar_entry().expect("a JDK").clone();
        let ct_sym = vlie_library_index::jdk_release_view(&jdk.path, main_release.into()).expect("ct.sym");
        let ct_sym_hash = vlie_binary_archives::archive_version_fingerprint(&ct_sym);
        let views = [main_release, test_release]
            .map(|r| vlie_salsa::JarEntry::at_release(ct_sym.clone(), ct_sym_hash, r.into()));
        let classpath = vlie_salsa::ClasspathInput::new(
            db.db(),
            Arc::from([vec![jdk], views.to_vec()].concat()),
        );
        db.db_mut().set_classpath(classpath);
        let release = |java: u8| vlie_core::TargetVersions {
            java: vlie_core::JavaVersion(java),
            java_release: true,
            ..Default::default()
        };
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            BTreeMap::from([
                (main_file, release(main_release)),
                (test_file, release(test_release)),
            ]),
            vlie_core::TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        db.seal_workspace();

        let module = SmolStr::new(":m");
        let id = |name: &str| vlie_salsa::CompilationId {
            module: module.clone(),
            name: SmolStr::new(name),
        };
        let compilation = vlie_salsa::Compilation {
            archives: None,
            depends_on: Vec::new(),
            platform: None,
            patches: Arc::default(),
            ..vlie_salsa::Compilation::default()
        };
        let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
        let compilations =
            BTreeMap::from([(id("main"), compilation.clone()), (id("test"), compilation)]);
        let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        let by_module = BTreeMap::from([(
            module,
            Arc::new(options(&["--limit-modules", "java.xml.bind"])),
        )]);
        let compiler = vlie_salsa::CompilerOptions::new(
            db.db_mut(),
            by_module,
            BTreeMap::new(),
            Arc::new(options(&[])),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(compiler);
        compilation_diagnostics(db.db())
            .iter()
            .filter(|d| d.diagnostic.kind == DiagnosticKind::ModuleForOptionNotFound)
            .map(|d| d.diagnostic.args.to_vec())
            .collect()
    }

    /// REQ-6924, REQ-6956: two compilations of one build module that share
    /// their options but compile at releases 10 and 17 read the JDK's
    /// modules of their own release. `java.xml.bind` is a system module at
    /// release 10 and none at 17, so the release-17 compilation reports
    /// `--limit-modules java.xml.bind` as not found, whichever compilation
    /// comes first.
    #[test]
    fn each_release_of_one_option_set_reads_its_own_jdk_modules() {
        let Some(image) = vlie_binary_archives::jdk_jar_entry() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        if vlie_library_index::jdk_release_view(&image.path, 10).is_none()
            || vlie_library_index::jdk_release_view(&image.path, 17).is_none()
        {
            vlie_fixtures::testing::lacks("ct.sym serving releases 10 and 17", false);
            return;
        }
        let not_found = [vec![
            SmolStr::new("--limit-modules"),
            SmolStr::new("java.xml.bind"),
        ]];
        assert_eq!(limit_modules_not_found(10, 17), not_found);
        assert_eq!(limit_modules_not_found(17, 10), not_found);
        assert!(limit_modules_not_found(10, 10).is_empty());
    }
}
