// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vlie_core::{JavaVersion, KotlinVersion, TargetVersions};
use vlie_diagnostics::DiagnosticKind;

use vlie_diagnostics::SourceOrigin;
use vlie_salsa::*;
use vlie_test_mocks::TestDb;

use crate::support::{compilation, config_with_rules};

/// The configured level of a check decides before the build's options and the
/// check's own default do, and nothing turns a compiler error off.
#[test]
fn check_enabled_asks_the_configuration_before_the_build() {
    let (hard, on, off) = (
        DiagnosticKind::TypeMismatch,
        DiagnosticKind::UnusedImport,
        DiagnosticKind::UnusedLocalVariable,
    );
    let mut db = TestDb::new();
    let (_, written) = db.add_file_at("/ws/A.java", "class A {}", Language::Java);
    let (_, generated) = db.add_file_at(
        "/ws/target/generated-sources/B.java",
        "class B {}",
        Language::Java,
    );
    let runs = |db: &TestDb, file| [hard, on, off].map(|kind| check_enabled(db.db(), file, kind));

    assert_eq!(runs(&db, written), [true, true, false]);
    assert_eq!(runs(&db, generated), [true, false, false]);

    for (rules, expected) in [
        (&[(on, None), (hard, None)][..], [true, false, false]),
        (&[(off, Some(Severity::Warning))], [true, true, true]),
        (&[], [true, true, false]),
    ] {
        let rules: Vec<_> = rules
            .iter()
            .map(|&(kind, level)| (kind.code(), level))
            .collect();
        let config = config_with_rules(db.db(), &rules);
        db.db_mut().set_diagnostics_config(config);
        assert_eq!(runs(&db, written), expected, "{rules:?}");
        assert_eq!(runs(&db, generated), [true, false, false], "{rules:?}");
    }
}

