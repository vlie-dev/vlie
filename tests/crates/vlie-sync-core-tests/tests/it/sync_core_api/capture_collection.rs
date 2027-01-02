// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::{Path, PathBuf};
    use vlie_sync_core::capture::collect::{
        CaptureCollectionSource, collect_from, drop_recompiled_from,
    };
    use vlie_sync_core::capture::{CaptureKit, CapturedModel, collect, load_captured};
    use vlie_sync_core::{ProjectConfig, SyncOptions};
    use vlie_test_mocks::capture_collection::MemoryCaptureCollection;

    /// The plugin turns itself off on a javac whose internals it can't
    /// reach, here one started without the exports it reads, and the sync's
    /// capture then says the capture was off instead of holding nothing.
    #[test]
    fn a_plugin_that_turns_itself_off_is_reported() {
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let options = SyncOptions::new(PathBuf::new());
        let kit = CaptureKit::prepare(&java_home, &options).expect("the plugin didn't build");
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let source = root.join("A.java");
        std::fs::write(&source, "class A {}\n").unwrap();
        // javac's own launcher, with the plugin on the class path and no
        // `--add-exports`: the plugin's first touch of javac's internals
        // fails to link.
        let mut javac = CaptureKit::apply_or_clear_request(
            Some(&kit),
            vlie_core::ProcessRequest::new(java_home.join("bin").join("javac")),
        )
        .command();
        let output = javac
            .arg("-proc:none")
            .arg("-cp")
            .arg(&kit.home)
            .arg("-d")
            .arg(root.join("out"))
            .arg(&source)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let config: ProjectConfig =
            serde_json::from_str(r#"{"version": 1, "modules": []}"#).unwrap();
        let model = collect(&root, &config, &kit)
            .expect("the capture is readable")
            .expect("no capture written");
        let report = model.report().expect("the capture reads as on");
        assert!(report.contains("turned itself off"), "{report}");
        assert_eq!(load_captured(&root).and_then(|m| m.report()), Some(report));
    }

    /// Maven runs `compile` once more after a failed goal: what it compiles
    /// again replaces the earlier capture, and what it finds up to date keeps
    /// the only one it has.
    #[test]
    fn a_compilation_that_ran_again_is_kept_once() {
        let source = MemoryCaptureCollection::new("/virtual/build");
        let kit = memory_kit(&source, "capture");
        let capture = |name: &str, output: serde_json::Value| {
            let header = serde_json::json!({"compilation": true, "output": output});
            source
                .files
                .borrow_mut()
                .file(kit.dir.join(name), format!("{header}\n"));
        };
        capture("a1.jsonl", "/p/a/classes".into());
        capture("b1.jsonl", "/p/b/classes".into());
        capture("c1.jsonl", serde_json::Value::Null);
        source
            .files
            .borrow_mut()
            .file(kit.dir.join("off-1.jsonl"), "{\"off\": \"why\"}\n");
        let held = || {
            source
                .entries(&kit.dir)
                .unwrap()
                .into_iter()
                .map(|path| path.file_name().unwrap().to_os_string())
        };
        let earlier = held().collect();
        capture("b2.jsonl", "/p/b/classes".into());
        capture("c2.jsonl", serde_json::Value::Null);
        drop_recompiled_from(&source, &kit, &earlier);
        let mut kept: Vec<_> = held().collect();
        kept.sort();
        assert_eq!(
            kept,
            [
                "a1.jsonl",
                "b2.jsonl",
                "c1.jsonl",
                "c2.jsonl",
                "off-1.jsonl"
            ]
        );
    }

    /// A kit that writes into `dir`, whose plugin no test runs.
    fn kit(dir: &Path) -> CaptureKit {
        std::fs::create_dir_all(dir).unwrap();
        CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: dir.to_path_buf(),
            jdk: PathBuf::new(),
        }
    }

    fn memory_kit(source: &MemoryCaptureCollection, name: &str) -> CaptureKit {
        let dir = Path::new("/virtual/build").join(name);
        source.files.borrow_mut().directory(&dir);
        CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir,
            jdk: PathBuf::new(),
        }
    }

    fn no_modules() -> ProjectConfig {
        serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap()
    }

    /// Every compile of a JDK gives the same reason, which the report names
    /// once, and a capture that breaks off or can't be read is named too.
    #[test]
    fn reasons_are_reported_once_and_lost_lines_never_silently() {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let kit = memory_kit(&source, "capture");
        let write =
            |name: &str, text: &[u8]| source.files.borrow_mut().file(kit.dir.join(name), text);
        write("a.jsonl", b"{\"off\":\"old JDK\"}\n");
        write("b.jsonl", b"{\"disabled\":\"Oops\"}\n");
        write("c.jsonl", b"{\"off\":\"old JDK\"}\n");
        write("d.jsonl", b"{\"compilation\":true}\n{\"key\":\"compi");
        write("e.jsonl", b"\xff\n");
        write("jdk-1.answer", b"not a compilation");
        let model = collect_from(&source, root, &no_modules(), &kit)
            .unwrap()
            .unwrap();
        let [old, disabled, early, unreadable] = model.off.as_slice() else {
            panic!("{:?}", model.off);
        };
        assert_eq!(old, "old JDK");
        assert!(disabled.contains("turned itself off"), "{disabled}");
        assert!(early.contains("ends early"), "{early}");
        assert!(unreadable.contains("couldn't be read"), "{unreadable}");
        assert!(source.discarded.borrow().contains(&kit.dir));
        assert_eq!(source.records.borrow().get(root), Some(&model));
    }

    /// A record that can't be written is an error, because the earlier sync's
    /// diagnostics would otherwise read as this one's.
    #[test]
    fn an_unwritable_record_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit(&tmp.path().join("capture"));
        std::fs::write(kit.dir.join("a.jsonl"), "{\"off\":\"x\"}\n").unwrap();
        std::fs::write(tmp.path().join(".vlie"), "a file, not a directory").unwrap();
        assert!(collect(tmp.path(), &no_modules(), &kit).is_err());
        assert!(!kit.dir.exists());
    }

    #[test]
    fn capture_collection_preserves_enabled_previous_record_on_no_compile_and_replaces_disabled_record()
     {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let model = no_modules();
        let kit = memory_kit(&source, "empty");
        assert_eq!(collect_from(&source, root, &model, &kit).unwrap(), None);
        assert!(source.records.borrow().is_empty());
        let earlier = CapturedModel::without_plugin(Some("old".into()), "previous".into());
        source
            .records
            .borrow_mut()
            .insert(root.to_path_buf(), earlier.clone());
        let kit = memory_kit(&source, "up-to-date");
        source
            .files
            .borrow_mut()
            .file(kit.dir.join("jdk.answer"), "{}");
        assert_eq!(collect_from(&source, root, &model, &kit).unwrap(), None);
        assert_eq!(source.records.borrow().get(root), Some(&earlier));
        source.records.borrow_mut().insert(
            root.to_path_buf(),
            CapturedModel::disabled(Some("old".into())),
        );
        let kit = memory_kit(&source, "enabled-again");
        let mut model = model;
        model.synced_at = Some("new".into());
        let record = collect_from(&source, root, &model, &kit).unwrap().unwrap();
        assert!(!record.disabled);
        assert!(record.compilations.is_empty());
        assert_eq!(record.synced_at.as_deref(), Some("new"));
        assert!(record.off[0].contains("capture was turned back on"));
        assert_eq!(source.records.borrow().get(root), Some(&record));
        assert!(source.discarded.borrow().contains(&kit.dir));
    }

    #[test]
    fn capture_collection_discards_kit_on_listing_or_write_failure_without_publishing() {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let earlier = CapturedModel::disabled(Some("old".into()));
        source
            .records
            .borrow_mut()
            .insert(root.to_path_buf(), earlier.clone());
        let missing = memory_kit(&source, "missing");
        source
            .listing_errors
            .borrow_mut()
            .insert(missing.dir.clone(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            collect_from(&source, root, &no_modules(), &missing)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(source.discarded.borrow().contains(&missing.dir));
        let unwritable = memory_kit(&source, "unwritable");
        source
            .files
            .borrow_mut()
            .file(unwritable.dir.join("a.jsonl"), "{\"off\":\"why\"}\n");
        source
            .write_errors
            .borrow_mut()
            .insert(root.to_path_buf(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            collect_from(&source, root, &no_modules(), &unwritable)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        assert!(source.discarded.borrow().contains(&unwritable.dir));
        assert_eq!(source.records.borrow().get(root), Some(&earlier));
    }

    #[test]
    fn malformed_retry_header_cannot_discard_the_earlier_capture() {
        let source = MemoryCaptureCollection::new("/virtual/build");
        let kit = memory_kit(&source, "capture");
        let original = kit.dir.join("a.jsonl");
        source
            .files
            .borrow_mut()
            .file(&original, "{\"compilation\":true,\"output\":\"/out\"}\n");
        let earlier = source.held(&kit);
        source
            .files
            .borrow_mut()
            .file(kit.dir.join("no-header.jsonl"), "{\"output\":\"/out\"}\n");
        source.files.borrow_mut().file(
            kit.dir.join("false-header.jsonl"),
            "{\"compilation\":false,\"output\":\"/out\"}\n",
        );
        drop_recompiled_from(&source, &kit, &earlier);
        assert!(!source.removed.borrow().contains(&original));
        source.files.borrow_mut().file(
            kit.dir.join("valid-header.jsonl"),
            "{\"compilation\":true,\"output\":\"/out\"}\n",
        );
        drop_recompiled_from(&source, &kit, &earlier);
        assert!(source.removed.borrow().contains(&original));
    }

    #[test]
    fn capture_collection_keeps_valid_diagnostics_and_deduplicates_generated_classes() {
        let root = Path::new("/virtual/build");
        let source = MemoryCaptureCollection::new(root);
        let kit = memory_kit(&source, "capture");
        let file = root.join("b/src/A.java");
        let class = root.join("b/out/G.class");
        source.files.borrow_mut().file(&file, "class A {}\n");
        source
            .files
            .borrow_mut()
            .file(&class, [0xCA, 0xFE, 0xBA, 0xBE]);
        let header = serde_json::json!({"compilation":true,"output":root.join("a/target/classes"),"proc":"only","processor":"p.One,,p.Two"});
        let malformed = serde_json::json!({"compilation":false,"output":root.join("b/out")});
        let diagnostic = serde_json::json!({"key":"compiler.err.x","kind":"ERROR","file":file,"line":1,"column":1,"message":"m"});
        let generated = serde_json::json!({"generated":"G","file":class});
        let rejected = serde_json::json!({"key":"foreign.err.x","kind":"ERROR","file":file,"line":1,"column":1});
        source.files.borrow_mut().file(
            kit.dir.join("run.jsonl"),
            format!("{header}\n{malformed}\n{diagnostic}\n{rejected}\n{generated}\n{generated}\n"),
        );
        let config: ProjectConfig = serde_json::from_str(r#"{"version":4,"modules":[{"id":":a","path":"a","source_roots":[]},{"id":":b","path":"b","source_roots":[]}] }"#).unwrap();
        let record = collect_from(&source, root, &config, &kit).unwrap().unwrap();
        let [compilation] = record.compilations.as_slice() else {
            panic!("{:?}", record.compilations)
        };
        assert_eq!(compilation.module.as_deref(), Some(":a"));
        assert_eq!(compilation.proc.as_deref(), Some("only"));
        assert_eq!(compilation.processors, ["p.One", "p.Two"]);
        assert_eq!(compilation.diagnostics.len(), 1);
        assert_eq!(compilation.generated.len(), 1);
        assert_eq!(record.off, Vec::<String>::new());
        assert_eq!(source.records.borrow().get(root), Some(&record));
    }
}

#[cfg(unix)]
#[test]
fn capture_collection_refuses_a_substituted_capture_file_link() {
    use std::path::PathBuf;
    use vlie_sync_core::ProjectConfig;
    use vlie_sync_core::capture::{CaptureKit, collect};

    let tmp = tempfile::tempdir().unwrap();
    let kit = CaptureKit {
        home: PathBuf::new(),
        wrapper: PathBuf::new(),
        dir: tmp.path().join("capture"),
        jdk: PathBuf::new(),
    };
    kit.open().unwrap();
    let outside = tmp.path().join("outside.jsonl");
    std::fs::write(&outside, "{\"off\":\"injected\"}\n").unwrap();
    std::os::unix::fs::symlink(&outside, kit.dir.join("linked.jsonl")).unwrap();
    std::fs::write(kit.dir.join("regular.jsonl"), "{\"off\":\"real reason\"}\n").unwrap();
    let config: ProjectConfig = serde_json::from_str(r#"{"version":4,"modules":[]}"#).unwrap();
    let capture = collect(tmp.path(), &config, &kit).unwrap().unwrap();
    assert!(
        capture
            .off
            .iter()
            .any(|reason| reason.contains("couldn't be read"))
    );
    assert!(capture.off.contains(&"real reason".to_owned()));
    assert!(!capture.off.iter().any(|reason| reason.contains("injected")));
    assert!(outside.exists());
}

#[cfg(unix)]
#[test]
fn a_linked_retry_header_cannot_discard_the_earlier_capture() {
    use std::path::PathBuf;
    use vlie_sync_core::capture::{CaptureKit, drop_recompiled};

    let tmp = tempfile::tempdir().unwrap();
    let kit = CaptureKit {
        home: PathBuf::new(),
        wrapper: PathBuf::new(),
        dir: tmp.path().join("capture"),
        jdk: PathBuf::new(),
    };
    kit.open().unwrap();
    let header = "{\"compilation\":true,\"output\":\"/out\"}\n";
    let first = kit.dir.join("first.jsonl");
    std::fs::write(&first, header).unwrap();
    let earlier = kit.held();
    let outside = tmp.path().join("outside.jsonl");
    std::fs::write(&outside, header).unwrap();
    std::os::unix::fs::symlink(&outside, kit.dir.join("linked.jsonl")).unwrap();
    drop_recompiled(&kit, &earlier);
    assert!(first.exists());
    assert!(outside.exists());
}
