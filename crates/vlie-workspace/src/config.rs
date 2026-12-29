// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Applies a parsed `.vlie.toml` ([`vlie_project::Config`]) to the Salsa
//! workspace: turns `[project]` into a [`LanguageVersions`] default override
//! and `[lint]` into a [`DiagnosticsConfig`].
//!
//! Parsing is Salsa-free (`vlie_project::config`); this module is the
//! Salsa-aware "application" half of the split documented in
//! `project/specs/SPC-0770-vlie-toml-configuration.md`.
//! Call after [`crate::bootstrap_workspace`] — it needs the per-module
//! `LanguageVersions::overrides` that bootstrap already populated.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vlie_common::TargetVersions;
use vlie_project::{Config, RuleSetting};
use vlie_salsa::{Baseline, Db, DiagnosticsConfig, LanguageVersions};

/// Overrides `db`'s [`LanguageVersions`] default with `config`'s
/// `[project].java_version`/`kotlin_version`, preserving whatever per-module
/// overrides bootstrap already recorded. A field `config` left unset takes
/// the built-in default for that language, not the one in force, so applying
/// a changed configuration drops a version the old one set (REQ-9950).
pub fn apply_language_versions<D: Db>(db: &mut D, config: &Config) {
    let (overrides, default, detected) = match db.language_versions() {
        Some(lv) => (
            lv.overrides(db).clone(),
            lv.default(db),
            lv.detected_compiler(db),
        ),
        None => (BTreeMap::new(), TargetVersions::default(), None),
    };
    let built_in = TargetVersions::default();
    let java = config.project.java_version.unwrap_or(built_in.java);
    let detected = detected.unwrap_or(default.java_compiler);
    let default = TargetVersions {
        java,
        kotlin: config.project.kotlin_version.unwrap_or(built_in.kotlin),
        java_preview: default.java_preview,
        java_force_preview: default.java_force_preview,
        java_release: default.java_release,
        java_compiler: detected.max(java),
        kotlin_features: default.kotlin_features,
    };
    db.set_language_versions(
        LanguageVersions::builder(overrides, default)
            .detected_compiler(Some(detected))
            .durability(vlie_salsa::Durability::HIGH)
            .new(db),
    );
}

/// Apply workspace-wide refactoring options.
pub fn apply_refactor_options<D: Db>(db: &mut D, config: &Config) {
    db.set_rename_options(config.refactor.rename.options());
    db.set_extract_local_options(config.refactor.extract_local_variable.options());
}

