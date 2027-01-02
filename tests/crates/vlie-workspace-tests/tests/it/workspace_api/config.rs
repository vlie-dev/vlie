// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use vlie_core::TargetVersions;
use vlie_diagnostics::{Category, DiagnosticKind, Severity};
use vlie_project_model::LintSection;
use vlie_project_model::{Config, RuleSetting};
use vlie_salsa::LanguageVersions;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::database_with_validation_count;
use vlie_vfs::Vfs;
use vlie_workspace::{
    ProjectSettings, apply_language_versions, apply_refactor_options, diagnostics_config,
    path_lints, same_settings,
};

#[test]
fn apply_language_versions_overrides_default_only() {
    let mut db = VlieDatabase::new();
    let mut overrides = BTreeMap::new();
    overrides.insert(
        vlie_core::FileId::new(1),
        TargetVersions {
            java: vlie_core::JavaVersion(11),
            ..Default::default()
        },
    );
    db.set_language_versions(LanguageVersions::new(
        &db,
        overrides.clone(),
        TargetVersions::default(),
    ));

    let config = Config {
        schema_version: None,
        daemon_ignored: false,
        folder: None,
        sync: Default::default(),
        project: vlie_project_model::ProjectSection {
            java_version: Some(vlie_core::JavaVersion(17)),
            kotlin_version: None,
        },
        lint: LintSection::default(),
        analysis: vlie_project_model::AnalysisSection::default(),
        compiler: Default::default(),
        extensions: vlie_project_model::ExtensionsSection::default(),
        starlark: vlie_project_model::StarlarkSection::default(),
        format: vlie_project_model::FormatSection::default(),
        refactor: vlie_project_model::RefactorSection::default(),
    };
    apply_language_versions(&mut db, &config);

    let lv = db.language_versions().unwrap();
    assert_eq!(lv.default(&db).java, vlie_core::JavaVersion(17));
    assert_eq!(lv.default(&db).kotlin, vlie_core::KotlinVersion::LATEST);
    // Per-module override is untouched.
    assert_eq!(
        lv.resolve(&db, vlie_core::FileId::new(1)).java,
        vlie_core::JavaVersion(11)
    );
}

/// REQ-3311, issue #550: a bootstrapped file that detected no build-tool
/// version (the common case: a plain directory, or a module with no
/// declared `sourceCompatibility`) must still read the `.vlie.toml`
/// `[project]` default `apply_language_versions` sets, applied after
/// `bootstrap_workspace` as the real `vlie check` path does.
#[test]
fn apply_language_versions_default_reaches_a_file_bootstrap_detected_no_version_for() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = vlie_vfs::Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    let file_id = report.files_indexed[0];

    let config = Config {
        schema_version: None,
        daemon_ignored: false,
        folder: None,
        sync: Default::default(),
        project: vlie_project_model::ProjectSection {
            java_version: Some(vlie_core::JavaVersion(11)),
            kotlin_version: None,
        },
        lint: LintSection::default(),
        analysis: vlie_project_model::AnalysisSection::default(),
        compiler: Default::default(),
        extensions: vlie_project_model::ExtensionsSection::default(),
        starlark: vlie_project_model::StarlarkSection::default(),
        format: vlie_project_model::FormatSection::default(),
        refactor: vlie_project_model::RefactorSection::default(),
    };
    apply_language_versions(&mut db, &config);

    let lv = db.language_versions().unwrap();
    assert_eq!(
        lv.resolve(&db, file_id).java,
        vlie_core::JavaVersion(11),
        "[project] java_version must reach a file with no detected build-tool version"
    );
}

#[test]
fn apply_language_versions_defaults_when_unset() {
    let mut db = VlieDatabase::new();
    let config = Config::default();
    apply_language_versions(&mut db, &config);

    let lv = db.language_versions().unwrap();
    assert_eq!(lv.default(&db), TargetVersions::default());
}

#[test]
fn rename_options_reload_and_reset() {
    let mut db = VlieDatabase::new();
    let config = vlie_project_model::parse(
        "[refactor.rename]\nrename_accessors = false\nrename_in_strings_and_comments = true",
        std::path::Path::new(".vlie.toml"),
    )
    .unwrap();
    apply_refactor_options(&mut db, &config);
    assert!(!db.rename_options().rename_accessors);
    assert!(db.rename_options().rename_in_strings_and_comments);
    apply_refactor_options(&mut db, &Config::default());
    assert_eq!(db.rename_options(), Default::default());
}

