// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Diagnostics of a build module's compilation as a whole, which javac
//! reports with no source position (ADR-0545).
//!
//! [`compilation_diagnostics`] gives the ones the inputs alone decide: it
//! reads build-module options, workspace membership, and installed platform
//! archives. [`werror_diagnostic`] gives `-Werror`'s, which depends on every
//! file's findings, so only a caller that analyzed the whole compilation runs it.

use std::collections::BTreeSet;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Counterpart, Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, Db, JavacOptions};

use crate::configuration_diagnostics;

mod findings;
mod groups;
mod levels;
mod module_options;
mod options;

pub use findings::{Decided, FindingCounts, add_finding, merge_findings, push_captured};
pub use options::diagnose;

use groups::{
    OptionGroup, compilation_levels, compiled_modules, default_compiles_a_file, module_levels,
    option_groups, patched_compilations, patched_modules, source_path_modules,
};
use levels::{diagnose_level, source_target_conflict};
use options::{OptionFacts, diagnose_options};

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
        let compiled = compiled_modules(db)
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
        compiled_modules(db)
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
        let group = OptionGroup::pooled(options.default(db), false);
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

/// The build module that states the options `file` compiles with, which
/// reports what they decide, or `None` for the default options.
pub fn options_module(db: &dyn Db, file: vlie_core::FileId) -> Option<SmolStr> {
    db.compiler_options()?.owner_of(db, file).into_module()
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
    warned.then(|| Diagnostic::of_compilation(DiagnosticKind::WarningsWithWerror, []))
}
