//! End-to-end CLI integration tests for workspace trust gating (`REQ-0756`,
//! `REQ-0757`, `REQ-0758`, `REQ-0669`) and pre-answer build-file staleness
//! auto-sync (`REQ-0678`).

#![cfg(unix)]

use std::fs;
use std::path::Path;
use std::process::Command;

fn vlie_with_config(xdg_config: &Path) -> Command {
    let mut cmd = crate::vlie_command();
    cmd.env("XDG_CONFIG_HOME", xdg_config);
    cmd.env("VLIE_STORE", "0");
    cmd
}

fn write_fake_gradle_workspace(root: &Path, delay_secs: Option<&str>) {
    fs::create_dir_all(root.join("src/main/java")).unwrap();
    fs::write(root.join("src/main/java/Good.java"), "class Good {}\n").unwrap();
    fs::write(
        root.join("settings.gradle.kts"),
        "rootProject.name = \"demo\"\n",
    )
    .unwrap();
    fs::write(
        root.join("build.gradle.kts"),
        "plugins { java }\napply(from = \"gradle/extra.gradle.kts\")\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("gradle")).unwrap();
    fs::write(root.join("gradle/extra.gradle.kts"), "// extra v1\n").unwrap();
    fs::write(root.join("gradle/libs.versions.toml"), "[versions]\n").unwrap();

    let model = serde_json::json!({
        "version": 2,
        "build_system": "gradle",
        "modules": [{
            "id": ":app",
            "path": ".",
            "source_roots": [{
                "path": "src/main/java",
                "kind": "source",
                "language": "java",
                "generated": false
            }]
        }]
    })
    .to_string();

    let sleep_cmd = delay_secs
        .map(|s| format!("sleep {s}\n"))
        .unwrap_or_default();
    let script = format!(
        "#!/bin/sh\n\
         case \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
         {sleep_cmd}\
         echo run >> sync-count.log\n\
         if grep -q 'BROKEN_BUILD' build.gradle.kts; then\n\
           printf '\\033[31mBUILD FAILED: broken script\\033[0m\\n' >&2\n\
           exit 1\n\
         fi\n\
         mkdir -p .vlie\n\
         printf '%s' '{model}' > .vlie/sync-output.json\n"
    );
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(&wrapper, script).unwrap();
}

/// REQ-0758: a symlink into an untrusted directory, a clone nested under a
/// trusted root, and a second sibling clone each remain untrusted.
#[test]
fn symlink_escape_nested_clone_and_sibling_clone_stay_untrusted() {
    let xdg = tempfile::tempdir().unwrap();
    let base = tempfile::tempdir().unwrap();

    let outer = base.path().join("outer");
    let nested = outer.join("nested-clone");
    let sibling = base.path().join("second-clone");
    let untrusted = base.path().join("untrusted-target");
    for dir in [&outer, &nested, &sibling, &untrusted] {
        write_fake_gradle_workspace(dir, None);
    }

    // Trust `outer` only.
    assert!(
        vlie_with_config(xdg.path())
            .args(["sync", "--trust", "--project-dir", outer.to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );

    // Nested clone and sibling clone must both refuse with exit 2.
    for other in [&nested, &sibling] {
        let out = vlie_with_config(xdg.path())
            .args(["sync", "--project-dir", other.to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected refusal for {}",
            other.display()
        );
        assert!(!other.join("sync-count.log").exists());
    }

    // Symlink pointing into `untrusted` must refuse with exit 2.
    let link = base.path().join("symlink-to-untrusted");
    std::os::unix::fs::symlink(&untrusted, &link).unwrap();
    let out = vlie_with_config(xdg.path())
        .args(["sync", "--project-dir", link.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(!untrusted.join("sync-count.log").exists());
}

/// Two concurrent `vlie check` processes seeing changed build files serialize
/// on `.vlie/sync.lock` and execute only one build sync between them.
#[test]
fn concurrent_vlie_checks_serialize_on_sync_lock_and_sync_once() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), Some("0.3"));

    assert!(
        vlie_with_config(xdg.path())
            .args([
                "sync",
                "--trust",
                "--project-dir",
                ws.path().to_str().unwrap()
            ])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        1
    );

    fs::write(
        ws.path().join("build.gradle.kts"),
        "plugins { java }\n// concurrent edit\n",
    )
    .unwrap();

    let mut c1 = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .spawn()
        .unwrap();
    let mut c2 = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .spawn()
        .unwrap();
    assert_eq!(c1.wait().unwrap().code(), Some(0));
    assert_eq!(c2.wait().unwrap().code(), Some(0));

    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        2,
        "concurrent callers must serialize on .vlie/sync.lock and run only one sync"
    );
}
