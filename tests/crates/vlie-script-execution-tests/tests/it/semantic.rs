// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Semantic validation of merged transforms on an owned workspace.

use std::path::Path;

use rowan::{TextRange, TextSize};
use vlie_analysis::Jobs;
use vlie_core::FileId;
use vlie_ide_edit::transaction::RefactoringTransaction;
use vlie_salsa::{AnalysisDraft, Db, VlieDatabase};
use vlie_script_execution::{ScriptError, semantic::SemanticGate};
use vlie_test_mocks::TestDb;
use vlie_vfs::{FileLanguage, Vfs};
use vlie_workspace::SourceLayout;

use crate::support::{ROOT, workspace};

fn fixture(files: &[(&str, &str)]) -> (TestDb, Vfs) {
    let db = workspace(files);
    let mut vfs = Vfs::new();
    for (index, (path, text)) in files.iter().enumerate() {
        let path = Path::new(ROOT).join(path);
        let file = vfs.intern_file(&path, FileLanguage::from_path(&path));
        assert_eq!(file, FileId::new(index as u32));
        vfs.set_overlay(file, *text);
    }
    (db, vfs)
}

fn validate(
    db: &mut VlieDatabase,
    vfs: &Vfs,
    tx: &RefactoringTransaction,
) -> Result<RefactoringTransaction, ScriptError> {
    SemanticGate {
        root: Path::new(ROOT),
        vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    }
    .validate_for_write_with_trial(db, tx, None, || false)
}

fn replace(tx: &mut RefactoringTransaction, db: &VlieDatabase, file: FileId, old: &str, new: &str) {
    let text = db
        .lookup_file(file)
        .expect("fixture file exists")
        .content(db);
    let offset = text.find(old).expect("fixture contains the original text");
    tx.edit(
        db,
        file,
        TextRange::at(TextSize::of(&text[..offset]), TextSize::of(old)),
        new,
    )
    .expect("fixture edit names an existing file");
}

#[test]
fn semantic_gate_checks_java_and_kotlin_dependents_of_a_java_edit() {
    let (mut db, vfs) = fixture(&[
        ("A.java", "class A { static int value() { return 1; } }"),
        ("B.java", "class B { int use() { return A.value(); } }"),
        ("C.kt", "fun use(): Int = A.value()"),
    ]);
    let mut tx = RefactoringTransaction::new("rename without references");
    replace(&mut tx, &db, FileId::new(0), "value", "gone");
    let error = validate(&mut db, &vfs, &tx).unwrap_err().to_string();
    assert!(error.contains("B.java"), "{error}");
    assert!(error.contains("C.kt"), "{error}");
    assert!(error.contains("value"), "{error}");
    assert!(
        db.lookup_file(FileId::new(0))
            .unwrap()
            .content(&*db)
            .contains("value")
    );
}

#[test]
fn semantic_gate_checks_kotlin_dependents_of_a_kotlin_edit() {
    let (mut db, vfs) = fixture(&[
        ("A.kt", "package p\nfun value(): Int = 1"),
        ("B.kt", "package p\nfun use(): Int = value()"),
    ]);
    let mut tx = RefactoringTransaction::new("rename without references");
    replace(&mut tx, &db, FileId::new(0), "value", "gone");
    let error = validate(&mut db, &vfs, &tx).unwrap_err().to_string();
    assert!(error.contains("B.kt"), "{error}");
    assert!(error.contains("value"), "{error}");
}

#[test]
fn semantic_gate_preserves_existing_errors_but_refuses_a_replacement_error() {
    let original = "class C { int f() { return true; } int g() { return 1; } }";
    let (mut db, vfs) = fixture(&[("C.java", original)]);
    let file = FileId::new(0);
    let mut clean = RefactoringTransaction::new("shift a diagnostic");
    clean.insert(&*db, file, 0.into(), "// comment\n").unwrap();
    validate(&mut db, &vfs, &clean).unwrap();
    let mut swapped = RefactoringTransaction::new("move the error to another declaration");
    replace(&mut swapped, &db, file, "true", "1");
    replace(&mut swapped, &db, file, "return 1", "return true");
    let error = validate(&mut db, &vfs, &swapped).unwrap_err().to_string();
    assert!(error.contains("C.java"), "{error}");
    assert_eq!(
        db.lookup_file(file).unwrap().content(&*db).as_ref(),
        original
    );
    assert!(vfs.has_overlay(file));
}

