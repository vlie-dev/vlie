// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::cli::OutputFormat;
use vlie_core::ContentHash;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::QueryRecorder;
use vlie_vfs::Vfs;
use vlied_check::{CheckReporting, CheckRequest, CheckScope, Measure, Sources};
use vlied_edit_commands::check_fix::{CheckFixError, CheckFixOptions};
use vlied_engine::WorkspaceSession;

#[cfg(unix)]
#[test]
fn batch_fix_keeps_literal_backslashes_and_directory_separators_distinct() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir(root.join("p")).unwrap();
    std::fs::create_dir(root.join("dir")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p; public class Unused {}\n",
    )
    .unwrap();
    let paths = [root.join("dir/A.java"), root.join(r"dir\A.java")];
    let originals = [
        "import p.Unused;\nclass One {}\n",
        "import p.Unused;\nclass Two {}\n",
    ];
    for (path, text) in paths.iter().zip(originals) {
        std::fs::write(path, text).unwrap();
    }
    let mut session = WorkspaceSession::default();
    let result = session
        .check_fix(
            CheckRequest {
                project_dir: root,
                config_path: None,
                jobs_flag: Some(1),
                scope: CheckScope::WorkingSet,
                min_severity: None,
                reporting: CheckReporting {
                    strict: false,
                    measure: Measure::default(),
                    format: OutputFormat::Text,
                },
            },
            CheckFixOptions {
                dry_run: true,
                include: &[],
                exclude: &[],
                allow_dirty: false,
            },
            |_| {},
        )
        .unwrap();
    assert_eq!(result.files_changed, 2);
    assert_eq!(result.fixed_count, 2);
    let snapshot = session.working_tree_snapshot(root).unwrap();
    for (path, original) in paths.iter().zip(originals) {
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
        let file = snapshot.get(&Vfs::canonical_path(path)).unwrap();
        assert_eq!(file.content.as_ref(), original);
    }
}

/// A retained `WorkspaceSession` keeps its in-memory inputs on dry-run
/// and write failure. Fixing uses one trial draft, and checking the
/// resulting clean workspace needs none.
#[test]
fn retained_session_restores_overlays_on_dry_run_and_write_error() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let model = serde_json::json!({
        "version": 2,
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
            "dependencies": []
        }]
    });
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p;\npublic class Unused {}\n",
    )
    .unwrap();
    let target_path = root.join("A.java");
    let original = "import p.Unused;\nclass A {}\n";
    std::fs::write(&target_path, original).unwrap();

    let mut session = WorkspaceSession::default();
    let request = CheckRequest {
        project_dir: root,
        config_path: None,
        jobs_flag: Some(1),
        scope: CheckScope::WorkingSet,
        min_severity: None,
        reporting: CheckReporting {
            strict: false,
            measure: Measure::default(),
            format: OutputFormat::Text,
        },
    };

    let run = |session: &mut WorkspaceSession, dry_run, allow_dirty| {
        session.check_fix(
            request,
            CheckFixOptions {
                dry_run,
                include: &[],
                exclude: &[],
                allow_dirty,
            },
            |_| {},
        )
    };
    let type_queries = |events: &[String]| {
        events
            .iter()
            .filter(|query| query.contains("type_diagnostics("))
            .count()
    };

    let recorder = QueryRecorder::new(std::sync::Arc::default());
    let loaded = session
        .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
        .expect("the session loads")
        .loaded;
    loaded.db = loaded
        .db
        .rebuild_into(VlieDatabase::with_event_hook(recorder.hook()));

    // Dry-run finds a fix, emits a diff, and leaves workspace inputs intact.
    let (dry, drafts) = recorder.observe_drafts(|| run(&mut session, true, false));
    let dry = dry.expect("dry-run succeeds");
    assert_eq!(drafts.len(), 1);
    assert_eq!(type_queries(&drafts[0]), 2);
    assert_eq!(dry.fixed_count, 1);
    assert!(dry.diff.contains("-import p.Unused;"));
    let unused_src = "package p;\npublic class Unused {}\n";
    assert_eq!(
        dry.check.stats.bytes,
        original.len() + unused_src.len(),
        "check --fix stats must reflect the pre-fix source bytes"
    );
    assert_eq!(
        dry.check.stats.lines,
        original.lines().count() + unused_src.lines().count(),
        "check --fix stats must reflect the pre-fix source line count, not post-fix timings"
    );
    let snapshot = session
        .working_tree_snapshot(root)
        .expect("session remains loaded");
    let file = snapshot
        .get(&Vfs::canonical_path(&target_path))
        .expect("file indexed");
    assert_eq!(file.content.as_ref(), original);
    assert_eq!(file.hash, ContentHash::of(original));

    // A write refused in a non-git directory leaves workspace inputs intact.
    let err = run(&mut session, false, false)
        .err()
        .expect("expected dirty/non-git write refusal");
    assert!(matches!(err, CheckFixError::Write(_)));
    let snapshot = session
        .working_tree_snapshot(root)
        .expect("session remains loaded");
    let file = snapshot
        .get(&Vfs::canonical_path(&target_path))
        .expect("file indexed");
    assert_eq!(file.content.as_ref(), original);
    assert_eq!(file.hash, ContentHash::of(original));

    let (fixed, drafts) = recorder.observe_drafts(|| run(&mut session, false, true));
    assert_eq!(fixed.expect("write succeeds").fixed_count, 1);
    assert_eq!(drafts.len(), 1);
    assert_eq!(type_queries(&drafts[0]), 2);
    assert!(
        !std::fs::read_to_string(&target_path)
            .unwrap()
            .contains("import p.Unused;")
    );

    let (clean, drafts) = recorder.observe_drafts(|| run(&mut session, true, false));
    let clean = clean.expect("check succeeds after fixing");
    assert_eq!(clean.files_changed, 0);
    assert_eq!(clean.fixed_count, 0);
    assert!(drafts.is_empty());
}
