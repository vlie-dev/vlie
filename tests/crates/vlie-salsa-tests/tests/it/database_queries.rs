// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use salsa::Setter as _;
use smol_str::SmolStr;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vlie_core::TargetVersions;
use vlie_diagnostics::{DiagnosticKind, Severity};
use vlie_salsa::{
    CheckedFiles, Compilation, CompilationId, CompilerOptions, ContentHash, DeclOrigin,
    DiagnosticsConfig, Durability, FileCompilations, FileId, FqName, JavacOptions, KotlincOptions,
    Language, SourceFile, SourceText, TypeId, VlieDatabase, check_enabled, compilation_level,
    compilation_level_by, diagnostics_config_for_file, diagnostics_config_for_path, is_generated,
    javac_reads_class_file, memo_usage,
};
use vlie_test_mocks::TestDb;

fn empty_config(db: &VlieDatabase) -> DiagnosticsConfig {
    DiagnosticsConfig::builder(
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        true,
        None,
        None,
    )
    .durability(Durability::MEDIUM)
    .new(db)
}

#[test]
fn compilation_level_and_check_enabled_follow_compiler_flags() {
    let mut db = TestDb::new();
    let (_, file) = db.add_file_at("/ws/mod/A.java", "class A {}", Language::Java);
    let (_, kt_file) = db.add_file_at("/ws/mod/B.kt", "fun b() {}", Language::Kotlin);

    // Find one non-mandatory javac lint warning and one kotlinc extra warning.
    let javac_lint_kind = DiagnosticKind::ALL
        .iter()
        .copied()
        .find(|k| {
            k.configurable()
                && k.javac_lint().is_some_and(|l| l == "serial")
                && !k.mandatory_javac_warning()
        })
        .expect("a serial javac lint warning exists");
    let kotlinc_extra = DiagnosticKind::ALL
        .iter()
        .copied()
        .find(|k| k.configurable() && k.kotlinc_extra_warning())
        .expect("a kotlinc -Wextra warning exists");

    let versions = TargetVersions::default();
    let default_javac = JavacOptions::default();
    let serial_on = JavacOptions::parse(&["-Xlint:serial".to_string()]);
    let nowarn = JavacOptions::parse(&["-Xlint:serial".to_string(), "-nowarn".to_string()]);

    assert_eq!(
        compilation_level(
            db.db(),
            CheckedFiles::Files(&[file]),
            javac_lint_kind,
            &default_javac,
            &versions,
        ),
        None
    );
    assert_eq!(
        compilation_level(
            db.db(),
            CheckedFiles::Files(&[file]),
            javac_lint_kind,
            &serial_on,
            &versions,
        ),
        Some(Severity::Warning)
    );
    assert_eq!(
        compilation_level(
            db.db(),
            CheckedFiles::Files(&[file]),
            javac_lint_kind,
            &nowarn,
            &versions,
        ),
        None
    );

    // Kotlinc `-Wextra` enables extra warnings on that compilation's files.
    assert!(!check_enabled(db.db(), kt_file, kotlinc_extra));
    let comp = CompilationId {
        module: "m".into(),
        name: "main".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(kt_file, comp.clone())]),
        BTreeMap::from([(
            comp,
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&["-Wextra".to_string()]))),
                ..Default::default()
            },
        )]),
    );
    db.db_mut().set_file_compilations(table);
    assert!(check_enabled(db.db(), kt_file, kotlinc_extra));
}

#[test]
fn javac_reads_class_file_distinguishes_bytecode_same_and_cross_compilation() {
    let mut db = TestDb::new();
    let (_, f1) = db.add_java("class A {}");
    let (_, f2) = db.add_java("class B {}");
    let (_, f3) = db.add_java("class C {}");

    let main = CompilationId {
        module: "app".into(),
        name: "main".into(),
    };
    let test = CompilationId {
        module: "app".into(),
        name: "test".into(),
    };
    let class_of = |db: &TestDb, file| {
        let fqn = FqName::from_segments("p", &["T"]);
        javac_reads_class_file(
            db.db(),
            TypeId::new(db.db(), DeclOrigin::Source(file), fqn),
            f1,
        )
    };
    assert!(!class_of(&db, f3), "no compilation is known yet");
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(f1, main.clone()), (f2, main), (f3, test)]),
        BTreeMap::new(),
    );
    db.db_mut().set_file_compilations(table);
    assert!(class_of(&db, f3));
    assert!(!class_of(&db, FileId::new(99)), "an unknown declaring file");

    let fqn = FqName::from_segments("p", &["T"]);
    let bytecode = TypeId::new(db.db(), DeclOrigin::Bytecode, fqn.clone());
    let same_comp = TypeId::new(db.db(), DeclOrigin::Source(f2), fqn.clone());
    let other_comp = TypeId::new(db.db(), DeclOrigin::Source(f3), fqn.clone());
    let err = TypeId::new(db.db(), DeclOrigin::Error, fqn);

    assert!(javac_reads_class_file(db.db(), bytecode, f1));
    assert!(!javac_reads_class_file(db.db(), same_comp, f1));
    assert!(javac_reads_class_file(db.db(), other_comp, f1));
    assert!(!javac_reads_class_file(db.db(), err, f1));
    // Unassigned caller file has unknown compilation, so source classes stay false.
    assert!(!javac_reads_class_file(
        db.db(),
        other_comp,
        FileId::new(99)
    ));
}

