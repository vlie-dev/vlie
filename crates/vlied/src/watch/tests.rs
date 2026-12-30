// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use vlie::cli::OutputFormat;
use vlie_common::FileId;
use vlie_salsa::{Db as _, VlieDatabase};
use vlie_vfs::{ChangeKind, ChangePipeline, FileDurability, SourceRootId, SourceRootRegistry, Vfs};

use super::*;

#[test]
fn emit_watch_output_writes_and_overwrites_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let out_path = tmp.path().join("watch.compact");

    emit_watch_output(
        "A.java:1:1:1:6: error: J01001: first\n",
        Some(&out_path),
        &mut std::io::sink(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&out_path).unwrap(),
        "A.java:1:1:1:6: error: J01001: first\n"
    );

    emit_watch_output(
        "B.java:2:1:2:4: error: J01001: second\n",
        Some(&out_path),
        &mut std::io::sink(),
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(&out_path).unwrap(),
        "B.java:2:1:2:4: error: J01001: second\n"
    );
}

/// `emit_watch_output` and `run_check_watch` surface unwritable `--output`
/// paths as `WatchError::Output` (failing on the initial pass before
/// entering the watch loop).
#[test]
fn watch_output_returns_output_error_when_path_is_unwritable() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Bad.java"), "class Bad {").unwrap();
    let bad_path = tmp.path().join("missing-dir/watch.compact");

    let err = emit_watch_output("payload\n", Some(&bad_path), &mut std::io::sink())
        .expect_err("unwritable output path must return WatchError::Output");
    assert!(std::error::Error::source(&err).is_some());
    let WatchError::Output { path, source } = err else {
        panic!("expected WatchError::Output, got {err:?}");
    };
    assert_eq!(path, bad_path);
    assert_eq!(source.kind(), std::io::ErrorKind::NotFound);

    let watch_err = run_check_watch(
        tmp.path(),
        &WatchOptions {
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: OutputFormat::Compact,
            color: false,
            output_path: Some(&bad_path),
            quiet: true,
            jobs: None,
            scope: WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        },
        &mut std::io::sink(),
        &mut std::io::sink(),
    )
    .expect_err("run_check_watch must fail on initial pass for unwritable --output");
    let WatchError::Output { path, source } = watch_err else {
        panic!("expected WatchError::Output, got {watch_err:?}");
    };
    assert_eq!(path, bad_path);
    assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
}

/// A project whose model names a dependency archive that doesn't exist,
/// with one syntax error so the check has a diagnostic to write.
fn project_missing_an_archive() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::TempDir::new().unwrap();
    let src = tmp.path().join("src/main/java");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("Bad.java"), "class Bad {").unwrap();
    let missing = tmp.path().join("libs/missing-1.0.jar");
    let model = serde_json::json!({
        "version": 2,
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{
                "path": src.to_string_lossy(),
                "kind": "source",
                "language": "java",
                "generated": false
            }],
            "dependencies": [{
                "id": "g:missing:1.0",
                "group": "g",
                "artifact": "missing",
                "version": "1.0",
                "path": missing.to_string_lossy(),
                "scope": "compile"
            }]
        }]
    });
    std::fs::create_dir_all(tmp.path().join(".vlie")).unwrap();
    std::fs::write(tmp.path().join(".vlie/project.json"), model.to_string()).unwrap();
    (tmp, missing)
}

/// A writer whose every write fails, as a closed pipe's does.
struct FailingWriter;

impl std::io::Write for FailingWriter {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }
}

/// `check --watch` names the dependency archive its classpath left off on
/// stderr, and stops with the write error once its diagnostics can't be
/// delivered, rather than watch on and deliver nothing.
#[test]
fn watch_warns_of_a_missing_archive_and_stops_when_output_fails() {
    let (tmp, missing) = project_missing_an_archive();
    let mut stderr = Vec::new();
    let result = run_check_watch(
        tmp.path(),
        &WatchOptions {
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: OutputFormat::Json,
            color: false,
            output_path: None,
            quiet: false,
            jobs: None,
            scope: WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        },
        &mut FailingWriter,
        &mut stderr,
    );
    assert!(
        matches!(result, Err(WatchError::Stream(ref e)) if e.kind() == std::io::ErrorKind::BrokenPipe),
        "{result:?}"
    );
    let stderr = String::from_utf8(stderr).unwrap();
    assert!(
        stderr.contains(&format!("warning: JAR not found: {}", missing.display())),
        "{stderr}"
    );
}