#[test]
fn extract_local_options_reload_and_reset() {
    let mut db = VlieDatabase::new();
    let config = vlie_project_model::parse(
        "[refactor.extract_local_variable]\nreplace_all_occurrences = true\ndeclare_final = false\nuse_var = false",
        std::path::Path::new(".vlie.toml"),
    ).unwrap();
    apply_refactor_options(&mut db, &config);
    assert!(db.extract_local_options().replace_all_occurrences);
    assert!(!db.extract_local_options().declare_final);
    assert!(!db.extract_local_options().use_var);
    apply_refactor_options(&mut db, &Config::default());
    assert_eq!(db.extract_local_options(), Default::default());
}

/// REQ-9950: a configuration applied after another replaces its
/// default, so a version the first set and the second doesn't is gone.
#[test]
fn apply_language_versions_replaces_an_earlier_configuration() {
    let mut db = VlieDatabase::new();
    let mut first = Config::default();
    first.project.java_version = Some(vlie_core::JavaVersion(11));
    apply_language_versions(&mut db, &first);
    apply_language_versions(&mut db, &Config::default());

    let lv = db.language_versions().unwrap();
    assert_eq!(lv.default(&db), TargetVersions::default());
}

#[test]
fn diagnostics_config_translates_off_and_severity_settings() {
    let db = VlieDatabase::new();
    let mut config = Config::default();
    config
        .lint
        .rules
        .insert("K19008".to_string(), RuleSetting::Off);
    config
        .lint
        .categories
        .insert(Category::Nullability, RuleSetting::Severity(Severity::Hint));

    let diag_config = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    let resolve =
        |kind: DiagnosticKind| diag_config.resolve_severity(&db, kind, kind.default_severity());
    assert!(resolve(DiagnosticKind::KDuplicateLabel).is_none());

    let resolved = resolve(DiagnosticKind::KNullableTypeMultiple);
    assert_eq!(resolved, Some(Severity::Hint));
}

/// `[lint].generated` reaches the diagnostics configuration, off unless
/// the file turns it on, and a hard error is reported either way.
#[test]
fn diagnostics_config_carries_the_generated_lint_setting() {
    use vlie_diagnostics::SourceOrigin::Generated;
    let db = VlieDatabase::new();
    let lint = DiagnosticKind::KNullableTypeMultiple;
    let hard = DiagnosticKind::TypeMismatch;
    let mut config = Config::default();
    for (generated, expected) in [(None, None), (Some(false), None), (Some(true), Some(true))] {
        config.lint.generated = generated;
        let diag_config = diagnostics_config(&db, &config, Path::new("/w"), None, None);
        let resolve = |kind: DiagnosticKind| {
            diag_config
                .project_wide()
                .resolve(&db, kind, kind.default_severity(), Generated)
        };
        assert_eq!(diag_config.lint_generated(&db), generated.unwrap_or(false));
        assert_eq!(resolve(lint), expected.map(|_| lint.default_severity()));
        assert_eq!(resolve(hard), Some(Severity::Error));
    }
}

/// A `[lint.rules]` level re-enables one code in a theme that
/// `[lint.categories]` turns off, and the check still runs.
#[test]
fn diagnostics_config_rule_entry_outranks_disabled_category() {
    let db = VlieDatabase::new();
    let kind = DiagnosticKind::KNullableTypeMultiple;
    let base = kind.default_severity();
    let mut config = Config::default();
    config
        .lint
        .categories
        .insert(Category::Nullability, RuleSetting::Off);
    let off = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    assert!(
        !off.project_wide()
            .runs(&db, kind, base, Default::default, || true)
    );

    config.lint.rules.insert(
        kind.code().to_string(),
        RuleSetting::Severity(Severity::Warning),
    );
    let on = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    assert_eq!(
        on.resolve_severity(&db, kind, base),
        Some(Severity::Warning)
    );
    assert!(
        on.project_wide()
            .runs(&db, kind, base, Default::default, || true)
    );
}

