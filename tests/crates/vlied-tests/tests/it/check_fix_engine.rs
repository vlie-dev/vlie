// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie::cli::OutputFormat;
use vlie_core::ContentHash;
use vlie_vfs::Vfs;
use vlied_engine::check_fix::{CheckFixError, CheckFixOptions};
use vlied_engine::{CheckRequest, CheckReporting, CheckScope, Measure, WorkspaceSession};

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