/// Doclint's compiler options select the declared package, while an explicit
/// rule still decides the code and `-nowarn` affects the warnings only.
#[test]
fn doclint_package_gate_respects_configuration_and_compiler_precedence() {
    use salsa::Setter as _;
    use vlie_diagnostics::{DiagnosticGroup, LevelTable, PathGlobs, PathLints, PathOverride};

    let mut db = TestDb::new();
    let (_, file) = db.add_file_at(
        "/w/p/enabled/A.java",
        "package p.enabled; class A {}",
        Language::Java,
    );
    let kinds = [
        DiagnosticKind::DocMissingComment,
        DiagnosticKind::DocReturnInvalid,
    ];
    let runs = |db: &TestDb, package: &str| {
        kinds.map(|kind| check_enabled_in_package(db.db(), file, kind, || package))
    };
    let compile = |db: &mut TestDb, args: &[&str]| {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let options = CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            Arc::new(JavacOptions::parse(&args)),
            BTreeMap::new(),
            Arc::from([]),
        );
        db.db_mut().set_compiler_options(options);
    };
    let unexpected_package = || -> &'static str { panic!("the package is unnecessary") };
    assert_eq!(runs(&db, "p.enabled"), [false, false]);
    assert!(!check_enabled_in_package(
        db.db(),
        file,
        kinds[0],
        unexpected_package
    ));
    compile(&mut db, &["-Xdoclint:missing,reference"]);
    assert_eq!(
        kinds.map(|kind| check_enabled(db.db(), file, kind)),
        [true, true]
    );
    assert!(check_enabled_in_package(
        db.db(),
        file,
        kinds[0],
        unexpected_package
    ));
    compile(
        &mut db,
        &[
            "-Xdoclint:missing,reference",
            "-Xdoclint/package:-p.excluded",
        ],
    );
    assert_eq!(runs(&db, ""), [true, true]);
    assert_eq!(
        kinds.map(|kind| check_enabled(db.db(), file, kind)),
        [false, false]
    );
    let options = [
        "-Xdoclint:missing,reference",
        "-Xdoclint/package:p.*,-p.excluded",
    ];
    compile(&mut db, &options);
    assert_eq!(runs(&db, "p.enabled"), [true, true]);
    assert_eq!(
        kinds.map(|kind| check_enabled(db.db(), file, kind)),
        [false, false]
    );
    for excluded in ["p.excluded", "other", ""] {
        assert_eq!(runs(&db, excluded), [false, false]);
    }
    compile(&mut db, &[options[0], options[1], "-nowarn"]);
    assert_eq!(runs(&db, "p.enabled"), [false, true]);
    assert_eq!(runs(&db, "p.excluded"), [false, false]);

    let config = config_with_rules(
        db.db(),
        &[
            (kinds[0].code(), Some(Severity::Warning)),
            (kinds[1].code(), None),
        ],
    );
    db.db_mut().set_diagnostics_config(config);
    for package in ["p.enabled", "p.excluded", "other", ""] {
        assert_eq!(runs(&db, package), [true, false]);
    }
    assert_eq!(
        kinds.map(|kind| check_enabled_in_package(db.db(), file, kind, unexpected_package)),
        [true, false]
    );

    let warnings = DiagnosticGroup::parse("compiler-warnings").unwrap();
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .group_overrides(BTreeMap::from([(warnings, Some(Severity::Warning))]))
    .new(db.db());
    db.db_mut().set_diagnostics_config(config);
    compile(&mut db, &options);
    assert_eq!(runs(&db, "p.excluded"), [true, false]);
    config
        .set_group_overrides(db.db_mut())
        .to(BTreeMap::from([(warnings, None)]));
    assert_eq!(runs(&db, "p.enabled"), [false, true]);

    let globs = || PathGlobs::compile(vec!["p/enabled/**".to_owned()]).unwrap();
    let override_entry = PathOverride {
        files: globs(),
        levels: Arc::new(LevelTable {
            groups: BTreeMap::from([(warnings, Some(Severity::Warning))]),
            rules: BTreeMap::from([(kinds[1].code().to_owned(), Some(Severity::Error))]),
            ..LevelTable::default()
        }),
    };
    let paths = |exclude, entry| {
        PathLints::new("/w".into(), Default::default(), exclude, Box::new([entry]))
    };
    config
        .set_path_lints(db.db_mut())
        .to(paths(PathGlobs::default(), override_entry.clone()));
    assert_eq!(runs(&db, "p.excluded"), [true, true]);
    config
        .set_path_lints(db.db_mut())
        .to(paths(globs(), override_entry));
    assert_eq!(runs(&db, "p.enabled"), [false, false]);
}