#[test]
fn semantic_gate_distinguishes_a_second_equal_error_in_one_declaration() {
    let (mut db, vfs) = fixture(&[("C.java", "class C { int f() { return missing() + 1; } }")]);
    let mut tx = RefactoringTransaction::new("add a second equal error in the same method");
    replace(&mut tx, &db, FileId::new(0), "+ 1", "+ missing()");
    let error = validate(&mut db, &vfs, &tx).unwrap_err().to_string();
    assert_eq!(error.matches("error[").count(), 1, "{error}");
    assert!(error.contains("missing"), "{error}");
}

#[test]
fn semantic_gate_checks_created_files_and_restores_membership() {
    let (mut db, vfs) = fixture(&[("A.java", "class A {}")]);
    let original = db.workspace().unwrap().files(&*db).clone();
    for (path, bad, good) in [
        (
            "Broken.java",
            "class Broken { int x = true; }",
            "class Broken { int x = 1; }",
        ),
        (
            "Broken.kt",
            "fun broken() = missing()",
            "fun broken(): Int = 1",
        ),
    ] {
        let mut tx = RefactoringTransaction::new("create a file");
        tx.creates.push((path.to_owned(), bad.to_owned()));
        let standalone = workspace(&[(path, bad)]);
        let source = standalone.lookup_file(FileId::new(0)).unwrap();
        let diagnostics = vlie_analysis::all_diagnostics(&*standalone, source);
        assert!(
            diagnostics.iter().any(|d| vlie_salsa::diagnostic_level(
                &*standalone,
                source.file_id(&*standalone),
                d.kind
            ) == vlie_diagnostics::Severity::Error),
            "{path}: {diagnostics:?}"
        );
        let error = validate(&mut db, &vfs, &tx).expect_err(path).to_string();
        assert!(error.contains(path), "{error}");
        assert_eq!(db.workspace().unwrap().files(&*db), &original);
        assert!(vfs.lookup(&Path::new(ROOT).join(path)).is_none());
        tx.creates[0].1 = good.to_owned();
        validate(&mut db, &vfs, &tx).unwrap();
        assert_eq!(db.workspace().unwrap().files(&*db), &original);
    }
}

#[test]
fn semantic_gate_searches_for_new_declarations_from_created_files() {
    let (mut db, vfs) = fixture(&[
        ("q/C.java", "package q; public class C {}"),
        ("r/R.java", "package r; public class R {}"),
        (
            "p/Use.java",
            "package p; import q.*; import r.*; class Use { C c; }",
        ),
    ]);
    let mut tx = RefactoringTransaction::new("introduce a competing type");
    tx.creates.push((
        "r/C.java".to_owned(),
        "package r; public class C {}".to_owned(),
    ));
    let error = validate(&mut db, &vfs, &tx).unwrap_err().to_string();
    assert!(error.contains("Use.java"), "{error}");
}

#[test]
fn semantic_gate_preserves_an_error_in_a_renamed_declaration() {
    let (mut db, vfs) = fixture(&[("C.java", "class C { int f() { return true; } }")]);
    let mut tx = RefactoringTransaction::new("rename a declaration with an existing error");
    replace(&mut tx, &db, FileId::new(0), "f()", "renamed()");
    validate(&mut db, &vfs, &tx).unwrap();
}

#[test]
fn semantic_gate_detects_a_changed_message_in_the_same_declaration() {
    let (mut db, vfs) = fixture(&[("C.java", "class C { int f() { return missing; } }")]);
    let mut tx = RefactoringTransaction::new("replace one unresolved name with another");
    replace(&mut tx, &db, FileId::new(0), "missing", "another");
    let error = validate(&mut db, &vfs, &tx).unwrap_err().to_string();
    assert!(error.contains("another"), "{error}");
}

