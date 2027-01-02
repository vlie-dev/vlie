// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What goes on a build file, and how it joins the report of the source
//! file it may also be.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::{Code, Range};
use smol_str::SmolStr;
use vlie_core::{JavaVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind::{ObsoleteSourceLevel, ProjectModelStale};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_lsp_delivery::descriptors::{Descriptors, descriptor_reports};
use vlie_lsp_editor_state::working_set::ModuleWorkingSets;
use vlie_lsp_protocol::diagnostics::{FileReport, Rendering, result_id};
use vlie_salsa::{
    AvailabilityLevel, Baseline, CompilerOptions, LanguageVersions, ModuleAssignments, VlieDatabase,
};

use crate::support::{Workspace, report, uri, with_baseline};

/// Put a Java file in each of `modules`, which javac compiles for Java 8,
/// an obsolete source level, and give each its build file. A module key
/// `<root>#<id>` stands for module `<id>` of one of several folders.
fn compile_for_java_8(workspace: &mut Workspace, modules: &[(&str, &str)]) {
    let files: BTreeMap<_, SmolStr> = modules
        .iter()
        .enumerate()
        .map(|(index, (module, _))| {
            let path = format!("/w/{index}/A{index}.java");
            let text = format!("class A{index} {{}}");
            (workspace.add(&path, &text), (*module).into())
        })
        .collect();
    let db = &mut workspace.db;
    let input = vlie_salsa::Workspace::new(db, files.keys().copied().collect());
    db.set_workspace_handle(input);
    let assignments = ModuleAssignments::new(db, files, BTreeMap::new());
    db.set_module_assignments(assignments);
    let options = CompilerOptions::new(
        db,
        modules
            .iter()
            .map(|(module, _)| ((*module).into(), Arc::default()))
            .collect(),
        BTreeMap::new(),
        Arc::default(),
        modules
            .iter()
            .filter(|(_, descriptor)| !descriptor.is_empty())
            .map(|(module, descriptor)| ((*module).into(), PathBuf::from(descriptor)))
            .collect(),
        Arc::from([]),
    );
    let names = modules
        .iter()
        .filter_map(|(module, _)| Some(((*module).into(), module.split_once('#')?.1.into())))
        .collect();
    salsa::Setter::to(options.set_module_names(db), names);
    db.set_compiler_options(options);
    let versions = LanguageVersions::new(
        db,
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion(8),
            ..TargetVersions::default()
        },
    );
    db.set_language_versions(versions);
}

fn reports(
    db: &VlieDatabase,
    stale: &[&str],
    working_sets: &ModuleWorkingSets,
) -> Vec<(PathBuf, FileReport)> {
    let stale: BTreeSet<_> = stale.iter().map(PathBuf::from).collect();
    descriptor_reports(db, Rendering::default(), &stale, working_sets)
        .into_reports()
        .collect()
}

/// The path of each of `reports`, with its stale model and its obsolete
/// source levels. javac has more to say of Java 8, beside the source level.
fn kinds(reports: Vec<(PathBuf, FileReport)>) -> Vec<(PathBuf, Vec<DiagnosticKind>)> {
    let kept = |kind: &DiagnosticKind| [ObsoleteSourceLevel, ProjectModelStale].contains(kind);
    reports
        .into_iter()
        .map(|(path, report)| {
            let kinds = report.sources.iter().map(|d| d.kind);
            (path, kinds.filter(kept).collect())
        })
        .collect()
}