#[test]
fn diagnostics_config_applies_group_overrides_and_rule_precedence() {
    let db = VlieDatabase::new();
    let mut config = Config::default();
    let unused = vlie_diagnostics::DiagnosticGroup::parse("unused").unwrap();
    let java_unused = vlie_diagnostics::DiagnosticGroup::parse("java/unused").unwrap();

    // Turning a group off disables its default-on members.
    config.lint.groups.insert(unused, RuleSetting::Off);
    let off = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    assert!(
        off.resolve_severity(
            &db,
            DiagnosticKind::UnusedImport,
            DiagnosticKind::UnusedImport.default_severity()
        )
        .is_none()
    );
    assert!(!off.project_wide().runs(
        &db,
        DiagnosticKind::UnusedImport,
        DiagnosticKind::UnusedImport.default_severity(),
        Default::default,
        || true,
    ));

    // A language-scoped group level re-enables default-off Java members.
    config
        .lint
        .groups
        .insert(java_unused, RuleSetting::Severity(Severity::Warning));
    let java_on = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    let default_off = DiagnosticKind::UnusedLocalVariable;
    assert_eq!(
        java_on.resolve_severity(&db, default_off, default_off.default_severity()),
        Some(Severity::Warning)
    );
    assert!(java_on.project_wide().runs(
        &db,
        default_off,
        default_off.default_severity(),
        Default::default,
        || false,
    ));
    assert!(
        java_on
            .resolve_severity(
                &db,
                DiagnosticKind::KUnusedImport,
                DiagnosticKind::KUnusedImport.default_severity()
            )
            .is_none()
    );

    // `[lint.rules]` re-enables a single code inside a disabled group.
    config.lint.groups.remove(&java_unused);
    config.lint.rules.insert(
        DiagnosticKind::UnusedImport.code().to_string(),
        RuleSetting::Severity(Severity::Error),
    );
    let rule_override = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    assert_eq!(
        rule_override.resolve_severity(
            &db,
            DiagnosticKind::UnusedImport,
            DiagnosticKind::UnusedImport.default_severity()
        ),
        Some(Severity::Error)
    );
}

/// `[lint].exclude` and `[[lint.overrides]]` reach the configuration with
/// globs relative to the folder of the `.vlie.toml`, which may lie above
/// the project, through a symlink too.
#[test]
fn path_lints_are_relative_to_the_configuration_folder() {
    use vlie_diagnostics::PathSettings;
    let tmp = tempfile::TempDir::new().unwrap();
    let app = tmp.path().join("real/app");
    std::fs::create_dir_all(&app).unwrap();
    let text = concat!(
        "[lint]\nexclude = [\"app/gen/**\"]\n",
        "[[lint.overrides]]\nfiles = [\"app/src/test/**\"]\n",
        "[lint.overrides.rules]\nJ50001 = \"off\"\nK12012 = \"hint\"\n",
        "[lint.overrides.categories]\nnullability = \"off\"\n",
        "[lint.overrides.groups]\nstyle = \"off\"\n",
    );
    let check = |project: &Path| {
        let config = vlie_project_model::load_from(project).unwrap();
        let lints = path_lints(&config, project);
        let at = |file: &str| {
            let path = Vfs::canonical_path(&app.join(file));
            lints.settings_for(&vlie_core::logical_path(&path))
        };
        assert_eq!(at("gen/A.java"), PathSettings::Excluded);
        assert_eq!(at("src/main/A.java"), PathSettings::Unmatched);
        let PathSettings::Overridden(entries) = at("src/test/A.java") else {
            panic!("the entry matches");
        };
        let style = vlie_diagnostics::DiagnosticGroup::parse("style").unwrap();
        assert_eq!(entries[0].rules["J50001"], None);
        assert_eq!(entries[0].rules["K12012"], Some(Severity::Hint));
        assert_eq!(entries[0].categories[&Category::Nullability], None);
        assert_eq!(entries[0].groups[&style], None);
    };
    std::fs::write(tmp.path().join("real/.vlie.toml"), text).unwrap();
    check(&app);
    #[cfg(unix)]
    {
        std::fs::remove_file(tmp.path().join("real/.vlie.toml")).unwrap();
        let linked = tmp.path().join("linked");
        std::fs::create_dir(&linked).unwrap();
        std::os::unix::fs::symlink(&app, linked.join("app")).unwrap();
        std::fs::write(linked.join(".vlie.toml"), text).unwrap();
        check(&linked.join("app"));
    }
}

