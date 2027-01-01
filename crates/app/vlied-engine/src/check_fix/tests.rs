// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::ContentHash;

use super::*;
use crate::Measure;

#[test]
fn capped_views_are_incomplete_for_the_fixpoint() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("A.java"),
        format!(
            "class A {{ void f() {{ {} }} }}",
            "int x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1)
        ),
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("B.kt"),
        format!(
            "class B {{ fun f() {{ {} }} }}",
            "val x = ; ".repeat(vlie_parse_queries::MAX_ERRORS_PER_FILE + 1)
        ),
    )
    .unwrap();
    let (loaded, _) = crate::load(tmp.path(), None, Some(1), None, &mut |_| {}).unwrap();
    for name in ["A.java", "B.kt"] {
        let path = Vfs::canonical_path(&tmp.path().join(name));
        let id = loaded.vfs.lookup(&path).unwrap();
        let source = loaded.db.lookup_file(id).unwrap();
        let report = vlie_analysis::compute_file_diagnostics(
            &loaded.db,
            source,
            vlie_salsa::AvailabilityLevel::FullSemantic,
        );
        assert!(report.capped && !report.partial, "{name}");
        assert!(analyzed_fixpoint_view(&loaded.db, id).partial, "{name}");
    }
}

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
    let loaded = session.loaded().unwrap();
    for (path, original) in paths.iter().zip(originals) {
        assert_eq!(std::fs::read_to_string(path).unwrap(), original);
        let file = loaded.vfs.lookup(&Vfs::canonical_path(path)).unwrap();
        assert_eq!(
            loaded
                .db
                .lookup_file(file)
                .unwrap()
                .content(&loaded.db)
                .as_ref(),
            original
        );
    }
}

/// A check with fixes keeps its baseline and restores its overlays even
/// when the final diagnostic collection rebuilds the database.
#[test]
fn dry_run_reports_and_restores_overlays_after_rebuild() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    let original = "import p.Unused;\nclass C0 {}\n";
    std::fs::write(root.join("C0.java"), original).unwrap();
    std::fs::create_dir(root.join("p")).unwrap();
    std::fs::write(
        root.join("p/Unused.java"),
        "package p; public class Unused {}",
    )
    .unwrap();
    for i in 1..Waves::CHECK_SIZE.get() {
        std::fs::write(root.join(format!("C{i}.kt")), format!("class C{i}")).unwrap();
    }

    let mut session = WorkspaceSession::retained();
    let baseline = Arc::new(vlie_salsa::Baseline::new(root, root));
    session.set_baseline_override(Some(baseline.clone()));
    let prepared = session
        .prepare(root, None, Some(2), None, Sources::Project, &mut |_| {})
        .unwrap();
    let loaded = prepared.loaded;
    loaded.store = None;
    let file = loaded.vfs.lookup(&root.join("C0.java")).unwrap();
    crate::waves::seed_rebuild_pressure(&loaded.db);

    let dry = session
        .check_fix(
            CheckRequest {
                project_dir: root,
                config_path: None,
                jobs_flag: Some(2),
                scope: CheckScope::WorkingSet,
                min_severity: None,
                reporting: CheckReporting {
                    strict: false,
                    measure: Measure::default(),
                    format: OutputFormat::Compact,
                },
            },
            CheckFixOptions {
                dry_run: true,
                include: &["C0.java".into()],
                exclude: &[],
                allow_dirty: false,
            },
            |_| {},
        )
        .unwrap();
    assert!(dry.check.timings.warm);
    assert_eq!(dry.check.file_timings.len(), Waves::CHECK_SIZE.get() + 1);
    assert_eq!(dry.check.baseline, Some(baseline));
    assert_eq!(dry.fixed_count, 1);
    assert!(dry.diff.contains("-import p.Unused;"));
    let loaded = session.loaded().unwrap();
    let source = loaded.db.lookup_file(file).unwrap();
    assert_eq!(source.content(&loaded.db).as_ref(), original);
    assert_eq!(source.content_hash(&loaded.db), ContentHash::of(original));
    assert_eq!(
        std::fs::read_to_string(root.join("C0.java")).unwrap(),
        original,
    );
    assert!(
        loaded
            .files_indexed
            .iter()
            .filter(|&&id| id != file)
            .all(|&id| {
                loaded
                    .db
                    .lookup_file(id)
                    .unwrap()
                    .persisted(&loaded.db)
                    .is_some()
            }),
        "the final check must have carried the unchanged item trees across a rebuild"
    );
}

/// A retained `WorkspaceSession` restores all in-memory overlays and
/// content hashes on `--dry-run` and on write failure (refusal without
/// `--allow-dirty`).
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

    // 1. Dry-run finds a fix, emits diff, and restores DB overlay.
    let dry = session
        .check_fix(
            request,
            CheckFixOptions {
                dry_run: true,
                include: &[],
                exclude: &[],
                allow_dirty: false,
            },
            |_| {},
        )
        .expect("dry-run succeeds");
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
    let loaded = session.loaded().expect("session remains loaded");
    let file_id = loaded
        .vfs
        .lookup(&Vfs::canonical_path(&target_path))
        .expect("file indexed");
    let sf = loaded.db.lookup_file(file_id).unwrap();
    assert_eq!(sf.content(&loaded.db).as_ref(), original);
    assert_eq!(sf.content_hash(&loaded.db), ContentHash::of(original));

    // 2. Write refusal without `--allow-dirty` in non-git dir restores DB overlay.
    let err = session
        .check_fix(
            request,
            CheckFixOptions {
                dry_run: false,
                include: &[],
                exclude: &[],
                allow_dirty: false,
            },
            |_| {},
        )
        .err()
        .expect("expected dirty/non-git write refusal");
    assert!(matches!(err, CheckFixError::Write(_)));
    let loaded = session.loaded().expect("session remains loaded");
    let sf = loaded.db.lookup_file(file_id).unwrap();
    assert_eq!(sf.content(&loaded.db).as_ref(), original);
    assert_eq!(sf.content_hash(&loaded.db), ContentHash::of(original));
}