#[test]
fn memo_usage_counts_salsa_structs_and_memos() {
    let mut db = VlieDatabase::new();
    let before = memo_usage(&mut db);
    let sf = SourceFile::new(
        &db,
        FileId::new(0),
        SourceText::from("class A {}"),
        ContentHash::of("class A {}"),
        Language::Java,
        SmolStr::new("A.java"),
    );
    db.insert_file(FileId::new(0), sf);
    let _ = is_generated(&db, sf);
    let after = memo_usage(&mut db);
    assert!(after.structs > before.structs);
    assert!(after.memos > before.memos);
    assert!(after.bytes > before.bytes);

    // Asking again computes nothing, so it holds nothing more.
    let _ = is_generated(&db, sf);
    assert_eq!(memo_usage(&mut db), after);
}

#[test]
fn folder_config_selection_picks_deepest_folder_and_falls_back_to_first() {
    let mut db = TestDb::new();
    let cfg_root = empty_config(db.db());
    let cfg_sub = empty_config(db.db());
    let cfg_other = empty_config(db.db());

    // Empty list returns None.
    assert!(diagnostics_config_for_path(db.db(), Path::new("/ws/a.java")).is_none());

    db.db_mut().set_diagnostics_configs(vec![
        (SmolStr::new("/ws"), cfg_root),
        (SmolStr::new("/ws/sub"), cfg_sub),
        (SmolStr::new("/other"), cfg_other),
    ]);

    assert!(diagnostics_config_for_path(db.db(), Path::new("/ws/sub/A.java")) == Some(cfg_sub));
    assert!(
        diagnostics_config_for_path(db.db(), Path::new("/ws/sub2/A.java")) == Some(cfg_root),
        "prefix match must respect path segment boundary"
    );
    assert!(
        diagnostics_config_for_path(db.db(), Path::new("/outside/A.java")) == Some(cfg_root),
        "outside paths fall back to the first folder"
    );

    // A module without files uses its descriptor's folder. An empty
    // default scope falls back to the first folder.
    let module = SmolStr::new("submod");
    let kind = DiagnosticKind::UnusedImport;
    cfg_root
        .set_severity_overrides(db.db_mut())
        .to(BTreeMap::from([(
            kind.code().to_string(),
            Severity::Warning,
        )]));
    cfg_sub
        .set_severity_overrides(db.db_mut())
        .to(BTreeMap::from([(kind.code().to_string(), Severity::Hint)]));
    let opts = CompilerOptions::new(
        db.db(),
        BTreeMap::new(),
        BTreeMap::new(),
        Arc::default(),
        BTreeMap::from([(module.clone(), PathBuf::from("/ws/sub/pom.xml"))]),
        Arc::from([]),
    );
    db.db_mut().set_compiler_options(opts);
    assert_eq!(
        compilation_level_by(db.db(), CheckedFiles::Module(&module), kind, || false),
        Some(Severity::Hint)
    );
    assert_eq!(
        compilation_level_by(db.db(), CheckedFiles::Default, kind, || false),
        Some(Severity::Warning)
    );
    let (_, file) = db.add_file_at("/ws/sub/A.java", "class A {}", Language::Java);
    assert!(diagnostics_config_for_file(db.db(), file) == Some(cfg_sub.project_wide()));
    assert_eq!(
        compilation_level_by(db.db(), CheckedFiles::Files(&[file]), kind, || false),
        Some(Severity::Hint)
    );

    // An empty folder root must not match arbitrary paths; outside absolute
    // paths still fall back to the first folder in workspace order.
    let cfg_empty = empty_config(db.db());
    db.db_mut().set_diagnostics_configs(vec![
        (SmolStr::new("/ws"), cfg_root),
        (SmolStr::new(""), cfg_empty),
    ]);
    assert!(
        diagnostics_config_for_path(db.db(), Path::new("/outside/A.java")) == Some(cfg_root),
        "later empty root must not steal outside paths from the first folder"
    );
}
