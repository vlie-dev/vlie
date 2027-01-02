// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Setter as _;
use vlie_core::Language;
use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};

use smol_str::SmolStr;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, CompilationId, Db, DiagnosticsConfig, OptionsOwner};
use vlie_salsa::{
    CompilerOptions, FileCompilations, JavacOptions, ModuleAssignments, SourceFile, check_enabled,
    compilation_level_by, diagnostics_config_for_file,
};
use vlie_test_mocks::TestDb;

use crate::support::compilation;

const KIND: DiagnosticKind = DiagnosticKind::UnusedImport;

#[salsa::tracked(returns(copy))]
fn probe_check(db: &dyn Db, source: SourceFile) -> bool {
    check_enabled(db, source.file_id(db), KIND)
}

#[salsa::tracked(returns(copy))]
fn probe_workspace_check(db: &dyn Db) -> bool {
    compilation_level_by(db, CheckedFiles::Workspace, KIND, || true).is_some()
}

fn globs(patterns: &[&str]) -> PathGlobs {
    PathGlobs::compile(patterns.iter().map(|&p| p.to_owned()).collect()).unwrap()
}

/// Settings below `/w`: `exclude`, and an entry giving [`KIND`] a rule
/// setting for each of `entries`.
fn lints(exclude: &[&str], entries: &[(&str, Option<Severity>)]) -> PathLints {
    let overrides = entries
        .iter()
        .map(|&(glob, setting)| PathOverride {
            files: globs(&[glob]),
            levels: Arc::new(LevelTable {
                rules: BTreeMap::from([(KIND.code().to_owned(), setting)]),
                ..LevelTable::default()
            }),
        })
        .collect();
    PathLints::new("/w".into(), SmolStr::default(), globs(exclude), overrides)
}

fn install(db: &mut TestDb, path_lints: PathLints) -> DiagnosticsConfig {
    let config = DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .path_lints(path_lints)
    .new(db.db());
    db.db_mut().set_diagnostics_config(config);
    config
}

/// REQ-6227: an edit to the path settings re-executes the checks of the
/// files whose bucket it changes, and of no other file.
#[test]
fn an_override_edit_reruns_only_the_files_whose_bucket_changed() {
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let files = ["/w/a/A.java", "/w/b/B.java", "/w/c/C.java"]
        .map(|path| db.add_file_at(path, "class A {}", Language::Java).0);
    db.seal_workspace();
    let hint = Some(Severity::Hint);
    let config = install(&mut db, lints(&[], &[("a/**", None), ("b/**", hint)]));
    // The answers, and how many files' checks ran to give them.
    let probe = |db: &TestDb| {
        *logs.lock() = Some(Vec::new());
        let on = files.map(|file| probe_check(db.db(), file));
        let ran = logs.lock().take().unwrap();
        let count = ran.iter().filter(|e| e.contains("probe_check")).count();
        (on, count)
    };
    assert_eq!(probe(&db), ([false, true, true], 3));

    for (edit, expected) in [
        // One entry's setting changes: only its file.
        (
            lints(&[], &[("a/**", hint), ("b/**", hint)]),
            ([true, true, true], 1),
        ),
        // A new first entry shifts the others but selects no file.
        (
            lints(&[], &[("z/**", None), ("a/**", hint), ("b/**", hint)]),
            ([true, true, true], 0),
        ),
        // Another glob selects the same file.
        (
            lints(&[], &[("**/A.java", hint), ("b/**", hint)]),
            ([true, true, true], 0),
        ),
        // An exclusion joins: only the excluded file.
        (
            lints(&["c/**"], &[("a/**", hint), ("b/**", hint)]),
            ([true, true, false], 1),
        ),
    ] {
        config.set_path_lints(db.db_mut()).to(edit);
        assert_eq!(probe(&db), expected);
    }
}

