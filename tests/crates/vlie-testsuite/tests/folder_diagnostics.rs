// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Folder-scoped diagnostic gates. This binary holds one test because check
//! execution counters are process-wide.

use vlie_test_support as _;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use vlie_core::{JavaVersion, Language, TargetVersions};
use vlie_diagnostics::{DiagnosticGroup, DiagnosticKind, Tier};
use vlie_runtime::counters::check_executions;
use vlie_salsa::{
    CheckedFiles, CompilerOptions, DiagnosticsConfig, LanguageVersions, ModuleAssignments,
    VlieDatabase,
};
use vlie_test_mocks::TestDb;

/// REQ-9944, REQ-3915: a disabled Java or Kotlin check runs zero times in
/// its own folder, even when enabled in another. Updating a folder on a
/// warm database and rebuilding both preserve the per-file decisions.
#[test]
fn folder_configuration_controls_stage_execution_and_survives_rebuild() {
    let mut db = TestDb::new();
    let mut files = Vec::new();
    let java = DiagnosticKind::UnusedImport;
    let kotlin = DiagnosticKind::KNullableTypeMultiple;
    let compilation = DiagnosticKind::ObsoleteSourceLevel;
    let modules = ["first", "second", "nested"];
    let roots = ["/first", "/second", "/first/nested"];
    for (root, module) in roots.into_iter().zip(modules) {
        let (_, java_id) = db.add_file_at(
            &format!("{root}/User.java"),
            &format!("import helpers.Helper; class User{module} {{}}"),
            Language::Java,
        );
        let (_, kotlin_id) = db.add_file_at(
            &format!("{root}/Source.kt"),
            &format!("class Type{module}\nfun f{module}(a: Type{module}??) {{}}"),
            Language::Kotlin,
        );
        files.push((java_id, kotlin_id));
    }
    let (_, outside) = db.add_file_at(
        "/second-neighbor/Outside.java",
        "import helpers.Helper; class Outside {}",
        Language::Java,
    );
    db.add_file_at(
        "/first/helpers/Helper.java",
        "package helpers; public class Helper {}",
        Language::Java,
    );
    db.seal_workspace();

    let assignments = ModuleAssignments::new(
        db.db(),
        files
            .iter()
            .zip(modules)
            .flat_map(|(&(java, kotlin), module)| {
                [
                    (java, module.into()),
                    (kotlin, format!("descriptorless-{module}").into()),
                ]
            })
            .collect(),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    let options = CompilerOptions::new(
        db.db(),
        modules
            .into_iter()
            .map(|module| (module.into(), Arc::default()))
            .collect(),
        BTreeMap::new(),
        Arc::default(),
        modules
            .into_iter()
            .zip(roots)
            .map(|(module, root)| (module.into(), PathBuf::from(root).join("pom.xml")))
            .collect(),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(options);
    let versions = LanguageVersions::new(
        db.db(),
        BTreeMap::new(),
        TargetVersions {
            java: JavaVersion(8),
            ..TargetVersions::default()
        },
    );
    db.db_mut().set_language_versions(versions);
    let config = |db: &VlieDatabase, disabled: bool| {
        let disabled = if disabled {
            [java, kotlin, compilation]
                .into_iter()
                .map(|kind| kind.code().to_owned())
                .collect()
        } else {
            BTreeSet::new()
        };
        DiagnosticsConfig::new(
            db,
            disabled,
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
    };
    let on = config(db.db(), false);
    let off = config(db.db(), true);
    db.db_mut().set_diagnostics_configs(vec![
        (roots[0].into(), on),
        (roots[1].into(), off),
        (roots[2].into(), off),
    ]);

    // A module without a descriptor has the configuration of the folder its
    // files are in, and so do files no project model names a compilation of.
    for (index, module) in modules.into_iter().enumerate() {
        let level = (index == 0).then(|| compilation.default_severity());
        let descriptorless = format!("descriptorless-{module}").into();
        assert_eq!(
            vlie_salsa::compilation_level_by(
                db.db(),
                CheckedFiles::Module(&descriptorless),
                compilation,
                || true
            ),
            level
        );
        assert_eq!(
            vlie_salsa::compilation_level(
                db.db(),
                CheckedFiles::Files(&[files[index].0]),
                compilation,
                &vlie_salsa::JavacOptions::default(),
                &TargetVersions::default(),
            ),
            level
        );
    }

    let analyze = |db: &VlieDatabase, file, kind, expected| {
        let before = check_executions(kind);
        let source = db.lookup_file(file).unwrap();
        let diagnostics = vlie_analysis::all_diagnostics(db, source);
        assert_eq!(
            diagnostics.iter().filter(|d| d.kind == kind).count(),
            expected,
            "{file:?} {kind:?}"
        );
        assert_eq!(
            check_executions(kind) - before,
            expected as u64,
            "{file:?} {kind:?} executions"
        );
    };
    for (index, &(java_id, kotlin_id)) in files.iter().enumerate() {
        analyze(db.db(), java_id, java, usize::from(index == 0));
        analyze(db.db(), kotlin_id, kotlin, usize::from(index == 0));
    }
    analyze(db.db(), outside, java, 1);

    let compilation_reports = |db: &VlieDatabase| {
        vlie_analysis::compilation_diagnostics(db)
            .iter()
            .filter(|d| d.diagnostic.kind == compilation)
            .filter_map(|d| d.module.clone())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(compilation_reports(db.db()), ["first".into()].into());
    db.db_mut().set_diagnostics_configs(vec![
        (roots[0].into(), on),
        (roots[1].into(), on),
        (roots[2].into(), off),
    ]);
    analyze(db.db(), files[1].0, java, 1);
    analyze(db.db(), files[1].1, kotlin, 1);
    // The first folder's warmed gates retain their memoized results.
    for (file, kind) in [(files[0].0, java), (files[0].1, kotlin)] {
        let before = check_executions(kind);
        assert!(
            vlie_analysis::all_diagnostics(db.db(), db.db().lookup_file(file).unwrap())
                .iter()
                .any(|d| d.kind == kind)
        );
        assert_eq!(check_executions(kind), before, "unaffected {kind:?} reran");
    }
    assert_eq!(
        compilation_reports(db.db()),
        ["first".into(), "second".into()].into()
    );

    // The logical path uses slash separators even for a Windows verbatim
    // path; folder selection must use the same representation.
    let (_, windows) = db.add_file_at(
        r"\\?\C:/projects/nested/Windows.java",
        "import helpers.Helper; class Windows {}",
        Language::Java,
    );
    db.seal_workspace();
    let mut configs = db.db().diagnostics_configs().to_vec();
    configs.push((r"\\?\C:/projects".into(), on));
    configs.push((r"\\?\C:/projects/nested".into(), off));
    // Two client folder paths can refer to the same canonical folder.
    configs.push((roots[0].into(), off));
    db.db_mut().set_diagnostics_configs(configs);
    assert!(!vlie_salsa::check_enabled(db.db(), windows, java));
    assert!(vlie_salsa::check_enabled(db.db(), files[0].0, java));

    let rebuilt = db.db().rebuild_into(VlieDatabase::new());
    for (index, &(java_id, kotlin_id)) in files.iter().enumerate() {
        analyze(&rebuilt, java_id, java, usize::from(index != 2));
        analyze(&rebuilt, kotlin_id, kotlin, usize::from(index != 2));
    }
    analyze(&rebuilt, outside, java, 1);
    assert_eq!(
        compilation_reports(&rebuilt),
        ["first".into(), "second".into()].into()
    );

    // A `[lint.groups]` disable also survives `rebuild_into` with zero executions.
    let unused_group = DiagnosticGroup::Tier {
        tier: Tier::Unused,
        language: None,
    };
    let group_off = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .group_overrides(BTreeMap::from([(unused_group, None)]))
    .new(db.db());
    db.db_mut().set_diagnostics_configs(vec![
        (roots[0].into(), on),
        (roots[1].into(), group_off),
        (roots[2].into(), off),
    ]);
    let rebuilt_group = db.db().rebuild_into(VlieDatabase::new());
    analyze(&rebuilt_group, files[0].0, java, 1);
    analyze(&rebuilt_group, files[1].0, java, 0);
}