/// Builds a [`DiagnosticsConfig`] from `config`'s `[lint]` table.
///
/// `[lint.rules]`/`[lint.categories]` entries set to `"off"` become
/// `disabled_rules`/`disabled_categories`; entries set to a severity become
/// `severity_overrides`/`category_overrides`. `[lint.groups]` entries become
/// `group_overrides` (`None` for `"off"`, `Some(severity)` for a level).
/// Callers pass `min_severity`, the command line's `--min-severity` floor,
/// and `baseline`, the loaded baseline matcher from `[lint].baseline` or
/// `--baseline`.
pub fn diagnostics_config<D: Db>(
    db: &D,
    config: &Config,
    min_severity: Option<vlie_common::Severity>,
    baseline: Option<Arc<Baseline>>,
) -> DiagnosticsConfig {
    let mut disabled_rules = BTreeSet::new();
    let mut severity_overrides = BTreeMap::new();
    for (code, setting) in &config.lint.rules {
        match setting {
            RuleSetting::Off => {
                disabled_rules.insert(code.clone());
            }
            RuleSetting::Severity(severity) => {
                severity_overrides.insert(code.clone(), *severity);
            }
        }
    }

    let mut disabled_categories = BTreeSet::new();
    let mut category_overrides = BTreeMap::new();
    for (category, setting) in &config.lint.categories {
        match setting {
            RuleSetting::Off => {
                disabled_categories.insert(category.clone());
            }
            RuleSetting::Severity(severity) => {
                category_overrides.insert(category.clone(), *severity);
            }
        }
    }

    let group_overrides = config
        .lint
        .groups
        .iter()
        .map(|(&group, &setting)| {
            let value = match setting {
                RuleSetting::Off => None,
                RuleSetting::Severity(severity) => Some(severity),
            };
            (group, value)
        })
        .collect();

    DiagnosticsConfig::builder(
        disabled_rules,
        disabled_categories,
        severity_overrides,
        category_overrides,
        config
            .lint
            .enabled
            .unwrap_or(vlie_common::config_defaults::LINT_ENABLED),
        config.lint.severity,
        min_severity,
    )
    .lint_generated(
        config
            .lint
            .generated
            .unwrap_or(vlie_common::config_defaults::LINT_GENERATED),
    )
    .rule_params(config.lint.rule_params.clone())
    .group_overrides(group_overrides)
    .baseline(baseline)
    .durability(vlie_salsa::Durability::MEDIUM)
    .new(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_common::{Category, DiagnosticKind, Severity};
    use vlie_project::LintSection;
    use vlie_salsa::VlieDatabase;

    #[test]
    fn apply_language_versions_overrides_default_only() {
        let mut db = VlieDatabase::new();
        let mut overrides = BTreeMap::new();
        overrides.insert(
            vlie_common::FileId::new(1),
            TargetVersions {
                java: vlie_common::JavaVersion(11),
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
            sync: Default::default(),
            project: vlie_project::ProjectSection {
                java_version: Some(vlie_common::JavaVersion(17)),
                kotlin_version: None,
            },
            lint: LintSection::default(),
            analysis: vlie_project::AnalysisSection::default(),
            compiler: Default::default(),
            extensions: vlie_project::ExtensionsSection::default(),
            starlark: vlie_project::StarlarkSection::default(),
            format: vlie_project::FormatSection::default(),
            refactor: vlie_project::RefactorSection::default(),
        };
        apply_language_versions(&mut db, &config);

        let lv = db.language_versions().unwrap();
        assert_eq!(lv.default(&db).java, vlie_common::JavaVersion(17));
        assert_eq!(lv.default(&db).kotlin, vlie_common::KotlinVersion::LATEST);
        // Per-module override is untouched.
        assert_eq!(
            lv.resolve(&db, vlie_common::FileId::new(1)).java,
            vlie_common::JavaVersion(11)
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
        let report = crate::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
        let file_id = report.files_indexed[0];

        let config = Config {
            schema_version: None,
            daemon_ignored: false,
            sync: Default::default(),
            project: vlie_project::ProjectSection {
                java_version: Some(vlie_common::JavaVersion(11)),
                kotlin_version: None,
            },
            lint: LintSection::default(),
            analysis: vlie_project::AnalysisSection::default(),
            compiler: Default::default(),
            extensions: vlie_project::ExtensionsSection::default(),
            starlark: vlie_project::StarlarkSection::default(),
            format: vlie_project::FormatSection::default(),
            refactor: vlie_project::RefactorSection::default(),
        };
        apply_language_versions(&mut db, &config);

        let lv = db.language_versions().unwrap();
        assert_eq!(
            lv.resolve(&db, file_id).java,
            vlie_common::JavaVersion(11),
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
        let config = vlie_project::parse(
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
        let config = vlie_project::parse(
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
        first.project.java_version = Some(vlie_common::JavaVersion(11));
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

        let diag_config = diagnostics_config(&db, &config, None, None);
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
        use vlie_common::SourceOrigin::Generated;
        let db = VlieDatabase::new();
        let lint = DiagnosticKind::KNullableTypeMultiple;
        let hard = DiagnosticKind::TypeMismatch;
        let mut config = Config::default();
        for (generated, expected) in [(None, None), (Some(false), None), (Some(true), Some(true))] {
            config.lint.generated = generated;
            let diag_config = diagnostics_config(&db, &config, None, None);
            let resolve = |kind: DiagnosticKind| {
                diag_config.resolve_severity_in(&db, kind, kind.default_severity(), Generated)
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
        let off = diagnostics_config(&db, &config, None, None);
        assert!(!off.runs(&db, kind, base, Default::default, || true));

        config.lint.rules.insert(
            kind.code().to_string(),
            RuleSetting::Severity(Severity::Warning),
        );
        let on = diagnostics_config(&db, &config, None, None);
        assert_eq!(
            on.resolve_severity(&db, kind, base),
            Some(Severity::Warning)
        );
        assert!(on.runs(&db, kind, base, Default::default, || true));
    }

    #[test]
    fn diagnostics_config_applies_group_overrides_and_rule_precedence() {
        let db = VlieDatabase::new();
        let mut config = Config::default();
        let unused = vlie_common::DiagnosticGroup::parse("unused").unwrap();
        let java_unused = vlie_common::DiagnosticGroup::parse("java/unused").unwrap();

        // Turning a group off disables its default-on members.
        config.lint.groups.insert(unused, RuleSetting::Off);
        let off = diagnostics_config(&db, &config, None, None);
        assert!(
            off.resolve_severity(
                &db,
                DiagnosticKind::UnusedImport,
                DiagnosticKind::UnusedImport.default_severity()
            )
            .is_none()
        );
        assert!(!off.runs(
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
        let java_on = diagnostics_config(&db, &config, None, None);
        let default_off = DiagnosticKind::UnusedLocalVariable;
        assert_eq!(
            java_on.resolve_severity(&db, default_off, default_off.default_severity()),
            Some(Severity::Warning)
        );
        assert!(java_on.runs(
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
        let rule_override = diagnostics_config(&db, &config, None, None);
        assert_eq!(
            rule_override.resolve_severity(
                &db,
                DiagnosticKind::UnusedImport,
                DiagnosticKind::UnusedImport.default_severity()
            ),
            Some(Severity::Error)
        );
    }

    #[test]
    fn diagnostics_config_applies_global_tier() {
        let db = VlieDatabase::new();
        let mut config = Config::default();
        config.lint.enabled = Some(false);

        let diag_config = diagnostics_config(&db, &config, None, None);
        let resolve =
            |kind: DiagnosticKind| diag_config.resolve_severity(&db, kind, kind.default_severity());
        assert!(resolve(DiagnosticKind::KPlatformTypeCoercion).is_none());
        // Non-configurable codes ignore the global tier too.
        assert_eq!(resolve(DiagnosticKind::TypeMismatch), Some(Severity::Error));
    }

    #[test]
    fn diagnostics_config_copies_rule_params() {
        let mut db = VlieDatabase::new();
        let config = vlie_project::parse(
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

        let diag_config = diagnostics_config(&db, &config, None, None);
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

        let r1 = vlie_salsa::rule_params_for_code(&db, vlie_common::FileId::new(0), "my-ext/R001");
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
        let r2 = vlie_salsa::rule_params_for_code(&db, vlie_common::FileId::new(0), "my-ext/R002");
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
        let loaded = Arc::new(crate::read_baseline(&report, root.path()).unwrap());

        let db = VlieDatabase::new();
        let diag_config = diagnostics_config(&db, &Config::default(), None, Some(loaded.clone()));
        assert_eq!(diag_config.baseline(&db), Some(loaded));

        let empty = diagnostics_config(&db, &Config::default(), None, None);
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
            let _ = dc.baseline(db);
            1
        }
        #[salsa::tracked(returns(copy))]
        fn read_dc(db: &dyn vlie_salsa::Db) -> usize {
            read_dc_inner(db)
        }

        let validations = Arc::new(AtomicUsize::new(0));
        let mut db = VlieDatabase::with_validation_count(validations.clone());
        apply_language_versions(&mut db, &Config::default());
        let dc = diagnostics_config(&db, &Config::default(), None, None);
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
    }
}
