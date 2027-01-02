// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use rustc_hash::FxHashMap;
    use std::{
        path::{Path, PathBuf},
        time::Duration,
    };
    use vlie_sync_core::{SyncOptions, capture::CaptureKit};

    use vlie_sync_core::capture::KitError;
    use vlie_test_mocks::capture_exchange::MemoryCaptureExchange;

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
        let source = MemoryCaptureExchange::default();
        let own = PathBuf::from("/virtual/own");
        let old = PathBuf::from("/virtual/old");
        let kit = CaptureKit {
            home: PathBuf::from("/virtual/classes"),
            wrapper: PathBuf::new(),
            dir: PathBuf::from("/virtual/capture"),
            jdk: own.clone(),
        };
        source
            .kits
            .borrow_mut()
            .insert(own.clone(), Ok(kit.clone()));
        source.kits.borrow_mut().insert(
            old.join("jre"),
            Err(KitError::TooOld {
                home: old.clone(),
                version: 8,
            }),
        );
        for (name, home) in [
            ("a", own.clone()),
            ("b", old.join("jre")),
            ("c", old.join("jre")),
        ] {
            source.requests.borrow_mut().insert(
                kit.dir.join(format!("{name}.request")),
                Ok(home.display().to_string()),
            );
        }
        let options = SyncOptions::new(PathBuf::new());
        let mut answers = FxHashMap::default();
        kit.answer_requests_from(&source, &options, &mut answers);
        kit.answer_requests_from(&source, &options, &mut answers);
        let replies = source.replies.borrow();
        let reply =
            |name| serde_json::to_value(&replies[&kit.dir.join(format!("{name}.answer"))]).unwrap();
        let same = reply("a");
        assert_eq!(same["home"], kit.home.display().to_string());
        let args = same["jvm_args"].as_array().unwrap();
        assert!(args.iter().all(|a| a.as_str().unwrap().starts_with('-')));
        assert!(args.contains(&format!("-Dvlie.capture.dir={}", kit.dir.display()).into()));
        assert_eq!(reply("b"), serde_json::json!({}));
        assert_eq!(reply("c"), serde_json::json!({}));
        assert_eq!(*source.requested_kits.borrow(), [own, old.join("jre")]);
        let reasons = source.reasons.borrow();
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
        let source = MemoryCaptureExchange::default();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: PathBuf::from("/virtual/capture"),
            jdk: PathBuf::new(),
        };
        let request = kit.dir.join("a.request");
        source
            .requests
            .borrow_mut()
            .insert(request, Err(std::io::ErrorKind::InvalidData));
        let (options, mut answers) = (SyncOptions::new(PathBuf::new()), FxHashMap::default());
        kit.answer_requests_from(&source, &options, &mut answers);
        kit.answer_requests_from(&source, &options, &mut answers);
        assert!(source.requests.borrow().is_empty());
        assert!(answers.is_empty());
        assert_eq!(
            serde_json::to_value(&source.replies.borrow()[&kit.dir.join("a.answer")]).unwrap(),
            serde_json::json!({})
        );
        assert_eq!(source.reasons.borrow().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn linked_capture_request_is_answered_without_reading_its_target() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit_in(tmp.path().join("capture"));
        let other = tmp.path().join("other");
        std::fs::write(&other, "outside request").unwrap();
        let request = kit.dir.join("a.request");
        std::os::unix::fs::symlink(&other, &request).unwrap();
        let options = SyncOptions::new(PathBuf::new());
        let mut answers = FxHashMap::default();
        kit.answer_requests(&options, &mut answers);
        assert!(answers.is_empty());
        assert_eq!(std::fs::read(kit.dir.join("a.answer")).unwrap(), b"{}");
        assert!(!request.exists());
        assert_eq!(std::fs::read_to_string(other).unwrap(), "outside request");
    }

    #[test]
    fn capture_reply_failure_signals_waiters_and_cancelled_kits_are_not_warned() {
        let source = MemoryCaptureExchange::default();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: PathBuf::from("/virtual/capture"),
            jdk: PathBuf::new(),
        };
        let broken = kit.dir.join("a.request");
        let cancelled = kit.dir.join("b.request");
        source
            .requests
            .borrow_mut()
            .insert(broken.clone(), Err(std::io::ErrorKind::InvalidData));
        source.failures.borrow_mut().insert(
            broken.clone(),
            [std::io::ErrorKind::PermissionDenied].into(),
        );
        source
            .requests
            .borrow_mut()
            .insert(cancelled.clone(), Ok("/virtual/jdk".into()));
        source
            .kits
            .borrow_mut()
            .insert(PathBuf::from("/virtual/jdk"), Err(KitError::Cancelled));
        source
            .requests
            .borrow_mut()
            .insert(kit.dir.join("not.requested"), Ok("unused".into()));
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let options = SyncOptions::new(PathBuf::new()).cancellable(flag.clone());
        let mut answers = FxHashMap::default();
        kit.answer_requests_from(&source, &options, &mut answers);
        assert!(source.requested_kits.borrow().is_empty());
        assert!(source.replies.borrow().is_empty());
        flag.store(false, std::sync::atomic::Ordering::SeqCst);
        kit.answer_requests_from(&source, &options, &mut answers);
        assert_eq!(*source.signaled.borrow(), [broken]);
        assert_eq!(source.reasons.borrow().len(), 1);
        assert_eq!(
            serde_json::to_value(&source.replies.borrow()[&cancelled.with_extension("answer")])
                .unwrap(),
            serde_json::json!({})
        );
        assert_eq!(source.requests.borrow().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn capture_answer_never_writes_through_a_substituted_part_link() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = kit_in(tmp.path().join("capture"));
        let other = tmp.path().join("other");
        std::fs::write(&other, "outside").unwrap();
        std::os::unix::fs::symlink(&other, kit.dir.join("a.part")).unwrap();
        std::fs::write(kit.dir.join("a.request"), [0xff]).unwrap();
        let mut answers = FxHashMap::default();
        kit.answer_requests(&SyncOptions::new(PathBuf::new()), &mut answers);
        assert_eq!(std::fs::read_to_string(other).unwrap(), "outside");
        assert_eq!(std::fs::read(kit.dir.join("a.answer")).unwrap(), b"{}");
        assert!(!kit.dir.join("a.request").exists());
    }
}

