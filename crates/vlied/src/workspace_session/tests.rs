// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use super::*;
use salsa::Database as _;

#[test]
fn cancellation_is_local_and_late_interrupts_do_not_cancel_the_next_call() {
    let first = vlie_salsa::VlieDatabase::new();
    let second = vlie_salsa::VlieDatabase::new();
    let call = CallCancellation::default();
    call.attach(&first);
    call.cancel();
    assert!(first.cancellation_token().is_cancelled());
    assert!(!second.cancellation_token().is_cancelled());
    assert!(call.finish());
    let completed = CallCancellation::default();
    completed.attach(&second);
    assert!(!completed.finish());
    completed.cancel();
    assert!(!second.cancellation_token().is_cancelled());
}

#[test]
fn rename_preview_preserves_a_java_getter_read_as_a_kotlin_property() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let java = root.join("J.java");
    let text = "package p;\npublic class J { public String getName() { return \"\"; } }";
    std::fs::write(&java, text).unwrap();
    std::fs::write(
        root.join("F.kt"),
        "package q\nimport p.J\nfun f(j: J): String = j.name",
    )
    .unwrap();
    let offset = u32::try_from(text.find("getName").unwrap()).unwrap();
    let mut session = WorkspaceSession::default();
    for expected_warm in [false, true] {
        let QueryResult { count, warm, .. } = session
            .query(
                root,
                vlie::cli::QueryOperation::Rename,
                Some(&java),
                Some(offset),
            )
            .unwrap();
        assert_eq!(count, 2);
        assert_eq!(warm, expected_warm);
        assert_eq!(std::fs::read_to_string(&java).unwrap(), text);
    }
}

/// A hibernated session holds no database, and its next call loads one
/// that sees what changed on disk meanwhile.
#[test]
fn a_hibernated_session_loads_again_on_its_next_call() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("A.java");
    std::fs::write(&file, "class A {}").unwrap();
    let mut session = WorkspaceSession::retained();
    assert!(!session.is_hibernated());
    assert!(
        !session
            .prepare(dir.path(), None, None, None, &mut |_| {})
            .unwrap()
            .warm
    );
    session.sweep_memos();
    assert!(
        session
            .prepare(dir.path(), None, None, None, &mut |_| {})
            .unwrap()
            .warm
    );
    session.hibernate();
    assert!(session.is_hibernated() && !session.is_loaded());
    std::fs::write(dir.path().join("B.java"), "class B {}").unwrap();
    let prepared = session
        .prepare(dir.path(), None, None, None, &mut |_| {})
        .unwrap();
    assert!(!prepared.warm);
    assert_eq!(prepared.loaded.files_indexed.len(), 2);
    assert!(!session.is_hibernated());
}

#[test]
fn processor_and_captured_class_arrivals_and_edits_invalidate_bootstrap() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let source = root.join("src");
    let processor = root.join("processors");
    let generated = root.join("output/Generated.class");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    std::fs::write(source.join("A.java"), "class A {}").unwrap();
    let model = serde_json::json!({"version": 2, "modules": [{
        "id": ":app", "path": ".", "source_roots": [{"path": source, "kind": "source", "language": "java"}],
        "compiler": {"java_compiler_args": ["-processorpath", processor]}
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let captured = serde_json::json!({"version": 1, "compilations": [{
        "module": ":app", "generated": [{"name": "Generated", "file": generated}]
    }]});
    std::fs::write(root.join(".vlie/captured.json"), captured.to_string()).unwrap();

    let mut session = WorkspaceSession::default();
    let warm = |session: &mut WorkspaceSession| {
        session
            .prepare(root, None, Some(1), None, &mut |_| {})
            .unwrap()
            .warm
    };
    assert!(!warm(&mut session));
    assert!(warm(&mut session));
    std::fs::create_dir(&processor).unwrap();
    std::fs::write(processor.join("Processor.class"), b"first").unwrap();
    assert!(!warm(&mut session));
    assert!(warm(&mut session));
    std::fs::write(processor.join("Processor.class"), b"other").unwrap();
    assert!(!warm(&mut session));
    assert!(warm(&mut session));

    std::fs::create_dir(generated.parent().unwrap()).unwrap();
    std::fs::write(&generated, b"first").unwrap();
    assert!(!warm(&mut session));
    assert!(warm(&mut session));
    let mtime = generated.metadata().unwrap().modified().unwrap();
    std::fs::write(&generated, b"other").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&generated)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(mtime))
        .unwrap();
    assert!(!warm(&mut session));
    assert!(warm(&mut session));
}

#[cfg(unix)]
#[test]
fn retargeted_source_root_rebuilds_the_session() {
    let project = tempfile::tempdir().unwrap();
    let sources = tempfile::tempdir().unwrap();
    let first = sources.path().join("first");
    let second = sources.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    std::fs::write(first.join("A.java"), "class A {}").unwrap();
    std::fs::write(second.join("B.java"), "class B {}").unwrap();
    let root = project.path();
    let link = root.join("src");
    std::os::unix::fs::symlink(&first, &link).unwrap();
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let model = serde_json::json!({"version": 2, "modules": [{
        "id": ":app", "path": ".", "source_roots": [{"path": link, "kind": "source", "language": "java"}]
    }]});
    std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    let mut session = WorkspaceSession::default();
    let prepared = session
        .prepare(root, None, Some(1), None, &mut |_| {})
        .unwrap();
    assert!(!prepared.warm);
    assert!(prepared.loaded.vfs.lookup(&first.join("A.java")).is_some());
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&second, &link).unwrap();
    let prepared = session
        .prepare(root, None, Some(1), None, &mut |_| {})
        .unwrap();
    assert!(!prepared.warm);
    assert!(prepared.loaded.vfs.lookup(&first.join("A.java")).is_none());
    assert!(prepared.loaded.vfs.lookup(&second.join("B.java")).is_some());
}

