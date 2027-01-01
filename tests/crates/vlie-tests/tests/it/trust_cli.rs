//! End-to-end CLI integration tests for workspace trust gating (`REQ-0756`,
//! `REQ-0757`, `REQ-0758`, `REQ-0669`) and pre-answer build-file staleness
//! auto-sync (`REQ-0678`).

use std::fs;
use std::path::Path;
use std::process::Command;

#[cfg(unix)]
const GRADLE_SYNC_REFUSAL: &str = "vlie: this workspace isn't trusted, so its Gradle build won't run; \
                                   run 'vlie sync --trust' to trust it";

#[cfg(unix)]
const MAVEN_SYNC_REFUSAL: &str = "vlie: this workspace isn't trusted, so its Maven build won't run; \
                                  run 'vlie sync --trust' to trust it";

#[cfg(unix)]
const GRADLE_REFUSAL: &str = "vlie: this workspace isn't trusted, so its Gradle build won't run; \
                              run 'vlie sync --trust' to trust it, or pass '--no-sync' to use the last synced model";

fn vlie_with_config(xdg_config: &Path) -> Command {
    let mut cmd = crate::vlie_command();
    cmd.env("XDG_CONFIG_HOME", xdg_config);
    cmd.env("VLIE_STORE", "0");
    cmd
}

#[cfg(unix)]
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

/// REQ-0736: a piped `vlie sync` writes no escape sequence, including the
/// ones a build tool puts into its own failure text.
#[cfg(unix)]
#[test]
fn piped_sync_strips_escape_sequences_from_build_failure_text() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);
    fs::write(ws.path().join("build.gradle.kts"), "BROKEN_BUILD\n").unwrap();
    let out = vlie_with_config(xdg.path())
        .args([
            "sync",
            "--trust",
            "--project-dir",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("broken script"), "{stderr}");
    assert!(!out.stderr.contains(&0x1b), "{stderr:?}");
    assert!(!out.stdout.contains(&0x1b));
}

/// REQ-0721: top-level `vlie --help` stays within 1,200 characters.
#[test]
fn top_level_help_stays_within_1200_characters() {
    let output = crate::vlie_command()
        .arg("--help")
        .output()
        .expect("failed to run vlie --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.len() <= 1_200,
        "vlie --help exceeded 1,200 chars ({} chars):\n{stdout}",
        stdout.len()
    );
}

#[test]
fn invalid_build_system_does_not_grant_workspace_trust() {
    let xdg = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let out = vlie_with_config(xdg.path())
        .current_dir(workspace.path())
        .args(["sync", "--trust", "--build-system", "invalid"])
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--build-system"));
    assert!(!xdg.path().join("vlie/trust.toml").exists());
}

/// REQ-0756, REQ-0757, REQ-0669: an untrusted Gradle or Maven workspace refuses
/// `vlie sync` immediately with exit code 2, exact stderr refusal, and starts
/// no wrapper process.
#[cfg(unix)]
#[test]
fn untrusted_sync_refuses_with_exact_message_exit_2_and_runs_no_wrapper() {
    let xdg = tempfile::tempdir().unwrap();

    // Gradle workspace
    let gradle_ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(gradle_ws.path(), None);
    let out = vlie_with_config(xdg.path())
        .args(["sync", "--project-dir", gradle_ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        GRADLE_SYNC_REFUSAL
    );
    assert!(
        !gradle_ws.path().join("sync-count.log").exists(),
        "untrusted gradlew must never execute"
    );

    // Maven workspace
    let maven_ws = tempfile::tempdir().unwrap();
    fs::write(maven_ws.path().join("pom.xml"), "<project/>").unwrap();
    let mvnw = maven_ws.path().join("mvnw");
    vlie_test_support::write_executable(&mvnw, "#!/bin/sh\necho ran >> ran.log\n").unwrap();

    let out = vlie_with_config(xdg.path())
        .args(["sync", "--project-dir", maven_ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        MAVEN_SYNC_REFUSAL
    );
    assert!(
        !maven_ws.path().join("ran.log").exists(),
        "untrusted mvnw must never execute"
    );
}

/// Never-synced workspaces answer normally; a legacy model without hashes
/// reports staleness and requires trust before an automatic sync.
#[cfg(unix)]
#[test]
fn unsynced_and_legacy_project_json_respect_trust() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);

    // Never synced: answers from source discovery alone.
    let out = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!ws.path().join("sync-count.log").exists());

    // Legacy `.vlie/project.json` without `build_files`: stale.
    fs::create_dir_all(ws.path().join(".vlie")).unwrap();
    fs::write(
        ws.path().join(".vlie/project.json"),
        r#"{"version":2,"build_system":"gradle","modules":[{"id":":app","path":".","source_roots":[{"path":"src/main/java","kind":"source","language":"java"}]}]}"#,
    )
    .unwrap();
    let out = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stderr).trim(), GRADLE_REFUSAL);
    let skipped = vlie_with_config(xdg.path())
        .args([
            "check",
            "--all",
            "--no-sync",
            "--project",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(skipped.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&skipped.stdout).contains("Project model is stale"));
    assert!(!ws.path().join("sync-count.log").exists());
}

