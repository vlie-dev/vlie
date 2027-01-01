// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use rustc_hash::FxHashMap;
    use std::{
        path::{Path, PathBuf},
        time::Duration,
    };
    use vlie_sync_core::{SyncOptions, capture::CaptureKit};

    /// Asks for the kit of `home` as the init script does.
    fn ask(kit: &CaptureKit, name: &str, home: &Path) -> serde_json::Value {
        let request = kit.dir.join(format!("{name}.request"));
        let part = kit.dir.join(format!("{name}.part"));
        std::fs::write(&part, home.display().to_string()).unwrap();
        std::fs::rename(&part, &request).unwrap();
        let answer = kit.dir.join(format!("{name}.answer"));
        while !answer.exists() {
            std::thread::sleep(Duration::from_millis(5));
        }
        serde_json::from_slice(&std::fs::read(answer).unwrap()).unwrap()
    }

    fn jdk(home: &Path, version: &str) {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("bin/javac"), "").unwrap();
        std::fs::write(
            home.join("release"),
            format!("JAVA_VERSION=\"{version}\"\n"),
        )
        .unwrap();
    }

    /// A task on the sync's JDK gets the sync's kit; one on a JDK that gives
    /// no plugin gets none, and the reason is recorded once for all of them.
    #[test]
    fn a_running_build_gets_the_kit_of_each_jdk_it_names() {
        let tmp = tempfile::tempdir().unwrap();
        let (own, old) = (tmp.path().join("own"), tmp.path().join("old"));
        jdk(&own, "25");
        jdk(&old, "1.8.0_402");
        let kit = CaptureKit {
            home: tmp.path().join("classes"),
            wrapper: PathBuf::new(),
            dir: tmp.path().join("capture"),
            jdk: own.clone(),
        };
        kit.open().unwrap();
        let options = SyncOptions::new(PathBuf::new());

        let (same, first, second) = kit.answering(&options, || {
            (
                ask(&kit, "a", &own),
                ask(&kit, "b", &old.join("jre")),
                ask(&kit, "c", &old.join("jre")),
            )
        });

        assert_eq!(same["home"], kit.home.display().to_string());
        let args = same["jvm_args"].as_array().unwrap();
        assert!(args.iter().all(|a| a.as_str().unwrap().starts_with('-')));
        assert!(args.contains(&format!("-Dvlie.capture.dir={}", kit.dir.display()).into()));
        assert_eq!(first, serde_json::json!({}));
        assert_eq!(second, serde_json::json!({}));
        let reasons: Vec<String> = std::fs::read_dir(&kit.dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|x| x == "jsonl"))
            .map(|path| std::fs::read_to_string(path).unwrap())
            .collect();
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(reasons[0].contains("is version 8"), "{reasons:?}");
    }

    /// The end of the build ends the answering, also by a panic, so neither
    /// leaves a sync waiting.
    #[test]
    fn answering_ends_with_the_build() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: tmp.path().to_path_buf(),
            jdk: PathBuf::new(),
        };
        let options = SyncOptions::new(PathBuf::new());
        assert_eq!(kit.answering(&options, || 7), 7);
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Nothing the closure captures is read after the unwind.
            kit.answering(&options, || panic!("the build broke"))
        }));
        assert!(ended.is_err());
    }
    /// A kit whose capture directory is `dir` and whose own JDK none names.
    fn kit_in(dir: PathBuf) -> CaptureKit {
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir,
            jdk: PathBuf::new(),
        };
        kit.open().unwrap();
        kit
    }

    /// A build that ends, by itself or at its deadline, while a plugin for it
    /// is built doesn't wait for that plugin.
    #[cfg(unix)]
    #[test]
    fn the_end_of_the_build_stops_a_plugin_build() {
        let tmp = tempfile::tempdir().unwrap();
        let slow = tmp.path().join("slow");
        jdk(&slow, "25");
        let started = tmp.path().join("started");
        vlie_test_support::write_executable(
            slow.join("bin/javac"),
            format!(
                "#!/bin/sh\necho $$ > '{}.tmp'\nmv '{}.tmp' '{}'\nexec sleep 100\n",
                started.display(),
                started.display(),
                started.display()
            ),
        )
        .unwrap();
        let kit = kit_in(tmp.path().join("capture"));
        let options = SyncOptions::new(PathBuf::new());

        kit.answering(&options, || {
            std::fs::write(kit.dir.join("a.request"), slow.display().to_string()).unwrap();
            while !started.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let pid = std::fs::read_to_string(&started).unwrap();
        let alive = std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .output()
            .unwrap();
        assert!(!alive.status.success(), "plugin process {pid} still runs");
        // The build's end is no reason a compile ran uncaptured.
        assert!(
            kit.held()
                .iter()
                .all(|n| !n.to_string_lossy().ends_with("jsonl"))
        );
    }

    /// A request that can't be read is answered with no plugin, and once.
    #[test]
    fn an_unreadable_request_is_answered_without_a_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit_in(tmp.path().join("capture"));
        let request = kit.dir.join("a.request");
        std::fs::write(&request, [0xff, 0xfe]).unwrap();
        let (options, mut answers) = (SyncOptions::new(PathBuf::new()), FxHashMap::default());
        kit.answer_requests(&options, &mut answers);
        kit.answer_requests(&options, &mut answers);
        assert!(!request.exists());
        assert_eq!(std::fs::read(kit.dir.join("a.answer")).unwrap(), b"{}");
        let reasons = kit.held();
        assert_eq!(reasons.len(), 2, "{reasons:?}");
    }
}