/// REQ-9997: a diagnostic of a module's compilation is shown at the start
/// of the module's build file. A module without one has no file to show it
/// on, and a build file whose module has none gets an empty report, which
/// clears what the client may hold.
#[test]
fn a_module_diagnostic_is_shown_on_its_build_file() {
    let mut workspace = Workspace::new();
    let modules = [
        ("two", "/w/two/pom.xml"),
        ("one", "/w/one/pom.xml"),
        ("default", ""),
    ];
    compile_for_java_8(&mut workspace, &modules);
    let found = reports(&workspace.db, &[], &ModuleWorkingSets::default());
    for (_, report) in &found {
        assert_eq!(report.items.len(), report.sources.len());
        for (item, source) in report.items.iter().zip(&report.sources) {
            assert_eq!(item.range, Range::default());
            assert_eq!(item.code, Some(Code::String(source.code().to_owned())));
        }
        assert_eq!(report.result_id, result_id(&report.items));
    }
    assert_eq!(
        kinds(found),
        ["/w/one/pom.xml", "/w/two/pom.xml"]
            .map(|path| (PathBuf::from(path), vec![ObsoleteSourceLevel]))
    );

    let versions = LanguageVersions::new(
        &workspace.db,
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion(21),
            java_release: true,
            ..TargetVersions::default()
        },
    );
    workspace.db.set_language_versions(versions);
    let found: Vec<_> = reports(&workspace.db, &[], &ModuleWorkingSets::default())
        .into_iter()
        .map(|(path, report)| (path, report.items.len()))
        .collect();
    assert_eq!(
        found,
        ["/w/one/pom.xml", "/w/two/pom.xml"].map(|path| (PathBuf::from(path), 0))
    );
}

/// SPC-0262: compilation diagnostics wait for the whole index, because an
/// incomplete one would clear them. A stale model is found without it.
#[test]
fn an_early_level_reports_stale_models_alone() {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::OpenFilesParsed);
    let mut workspace = Workspace::over(db);
    compile_for_java_8(&mut workspace, &[("one", "/w/one/pom.xml")]);
    let all = ModuleWorkingSets::default();
    assert_eq!(kinds(reports(&workspace.db, &[], &all)), []);
    let stale = ["/w/one/pom.xml"];
    assert_eq!(
        kinds(reports(&workspace.db, &stale, &all)),
        [(PathBuf::from(stale[0]), vec![ProjectModelStale])]
    );
    workspace
        .db
        .set_availability(AvailabilityLevel::FullSemantic);
    assert_eq!(
        kinds(reports(&workspace.db, &stale, &all)),
        [(
            PathBuf::from(stale[0]),
            vec![ObsoleteSourceLevel, ProjectModelStale]
        )]
    );
}