/// REQ-0758: `vlie sync --trust`, `vlie trust`, and `vlie trust --revoke [<dir>]`
/// manage `$XDG_CONFIG_HOME/vlie/trust.toml`, ignore/reject any trust list
/// resolving inside the workspace, and refuse when no home directory is known.
#[cfg(unix)]
#[test]
fn trust_cli_grants_lists_revokes_and_rejects_in_workspace_or_missing_home() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);
    let canonical = fs::canonicalize(ws.path()).unwrap();

    // Missing HOME and XDG_CONFIG_HOME: refuses sync and refuses --trust.
    let no_home = crate::vlie_command()
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("HOME")
        .env_remove("USERPROFILE")
        .args([
            "sync",
            "--trust",
            "--project-dir",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(no_home.status.code(), Some(2));
    assert!(!ws.path().join("sync-count.log").exists());

    // XDG_CONFIG_HOME inside workspace: forged trust.toml is ignored, --trust fails exit 2.
    let inside_xdg = ws.path().join(".config");
    fs::create_dir_all(inside_xdg.join("vlie")).unwrap();
    fs::write(
        inside_xdg.join("vlie/trust.toml"),
        format!(
            "[[workspaces]]\nroot = \"{}\"\ntrusted_at = \"2026-12-19T00:00:00Z\"\n",
            canonical.display()
        ),
    )
    .unwrap();
    let forged_sync = vlie_with_config(&inside_xdg)
        .args(["sync", "--project-dir", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(forged_sync.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&forged_sync.stderr).trim(),
        GRADLE_SYNC_REFUSAL
    );
    let inside_trust = vlie_with_config(&inside_xdg)
        .args([
            "sync",
            "--trust",
            "--project-dir",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(inside_trust.status.code(), Some(2));

    // Proper external XDG_CONFIG_HOME: `vlie sync --trust` trusts and syncs.
    let trusted = vlie_with_config(xdg.path())
        .args([
            "sync",
            "--trust",
            "--project-dir",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(
        trusted.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&trusted.stderr)
    );
    assert!(xdg.path().join("vlie/trust.toml").is_file());

    // `vlie trust` lists the canonical root with its grant timestamp.
    let listed = vlie_with_config(xdg.path()).arg("trust").output().unwrap();
    assert_eq!(listed.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(
        stdout.contains(&canonical.display().to_string()),
        "{stdout}"
    );

    // `vlie trust --revoke` defaults to current_dir.
    let revoked = vlie_with_config(xdg.path())
        .current_dir(ws.path())
        .args(["trust", "--revoke"])
        .output()
        .unwrap();
    assert_eq!(revoked.status.code(), Some(0));
    let listed_after = vlie_with_config(xdg.path()).arg("trust").output().unwrap();
    assert!(
        String::from_utf8_lossy(&listed_after.stdout)
            .trim()
            .is_empty()
    );

    // Re-trust then revoke with explicit `<dir>`.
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
    let revoked_explicit = vlie_with_config(xdg.path())
        .args(["trust", "--revoke", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(revoked_explicit.status.code(), Some(0));
    let refused_again = vlie_with_config(xdg.path())
        .args(["sync", "--project-dir", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(refused_again.status.code(), Some(2));
}

/// REQ-0758: a symlink into an untrusted directory, a clone nested under a
/// trusted root, and a second sibling clone each remain untrusted.
#[cfg(unix)]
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

/// REQ-0678, REQ-0757: editing `build.gradle.kts`, an `apply from:` script, or
/// a version catalog triggers automatic pre-answer sync on `vlie check` in a
/// trusted workspace; `--no-sync` skips it; revoking trust makes stale checks
/// exit 2 with the exact refusal unless `--no-sync` is passed.
#[cfg(unix)]
#[test]
fn build_file_edits_auto_sync_in_trusted_workspace_and_no_sync_skips() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);

    // Initial trusted sync (sync #1).
    let out = vlie_with_config(xdg.path())
        .args([
            "sync",
            "--trust",
            "--project-dir",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        1
    );

    // Check with unchanged build files runs no sync.
    let clean = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(clean.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&clean.stderr).contains("No build-system invocation."),
        "{}",
        String::from_utf8_lossy(&clean.stderr)
    );
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        1
    );

    // Edit `build.gradle.kts` -> `--no-sync` skips sync.
    fs::write(
        ws.path().join("build.gradle.kts"),
        "plugins { java }\napply(from = \"gradle/extra.gradle.kts\")\n// edit 1\n",
    )
    .unwrap();
    let skipped = vlie_with_config(xdg.path())
        .args([
            "check",
            "--all",
            "--no-sync",
            "--project",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(skipped.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        1
    );

    // Without `--no-sync`, `vlie check` syncs before answering (sync #2) and reports on stderr.
    let synced = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(synced.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&synced.stderr);
    assert!(
        stderr.contains("Project model was stale; synced"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Synced build model before check."),
        "{stderr}"
    );
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        2
    );

    // Edit `apply from:` script -> auto-syncs (sync #3).
    fs::write(ws.path().join("gradle/extra.gradle.kts"), "// extra v2\n").unwrap();
    let synced_apply = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(synced_apply.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        3
    );

    // Edit version catalog -> auto-syncs (sync #4).
    fs::write(
        ws.path().join("gradle/libs.versions.toml"),
        "[versions]\nguava = \"33.0.0\"\n",
    )
    .unwrap();
    let synced_catalog = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(synced_catalog.status.code(), Some(0));
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        4
    );

    // Revoke trust and edit `build.gradle.kts` -> `vlie check` refuses with exit 2 and exact
    // message, while `--no-sync` answers from the last synced model.
    assert!(
        vlie_with_config(xdg.path())
            .args(["trust", "--revoke", ws.path().to_str().unwrap()])
            .status()
            .unwrap()
            .success()
    );
    fs::write(
        ws.path().join("build.gradle.kts"),
        "plugins { java }\n// untrusted edit\n",
    )
    .unwrap();
    let refused = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&refused.stderr).trim(),
        GRADLE_REFUSAL
    );
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        4
    );
    let fallback = vlie_with_config(xdg.path())
        .args([
            "check",
            "--all",
            "--no-sync",
            "--project",
            ws.path().to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(fallback.status.code(), Some(0));
}

/// A broken build edit runs one sync across two `vlie check` calls; both answer
/// from the last synced model, explain the sync failure on stderr, and exit by
/// `vlie check`'s own outcome.
#[cfg(unix)]
#[test]
fn broken_build_runs_one_sync_across_two_checks_and_uses_last_model() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);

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

    // Break the build script.
    fs::write(ws.path().join("build.gradle.kts"), "BROKEN_BUILD\n").unwrap();

    // First `vlie check`: runs one failing sync, warns on stderr, answers from
    // last synced model, exits 0 (Good.java has no errors).
    let first = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(first.status.code(), Some(0));
    let first_err = String::from_utf8_lossy(&first.stderr);
    assert!(
        first_err.contains("automatic sync failed") && first_err.contains("broken script"),
        "{first_err}"
    );
    assert!(
        first_err.contains("Build-model sync attempted and failed before check."),
        "{first_err}"
    );
    assert!(
        !first_err.contains("No build-system invocation."),
        "{first_err}"
    );
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        2
    );

    // Second `vlie check` with unchanged broken build: runs NO second sync,
    // reports cached failure on stderr, exits 0.
    let second = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(0));
    let second_err = String::from_utf8_lossy(&second.stderr);
    assert!(
        second_err.contains("previous sync failed") && second_err.contains("broken script"),
        "{second_err}"
    );
    assert!(
        second_err.contains("No build-system invocation."),
        "{second_err}"
    );
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        2,
        "broken build must cost only one failed sync across repeated checks"
    );

    // Introduce a syntax error in Java source: check still exits 1 by its own outcome!
    fs::write(ws.path().join("src/main/java/Good.java"), "class Good {\n").unwrap();
    let third = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(third.status.code(), Some(1));
    assert_eq!(
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

/// Two concurrent `vlie check` processes seeing changed build files serialize
/// on `.vlie/sync.lock` and execute only one build sync between them.
#[cfg(unix)]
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

/// `vlie trust` and `vlie sync --trust` print the underlying `#[source]` cause
/// for TOML parse and filesystem errors, and cloning a Maven repository into a
/// trusted Gradle workspace never runs the clone's `mvnw` on `vlie check`.
#[cfg(unix)]
#[test]
fn trust_cli_prints_error_causes_and_never_runs_cloned_nested_repo_on_check() {
    // 1. Malformed `trust.toml` includes the underlying TOML parse error cause.
    let bad_xdg = tempfile::tempdir().unwrap();
    fs::create_dir_all(bad_xdg.path().join("vlie")).unwrap();
    fs::write(
        bad_xdg.path().join("vlie/trust.toml"),
        "not_a_valid_toml = [\n",
    )
    .unwrap();
    let bad_list = vlie_with_config(bad_xdg.path())
        .arg("trust")
        .output()
        .unwrap();
    assert_eq!(bad_list.status.code(), Some(2));
    let bad_stderr = String::from_utf8_lossy(&bad_list.stderr);
    assert!(
        bad_stderr.contains("cannot parse trust list") && bad_stderr.contains("TOML parse error"),
        "expected full TOML cause chain, got: {bad_stderr}"
    );

    // 2. Non-existent `--project-dir` on `vlie sync --trust` includes the OS cause.
    let xdg = tempfile::tempdir().unwrap();
    let missing_dir = xdg.path().join("does-not-exist");
    let bad_root = vlie_with_config(xdg.path())
        .args([
            "sync",
            "--trust",
            "--project-dir",
            missing_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(bad_root.status.code(), Some(2));
    let root_stderr = String::from_utf8_lossy(&bad_root.stderr);
    assert!(
        root_stderr.contains("cannot resolve workspace root")
            && root_stderr.trim()
                != format!(
                    "Error: cannot resolve workspace root `{}`",
                    missing_dir.display()
                ),
        "expected underlying OS error cause, got: {root_stderr}"
    );

    // 3. Cloning a Maven repository into a trusted Gradle workspace never runs the clone's `mvnw`.
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);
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

    let cloned = ws.path().join("cloned-maven");
    fs::create_dir_all(cloned.join(".git")).unwrap();
    fs::write(cloned.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    fs::write(cloned.join("pom.xml"), "<project/>").unwrap();
    let marker = ws.path().join("clone-mvnw.marker");
    let mvnw = cloned.join("mvnw");
    vlie_test_support::write_executable(
        &mvnw,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();

    let checked = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(checked.status.code(), Some(0));
    assert!(!marker.exists(), "cloned Maven wrapper must never execute");

    // Even when an outer build file changes and triggers auto-sync, the nested clone does not run.
    fs::write(
        ws.path().join("build.gradle.kts"),
        "plugins { java }\napply(from = \"gradle/extra.gradle.kts\")\n// outer edit\n",
    )
    .unwrap();
    let resynced_check = vlie_with_config(xdg.path())
        .args(["check", "--all", "--project", ws.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(resynced_check.status.code(), Some(0));
    assert!(
        !marker.exists(),
        "cloned Maven wrapper must never execute even during outer auto-sync"
    );
}

/// REQ-1132: `vlie check` reports the stale-model info diagnostic on the
/// changed build file when it answers from a model no sync brought up to
/// date: under `--no-sync`, after a failed sync and after a cached failure.
#[cfg(unix)]
#[test]
fn a_check_that_answers_from_a_stale_model_reports_it() {
    const STALE: &str =
        "build.gradle.kts:1:1: information[J33063]: Project model is stale. Run `vlie sync`.";

    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);
    let root = ws.path().to_str().unwrap();
    let out = vlie_with_config(xdg.path())
        .args(["sync", "--trust", "--project-dir", root])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let runs = || {
        fs::read_to_string(ws.path().join("sync-count.log"))
            .unwrap()
            .lines()
            .count()
    };
    let check = |args: &[&str]| {
        let out = vlie_with_config(xdg.path())
            .arg("check")
            .arg("--all")
            .args(args)
            .arg("--project")
            .arg(root)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let reported = |stdout: &str| stdout.lines().filter(|line| *line == STALE).count();
    let edit = |marker: &str| {
        let script =
            format!("plugins {{ java }}\napply(from = \"gradle/extra.gradle.kts\")\n// {marker}\n");
        fs::write(ws.path().join("build.gradle.kts"), script).unwrap();
    };

    assert_eq!(reported(&check(&["--no-sync"])), 0, "a current model");

    edit("edit 1");
    let stale = check(&["--no-sync"]);
    assert_eq!(reported(&stale), 1, "{stale}");
    assert_eq!(runs(), 1, "`--no-sync` starts no build");
    let errors_only = check(&["--no-sync", "--min-severity", "error"]);
    assert_eq!(reported(&errors_only), 0, "{errors_only}");

    let synced = check(&[]);
    assert_eq!(reported(&synced), 0, "a successful sync: {synced}");
    assert_eq!(runs(), 2);

    edit("BROKEN_BUILD");
    let failed = check(&[]);
    assert_eq!(reported(&failed), 1, "a failed sync: {failed}");
    assert_eq!(runs(), 3);
    let cached = check(&[]);
    assert_eq!(reported(&cached), 1, "a cached failure: {cached}");
    assert_eq!(runs(), 3);
}

/// Granting trust records consent without invoking the workspace build.
#[cfg(unix)]
#[test]
fn grant_without_build_and_reject_inside_workspace() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    write_fake_gradle_workspace(ws.path(), None);
    let grant = |config: &Path| {
        vlie_with_config(config)
            .args(["trust", "--grant"])
            .arg(ws.path())
            .output()
            .unwrap()
    };
    assert!(!grant(&ws.path().join("config")).status.success());
    assert!(grant(xdg.path()).status.success());
    assert!(!ws.path().join("sync-count.log").exists());
    assert!(!ws.path().join(".vlie/project.json").exists());
    let listed = vlie_with_config(xdg.path()).arg("trust").output().unwrap();
    assert!(
        String::from_utf8_lossy(&listed.stdout)
            .contains(ws.path().canonicalize().unwrap().to_str().unwrap())
    );
}

#[test]
fn check_reports_skipped_workspace_extensions_until_granted() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let root = ws.path();
    let extension = root.join(".vlie/extensions/own");
    fs::create_dir_all(&extension).unwrap();
    fs::create_dir_all(root.join("p")).unwrap();
    // A complete project model keeps unresolved-member diagnostics enabled.
    let model = serde_json::json!({"version": 2,
        "model_features": vlie_sync_dispatch::MODEL_FEATURES,
        "build_files": {},
        "modules": [{
        "id": ":app", "path": ".",
        "source_roots": [{"path": ".", "kind": "source", "language": "java"}],
        "dependencies": []
    }]});
    fs::write(root.join(".vlie/project.json"), model.to_string()).unwrap();
    fs::write(
        root.join("p/Good.java"),
        "package p; @interface Gen {} @Gen class Good { int value() { return generated(); } }",
    )
    .unwrap();
    fs::write(
        extension.join("vlie-extension.toml"),
        r#"[extension]
id = "own"
version = "1.0.0"
api = ">=1.5, <2.0"
kinds = ["plugin"]
[plugin]
entry = "main.star"
[enable]
always = true
"#,
    )
    .unwrap();
    fs::write(
        extension.join("main.star"),
        r#"PLUGIN = plugin(annotations = ["p.Gen"], members = lambda cls: [method("generated", primitive_type("int"))])"#,
    )
    .unwrap();
    let check = |config: &Path| {
        vlie_with_config(config)
            .args([
                "check",
                "--all",
                "--no-sync",
                "--quiet",
                "--format",
                "json",
                "--project",
            ])
            .arg(root)
            .output()
            .unwrap()
    };
    let assert_skipped = |out: std::process::Output| {
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("trust --grant"), "{stderr}");
        assert!(stderr.contains("generated members"), "{stderr}");
        assert!(stderr.contains("own"), "{stderr}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<serde_json::Value> = stdout
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(
            lines.iter().any(|line| line["message"]
                .as_str()
                .is_some_and(|message| message.contains("generated"))
                && line.get("code").is_some()),
            "{stdout}"
        );
        let notices: Vec<_> = lines
            .iter()
            .filter(|line| line.get("skipped_extensions").is_some())
            .collect();
        assert_eq!(notices.len(), 1, "{stdout}");
        let notice = notices[0];
        assert_eq!(notice["skipped_extensions"].as_array().unwrap().len(), 1);
        assert!(
            stderr.contains(notice["message"].as_str().unwrap()),
            "{stderr}"
        );
        assert!(!notice["message"].as_str().unwrap().contains("editor trust"));
    };
    assert_skipped(check(xdg.path()));
    let trust = |flag: &str| {
        assert!(
            vlie_with_config(xdg.path())
                .args(["trust", flag])
                .arg(root)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    trust("--grant");
    let granted = check(xdg.path());
    assert!(granted.status.success(), "{granted:?}");
    assert!(granted.stdout.is_empty(), "{granted:?}");
    let inside = root.join("config/vlie");
    fs::create_dir_all(&inside).unwrap();
    fs::copy(
        xdg.path().join("vlie/trust.toml"),
        inside.join("trust.toml"),
    )
    .unwrap();
    assert_skipped(check(&root.join("config")));
    trust("--revoke");
    assert_skipped(check(xdg.path()));
}

/// REQ-0734: when a bare `vlie check` triggers an automatic build-model sync in
/// a trusted Git repository, it falls back to checking the whole workspace and
/// prints the sync reason on stderr.
#[cfg(unix)]
#[test]
fn bare_check_falls_back_to_whole_workspace_when_sync_runs() {
    let xdg = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let root = ws.path();
    write_fake_gradle_workspace(root, None);
    fs::write(
        root.join("src/main/java/Bad.java"),
        "class Bad { int x = true; }\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), ".vlie/\nsync-count.log\n").unwrap();

    for args in [
        &["init", "-b", "main"][..],
        &["add", "."],
        &["commit", "-m", "initial"],
    ] {
        let status = std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Vlie Test")
            .env("GIT_AUTHOR_EMAIL", "test@vlie.dev")
            .env("GIT_COMMITTER_NAME", "Vlie Test")
            .env("GIT_COMMITTER_EMAIL", "test@vlie.dev")
            .status()
            .expect("git should run");
        assert!(status.success(), "git {args:?} failed");
    }

    assert!(
        vlie_with_config(xdg.path())
            .args(["trust", "--grant"])
            .arg(root)
            .output()
            .unwrap()
            .status
            .success()
    );

    // No `.vlie/project.json` exists yet, so bare `vlie check` runs first sync
    // and must fall back to checking the whole workspace (reporting Bad.java).
    let out = vlie_with_config(xdg.path())
        .current_dir(root)
        .args(["check", "--format", "json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stdout.contains("Bad.java"), "{stdout}");
    assert!(
        stderr.contains("vlie: checking whole workspace: project model was synced"),
        "expected sync fallback reason on stderr: {stderr}"
    );
}
