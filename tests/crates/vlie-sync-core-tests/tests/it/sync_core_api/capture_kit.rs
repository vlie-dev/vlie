// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use vlie_sync_core::SyncOptions;
    use vlie_sync_core::capture::{CaptureKit, KitError};

    /// The per-sync launcher carries its own capture directory, even when
    /// a forked process inherits a stale directory and a path contains shell
    /// metacharacters. The cached wrapper remains available to other callers.
    #[cfg(unix)]
    #[test]
    fn maven_capture_launcher_uses_its_own_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let java_home = tmp.path().join("jdk `echo $HOME` @DIR@");
        std::fs::create_dir_all(java_home.join("bin")).unwrap();
        let java = java_home.join("bin/java");
        vlie_test_support::write_executable(&java, "#!/bin/sh\nprintf '%s\\n' \"$@\"\n").unwrap();
        let dir = tmp.path().join("capture $dir @HOME@ with spaces");
        std::fs::create_dir_all(&dir).unwrap();
        let kit = CaptureKit {
            home: tmp.path().join("classes \"$PATH\" @JAVA@"),
            wrapper: tmp.path().join("shared-javac"),
            dir: dir.clone(),
            jdk: java_home,
        };
        std::fs::write(&kit.wrapper, "shared wrapper").unwrap();
        let args = kit.maven_args().unwrap();
        let launcher = args[1]
            .strip_prefix("-Dmaven.compiler.executable=")
            .unwrap();
        let output = Command::new(launcher)
            .env("VLIE_CAPTURE_DIR", "/stale")
            .args(["-J-Dspaced=a b", "A.java"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            stdout
                .lines()
                .any(|line| line == format!("-Dvlie.capture.dir={}", dir.display())),
            "{stdout}"
        );
        assert!(
            stdout.lines().any(|line| line == "-Dspaced=a b"),
            "{stdout}"
        );
        assert!(
            stdout.lines().any(|line| Path::new(line) == kit.home),
            "{stdout}"
        );
        assert!(!stdout.contains("/stale"));
        assert_eq!(
            std::fs::read_to_string(&kit.wrapper).unwrap(),
            "shared wrapper"
        );
    }

    /// A second sync with the same JDK reuses the cached kit and leaves its
    /// wrapper as the first one wrote it, so a compile running it never
    /// reads a file being rewritten.
    #[test]
    fn a_cached_kit_is_never_rewritten() {
        let Some(java_home) = std::env::var_os("JAVA_HOME").map(PathBuf::from) else {
            vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let options = SyncOptions::new(PathBuf::new());
        let first = CaptureKit::prepare(&java_home, &options).expect("the plugin didn't build");
        let written = std::fs::metadata(&first.wrapper)
            .and_then(|m| m.modified())
            .unwrap();
        let second = CaptureKit::prepare(&java_home, &options).expect("no kit was cached");
        assert_eq!(first.wrapper, second.wrapper);
        assert_eq!(
            std::fs::metadata(&second.wrapper)
                .and_then(|m| m.modified())
                .unwrap(),
            written
        );
        let _ = std::fs::remove_dir_all(&first.dir);
        let _ = std::fs::remove_dir_all(&second.dir);
    }

    /// A second attempt captures into the directory of the first, or makes it
    /// again, but never into one another user could have put there.
    #[cfg(unix)]
    #[test]
    fn only_a_private_directory_is_captured_into() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let kit = |name: &str| CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: tmp.path().join(name),
            jdk: PathBuf::new(),
        };
        let own = kit("own");
        own.open().unwrap();
        own.open().unwrap();
        std::os::unix::fs::symlink(&own.dir, tmp.path().join("link")).unwrap();
        let open = std::fs::Permissions::from_mode(0o755);
        std::fs::create_dir(tmp.path().join("open")).unwrap();
        std::fs::set_permissions(tmp.path().join("open"), open).unwrap();
        for name in ["link", "open"] {
            let refused = kit(name).open();
            assert!(matches!(refused, Err(KitError::NotStored { .. })), "{name}");
        }
    }

    /// What an attempt left goes before the next one, and what the builds
    /// before it captured stays.
    #[test]
    fn an_attempt_that_starts_over_keeps_what_earlier_builds_captured() {
        let tmp = tempfile::tempdir().unwrap();
        let kit = CaptureKit {
            home: PathBuf::new(),
            wrapper: PathBuf::new(),
            dir: tmp.path().to_path_buf(),
            jdk: PathBuf::new(),
        };
        std::fs::write(kit.dir.join("earlier.jsonl"), "").unwrap();
        let before = kit.held();
        std::fs::write(kit.dir.join("failed.jsonl"), "").unwrap();
        std::fs::write(kit.dir.join("failed.request"), "").unwrap();
        kit.rewind(&before);
        assert_eq!(kit.held(), before);
    }

    /// REQ-6951: a build that runs uncaptured doesn't get the directory this
    /// process was started with, which would make its compiles ask for a
    /// plugin.
    #[test]
    fn an_uncaptured_build_inherits_no_capture_directory() {
        let request =
            CaptureKit::apply_or_clear_request(None, vlie_core::ProcessRequest::new("gradle"));
        let command = request.command();
        let removed: Vec<_> = command.get_envs().collect();
        assert_eq!(removed, [(std::ffi::OsStr::new("VLIE_CAPTURE_DIR"), None)]);
    }
}

#[test]
fn capture_requests_replace_or_remove_an_inherited_capture_directory() {
    use std::{ffi::OsStr, path::PathBuf};
    use vlie_core::ProcessRequest;
    use vlie_sync_core::capture::CaptureKit;
    let kit = CaptureKit {
        home: PathBuf::new(),
        wrapper: PathBuf::new(),
        dir: PathBuf::from("capture path"),
        jdk: PathBuf::new(),
    };
    let request = ProcessRequest::new("build")
        .env("VLIE_CAPTURE_DIR", "old")
        .env("OTHER", "unchanged");
    for (kit, expected) in [(Some(&kit), Some(OsStr::new("capture path"))), (None, None)] {
        let command = CaptureKit::apply_or_clear_request(kit, request.clone()).command();
        let envs = command
            .get_envs()
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(envs.get(OsStr::new("VLIE_CAPTURE_DIR")), Some(&expected));
        assert_eq!(
            envs.get(OsStr::new("OTHER")),
            Some(&Some(OsStr::new("unchanged")))
        );
    }
}