/// A check of a compilation runs where any of its files has it on, and is
/// reported at the most severe level they give it.
#[test]
fn a_compilation_check_follows_the_buckets_of_its_files() {
    let mut db = TestDb::new();
    let ids = [
        "/w/app/main/A.java",
        "/w/app/test/B.java",
        "/w/gen/C.java",
        "/w/free/D.java",
    ]
    .map(|path| db.add_file_at(path, "class A {}", Language::Java).1);
    db.seal_workspace();
    let compilation = |name: &str| CompilationId {
        module: "app".into(),
        name: name.into(),
    };
    let (main, test) = (compilation("main"), compilation("test"));
    let assignments = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([
            (ids[0], "app".into()),
            (ids[1], "app".into()),
            (ids[2], "gen".into()),
        ]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(ids[0], main.clone()), (ids[1], test.clone())]),
        BTreeMap::new(),
    );
    db.db_mut().set_file_compilations(compilations);
    let options = CompilerOptions::new(
        db.db(),
        BTreeMap::from([
            ("app".into(), Arc::default()),
            ("gen".into(), Arc::default()),
        ]),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(options);
    let config = install(
        &mut db,
        lints(
            &["gen/**"],
            &[("app/**", Some(Severity::Error)), ("**/test/**", None)],
        ),
    );
    let base = KIND.default_severity();
    let error = Some(Severity::Error);
    let (app, gen_, gone) = ("app".into(), "gen".into(), "gone".into());
    let both = [test, main];
    for (files, level) in [
        (CheckedFiles::Compilations(&both[..1]), None),
        (CheckedFiles::Compilations(&both[1..]), error),
        (CheckedFiles::Compilations(&both), error),
        (CheckedFiles::Module(&app), error),
        (CheckedFiles::Module(&gen_), None),
        (CheckedFiles::Files(&[ids[1], ids[2]]), None),
        (CheckedFiles::Files(&[ids[0], ids[2]]), error),
        // A module with no file, and the files no module compiles, have
        // the project settings.
        (CheckedFiles::Module(&gone), Some(base)),
        (CheckedFiles::Default, Some(base)),
        (CheckedFiles::Workspace, error),
    ] {
        assert_eq!(
            compilation_level_by(db.db(), files, KIND, || true),
            level,
            "{files:?}"
        );
    }
    assert!(probe_workspace_check(db.db()));
    config
        .set_path_lints(db.db_mut())
        .to(lints(&["**"], &[("app/**", Some(Severity::Error))]));
    assert!(!probe_workspace_check(db.db()));
    // A compiler error has no configuration to turn it off.
    let hard = DiagnosticKind::TypeMismatch;
    assert_eq!(
        compilation_level_by(db.db(), CheckedFiles::Workspace, hard, || false),
        Some(hard.default_severity())
    );
}

/// A file whose settings leave a code to a lint category that is off
/// doesn't run its check, so it says nothing about the level of what the
/// other files' settings turn on.
#[test]
fn a_file_the_check_is_off_in_gives_a_finding_no_level() {
    let kind = DiagnosticKind::UnusedLocalVariable;
    assert!(!kind.enabled_by_default());
    assert!(kind.default_severity() < Severity::Hint);
    let mut db = TestDb::new();
    for path in ["/w/a/A.java", "/w/b/B.java"] {
        db.add_file_at(path, "class A {}", Language::Java);
    }
    db.seal_workspace();
    let levels = LevelTable {
        rules: BTreeMap::from([(kind.code().to_owned(), Some(Severity::Hint))]),
        ..LevelTable::default()
    };
    let entry = PathOverride {
        files: globs(&["a/**"]),
        levels: Arc::new(levels),
    };
    install(
        &mut db,
        PathLints::new(
            "/w".into(),
            SmolStr::default(),
            PathGlobs::default(),
            vec![entry].into(),
        ),
    );
    let level = |lint_on| compilation_level_by(db.db(), CheckedFiles::Workspace, kind, || lint_on);
    assert_eq!(level(false), Some(Severity::Hint));
    assert_eq!(level(true), Some(kind.default_severity()));
}

/// The files that compile with the default options are the ones neither a
/// compilation nor a module states options for, so a compilation with
/// options of its own says nothing about them.
#[test]
fn the_default_options_scope_leaves_out_a_compilation_with_its_own() {
    let mut db = TestDb::new();
    let [plain, own] = ["/w/plain/A.java", "/w/own/B.java"]
        .map(|path| db.add_file_at(path, "class A {}", Language::Java).1);
    db.seal_workspace();
    let id = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let assignments = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(plain, "plain".into()), (own, "app".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(own, id.clone())]),
        BTreeMap::new(),
    );
    db.db_mut().set_file_compilations(compilations);
    let options = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::from([(id.clone(), Arc::<JavacOptions>::default())]),
        Arc::default(),
        BTreeMap::new(),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(options);
    assert_eq!(options.owner_of(db.db(), plain), OptionsOwner::Default);
    assert_eq!(
        options.owner_of(db.db(), own),
        OptionsOwner::Compilation(id.clone())
    );
    install(&mut db, lints(&["plain/**"], &[]));
    let level = |files| compilation_level_by(db.db(), files, KIND, || true);
    assert_eq!(level(CheckedFiles::Default), None);
    assert_eq!(
        level(CheckedFiles::Compilations(&[id])),
        Some(KIND.default_severity())
    );
}

