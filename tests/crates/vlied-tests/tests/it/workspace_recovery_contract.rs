// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::sync::{Arc, atomic::Ordering};
use vlied_check::Sources;
use vlied_engine::workspace_session::*;

#[test]
fn a_failed_cold_load_retires_the_previous_watch() {
    let _cache = crate::engine_test_cache();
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
    let cancelled = session.test_watcher_cancellation().unwrap();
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
    assert!(session.test_watcher_cancellation().is_none());
    assert!(cancelled.load(Ordering::Acquire));
    assert!(session.test_archive_stamps_empty());

    std::fs::write(&config, "").unwrap();
    assert!(
        !session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
    let replacement = &session.test_watcher_cancellation().unwrap();
    assert!(!Arc::ptr_eq(&cancelled, replacement));
    assert!(!replacement.load(Ordering::Acquire));
    session.hibernate();
    assert!(session.is_hibernated());
    assert!(session.test_watcher_cancellation().is_none());
}

#[test]
fn a_disk_fallback_does_not_outlive_an_editor_attached_call() {
    let _cache = crate::engine_test_cache();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("A.java"), "class A {}\n").unwrap();
    let mut session = WorkspaceSession::retained();
    let editor = vlie_lsp_session::session::SessionEndpoint::new(|_, _, _| Ok(()));
    session.set_editor(Some(editor));
    assert!(
        !session
            .prepare(root, None, Some(1), None, Sources::Project, &mut |_| {})
            .unwrap()
            .warm
    );
    let cancelled = session.test_watcher_cancellation().unwrap();
    assert!(session.is_loaded());
    session.set_editor(None);
    assert!(!session.is_loaded());
    assert!(session.test_watcher_cancellation().is_none());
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
    let _cache = crate::engine_test_cache();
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
    let _cache = crate::engine_test_cache();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let java = root.join("A.java");
    std::fs::write(&java, "class A {}\n").unwrap();
    let mut session = WorkspaceSession::retained();
    let check = |session: &mut WorkspaceSession| {
        session
            .check(
                vlied_check::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: vlied_check::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: vlied_check::CheckReporting {
                        strict: false,
                        measure: vlied_check::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap()
    };
    assert!(!check(&mut session).timings.warm);
    session.test_remove_watcher();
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

#[test]
fn warm_workspace_reloads_changed_extension_source_and_manifest() {
    let _cache = crate::engine_test_cache();
    // Isolate the per-user trust list from the developer and other tests.
    const CHILD_CONFIG: &str = "VLIE_TEST_EXTENSION_RELOAD_CONFIG";
    let Some(config_home) = std::env::var_os(CHILD_CONFIG) else {
        let config = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(
                    "workspace_recovery_contract::",
                    "warm_workspace_reloads_changed_extension_source_and_manifest"
                ),
                "--color",
                "never",
            ])
            .env(CHILD_CONFIG, config.path())
            .env("XDG_CONFIG_HOME", config.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    };
    let trust_config = PathBuf::from(config_home).join("vlie");
    assert_eq!(
        vlie_core::user_config_dir().as_deref(),
        Some(trust_config.as_path())
    );
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let extension = root.join(".vlie/extensions/local");
    std::fs::create_dir_all(&extension).unwrap();
    let manifest = extension.join("vlie-extension.toml");
    let entry = extension.join("main.star");
    std::fs::write(root.join("A.java"), "class A {}").unwrap();
    let manifest_text = "[extension]\nid = \"lombok\"\nversion = \"2.0.0\"\napi = \">=1.0, <2.0\"\nkinds = [\"plugin\"]\n[plugin]\nentry = \"main.star\"\n[enable]\nalways = true\n";
    std::fs::write(&manifest, manifest_text).unwrap();
    std::fs::write(
        &entry,
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
    let mut session = WorkspaceSession::retained();
    let check = |session: &mut WorkspaceSession| {
        session
            .check(
                vlied_check::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    scope: vlied_check::CheckScope::WorkingSet,
                    min_severity: None,
                    reporting: vlied_check::CheckReporting {
                        strict: false,
                        measure: vlied_check::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap()
    };
    let extension_hash = |session: &WorkspaceSession| {
        session
            .loaded()
            .unwrap()
            .db
            .active_extensions()
            .extensions
            .iter()
            .find(|extension| extension.id == "lombok")
            .map(|extension| extension.content_hash)
    };
    vlie_sync_dispatch::trust_workspace_in(root, Some(&trust_config)).unwrap();
    let initial = check(&mut session);
    assert!(!initial.timings.warm);
    assert!(initial.skipped_extensions.is_empty());
    assert!(
        initial
            .warnings
            .iter()
            .all(|warning| !warning.contains("wasn't loaded")),
        "{:?}",
        initial.warnings
    );
    let initial_hash = extension_hash(&session).unwrap();
    std::fs::write(&entry, "not_a_defined_function()\n").unwrap();
    let failed = check(&mut session);
    assert!(failed.timings.warm);
    assert!(
        failed
            .warnings
            .iter()
            .any(|warning| warning.contains("wasn't loaded"))
    );
    assert!(extension_hash(&session).is_none());
    std::fs::write(
        &entry,
        "PLUGIN = plugin(annotations = [], members = lambda cls: [])\n",
    )
    .unwrap();
    std::fs::write(&manifest, manifest_text.replace("2.0.0", "2.1.0")).unwrap();
    let repaired = check(&mut session);
    assert!(repaired.timings.warm);
    assert!(
        repaired
            .warnings
            .iter()
            .all(|warning| !warning.contains("wasn't loaded"))
    );
    let repaired_hash = extension_hash(&session).unwrap();
    assert_ne!(repaired_hash, initial_hash);
    std::fs::write(root.join(".vlie/extensions.lock"), "changed lock").unwrap();
    assert!(!check(&mut session).timings.warm);
    assert!(check(&mut session).timings.warm);
    assert_eq!(extension_hash(&session), Some(repaired_hash));
    assert!(vlie_sync_dispatch::revoke_workspace_in(root, Some(&trust_config)).unwrap());
    let revoked = check(&mut session);
    assert!(!revoked.timings.warm);
    assert_eq!(revoked.skipped_extensions, vec![extension]);
    assert_ne!(extension_hash(&session), Some(repaired_hash));
}
