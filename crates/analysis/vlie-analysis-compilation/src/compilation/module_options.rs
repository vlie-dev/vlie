// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The options that name modules, checked against the modules a compilation
//! finds and resolves.

use std::collections::BTreeSet;

use smol_str::SmolStr;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::{Db, JavacOptions, is_java_name};

use super::options::OptionFacts;

/// The option checks of javac's `Modules`: a `--limit-modules` or
/// `--add-modules` that names a module javac doesn't find, an
/// `--add-exports` or `--add-reads` that names one the compilation doesn't
/// resolve, or a system module under `--release`, and a package the unnamed
/// module reads from two modules.
pub(super) fn diagnose_module_options(
    db: &dyn Db,
    javac: &JavacOptions,
    facts: &OptionFacts<'_>,
    push: &mut impl FnMut(DiagnosticKind, Vec<SmolStr>),
) {
    let mentions_modules = !javac.add_exports.is_empty()
        || !javac.add_reads.is_empty()
        || !javac.add_modules.is_empty()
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
        facts.compiles_named.then_some(facts.compiled),
        facts.platform,
        release_number,
        facts.versions.copied().unwrap_or_default().java,
    );
    // REQ-6924: `Modules.setupAllModules` takes the closure of the modules
    // `--limit-modules` names and then of its roots, which those
    // `--add-modules` names are, and `computeTransitiveClosure` reports each
    // named module it doesn't find once. Its warning for a limit outside that
    // closure never comes, because the closure holds the limits themselves.
    let limits = javac.limit_modules.iter().flatten();
    let added = javac
        .add_modules
        .iter()
        .filter(|name| !modules.may_build(name));
    let mut missing: BTreeSet<&SmolStr> = Default::default();
    for name in limits.chain(added) {
        if is_java_name(name) && !modules.finds(name) && missing.insert(name) {
            push(DiagnosticKind::ModuleNotFound, vec![name.clone()]);
        }
    }
    let release = facts.versions.is_some_and(|v| v.java_release);
    let mut unknown_reported: BTreeSet<(&str, SmolStr)> = Default::default();
    let mut not_found =
        |option: &'static str,
         name: &SmolStr,
         push: &mut dyn FnMut(DiagnosticKind, Vec<SmolStr>)| {
            if unknown_reported.insert((option, name.clone())) {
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
        if !modules.resolves(&export.module) {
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
            if target != "ALL-UNNAMED" && is_java_name(target) && !modules.resolves(target) {
                not_found("--add-exports", target, push);
            }
        }
    }
    for (source, targets) in &javac.add_reads {
        if !is_java_name(source) {
            continue;
        }
        if !modules.resolves(source) {
            not_found("--add-reads", source, push);
            continue;
        }
        if release && modules.is_system_module(source) {
            push(DiagnosticKind::AddReadsWithRelease, vec![source.clone()]);
            continue;
        }
        for target in targets {
            if target != "ALL-UNNAMED" && is_java_name(target) && !modules.resolves(target) {
                not_found("--add-reads", target, push);
            }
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