/// REQ-8661: classpath warnings discovered before `.vlie.toml` is parsed
/// are delivered immediately, so a configuration error never drops them in
/// `run_check_scoped`, `run_check_watch`, or `Session::open`.

/// content updates into the Salsa database.
#[test]
fn change_propagation_mock_watcher_to_salsa() {
    use vlie_vfs::{ChangeEvent, RawFileEvent};

    let tmp = tempfile::TempDir::new().unwrap();
    let src_path = tmp.path().join("Foo.java");
    std::fs::write(&src_path, "class Foo {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    assert_eq!(report.files_indexed.len(), 1);
    let file_id = report.files_indexed[0];

    let sf = db.lookup_file(file_id).unwrap();
    assert_eq!(sf.content(&db).as_ref(), "class Foo {}");
    let diags_before = vlie_parser::queries::syntax_diagnostics(&db, sf);
    assert!(diags_before.is_empty(), "no initial diagnostics");

    // Wire up the pipeline (as run_check_watch would)
    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

    // Simulate watcher: overwrite file on disk, then submit a disk Modified event
    std::fs::write(&src_path, "class Foo {").unwrap(); // broken syntax
    let canonical = src_path.canonicalize().unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: canonical,
        kind: ChangeKind::Modified,
    }));

    let changes = pipeline.drain();
    assert!(
        !changes.is_empty(),
        "pipeline should have produced a change"
    );

    let summary = vlie_workspace::apply_validated_changes(
        &mut db,
        pipeline.vfs_mut(),
        &report.layout,
        changes,
    );
    assert!(summary.removed.is_empty());
    assert!(summary.added.is_empty());

    // Salsa should now see the updated content
    let sf_after = db.lookup_file(file_id).unwrap();
    assert_eq!(sf_after.content(&db).as_ref(), "class Foo {");

    let diags_after = vlie_parser::queries::syntax_diagnostics(&db, sf_after);
    assert!(
        !diags_after.is_empty(),
        "broken file should produce parse diagnostics after update"
    );
}

/// New file created on disk is added to the Salsa workspace via the pipeline.
#[test]
fn change_propagation_new_file_added_to_workspace() {
    use vlie_vfs::{ChangeEvent, RawFileEvent};

    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("Existing.java"), "class Existing {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    assert_eq!(report.files_indexed.len(), 1);

    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

    // Write a new file and simulate a Created watcher event
    let new_path = tmp.path().join("New.java");
    std::fs::write(&new_path, "class New {}").unwrap();
    let canonical = new_path.canonicalize().unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: canonical,
        kind: ChangeKind::Created,
    }));

    let changes = pipeline.drain();
    let summary = vlie_workspace::apply_validated_changes(
        &mut db,
        pipeline.vfs_mut(),
        &report.layout,
        changes,
    );

    assert_eq!(summary.added.len(), 1, "new file should be in added list");
    let new_id = summary.added[0];

    let workspace = db.workspace().unwrap();
    let files: rustc_hash::FxHashSet<FileId> = workspace.files(&db).iter().copied().collect();
    assert!(
        files.contains(&new_id),
        "new file should appear in workspace"
    );

    let sf = db.lookup_file(new_id).unwrap();
    assert_eq!(sf.content(&db).as_ref(), "class New {}");
}