#[test]
fn semantic_gate_temporary_sources_restore_on_unwind() {
    use std::sync::Arc;
    use vlie_workspace::{TemporarySource, with_temporary_sources};

    let (db, vfs) = fixture(&[("C.java", "class C {}")]);
    let file = FileId::new(0);
    let members = db.workspace().unwrap().files(&*db).clone();
    let snapshot = db.db().clone();
    let mut draft = AnalysisDraft::from_workspace(&db);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_temporary_sources(
            &mut draft,
            &vfs,
            &SourceLayout::default(),
            &[
                TemporarySource::Edit {
                    file,
                    path: "/w/C.java".into(),
                    text: Arc::from("class Changed {}"),
                },
                TemporarySource::Create {
                    path: "/w/Added.java".into(),
                    text: Arc::from("class Added {}"),
                    file: None,
                },
            ],
            |db, _, created| {
                assert_eq!(
                    db.lookup_file(file).unwrap().content(db).as_ref(),
                    "class Changed {}"
                );
                assert_eq!(created.len(), 1);
                assert_eq!(
                    snapshot
                        .lookup_file(file)
                        .unwrap()
                        .content(&snapshot)
                        .as_ref(),
                    "class C {}"
                );
                assert!(db.lookup_file(created[0]).is_some());
                panic!("interrupted trial");
            },
        )
        .unwrap();
    }));
    assert!(result.is_err());
    assert_eq!(
        draft
            .lookup_file(file)
            .unwrap()
            .content(draft.database())
            .as_ref(),
        "class C {}"
    );
    assert!(draft.lookup_file(FileId::new(1)).is_none());
    assert_eq!(draft.workspace().unwrap().files(draft.database()), &members);
    assert_eq!(
        db.lookup_file(file).unwrap().content(&*db).as_ref(),
        "class C {}"
    );
    assert_eq!(db.workspace().unwrap().files(&*db), &members);
    assert!(db.lookup_file(FileId::new(1)).is_none());
}

#[test]
fn semantic_gate_keeps_live_read_handles_through_failure_and_unwind() {
    use std::sync::Arc;
    use vlie_salsa::CallCancellation;

    let (db, vfs) = fixture(&[("C.java", "class C { int x = 1; }")]);
    let file = FileId::new(0);
    let mut live = db.db().clone();
    let call = Arc::new(CallCancellation::default());
    live.set_call(Some(call.clone()));
    let source = live.lookup_file(file).unwrap();
    let original = vlie_parse_queries::queries::full_cst(&live, source)
        .green()
        .clone();
    let mut tx = RefactoringTransaction::new("introduce a type error");
    replace(&mut tx, &db, file, "1", "true");
    let gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    assert!(
        gate.validate_for_write_with_trial(&db, &tx, None, || false)
            .is_err()
    );
    let mut rendered = false;
    let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        gate.check_delta_with_trial(
            &db,
            &tx,
            None,
            || false,
            |trial, _, diagnostics| {
                rendered = true;
                assert!(!diagnostics.is_empty());
                assert!(
                    trial
                        .lookup_file(file)
                        .unwrap()
                        .content(trial)
                        .contains("true")
                );
                assert!(source.content(&live).contains("x = 1"));
                panic!("interrupted diagnostic rendering");
            },
        )
    }));
    assert!(unwind.is_err());
    assert!(rendered);
    assert!(!call.is_cancelled());
    assert_eq!(
        vlie_parse_queries::queries::full_cst(&live, source).green(),
        &original
    );
    assert!(source.content(&live).contains("x = 1"));
}