#[test]
fn disk_and_memory_capture_exchange_share_request_and_reply_contract() {
    use std::path::PathBuf;
    use vlie_sync_core::{
        SyncOptions,
        capture::{
            CaptureKit,
            exchange::{CaptureExchangeSource, DiskCaptureExchange},
        },
    };
    use vlie_test_mocks::capture_exchange::MemoryCaptureExchange;

    let directory = tempfile::tempdir().unwrap();
    let kit = CaptureKit {
        dir: directory.path().to_path_buf(),
        home: directory.path().join("classes"),
        wrapper: PathBuf::new(),
        jdk: directory.path().join("jdk"),
    };
    std::fs::create_dir_all(&kit.jdk).unwrap();
    let request = kit.dir.join("a.request");
    std::fs::write(&request, [0xff]).unwrap();
    let memory = MemoryCaptureExchange::default();
    memory
        .requests
        .borrow_mut()
        .insert(request.clone(), Err(std::io::ErrorKind::InvalidData));
    for source in [&DiskCaptureExchange as &dyn CaptureExchangeSource, &memory] {
        assert_eq!(source.requests(&kit.dir), std::slice::from_ref(&request));
        assert_eq!(
            source.read_request(&request).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        kit.answer_requests_from(
            source,
            &SyncOptions::new(PathBuf::new()),
            &mut rustc_hash::FxHashMap::default(),
        );
        assert!(source.read_request(&request).is_err());
        assert!(source.requests(&kit.dir).is_empty());
        assert!(source.signal_unanswered(&request).is_err());
    }
    let disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(request.with_extension("answer")).unwrap()).unwrap();
    let mocked =
        serde_json::to_value(&memory.replies.borrow()[&request.with_extension("answer")]).unwrap();
    assert_eq!(disk, mocked);
    assert_eq!(disk, serde_json::json!({}));
    assert_eq!(memory.reasons.borrow().len(), 1);

    let valid = kit.dir.join("b.request");
    let home = kit.jdk.display().to_string();
    std::fs::write(&valid, &home).unwrap();
    memory
        .requests
        .borrow_mut()
        .insert(valid.clone(), Ok(home.clone()));
    memory
        .kits
        .borrow_mut()
        .insert(kit.jdk.clone(), Ok(kit.clone()));
    for source in [&DiskCaptureExchange as &dyn CaptureExchangeSource, &memory] {
        assert_eq!(source.requests(&kit.dir), std::slice::from_ref(&valid));
        assert_eq!(source.read_request(&valid).unwrap(), home);
        kit.answer_requests_from(
            source,
            &SyncOptions::new(PathBuf::new()),
            &mut rustc_hash::FxHashMap::default(),
        );
        assert!(source.requests(&kit.dir).is_empty());
    }
    let disk: serde_json::Value =
        serde_json::from_slice(&std::fs::read(valid.with_extension("answer")).unwrap()).unwrap();
    let mocked =
        serde_json::to_value(&memory.replies.borrow()[&valid.with_extension("answer")]).unwrap();
    assert_eq!(disk, mocked);
    assert_eq!(disk["home"], kit.home.display().to_string());
}