/// Deleted file on disk is removed from the Salsa workspace via the pipeline.
#[test]
fn change_propagation_deleted_file_removed_from_workspace() {
    use vlie_vfs::{ChangeEvent, RawFileEvent};

    let tmp = tempfile::TempDir::new().unwrap();
    let keep_path = tmp.path().join("Keep.java");
    let del_path = tmp.path().join("Delete.java");
    std::fs::write(&keep_path, "class Keep {}").unwrap();
    std::fs::write(&del_path, "class Delete {}").unwrap();

    let mut db = VlieDatabase::new();
    let mut vfs = Vfs::new();
    let report = vlie_workspace::bootstrap_workspace(&mut db, &mut vfs, tmp.path());
    assert_eq!(report.files_indexed.len(), 2);

    // Canonicalize while the file still exists; canonicalize fails once it is gone.
    let del_canonical = del_path.canonicalize().unwrap();
    let del_id = vfs.lookup(&del_canonical).unwrap();

    let mut registry = SourceRootRegistry::new();
    registry.add(
        tmp.path().to_path_buf(),
        SourceRootId::new(0),
        FileDurability::Medium,
    );
    let (mut pipeline, _senders) = ChangePipeline::new(vfs, registry);

    std::fs::remove_file(&del_path).unwrap();
    pipeline.submit(ChangeEvent::Disk(RawFileEvent {
        path: del_canonical,
        kind: ChangeKind::Deleted,
    }));

    let changes = pipeline.drain();
    let summary = vlie_workspace::apply_validated_changes(
        &mut db,
        pipeline.vfs_mut(),
        &report.layout,
        changes,
    );

    assert_eq!(summary.removed, vec![del_id]);

    let workspace = db.workspace().unwrap();
    let files: rustc_hash::FxHashSet<FileId> = workspace.files(&db).iter().copied().collect();
    assert!(
        !files.contains(&del_id),
        "deleted file must be absent from workspace"
    );
    assert!(db.lookup_file(del_id).is_none());
}

/// `--jobs` reaches the watch's loaded session and wins over
/// `[analysis].jobs` in `.vlie.toml`.
#[test]
fn the_jobs_flag_sets_the_session_worker_count() {
    let tmp = tempfile::TempDir::new().unwrap();
    std::fs::write(tmp.path().join("A.java"), "class A {}\n").unwrap();
    std::fs::write(tmp.path().join(".vlie.toml"), "[analysis]\njobs = 3\n").unwrap();
    let threads = |jobs| {
        let options = WatchOptions {
            strict: false,
            baseline: None,
            daemon_process: None,
            stale_build_files: &[],
            config_path: None,
            format: vlie::cli::OutputFormat::Text,
            color: false,
            output_path: None,
            quiet: true,
            jobs,
            scope: crate::WatchScope::All,
            synced: false,
            min_severity: None,
            limit: None,
        };
        load_for_watch(tmp.path(), &options, &mut |_| {})
            .unwrap()
            .jobs
            .threads()
    };
    assert_eq!(threads(None), 3);
    assert_eq!(threads(Some(1)), 1);
}

/// A watcher that registers no root is no change source, while one that
/// registers any root is.
#[test]
fn a_watcher_over_no_registered_root_fails() {
    let roots = vec![PathBuf::from("/a"), PathBuf::from("/b")];
    let error = watch_roots(&roots, |_| Err("denied")).unwrap_err();
    assert!(error.contains("none of the 2"), "{error}");
    assert!(
        watch_roots(&roots, |root| if root.ends_with("a") {
            Err("denied")
        } else {
            Ok(())
        })
        .is_ok()
    );
    assert!(watch_roots::<String>(&[], |_| unreachable!()).is_ok());
}

/// When the watcher watches no root and the scanner's thread fails too,
/// the watch has no change source and says why for each.
#[test]
fn both_change_sources_failing_is_no_change_source() {
    let roots = vec![PathBuf::from("/a")];
    let watcher: Result<(), String> = watch_roots(&roots, |_| Err("denied"));
    let scanner: std::io::Result<()> = Err(std::io::Error::other("no thread"));
    match change_sources(watcher, scanner, &mut std::io::sink()) {
        Err(WatchError::NoChangeSource { watcher, scanner }) => {
            assert!(watcher.contains("denied"), "{watcher}");
            assert_eq!(scanner.to_string(), "no thread");
        }
        other => panic!("expected NoChangeSource, got {:?}", other.map(|_| ())),
    }
    assert!(matches!(
        change_sources(
            Ok(()),
            Err::<(), _>(std::io::Error::other("no thread")),
            &mut std::io::sink()
        ),
        Ok((Some(()), None))
    ));
    assert!(matches!(
        change_sources(
            Err::<(), _>("denied".to_string()),
            Ok(()),
            &mut std::io::sink()
        ),
        Ok((None, Some(())))
    ));
}
