// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Positionless advisories about the workspace's installed classpath.

use std::collections::{BTreeMap, BTreeSet};

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, CompilationId, Db};

use crate::CompilationDiagnostic;

/// Configuration advisories derived from workspace membership and installed archives.
#[salsa::tracked(returns(clone))]
pub fn configuration_diagnostics(db: &dyn Db) -> Vec<CompilationDiagnostic> {
    let mut out = Vec::new();
    incomplete_classpath(db, &mut out);
    let kind = DiagnosticKind::MissingPlatformLibrary;
    if let Some(severity) =
        vlie_salsa::compilation_level_by(db, CheckedFiles::Workspace, kind, || true)
    {
        missing_platform(db, severity, &mut out);
    }
    out
}

fn incomplete_classpath(db: &dyn Db, out: &mut Vec<CompilationDiagnostic>) {
    let (Some(workspace), Some(completeness), Some(_)) =
        (db.workspace(), db.classpath_completeness(), db.classpath())
    else {
        return;
    };
    let kind = DiagnosticKind::IncompleteClasspath;
    let mut checked = false;
    // The incomplete files of each root, and the most severe level one of
    // them gives the finding.
    let mut roots = BTreeMap::<SmolStr, (Severity, BTreeSet<SmolStr>)>::new();
    for &id in workspace.files(db).iter() {
        let Some(file) = db.lookup_file(id) else {
            continue;
        };
        let path = file.path(db);
        let root = db
            .module_assignments()
            .and_then(|ma| {
                ma.workspace_roots(db)
                    .iter()
                    .filter(|root| vlie_core::below_logical_root(path, root).is_some())
                    .max_by_key(|root| root.len())
                    .cloned()
            })
            .unwrap_or_else(|| SmolStr::new("."));
        let files = CheckedFiles::Files(std::slice::from_ref(&id));
        let Some(level) = vlie_salsa::compilation_level_by(db, files, kind, || true) else {
            continue;
        };
        checked = true;
        if completeness.is_incomplete(db, id) {
            let (severity, files) = roots.entry(root).or_insert((level, BTreeSet::new()));
            *severity = level.min(*severity);
            files.insert(path.clone());
        }
    }
    if checked {
        vlie_runtime::counters::record_check(kind);
    }
    for (root, (severity, files)) in roots {
        out.push(CompilationDiagnostic::new(
            descriptor_module(db, &root),
            Diagnostic::of_compilation(
                DiagnosticKind::IncompleteClasspath,
                [root, smol_str::format_smolstr!("{}", files.len())],
            ),
            severity,
        ));
    }
}

fn missing_platform(db: &dyn Db, severity: Severity, out: &mut Vec<CompilationDiagnostic>) {
    // Bootstrap installs both inputs, including an empty archive pool if no
    // platform is found. Synthetic databases without a workspace classpath
    // configuration have no installation to diagnose.
    let (Some(workspace), Some(_), Some(classpath)) =
        (db.workspace(), db.classpath_completeness(), db.classpath())
    else {
        return;
    };
    vlie_runtime::counters::record_check(DiagnosticKind::MissingPlatformLibrary);
    let mut compilations = BTreeMap::<Option<CompilationId>, bool>::new();
    for &id in workspace.files(db).iter() {
        let Some(file) = db.lookup_file(id) else {
            continue;
        };
        let kotlin = matches!(file.language(db), Language::Kotlin | Language::KotlinScript);
        let compilation = db
            .file_compilations()
            .and_then(|fc| fc.compilation_of(db, id));
        *compilations.entry(compilation).or_default() |= kotlin;
    }
    let mut missing_jdk = false;
    let mut missing_stdlib = false;
    for (id, kotlin) in compilations {
        let compilation = id
            .as_ref()
            .and_then(|id| db.file_compilations()?.compilations(db).get(id));
        let view = id.map_or(vlie_declaration_index::ClassViewKey::POOL, |id| {
            if kotlin {
                vlie_declaration_index::ClassViewKey::of_kotlin_compilation(db, id)
            } else {
                vlie_declaration_index::ClassViewKey::of_compilation(db, id)
            }
        });
        if !missing_jdk && compilation.is_none_or(|c| c.target_platform.uses_jvm()) {
            missing_jdk = !vlie_declaration_index::archives_in(db, view)
                .into_iter()
                .filter_map(|index| classpath.jars(db).get(index as usize))
                .any(|entry| entry.jdk_platform);
        }
        // Unit identifies the stdlib independently of the archive's file name.
        if kotlin && !missing_stdlib {
            missing_stdlib =
                vlie_declaration_index::class_copy_named(db, view, "kotlin.Unit").is_none();
        }
    }
    let missing = match (missing_jdk, missing_stdlib) {
        (true, true) => "JDK and Kotlin stdlib",
        (true, false) => "JDK",
        (false, true) => "Kotlin stdlib",
        (false, false) => return,
    };
    // One workspace configuration cause can affect every compilation. Use
    // the root descriptor when the workspace has one root; a multi-root
    // workspace has no single descriptor owning the shared fault.
    let root = db.module_assignments().and_then(|ma| {
        let roots = ma.workspace_roots(db);
        (roots.len() == 1).then(|| roots.first()).flatten()
    });
    let label = root.cloned().unwrap_or_else(|| SmolStr::new("default"));
    out.push(CompilationDiagnostic::new(
        root.and_then(|root| descriptor_module(db, root)),
        Diagnostic::of_compilation(
            DiagnosticKind::MissingPlatformLibrary,
            [label, SmolStr::new(missing)],
        ),
        severity,
    ));
}

fn descriptor_module(db: &dyn Db, root: &SmolStr) -> Option<SmolStr> {
    let descriptors = db.compiler_options()?.descriptors(db);
    if descriptors.contains_key(root) {
        return Some(root.clone());
    }
    let root = vlie_core::path_from_logical(root);
    descriptors
        .iter()
        .find(|(_, descriptor)| {
            descriptor.parent() == Some(root.as_path())
                || **descriptor == root.join(".vlie/project.json")
        })
        .map(|(module, _)| module.clone())
}