/// kotlinc's own warning options switch the checks that mirror its warnings:
/// each of `-Wextra`, the experimental checkers and `-nowarn` its own kinds.
/// A check only Vlie has, a level that is an error and a configured level
/// stand whatever they say.
#[test]
fn kotlinc_options_switch_only_the_warnings_kotlinc_reports() {
    use vlie_diagnostics::Counterpart;

    let find = |wanted: &dyn Fn(DiagnosticKind) -> bool| {
        let mut kinds = DiagnosticKind::ALL.iter().copied();
        kinds.find(|&kind| wanted(kind)).unwrap()
    };
    let extra = find(&|kind| kind.kotlinc_extra_warning());
    let experimental = find(&|kind| kind.kotlinc_experimental_checker());
    let warning = find(&|kind| {
        matches!(kind.counterpart(), Counterpart::Kotlinc(_))
            && kind.default_severity() == Severity::Warning
            && kind.configurable()
            && kind.enabled_by_default()
            && !kind.kotlinc_extra_warning()
            && !kind.kotlinc_experimental_checker()
            && matches!(kind.level_rule(), vlie_diagnostics::LevelRule::Fixed(_))
    });
    let own = find(&|kind| {
        kind.counterpart() == Counterpart::VlieOnly
            && kind.default_severity() == Severity::Warning
            && kind.code().starts_with('K')
            && kind.enabled_by_default()
    });
    let gated = DiagnosticKind::KWrappedLhsInAssignment;

    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("fun f() {}");
    let runs = |db: &TestDb| {
        [extra, experimental, warning, own, gated].map(|kind| check_enabled(db.db(), file, kind))
    };
    let compile = |db: &mut TestDb, args: &[&str]| {
        let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        let id = compilation("app", "main");
        let options = Compilation {
            kotlinc: Some(Arc::new(KotlincOptions::parse(&args))),
            ..Compilation::default()
        };
        let table = FileCompilations::new(
            db.db(),
            BTreeMap::from([(file, id.clone())]),
            BTreeMap::from([(id, options)]),
        );
        db.db_mut().set_file_compilations(table);
    };
    assert_eq!(runs(&db), [false, false, true, true, true]);
    for (args, expected) in [
        (&[][..], [false, false, true, true, true]),
        (&["-Wextra"], [true, false, true, true, true]),
        (
            &["-Xuse-fir-experimental-checkers"],
            [false, true, true, true, true],
        ),
        (&["-nowarn"], [false, false, false, true, false]),
        (
            &[
                "-nowarn",
                "-XXLanguage:+ForbidParenthesizedLhsInAssignments",
            ],
            [false, false, false, true, true],
        ),
    ] {
        compile(&mut db, args);
        assert_eq!(runs(&db), expected, "{args:?}");
    }

    compile(&mut db, &["-nowarn"]);
    let config = config_with_rules(
        db.db(),
        &[
            (extra.code(), Some(Severity::Warning)),
            (warning.code(), Some(Severity::Hint)),
        ],
    );
    db.db_mut().set_diagnostics_config(config);
    assert_eq!(runs(&db), [true, false, true, true, false]);
}

/// A Java warning runs under no option exactly when its descriptor says javac
/// prints it under none, `-nowarn` leaves the mandatory ones of those, and
/// each option family turns on its own kinds.
#[test]
fn a_java_check_follows_the_option_javac_reports_it_under() {
    let versions = TargetVersions {
        java: JavaVersion::V25,
        // The first javac whose categories are all the descriptors' own.
        java_compiler: JavaVersion::V27,
        ..TargetVersions::default()
    };
    let preview = TargetVersions {
        java_preview: true,
        ..versions
    };
    let db = VlieDatabase::new();
    let runs = |kind, args: &[&str]| {
        let args: Vec<String> = args.iter().map(|&arg| arg.to_owned()).collect();
        let javac = JavacOptions::parse(&args);
        compilation_level(&db, CheckedFiles::Default, kind, &javac, &versions).is_some()
    };
    let mut seen = BTreeSet::new();
    for &kind in DiagnosticKind::ALL {
        // What these two warn of needs preview features on, which turns
        // javac's `preview` category off.
        let needs_preview = matches!(
            kind,
            DiagnosticKind::PreviewFeatureUse | DiagnosticKind::PreviewClassFileUse
        );
        if needs_preview {
            let options = JavacOptions::default();
            let level = compilation_level(&db, CheckedFiles::Default, kind, &options, &preview);
            assert_eq!(level, None);
        }
        let default_on = kind.enabled_by_default() || needs_preview;
        let code = kind.code();
        if !kind.configurable() {
            assert!(
                runs(kind, &["-nowarn", "-Xlint:none"]),
                "{code} is an error"
            );
            continue;
        }
        assert_eq!(runs(kind, &[]), default_on, "{code}");
        let Some(option) = kind.javac_lint_at(versions.java_compiler) else {
            assert_eq!(runs(kind, &["-nowarn"]), default_on, "{code}");
            continue;
        };
        let warning = kind.default_severity() == Severity::Warning;
        let kept = default_on && (kind.mandatory_javac_warning() || !warning);
        assert_eq!(runs(kind, &["-nowarn"]), kept, "{code}");
        let (family, turned_on): (_, &[&str]) = match option {
            "always" => ("always", &[]),
            "-Xdoclint" => ("doclint", &["-Xdoclint:all"]),
            hidden if hidden.starts_with("-XD") => ("hidden", &[hidden]),
            _ => ("category", &["-Xlint:all"]),
        };
        assert!(runs(kind, turned_on), "{code} under {turned_on:?}");
        let near_miss = ["-Xdoclint:none", "-XDrawDiagnostics", "-Xlint:none"];
        assert_eq!(runs(kind, &near_miss), family == "always", "{code}");
        seen.insert(family);
    }
    assert_eq!(seen.len(), 4, "each family of options has a kind: {seen:?}");
}