#[test]
fn omitted_copy_changes_reconcile_without_a_watcher() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let first = root.join("first");
    let second = root.join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    std::fs::write(first.join("A.java"), "class A {}").unwrap();
    let copy = second.join("A.java");
    std::fs::write(&copy, "class A {}").unwrap();
    let mut session = WorkspaceSession::default();
    let prepare = |session: &mut WorkspaceSession| {
        let prepared = session
            .prepare(root, None, Some(1), None, &mut |_| {})
            .unwrap();
        (prepared.warm, prepared.loaded.files_indexed.len())
    };
    assert_eq!(prepare(&mut session), (false, 1));
    assert_eq!(prepare(&mut session), (true, 1));
    let mtime = copy.metadata().unwrap().modified().unwrap();
    std::fs::write(&copy, "class B {}").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&copy)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(mtime))
        .unwrap();
    assert_eq!(prepare(&mut session), (true, 2));
    std::fs::write(&copy, "class A {}").unwrap();
    assert_eq!(prepare(&mut session), (true, 1));
    assert_eq!(prepare(&mut session), (true, 1));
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
                    only: None,
                    min_severity: None,
                    reporting: crate::CheckReporting {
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

#[test]
fn warm_workspace_reloads_changed_extension_source_and_manifest() {
    // Isolate the per-user trust list from the developer and other tests.
    const CHILD_CONFIG: &str = "VLIE_TEST_EXTENSION_RELOAD_CONFIG";
    let Some(config_home) = std::env::var_os(CHILD_CONFIG) else {
        let config = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                concat!(
                    "workspace_session::tests::",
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
        vlie_common::user_config_dir().as_deref(),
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
                crate::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    only: None,
                    min_severity: None,
                    reporting: crate::CheckReporting {
                        measure: crate::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap()
    };
    let extension_hash = |session: &WorkspaceSession| {
        session
            .loaded
            .as_ref()
            .unwrap()
            .db
            .active_extensions()
            .extensions
            .iter()
            .find(|extension| extension.id == "lombok")
            .map(|extension| extension.content_hash)
    };
    vlie_project::trust_workspace_in(root, Some(&trust_config)).unwrap();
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
    assert!(vlie_project::revoke_workspace_in(root, Some(&trust_config)).unwrap());
    let revoked = check(&mut session);
    assert!(!revoked.timings.warm);
    assert_eq!(revoked.skipped_extensions, vec![extension]);
    assert_ne!(extension_hash(&session), Some(repaired_hash));
}

/// A hibernated session reads the configuration and the project model again,
/// so its next call answers from what they say by then.
#[test]
fn a_hibernated_session_loads_the_changed_configuration_and_model() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    // A redundant projection, which Kotlin warns of without a stdlib.
    let warning = "class Consumer<in T>\nclass S\nfun f(): Consumer<in S>? = null\n";
    for (source_root, name) in [("first", "A.kt"), ("second", "B.kt")] {
        std::fs::create_dir(root.join(source_root)).unwrap();
        std::fs::write(root.join(source_root).join(name), warning).unwrap();
    }
    std::fs::create_dir(root.join(".vlie")).unwrap();
    let model = |source_root: &str| {
        let model = serde_json::json!({"version": 2, "modules": [{
            "id": ":app", "path": ".", "source_roots": [
                {"path": root.join(source_root), "kind": "source", "language": "kotlin"}
            ]
        }]});
        std::fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    };
    model("first");
    let mut session = WorkspaceSession::retained();
    let check = |session: &mut WorkspaceSession| {
        let outcome = session
            .check(
                crate::CheckRequest {
                    project_dir: root,
                    config_path: None,
                    jobs_flag: Some(1),
                    only: None,
                    min_severity: None,
                    reporting: crate::CheckReporting {
                        measure: crate::Measure::default(),
                        format: vlie::cli::OutputFormat::Text,
                    },
                },
                |_| {},
            )
            .unwrap();
        let files: Vec<_> = outcome
            .diagnostics
            .iter()
            .map(|diagnostic| {
                let file = diagnostic.path.display();
                format!("{file}: {:?}", diagnostic.diagnostic)
            })
            .collect();
        (outcome.timings.warm, files.join("\n"))
    };
    let (_, found) = check(&mut session);
    assert!(found.contains("A.kt") && !found.contains("B.kt"), "{found}");

    session.hibernate();
    model("second");
    let (warm, found) = check(&mut session);
    assert!(!warm);
    assert!(found.contains("B.kt") && !found.contains("A.kt"), "{found}");

    session.hibernate();
    let rules = "[lint.rules]\n\"K09018\" = \"off\"\n";
    std::fs::write(root.join(".vlie.toml"), rules).unwrap();
    let (warm, found) = check(&mut session);
    assert!(!warm);
    assert!(!found.contains("B.kt"), "{found}");
}