/// REQ-6222: a configuration above a linked project has the same globs by
/// each of its paths, and they match the project's files.
#[cfg(unix)]
#[test]
fn path_lints_find_the_configuration_folder_by_any_of_its_names() {
    use vlie_diagnostics::PathSettings;
    let tmp = tempfile::TempDir::new().unwrap();
    let link = |to: &Path, at: &Path| std::os::unix::fs::symlink(to, at).unwrap();
    let project = tmp.path().join("real/project");
    let links = tmp.path().join("links");
    let alias = tmp.path().join("alias");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(links.join("nested")).unwrap();
    link(&project, &links.join("project"));
    link(&project, &links.join("nested/project"));
    link(&links, &alias);
    let text = "[lint]\nexclude = [\"project/gen/**\", \"nested/project/out/**\"]\n";
    std::fs::write(links.join(".vlie.toml"), text).unwrap();

    for (below, excluded, checked) in [
        ("project", "gen/A.java", "out/A.java"),
        ("nested/project", "out/A.java", "gen/A.java"),
    ] {
        let mut given = Vec::new();
        for named in [&links, &alias] {
            for loaded in [&links, &alias, &links.canonicalize().unwrap()] {
                let config = vlie_project_model::load(&loaded.join(".vlie.toml")).unwrap();
                let project_dir = named.join(below);
                let lints = path_lints(&config, &project_dir);
                let at = |file: &str| {
                    let path = Vfs::canonical_path(&project.join(file));
                    lints.settings_for(&vlie_core::logical_path(&path))
                };
                assert_eq!(at(excluded), PathSettings::Excluded, "{below} {named:?}");
                assert_eq!(at(checked), PathSettings::Unmatched, "{below} {named:?}");
                given.push(ProjectSettings::new(&config, &project_dir));
            }
        }
        assert!(given.iter().all(|settings| *settings == given[0]));
    }
}

/// REQ-6222: two paths of one configuration file give the same settings,
/// and equal files of two folders do not, since globs are relative to the
/// folder.
#[test]
fn settings_are_the_same_by_folder_and_not_by_its_spelling() {
    let tmp = tempfile::TempDir::new().unwrap();
    let load = |folder: &Path| vlie_project_model::load_from(folder).unwrap();
    let (app, other) = (tmp.path().join("app"), tmp.path().join("other"));
    for folder in [&app, &other] {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(
            folder.join(".vlie.toml"),
            "[lint]\nexclude = [\"gen/**\"]\n",
        )
        .unwrap();
    }
    #[cfg(unix)]
    let named = {
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&app, &link).unwrap();
        link
    };
    #[cfg(not(unix))]
    let named = app.clone();
    let canonical = load(&app.canonicalize().unwrap());
    assert_ne!(load(&named), canonical);
    assert!(same_settings(&load(&named), &canonical));
    assert!(!same_settings(&load(&other), &canonical));
    assert!(!same_settings(&Config::default(), &canonical));
    std::fs::write(app.join(".vlie.toml"), "[lint]\nexclude = []\n").unwrap();
    assert!(!same_settings(&load(&named), &canonical));
}

#[test]
fn diagnostics_config_applies_global_tier() {
    let db = VlieDatabase::new();
    let mut config = Config::default();
    config.lint.enabled = Some(false);

    let diag_config = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    let resolve =
        |kind: DiagnosticKind| diag_config.resolve_severity(&db, kind, kind.default_severity());
    assert!(resolve(DiagnosticKind::KPlatformTypeCoercion).is_none());
    // Non-configurable codes ignore the global tier too.
    assert_eq!(resolve(DiagnosticKind::TypeMismatch), Some(Severity::Error));
}

#[test]
fn diagnostics_config_copies_rule_params() {
    let mut db = VlieDatabase::new();
    let config = vlie_project_model::parse(
        r#"
        [lint.rules."my-ext/R001"]
        level = "warning"
        pattern = "^[A-Z]+$"
        max = 80
        strict = true
        order = ["public", "static"]

        [lint.rules."my-ext/R002"]
        enabled_flag = false
        "#,
        std::path::Path::new(".vlie.toml"),
    )
    .unwrap();

    let diag_config = diagnostics_config(&db, &config, Path::new("/w"), None, None);
    db.set_diagnostics_config(diag_config);

    assert_eq!(
        diag_config.severity_overrides(&db).get("my-ext/R001"),
        Some(&Severity::Warning)
    );
    assert!(
        !diag_config
            .severity_overrides(&db)
            .contains_key("my-ext/R002")
    );

    let r1 = vlie_salsa::rule_params_for_code(&db, vlie_core::FileId::new(0), "my-ext/R001");
    assert_eq!(r1.get_str("pattern"), Some("^[A-Z]+$"));
    assert_eq!(r1.get_int("max"), Some(80));
    assert_eq!(r1.get_bool("strict"), Some(true));
    assert_eq!(
        r1.get_list("order"),
        Some(
            &[
                smol_str::SmolStr::new("public"),
                smol_str::SmolStr::new("static")
            ][..]
        )
    );
    let r2 = vlie_salsa::rule_params_for_code(&db, vlie_core::FileId::new(0), "my-ext/R002");
    assert_eq!(r2.get_bool("enabled_flag"), Some(false));
}