/// A scope takes the settings of every workspace folder that holds one of
/// its files, whichever folder comes first and whichever holds the
/// module's descriptor, and only a scope with no file falls back to the
/// descriptor's folder.
#[test]
fn a_scope_reads_the_configuration_of_every_folder_it_has_files_in() {
    let mut db = TestDb::new();
    let ids =
        ["/w/A.java", "/x/B.java"].map(|path| db.add_file_at(path, "class A {}", Language::Java).1);
    db.seal_workspace();
    let assignments = ModuleAssignments::new(
        db.db(),
        ids.map(|id| (id, SmolStr::new("app"))).into(),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(assignments);
    let options = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::from([
            ("app".into(), "/w/pom.xml".into()),
            ("empty-w".into(), "/w/empty/pom.xml".into()),
            ("empty-x".into(), "/x/empty/pom.xml".into()),
        ]),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(options);
    let config = |exclude: &[&str], level, floor| {
        DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::from([(KIND.code().to_owned(), level)]),
            BTreeMap::new(),
            true,
            None,
            floor,
        )
        .path_lints(PathLints::new(
            "/w".into(),
            SmolStr::default(),
            globs(exclude),
            Box::default(),
        ))
        .new(db.db())
    };
    // `/w` excludes its file, and `/x` reports the code as a warning.
    let off = config(&["**"], Severity::Error, None);
    let on = config(&[], Severity::Warning, None);
    let floored = config(&[], Severity::Warning, Some(Severity::Error));
    let app = "app".into();
    let shared = [
        CheckedFiles::Workspace,
        CheckedFiles::Default,
        CheckedFiles::Module(&app),
        CheckedFiles::Files(&ids),
    ];
    for (x, level) in [(on, Some(Severity::Warning)), (floored, None)] {
        for folders in [[("/w", off), ("/x", x)], [("/x", x), ("/w", off)]] {
            db.db_mut()
                .set_diagnostics_configs(folders.map(|(root, c)| (root.into(), c)).into());
            for files in shared {
                assert_eq!(
                    compilation_level_by(db.db(), files, KIND, || true),
                    level,
                    "{files:?}"
                );
            }
        }
    }
    // With no file, the descriptor's folder decides, by its project
    // settings alone.
    let empty = |name: &str| {
        compilation_level_by(db.db(), CheckedFiles::Module(&name.into()), KIND, || true)
    };
    assert_eq!(empty("empty-w"), Some(Severity::Error));
    assert_eq!(empty("empty-x"), None);
}

/// An entry turns on a code that is off by default with a rule or group
/// level, and a theme's level doesn't.
#[test]
fn an_override_turns_on_a_default_off_code_like_the_project_tables() {
    let kind = DiagnosticKind::UnusedLocalVariable;
    assert!(!kind.enabled_by_default());
    let warning = Some(Severity::Warning);
    let group = vlie_diagnostics::DiagnosticGroup::parse("java/unused").unwrap();
    for (levels, on) in [
        (
            LevelTable {
                rules: BTreeMap::from([(kind.code().to_owned(), warning)]),
                ..LevelTable::default()
            },
            true,
        ),
        (
            LevelTable {
                groups: BTreeMap::from([(group, warning)]),
                ..LevelTable::default()
            },
            true,
        ),
        (
            LevelTable {
                categories: BTreeMap::from([(kind.category(), warning)]),
                ..LevelTable::default()
            },
            false,
        ),
    ] {
        let mut db = TestDb::new();
        let (_, inside) = db.add_file_at("/w/a/A.java", "class A {}", Language::Java);
        let (_, outside) = db.add_file_at("/w/b/B.java", "class B {}", Language::Java);
        db.seal_workspace();
        let entry = PathOverride {
            files: globs(&["a/**"]),
            levels: Arc::new(levels),
        };
        install(
            &mut db,
            PathLints::new(
                "/w".into(),
                SmolStr::default(),
                PathGlobs::default(),
                Box::new([entry]),
            ),
        );
        assert_eq!(check_enabled(db.db(), inside, kind), on);
        assert!(!check_enabled(db.db(), outside, kind));
    }
}