#[test]
fn semantic_gate_uses_named_declarations_when_a_replacement_covers_the_anchor() {
    let original = "class C { int f() { return true; } int g() { return 1; } }";
    let (mut db, vfs) = fixture(&[("C.java", original)]);
    let file = FileId::new(0);
    let mut clean = RefactoringTransaction::new("replace whole file with shifted error");
    replace(
        &mut clean,
        &db,
        file,
        original,
        &format!("// comment\n{original}"),
    );
    validate(&mut db, &vfs, &clean).unwrap();
    let mut changed =
        RefactoringTransaction::new("replace whole file with error in another method");
    replace(
        &mut changed,
        &db,
        file,
        original,
        "class C { int f() { return 1; } int g() { return true; } }",
    );
    assert!(validate(&mut db, &vfs, &changed).is_err());
}

#[test]
fn semantic_gate_honors_the_effective_diagnostic_severity() {
    use std::collections::{BTreeMap, BTreeSet};
    use vlie_diagnostics::{DiagnosticKind, Severity};

    let (mut db, vfs) = fixture(&[("C.kt", "fun value() = 1 / 1")]);
    let mut tx = RefactoringTransaction::new("introduce a warning");
    replace(&mut tx, &db, FileId::new(0), "/ 1", "/ 0");
    validate(&mut db, &vfs, &tx).unwrap();
    let warning = DiagnosticKind::KDivisionByZero;
    let config = vlie_salsa::DiagnosticsConfig::new(
        &*db,
        BTreeSet::new(),
        BTreeSet::new(),
        BTreeMap::from([(warning.code().to_owned(), Severity::Error)]),
        BTreeMap::new(),
        true,
        None,
        None,
    );
    db.set_diagnostics_config(config);
    let error = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: true,
        jobs: Jobs::Serial,
        deadline: None,
    }
    .validate_for_write_with_trial(&db, &tx, None, || false)
    .unwrap_err()
    .to_string();
    assert!(error.contains(warning.code()), "{error}");
}

#[test]
fn semantic_gate_checks_the_destination_of_a_file_rename() {
    let (mut db, vfs) = fixture(&[
        ("A.java", "public class A {}"),
        ("B.java", "class B { A a; }"),
    ]);
    let file = FileId::new(0);
    let mut tx = RefactoringTransaction::new("rename a class and its file");
    replace(&mut tx, &db, file, "class A", "class Renamed");
    replace(&mut tx, &db, FileId::new(1), "A a", "Renamed a");
    tx.move_file(file, "Renamed.java");
    validate(&mut db, &vfs, &tx).unwrap();
    assert_eq!(db.lookup_file(file).unwrap().path(&*db), "/w/A.java");
}

#[test]
fn semantic_gate_ignores_retired_views_of_an_edited_file() {
    let (mut db, mut vfs) = fixture(&[("C.java", "class C {}")]);
    let file = FileId::new(0);
    let retired = vfs.add_view(file);
    assert!(db.lookup_file(retired).is_none());
    let mut tx = RefactoringTransaction::new("edit a source with a retired view");
    tx.insert(&*db, file, 0.into(), "// comment\n").unwrap();
    validate(&mut db, &vfs, &tx).unwrap();
    assert!(db.lookup_file(retired).is_none());
}

#[test]
fn semantic_gate_respects_cancellation_and_the_attempt_deadline() {
    use std::time::{Duration, Instant};

    let (db, vfs) = fixture(&[("C.java", "class C {}")]);
    let mut tx = RefactoringTransaction::new("edit a source");
    tx.insert(&*db, FileId::new(0), 0.into(), "// comment\n")
        .unwrap();
    let mut gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    assert_eq!(
        gate.validate_for_write_with_trial(&db, &tx, None, || true),
        Err(ScriptError::Cancelled)
    );
    gate.deadline = Some((
        Instant::now() - Duration::from_secs(2),
        Duration::from_secs(1),
    ));
    assert!(matches!(
        gate.validate_for_write_with_trial(&db, &tx, None, || false),
        Err(ScriptError::Deadline { .. })
    ));
    assert_eq!(
        db.lookup_file(FileId::new(0))
            .unwrap()
            .content(&*db)
            .as_ref(),
        "class C {}"
    );
}