#[test]
fn diagnostics_config_carries_baseline() {
    let root = tempfile::tempdir().unwrap();
    let report = root.path().join("baseline.jsonl");
    std::fs::write(
        &report,
        "{\"file\":\"A.java\",\"code\":\"J08001\",\"message\":\"bad\"}\n",
    )
    .unwrap();
    let loaded = Arc::new(vlie_workspace::read_baseline(&report, root.path()).unwrap());

    let db = VlieDatabase::new();
    let diag_config = diagnostics_config(
        &db,
        &Config::default(),
        Path::new("/w"),
        None,
        Some(loaded.clone()),
    );
    assert_eq!(diag_config.baseline(&db), Some(loaded));

    let empty = diagnostics_config(&db, &Config::default(), Path::new("/w"), None, None);
    assert_eq!(empty.baseline(&db), None);
}

#[test]
fn diagnostics_config_is_medium_and_language_versions_is_high_durability() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_salsa::Durability;

    #[salsa::tracked(returns(copy))]
    fn read_lv_inner(db: &dyn vlie_salsa::Db) -> usize {
        let lv = db.language_versions().unwrap();
        let _ = lv.overrides(db);
        let _ = lv.default(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_lv(db: &dyn vlie_salsa::Db) -> usize {
        read_lv_inner(db)
    }

    #[salsa::tracked(returns(copy))]
    fn read_dc_inner(db: &dyn vlie_salsa::Db) -> usize {
        let dc = db.diagnostics_configs()[0].1;
        let _ = dc.disabled_rules(db);
        let _ = dc.disabled_categories(db);
        let _ = dc.severity_overrides(db);
        let _ = dc.category_overrides(db);
        let _ = dc.lint_enabled(db);
        let _ = dc.lint_default_severity(db);
        let _ = dc.min_severity(db);
        let _ = dc.lint_generated(db);
        let _ = dc.rule_params(db);
        let _ = dc.group_overrides(db);
        let _ = dc.path_lints(db);
        let _ = dc.baseline(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_dc(db: &dyn vlie_salsa::Db) -> usize {
        read_dc_inner(db)
    }

    let validations = Arc::new(AtomicUsize::new(0));
    let mut db = database_with_validation_count(validations.clone());
    apply_language_versions(&mut db, &Config::default());
    let dc = diagnostics_config(&db, &Config::default(), Path::new("/w"), None, None);
    db.set_diagnostics_config(dc);

    assert_eq!(read_lv(&db), 1);
    assert_eq!(read_dc(&db), 1);

    // LOW write: both HIGH LanguageVersions and MEDIUM DiagnosticsConfig take the fast path.
    salsa::Database::synthetic_write(&mut db, Durability::LOW);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_lv(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        1,
        "LanguageVersions must take the fast path after a LOW write"
    );
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_dc(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        1,
        "DiagnosticsConfig must take the fast path after a LOW write"
    );

    // MEDIUM write: HIGH LanguageVersions stays on fast path (delta == 1),
    // while MEDIUM DiagnosticsConfig revalidates its inner query (delta == 2).
    salsa::Database::synthetic_write(&mut db, Durability::MEDIUM);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_lv(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        1,
        "LanguageVersions must stay HIGH durability across MEDIUM writes"
    );
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_dc(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        2,
        "DiagnosticsConfig must be MEDIUM durability and revalidate after a MEDIUM write"
    );

    // HIGH write revalidates HIGH LanguageVersions (delta == 2), confirming the probe.
    salsa::Database::synthetic_write(&mut db, Durability::HIGH);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_lv(&db), 1);
    assert_eq!(validations.load(Ordering::Relaxed) - before, 2);

    // Re-applying an identical Config must not bump the HIGH durability revision.
    let before = validations.load(Ordering::Relaxed);
    apply_language_versions(&mut db, &Config::default());
    assert_eq!(read_lv(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        0,
        "unchanged apply_language_versions must not invalidate HIGH queries"
    );
}