/// A configuration asked about a file answers by the file's path, whether or
/// not it is the one installed for it, and by its project settings alone for
/// a file the database doesn't hold.
#[test]
fn a_configuration_judges_a_file_by_its_own_path_settings() {
    let mut db = TestDb::new();
    let (_, held) = db.add_file_at("/w/a/A.java", "class A {}", Language::Java);
    let unheld = vlie_salsa::FileId::new(99);
    let base = KIND.default_severity();
    let level = |db: &TestDb, config: DiagnosticsConfig, file| {
        let config = config.for_file(db.db(), file);
        config.resolve(db.db(), KIND, base, Default::default())
    };
    let excluding = install(&mut db, lints(&["a/**"], &[]));
    assert_eq!(level(&db, excluding, held), None);
    assert_eq!(level(&db, excluding, unheld), Some(base));

    let hinting = install(&mut db, lints(&[], &[("a/**", Some(Severity::Hint))]));
    assert_eq!(level(&db, hinting, held), Some(Severity::Hint));
    assert_eq!(level(&db, excluding, held), None, "no longer installed");
    let installed = diagnostics_config_for_file(db.db(), held).unwrap();
    assert!(installed.config() == hinting && installed == hinting.for_file(db.db(), held));
}

/// A run's floor lets through the level it names and the more severe ones.
/// A check whose level is below it is off, and nothing asks the build about
/// it, as nothing does where a configured level turns the check on.
#[test]
fn a_level_below_the_floor_turns_its_check_off() {
    use std::cell::Cell;
    use vlie_diagnostics::Severity::{Error, Hint, Information, Warning};

    let db = TestDb::new();
    for (floor, configured, reported) in [
        (None, Hint, true),
        (Some(Information), Warning, true),
        (Some(Information), Information, true),
        (Some(Information), Hint, false),
        (Some(Error), Warning, false),
    ] {
        let config = DiagnosticsConfig::new(
            db.db(),
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::from([(KIND.code().to_owned(), configured)]),
            BTreeMap::new(),
            true,
            None,
            floor,
        );
        let file = config.project_wide();
        let base = KIND.default_severity();
        let expected = reported.then_some(configured);
        let found = file.reported(db.db(), KIND, base, Default::default());
        assert_eq!(found, expected, "{configured:?} under {floor:?}");
        let asked = Cell::new(false);
        let level = file.check_level(db.db(), KIND, base, Default::default(), || {
            asked.set(true);
            true
        });
        assert_eq!((level, asked.get()), (expected, false));

        // A code the configuration leaves to the build asks it, once it is
        // at a level the run reports at all.
        let other = DiagnosticKind::KUnusedImport;
        let level = other.default_severity();
        let kept = floor.is_none_or(|floor| level <= floor);
        for build in [false, true] {
            let asked = Cell::new(false);
            let found = file.check_level(db.db(), other, level, Default::default(), || {
                asked.set(true);
                build
            });
            assert_eq!(found, (kept && build).then_some(level));
            assert_eq!(asked.get(), kept);
        }
    }
}

/// Compilations that hold no file take the settings of the folder that holds
/// the descriptor of the first one's module, and of the first folder when no
/// descriptor or no compilation is named.
#[test]
fn compilations_without_files_read_their_modules_folder() {
    let mut db = TestDb::new();
    let rule =
        |severity| crate::support::config_with_rules(db.db(), &[(KIND.code(), Some(severity))]);
    let configs = vec![
        ("/w".into(), rule(Severity::Warning)),
        ("/x".into(), rule(Severity::Hint)),
    ];
    db.db_mut().set_diagnostics_configs(configs);
    let options = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::from([("in-x".into(), "/x/app/pom.xml".into())]),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(options);
    let (known, unknown) = (compilation("in-x", "main"), compilation("gone", "main"));
    for (compilations, level) in [
        (&[known.clone(), unknown.clone()][..], Severity::Hint),
        (&[unknown, known], Severity::Warning),
        (&[], Severity::Warning),
    ] {
        let scope = CheckedFiles::Compilations(compilations);
        assert_eq!(
            compilation_level_by(db.db(), scope, KIND, || false),
            Some(level),
            "{compilations:?}"
        );
    }
}
