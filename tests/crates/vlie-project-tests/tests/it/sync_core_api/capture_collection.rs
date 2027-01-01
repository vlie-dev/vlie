// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use vlie_sync_core::capture::{CaptureKit, collect, drop_recompiled, load_captured};
    use vlie_sync_core::{ProjectConfig, SyncOptions};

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
        let mut javac = Command::new(java_home.join("bin").join("javac"));
        kit.apply(&mut javac);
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
        let tmp = tempfile::tempdir().unwrap();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: tmp.path().to_path_buf(),
            jdk: PathBuf::new(),
        };
        let capture = |name: &str, output: serde_json::Value| {
            let header = serde_json::json!({"compilation": true, "output": output});
            std::fs::write(tmp.path().join(name), format!("{header}\n")).unwrap();
        };
        capture("a1.jsonl", "/p/a/classes".into());
        capture("b1.jsonl", "/p/b/classes".into());
        capture("c1.jsonl", serde_json::Value::Null);
        std::fs::write(tmp.path().join("off-1.jsonl"), "{\"off\": \"why\"}\n").unwrap();
        let earlier = kit.held();
        capture("b2.jsonl", "/p/b/classes".into());
        capture("c2.jsonl", serde_json::Value::Null);
        drop_recompiled(&kit, &earlier);
        let mut kept: Vec<_> = kit.held().into_iter().collect();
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

    fn no_modules() -> ProjectConfig {
        serde_json::from_str(r#"{"version": 4, "modules": []}"#).unwrap()
    }

    /// Every compile of a JDK gives the same reason, which the report names
    /// once, and a capture that breaks off or can't be read is named too.
    #[test]
    fn reasons_are_reported_once_and_lost_lines_never_silently() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit(&tmp.path().join("capture"));
        let write = |name: &str, text: &[u8]| std::fs::write(kit.dir.join(name), text).unwrap();
        write("a.jsonl", b"{\"off\":\"old JDK\"}\n");
        write("b.jsonl", b"{\"disabled\":\"Oops\"}\n");
        write("c.jsonl", b"{\"off\":\"old JDK\"}\n");
        write("d.jsonl", b"{\"compilation\":true}\n{\"key\":\"compi");
        write("e.jsonl", b"\xff\n");
        write("jdk-1.answer", b"not a compilation");
        let model = collect(tmp.path(), &no_modules(), &kit).unwrap().unwrap();
        let [old, disabled, early, unreadable] = model.off.as_slice() else {
            panic!("{:?}", model.off);
        };
        assert_eq!(old, "old JDK");
        assert!(disabled.contains("turned itself off"), "{disabled}");
        assert!(early.contains("ends early"), "{early}");
        assert!(unreadable.contains("couldn't be read"), "{unreadable}");
        assert!(!kit.dir.exists());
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
}