#[test]
fn semantic_gate_distinguishes_same_named_declarations_in_different_blocks() {
    let original = "class C { void f() { { int local = true; } { int local = 1; } } }";
    let (mut db, vfs) = fixture(&[("C.java", original)]);
    let mut tx = RefactoringTransaction::new("replace a file with an error in another block");
    replace(
        &mut tx,
        &db,
        FileId::new(0),
        original,
        "class C { void f() { { int local = 1; } { int local = true; } } }",
    );
    let error = validate(&mut db, &vfs, &tx).unwrap_err().to_string();
    assert!(error.contains("C.java"), "{error}");
}

#[test]
fn semantic_gate_delta_counts_fixed_and_renders_introduced() {
    let (db, vfs) = fixture(&[
        (
            "Pair.java",
            "public class Pair { public int first = 1; public boolean second = true; }",
        ),
        (
            "Use.java",
            "class Use { int a = new Pair().first; boolean b = new Pair().second; }",
        ),
    ]);
    let mut swap = RefactoringTransaction::new("swap names");
    replace(&mut swap, &db, FileId::new(0), "first", "second");
    replace(&mut swap, &db, FileId::new(0), "second", "first");
    let gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    let delta = gate
        .check_delta_with_trial(
            &db,
            &swap,
            None,
            || false,
            |db, _, introduced| {
                introduced
                    .iter()
                    .map(|(file, diag)| {
                        serde_json::json!({
                            "file": db.lookup_file(*file).unwrap().path(db),
                            "code": diag.code(),
                            "message": diag.message(),
                        })
                    })
                    .collect()
            },
        )
        .unwrap();
    assert_eq!(delta.fixed, 0);
    assert_eq!(delta.introduced.len(), 2, "{delta:?}");
    assert!(
        db.lookup_file(FileId::new(0))
            .unwrap()
            .content(&*db)
            .contains("int first = 1;")
    );

    // Fixing a baseline error reports fixed = 1 and introduced = [].
    let (db, vfs) = fixture(&[("Broken.java", "class Broken { int x = true; }")]);
    let mut fix = RefactoringTransaction::new("fix type");
    replace(&mut fix, &db, FileId::new(0), "true", "1");
    let gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    let delta = gate
        .check_delta_with_trial(&db, &fix, None, || false, |_, _, _| Vec::new())
        .unwrap();
    assert_eq!(delta.fixed, 1);
    assert!(delta.introduced.is_empty(), "{delta:?}");
}