/// REQ-9907: a folder's working set picks its modules by the id the
/// project model gives them. A folder without one keeps all of them, one
/// of the same id included, and a build file whose module is left out gets
/// no report at all.
#[test]
fn a_working_set_filters_its_own_folder() {
    let mut workspace = Workspace::new();
    let modules = [
        ("/w#:core", "/w/core/build.gradle"),
        ("/w#:app", "/w/app/build.gradle"),
        ("/other#:app", "/other/app/build.gradle"),
    ];
    compile_for_java_8(&mut workspace, &modules);
    let paths = |workspace: &Workspace| {
        let selection = workspace.sets.module_selection();
        kinds(reports(&workspace.db, &[], &selection))
            .into_iter()
            .map(|(path, kinds)| {
                assert_eq!(kinds, [ObsoleteSourceLevel], "{}", path.display());
                path
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        paths(&workspace),
        [
            "/other/app/build.gradle",
            "/w/app/build.gradle",
            "/w/core/build.gradle"
        ]
        .map(PathBuf::from)
    );
    workspace.restrict(&[]);
    assert_eq!(
        paths(&workspace),
        ["/other/app/build.gradle", "/w/core/build.gradle"].map(PathBuf::from)
    );
}

/// Modules of one build file share its one list.
#[test]
fn modules_share_the_report_of_their_build_file() {
    let mut workspace = Workspace::new();
    let shared = "/w/.vlie/project.json";
    compile_for_java_8(&mut workspace, &[("one", shared), ("two", shared)]);
    assert_eq!(
        kinds(reports(&workspace.db, &[], &ModuleWorkingSets::default())),
        [(
            PathBuf::from(shared),
            vec![ObsoleteSourceLevel, ObsoleteSourceLevel]
        )]
    );
}

/// REQ-1269: a baseline hides as many diagnostics of a build file as it
/// records there, and none of another one.
#[test]
fn a_baseline_hides_what_it_records_on_a_build_file() {
    let mut workspace = Workspace::new();
    let (shared, apart) = ("/w/.vlie/project.json", "/w/apart/pom.xml");
    let modules = [("one", shared), ("two", shared), ("apart", apart)];
    compile_for_java_8(&mut workspace, &modules);
    let all = ModuleWorkingSets::default();
    let before = reports(&workspace.db, &[], &all);
    let sources = &before[0].1.sources;
    let obsolete = sources.iter().find(|d| d.kind == ObsoleteSourceLevel);
    let obsolete = obsolete.unwrap().clone();
    let stale = Diagnostic::of_compilation(ProjectModelStale, []);
    let mut baseline = Baseline::new(Path::new("/w"), Path::new("/w"));
    for recorded in [&obsolete, &stale] {
        baseline.record(
            Path::new(shared),
            recorded.code().to_owned(),
            &recorded.message(),
        );
    }
    let config = with_baseline(&mut workspace.db, baseline);
    workspace
        .db
        .set_diagnostics_configs(vec![("/w".into(), config)]);
    assert_eq!(
        kinds(reports(&workspace.db, &[shared, apart], &all)),
        [
            (PathBuf::from(shared), vec![ObsoleteSourceLevel]),
            (
                PathBuf::from(apart),
                vec![ObsoleteSourceLevel, ProjectModelStale]
            ),
        ]
    );
}

/// Reports whose build files are spelled differently but are one file are
/// one report, found by either spelling and delivered under the first.
#[cfg(unix)]
#[test]
fn aliases_of_a_build_file_share_one_report() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("build.gradle.kts");
    let alias = directory.path().join("alias.kts");
    std::fs::write(&path, "plugins {}").unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let (path, alias) = (path.to_str().unwrap(), alias.to_str().unwrap());
    let mut workspace = Workspace::new();
    compile_for_java_8(&mut workspace, &[("one", alias), ("two", path)]);
    let all = ModuleWorkingSets::default();
    assert_eq!(
        kinds(reports(&workspace.db, &[path], &all)),
        [(
            PathBuf::from(alias),
            vec![ObsoleteSourceLevel, ObsoleteSourceLevel, ProjectModelStale]
        )]
    );
    for (taken, other) in [(path, alias), (alias, path)] {
        let stale = [PathBuf::from(path)].into();
        let mut descriptors = descriptor_reports(&workspace.db, Rendering::default(), &stale, &all);
        let report = descriptors.take(Path::new(taken)).unwrap();
        assert!(report.sources.iter().any(|d| d.kind == ProjectModelStale));
        assert!(report.sources.iter().any(|d| d.kind == ObsoleteSourceLevel));
        assert!(descriptors.take(Path::new(other)).is_none());
    }
}

/// SPC-0262: a build file that is a source file too, known to the database
/// or only by its URI, holds what goes on it after its own diagnostics, and
/// it isn't left to be reported apart.
#[test]
fn a_source_report_takes_what_goes_on_its_build_file() {
    let mut workspace = Workspace::new();
    let held = workspace.add("/w/build.gradle.kts", "");
    let unheld = workspace.name("/w/settings.gradle.kts");
    let other = workspace.add("/w/Other.kt", "");
    let stale = [
        "/w/build.gradle.kts",
        "/w/settings.gradle.kts",
        "/w/pom.xml",
    ];
    let mut descriptors = descriptor_reports(
        &workspace.db,
        Rendering::default(),
        &stale.map(PathBuf::from).into(),
        &ModuleWorkingSets::default(),
    );
    let mut merged = |file, path: &str| {
        let mut source = report(1);
        descriptors.merge_into_file(&workspace.db, file, &uri(path), &mut source);
        assert_eq!(source.result_id, result_id(&source.items));
        (source.items.len(), source.items[0].code.is_none())
    };
    let expected = [
        (other, "/w/Other.kt", 1),
        // The database's path names a held file, whatever its URI says.
        (held, "/elsewhere/build.gradle.kts", 2),
        (unheld, "/w/settings.gradle.kts", 2),
        (held, "/w/build.gradle.kts", 1),
    ];
    for (file, path, items) in expected {
        assert_eq!(merged(file, path), (items, true), "{path}");
    }
    let mut source = report(0);
    descriptors.merge_into(Path::new("/w/pom.xml"), &mut source);
    assert_eq!(source.sources[0].kind, ProjectModelStale);
    assert_eq!(descriptors.into_reports().count(), 0);

    // With nothing on any build file, a source report stays as it is.
    let mut none = Descriptors::default();
    let mut source = report(1);
    none.merge_into_file(&workspace.db, held, &uri(stale[0]), &mut source);
    none.merge_into(Path::new(stale[0]), &mut source);
    assert_eq!(source.result_id, report(1).result_id);
}