/// The state a project's configuration gives a code names the tier that
/// decided it: a level from a category alone leaves a code that is off by
/// default off, and by default, whether or not `-Wextra` would turn it on.
#[test]
fn a_configured_state_leaves_a_default_off_code_to_its_default() {
    use vlie_diagnostics::{DecidingTier, SeverityDecision};

    let db = VlieDatabase::new();
    let versions = TargetVersions::default();
    let extra = DiagnosticKind::KUnusedVariable;
    for kind in [extra, DiagnosticKind::UnusedLocalVariable] {
        let by_category = DiagnosticsConfig::new(
            &db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::from([(kind.category(), Severity::Warning)]),
            true,
            None,
            None,
        );
        let by_rule = config_with_rules(&db, &[(kind.code(), Some(Severity::Hint))]);
        let off_by_rule = config_with_rules(&db, &[(kind.code(), None)]);
        for (config, level, tier) in [
            (by_category, None, DecidingTier::Default),
            (by_rule, Some(Severity::Hint), DecidingTier::Rule),
            (off_by_rule, None, DecidingTier::Rule),
        ] {
            assert_eq!(
                configured_state(&db, config, kind, &versions),
                SeverityDecision { level, tier },
                "{kind:?}"
            );
        }
    }
}

#[test]
fn a_files_versions_and_options_decide_its_levels() {
    let mut db = TestDb::new();
    let (_, file) = db.add_kotlin("fun f() {}");

    let default_versions = resolve_target_versions(db.db(), file);
    assert_eq!(default_versions, TargetVersions::default());

    let lv = LanguageVersions::new(
        db.db(),
        BTreeMap::from([(
            file,
            TargetVersions {
                java: JavaVersion(17),
                kotlin: KotlinVersion::V2_0,
                ..TargetVersions::default()
            },
        )]),
        TargetVersions::default(),
    );
    db.db_mut().set_language_versions(lv);
    let resolved = resolve_target_versions(db.db(), file);
    assert_eq!(resolved.java, JavaVersion(17));
    assert_eq!(resolved.kotlin, KotlinVersion::V2_0);

    // Kotlinc options override kotlin version and language features.
    let comp = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let fc = FileCompilations::new(
        db.db(),
        BTreeMap::from([(file, comp.clone())]),
        BTreeMap::from([(
            comp,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-language-version=2.2".to_string(),
                    "-XXLanguage:+ForbidParenthesizedLhsInAssignments".to_string(),
                ]))),
                ..Default::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(fc);
    let resolved = resolve_target_versions(db.db(), file);
    assert_eq!(resolved.kotlin, KotlinVersion::V2_2);
    assert_eq!(
        diagnostic_level(db.db(), file, DiagnosticKind::KWrappedLhsInAssignment),
        Severity::Error
    );
    assert_eq!(
        diagnostic_level(db.db(), file, DiagnosticKind::TypeMismatch),
        Severity::Error
    );
    assert_eq!(source_origin(db.db(), file), SourceOrigin::Written);
    assert_eq!(
        source_origin(db.db(), FileId::new(999)),
        SourceOrigin::Written
    );
    assert!(is_generated_path(
        db.db(),
        "target/generated-sources/A.java"
    ));
    assert!(!is_generated_path(db.db(), "src/main/java/A.java"));
}