#[cfg(unix)]
#[test]
fn semantic_gate_rejects_created_file_escaping_root_through_symlink() {
    use std::os::unix::fs::symlink;

    struct RemoveDir(std::path::PathBuf);
    impl Drop for RemoveDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let base = std::env::temp_dir().join(format!("vlie-semgate-symlink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let _cleanup = RemoveDir(base.clone());
    let root = base.join("ws");
    let outside = base.join("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    symlink(&outside, root.join("link")).unwrap();

    let mut vfs = Vfs::new();
    let mut db = TestDb::new();
    let file_path = root.join("A.java");
    std::fs::write(&file_path, "class A {}").unwrap();
    let id = vfs.intern_file(&file_path, FileLanguage::Java);
    vfs.set_overlay(id, "class A {}");
    db.add_file_at(
        &vlie_core::logical_path(&file_path),
        "class A {}",
        vlie_core::Language::Java,
    );
    db.seal_workspace();
    db.db_mut()
        .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);

    let mut tx = RefactoringTransaction::new("escape via symlink");
    tx.creates.push((
        vlie_core::logical_path(&root.join("link/Escape.java")).to_string(),
        "class Escape {}".to_owned(),
    ));
    let gate = SemanticGate {
        root: &root,
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    let error = gate
        .validate_for_write_with_trial(&db, &tx, None, || false)
        .unwrap_err()
        .to_string();
    assert!(error.contains("outside the workspace"), "{error}");
}

/// An admitted gate reads its before-state from the warm workspace. Empty,
/// cancelled, and structurally refused transactions never allocate a draft;
/// both gate entry points build one only for an actual trial revision.
#[test]
fn semantic_gate_reuses_warm_diagnostics_and_creates_only_trial_drafts() {
    use parking_lot::Mutex;
    use std::sync::Arc;
    use vlie_analysis::Schedule;
    use vlie_script_execution::snapshot::StagedTrial;
    use vlie_test_mocks::QueryRecorder;
    use vlie_workspace::{TemporarySource, stage_temporary_sources};

    let original = "class C { int f() { return true; } }";
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let recorder = QueryRecorder::new(logs.clone());
    let mut db = TestDb::with_recorder(&recorder);
    let path = Path::new(ROOT).join("C.java");
    let (source, id) = db.add_file_at(path.to_str().unwrap(), original, vlie_core::Language::Java);
    db.seal_workspace();
    let mut vfs = Vfs::new();
    assert_eq!(vfs.intern_file(&path, FileLanguage::from_path(&path)), id);
    vfs.set_overlay(id, original);
    let gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    let warm =
        vlie_analysis::diagnostics_for(db.db(), &[source], &Schedule::LongestFirst, Jobs::Serial)
            .unwrap();
    assert!(
        warm[0]
            .diagnostics
            .iter()
            .any(|d| vlie_salsa::diagnostic_level(db.db(), id, d.kind)
                == vlie_diagnostics::Severity::Error)
    );
    let initial = std::mem::take(logs.lock().as_mut().unwrap());
    let type_queries = |events: &[String]| {
        events
            .iter()
            .filter(|event| event.contains("type_diagnostics("))
            .count()
    };
    assert_eq!(
        type_queries(&initial),
        1,
        "warm-up must execute the diagnostic query"
    );

    let empty = RefactoringTransaction::new("no changes");
    let (admitted, drafts) = recorder
        .observe_drafts(|| gate.validate_for_write_with_trial(db.db(), &empty, None, || false));
    assert!(admitted.unwrap().is_empty());
    assert!(drafts.is_empty());
    let (delta, drafts) = recorder.observe_drafts(|| {
        gate.check_delta_with_trial(
            db.db(),
            &empty,
            None,
            || false,
            |_, _, _| panic!("empty delta cannot render errors"),
        )
    });
    let delta = delta.unwrap();
    assert_eq!(delta.fixed, 0);
    assert!(delta.introduced.is_empty());
    assert!(drafts.is_empty());

    let mut noop = RefactoringTransaction::new("replace text with itself");
    replace(&mut noop, db.db(), id, "true", "true");
    let (admitted, drafts) = recorder
        .observe_drafts(|| gate.validate_for_write_with_trial(db.db(), &noop, None, || false));
    assert!(admitted.is_ok());
    assert!(drafts.is_empty());
    let (delta, drafts) = recorder.observe_drafts(|| {
        gate.check_delta_with_trial(
            db.db(),
            &noop,
            None,
            || false,
            |_, _, _| panic!("unchanged delta cannot render errors"),
        )
    });
    let delta = delta.unwrap();
    assert_eq!(delta.fixed, 0);
    assert!(delta.introduced.is_empty());
    assert!(drafts.is_empty());

    let mut refused = RefactoringTransaction::new("missing source");
    refused.deletes.push(FileId::new(99));
    let (error, drafts) = recorder
        .observe_drafts(|| gate.validate_for_write_with_trial(db.db(), &refused, None, || false));
    assert!(matches!(error, Err(ScriptError::Raised(_))));
    assert!(drafts.is_empty());
    let (error, drafts) = recorder.observe_drafts(|| {
        gate.check_delta_with_trial(db.db(), &refused, None, || false, |_, _, _| Vec::new())
    });
    assert!(matches!(error, Err(ScriptError::Raised(_))));
    assert!(drafts.is_empty());
    let mut fix = RefactoringTransaction::new("repair return type");
    replace(&mut fix, db.db(), id, "true", "1");
    let (error, drafts) = recorder
        .observe_drafts(|| gate.validate_for_write_with_trial(db.db(), &fix, None, || true));
    assert_eq!(error.unwrap_err(), ScriptError::Cancelled);
    assert!(drafts.is_empty());
    assert_eq!(type_queries(logs.lock().as_ref().unwrap()), 0);

    for delta in [false, true] {
        logs.lock().as_mut().unwrap().clear();
        let (_, drafts) = recorder.observe_drafts(|| {
            if delta {
                let delta = gate
                    .check_delta_with_trial(db.db(), &fix, None, || false, |_, _, _| Vec::new())
                    .unwrap();
                assert_eq!(delta.fixed, 1);
                assert!(delta.introduced.is_empty());
            } else {
                assert!(
                    !gate
                        .validate_for_write_with_trial(db.db(), &fix, None, || false)
                        .unwrap()
                        .is_empty()
                );
            }
        });
        assert_eq!(drafts.len(), 1, "one trial for delta={delta}");
        assert_eq!(
            type_queries(&drafts[0]),
            1,
            "only the post-edit diagnostics execute in the draft"
        );
        assert_eq!(
            type_queries(logs.lock().as_ref().unwrap()),
            0,
            "before-state diagnostics are warm"
        );
        assert_eq!(source.content(db.db()).as_ref(), original);
    }

    for delta in [false, true] {
        logs.lock().as_mut().unwrap().clear();
        let (_, drafts) = recorder.observe_drafts(|| {
            let sources = vec![TemporarySource::Edit {
                file: id,
                path: source.path(db.db()).clone(),
                text: Arc::from("class C { int f() { return 1; } }"),
            }];
            let mut draft = AnalysisDraft::from_workspace(db.db());
            let (trial_vfs, _) =
                stage_temporary_sources(&mut draft, &vfs, gate.layout, &sources).unwrap();
            let trial_source = draft.lookup_file(id).unwrap();
            let reports = vlie_analysis::diagnostics_for(
                draft.database(),
                &[trial_source],
                &Schedule::LongestFirst,
                Jobs::Serial,
            )
            .unwrap();
            assert!(
                !reports[0]
                    .diagnostics
                    .iter()
                    .any(
                        |d| vlie_salsa::diagnostic_level(draft.database(), id, d.kind)
                            == vlie_diagnostics::Severity::Error
                    )
            );
            let trial = StagedTrial {
                db: draft,
                vfs: Arc::new(trial_vfs),
                sources,
            };
            if delta {
                let delta = gate
                    .check_delta_with_trial(
                        db.db(),
                        &fix,
                        Some(trial),
                        || false,
                        |_, _, _| Vec::new(),
                    )
                    .unwrap();
                assert_eq!(delta.fixed, 1);
                assert!(delta.introduced.is_empty());
            } else {
                assert!(
                    !gate
                        .validate_for_write_with_trial(db.db(), &fix, Some(trial), || false)
                        .unwrap()
                        .is_empty()
                );
            }
        });
        assert_eq!(
            drafts.len(),
            1,
            "the already-read trial is reused for delta={delta}"
        );
        assert_eq!(
            type_queries(&drafts[0]),
            1,
            "warm trial diagnostics are reused"
        );
        assert_eq!(
            type_queries(logs.lock().as_ref().unwrap()),
            0,
            "warm before-state diagnostics are reused"
        );
        assert_eq!(source.content(db.db()).as_ref(), original);
    }
}

#[test]
fn semantic_gate_rejects_disagreement_between_physical_and_compilation_view_hashes() {
    let original = "class A { int x; int y; }";
    let (mut db, mut vfs) = fixture(&[("A.java", original)]);
    let physical = FileId::new(0);
    let view = vfs.add_view(physical);
    let (_, source_view) = db.add_file_at(
        "/w/A.java",
        "class A { int x; int z; }",
        vlie_core::Language::Java,
    );
    assert_eq!(source_view, view);
    db.seal_workspace();
    let mut tx = RefactoringTransaction::new("rename two compilation views");
    replace(&mut tx, &db, physical, "x;", "a;");
    replace(&mut tx, &db, view, "z;", "b;");
    assert_eq!(
        validate(&mut db, &vfs, &tx),
        Err(ScriptError::Raised(
            "a file changed since the edit was computed".into()
        ))
    );
    assert_eq!(
        db.lookup_file(physical).unwrap().content(&*db).as_ref(),
        original
    );
}

#[test]
fn semantic_gate_refuses_capped_analysis_and_accepts_complete_analysis() {
    use std::time::Duration;
    use vlie_test_mocks::{timed_parse_observations, with_parse_time};

    let (mut db, vfs) = fixture(&[("C.java", "class C { int x = 1; }")]);
    db.db_mut()
        .set_parse_observations(timed_parse_observations());
    let id = FileId::new(0);
    let source = db.lookup_file(id).unwrap();
    let hash = source.content_hash(db.db());
    let mut tx = RefactoringTransaction::new("change the field initializer");
    replace(&mut tx, &db, id, "1", "2");
    let gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    let observations = db.full_parse_observations();
    with_parse_time(Duration::from_secs(5), || {
        observations.measure(id, hash, || ());
    });
    assert!(
        gate.validate_for_write_with_trial(&db, &tx, None, || false)
            .is_ok()
    );
    with_parse_time(Duration::from_secs(6), || {
        observations.measure(id, hash, || ());
    });
    let refusal = ScriptError::Raised("cannot validate incomplete analysis of /w/C.java".into());
    assert_eq!(
        gate.validate_for_write_with_trial(&db, &tx, None, || false),
        Err(refusal.clone()),
    );
    assert_eq!(
        gate.check_delta_with_trial(
            &db,
            &tx,
            None,
            || false,
            |_, _, _| { panic!("incomplete analysis cannot render a diagnostic delta") }
        )
        .unwrap_err(),
        refusal,
    );
}

#[test]
fn semantic_gate_refuses_partial_analysis_and_accepts_complete_analysis() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let fail = Arc::new(AtomicBool::new(false));
    let mut db = TestDb::with_event_hook({
        let fail = Arc::clone(&fail);
        move |event| {
            let kind = format!("{:?}", event.kind);
            if fail.load(Ordering::Acquire)
                && kind.starts_with("WillExecute")
                && kind.contains("type_diagnostics(")
            {
                panic!("injected diagnostic failure");
            }
        }
    });
    let original = "class C { int x = 1; }";
    let path = Path::new(ROOT).join("C.java");
    let (_, id) = db.add_file_at(path.to_str().unwrap(), original, vlie_core::Language::Java);
    db.seal_workspace();
    let mut vfs = Vfs::new();
    assert_eq!(vfs.intern_file(&path, FileLanguage::from_path(&path)), id);
    vfs.set_overlay(id, original);
    let gate = SemanticGate {
        root: Path::new(ROOT),
        vfs: &vfs,
        layout: &SourceLayout::default(),
        use_workspace_config: false,
        jobs: Jobs::Serial,
        deadline: None,
    };
    let mut tx = RefactoringTransaction::new("change the field initializer");
    replace(&mut tx, &db, id, "1", "2");
    fail.store(true, Ordering::Release);
    let refusal = ScriptError::Raised("cannot validate incomplete analysis of /w/C.java".into());
    assert_eq!(
        gate.validate_for_write_with_trial(&db, &tx, None, || false),
        Err(refusal.clone()),
    );
    assert_eq!(
        gate.check_delta_with_trial(
            &db,
            &tx,
            None,
            || false,
            |_, _, _| { panic!("incomplete analysis cannot render a diagnostic delta") }
        )
        .unwrap_err(),
        refusal,
    );
    fail.store(false, Ordering::Release);
    let admitted = gate
        .validate_for_write_with_trial(&db, &tx, None, || false)
        .unwrap();
    assert_eq!(admitted, tx);
    let delta = gate
        .check_delta_with_trial(&db, &tx, None, || false, |_, _, _| Vec::new())
        .unwrap();
    assert_eq!(delta.fixed, 0);
    assert!(delta.introduced.is_empty());
}
