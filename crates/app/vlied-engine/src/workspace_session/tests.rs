// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn a_failed_cold_load_retires_the_previous_watch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let mut session = WorkspaceSession::retained();
    assert!(
        !session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
    let cancelled = Arc::clone(&session.watcher.as_ref().unwrap().cancelled);
    assert!(!cancelled.load(Ordering::Acquire));

    let config = root.join(".vlie.toml");
    std::fs::write(&config, "[malformed").unwrap();
    assert!(
        session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .is_err()
    );
    assert!(!session.is_loaded());
    assert!(!session.is_hibernated());
    assert!(session.watcher.is_none());
    assert!(cancelled.load(Ordering::Acquire));
    assert!(session.archive_stamps.is_empty());

    std::fs::write(&config, "").unwrap();
    assert!(
        !session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
    let replacement = &session.watcher.as_ref().unwrap().cancelled;
    assert!(!Arc::ptr_eq(&cancelled, replacement));
    assert!(!replacement.load(Ordering::Acquire));
    session.hibernate();
    assert!(session.is_hibernated());
    assert!(session.watcher.is_none());
}

#[test]
fn a_disk_fallback_does_not_outlive_an_editor_attached_call() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    let mut session = WorkspaceSession::retained();
    let editor = vlie_lsp::session::SessionEndpoint::new(|_, _, _| Ok(()));
    session.set_editor(Some(editor));
    assert!(
        !session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
    let cancelled = Arc::clone(&session.watcher.as_ref().unwrap().cancelled);
    assert!(session.is_loaded());
    session.set_editor(None);
    assert!(!session.is_loaded());
    assert!(session.watcher.is_none());
    assert!(cancelled.load(Ordering::Acquire));

    // A following disk-only call can load and retain its own workspace again.
    assert!(
        !session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
    session.set_editor(None);
    assert!(session.is_loaded());
    assert!(
        session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
}

#[test]
fn hook_prior_buffer_selection_canonicalizes_each_path_once() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let supplied: Vec<(PathBuf, Arc<str>)> = (0..64)
        .map(|index| {
            (
                root.join(format!("F{index}.java")),
                Arc::from("class Before {}"),
            )
        })
        .collect();
    let paths: Vec<_> = supplied
        .iter()
        .map(|(path, _)| path.clone())
        .chain(std::iter::once(root.join("Missing.java")))
        .collect();
    HOOK_CANONICALIZATIONS.with(|count| count.set(0));
    let session = WorkspaceSession::default();
    assert_eq!(
        session.hook_before_buffers(&root, &paths, &supplied),
        supplied
    );
    assert!(HOOK_CANONICALIZATIONS.with(std::cell::Cell::get) <= supplied.len() + paths.len());
}

#[test]
fn warm_workspace_detects_disk_changes_without_watcher() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let java = root.join("A.java");
    std::fs::write(&java, "class A {}\n").unwrap();
    let mut session = WorkspaceSession::retained();
    let check = |session: &mut WorkspaceSession| {
        session
            .check(
                crate::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: crate::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: crate::CheckReporting {
                        strict: false,
                        measure: crate::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap()
    };
    assert!(!check(&mut session).timings.warm);
    session.watcher = None;
    let modified = java.metadata().unwrap().modified().unwrap();
    std::fs::write(&java, "class A { \n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&java)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let changed = check(&mut session);
    assert!(changed.timings.warm);
    assert!(!changed.diagnostics.is_empty());
    std::fs::remove_file(java).unwrap();
    std::fs::write(root.join("B.kt"), "fun broken( {\n").unwrap();
    let changed = check(&mut session);
    assert!(changed.timings.warm);
    assert_eq!(changed.files_indexed, 1);
    assert!(!changed.diagnostics.is_empty());
}
