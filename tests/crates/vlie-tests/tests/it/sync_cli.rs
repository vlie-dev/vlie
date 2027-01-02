//! `vlie sync` as a user runs it, and `vlie check` on the model it left:
//! what each reports and exits with, driven by fake build tools in
//! temporary projects.

#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Output;

/// A model of one module, as the Gradle init script writes it.
#[cfg(unix)]
const MODEL: &str = concat!(
    r#"{"version": 2, "build_system": "gradle", "#,
    r#""modules": [{"id": ":app", "path": "app", "source_roots": []}]}"#,
);

/// A Gradle build at a new temporary root whose `gradlew` logs each model
/// run to `calls.log`, writes [`MODEL`] as its output and exits with
/// `status`.
#[cfg(unix)]
fn gradle_build(status: u8) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    let wrapper = root.join("gradlew");
    vlie_test_support::write_executable(
        &wrapper,
        format!(
            "#!/bin/sh\ncase \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             echo model >> \"$(dirname \"$0\")/calls.log\"\n\
             echo \"$*\" >> args.log\n\
             mkdir -p .vlie && printf '%s' '{MODEL}' > .vlie/sync-output.json\n\
             echo '* What went wrong:' >&2\necho 'a task failed after the model' >&2\n\
             exit {status}\n"
        ),
    )
    .unwrap();
    tmp
}

/// `vlie sync` of the project at `root` with `args`.
#[cfg(unix)]
fn sync(root: &Path, args: &[&str]) -> Output {
    let config = tempfile::TempDir::new().unwrap();
    crate::vlie_command()
        .env("XDG_CONFIG_HOME", config.path())
        .args(["sync", "--trust"])
        .arg("--project-dir")
        .arg(root)
        .args(args)
        .output()
        .expect("failed to run vlie binary")
}

/// REQ-1139: a non-executable Gradle wrapper gets its executable bit set,
/// warns on stderr through `vlie sync`, and succeeds.
#[cfg(unix)]
#[test]
fn a_non_executable_wrapper_is_made_executable_warned_and_synced() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = gradle_build(0);
    let root = tmp.path();
    let wrapper = root.join("gradlew");
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o644)).unwrap();

    let output = sync(root, &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("was not executable"), "{stderr}");
    assert!(stderr.contains("Success! Synced 1 module(s)"), "{stderr}");
    let mode = std::fs::metadata(&wrapper).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
}

/// REQ-0678: when stderr is a terminal, the automatic sync inside `vlie check`
/// relays the same progress lines as `vlie sync` on stderr alongside the start
/// and end lines.
#[cfg(unix)]
#[test]
fn automatic_sync_in_check_relays_progress_lines_when_stderr_is_a_terminal() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    let config = tempfile::TempDir::new().unwrap();
    let dir = root.to_str().unwrap();

    let synced = crate::vlie_command()
        .env("XDG_CONFIG_HOME", config.path())
        .args(["sync", "--trust", "--project-dir", dir, "--capture", "off"])
        .output()
        .expect("failed to run vlie binary");
    assert!(synced.status.success());

    std::fs::write(root.join("settings.gradle"), "// tty edit\n").unwrap();
    let output = crate::without_daemon(crate::vlied_beside(&crate::vlie_bin()))
        .env("XDG_CONFIG_HOME", config.path())
        .args([
            "--oneshot",
            "--client-stderr-terminal=true",
            "check",
            "--all",
            "--project",
            dir,
        ])
        .output()
        .expect("failed to run vlied binary");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("vlie: project model is stale; syncing Gradle model…"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Build compiler diagnostics are not captured (capture is off)"),
        "terminal stderr should relay vlie sync progress lines: {stderr}"
    );
    assert!(
        stderr.contains("Project model was stale; synced 1 module(s) to .vlie/project.json."),
        "{stderr}"
    );

    // Even when stderr is a terminal, `--quiet` suppresses start, progress,
    // and end lines.
    std::fs::write(root.join("settings.gradle"), "// tty quiet edit\n").unwrap();
    let quiet = crate::without_daemon(crate::vlied_beside(&crate::vlie_bin()))
        .env("XDG_CONFIG_HOME", config.path())
        .args([
            "--oneshot",
            "--client-stderr-terminal=true",
            "check",
            "--all",
            "--quiet",
            "--project",
            dir,
        ])
        .output()
        .expect("failed to run vlied binary");
    let quiet_stderr = String::from_utf8_lossy(&quiet.stderr);
    assert!(quiet.status.success(), "{quiet_stderr}");
    assert!(
        !quiet_stderr.contains("syncing Gradle model"),
        "{quiet_stderr}"
    );
    assert!(
        !quiet_stderr.contains("Build compiler diagnostics are not captured (capture is off)"),
        "terminal --quiet should not relay progress lines: {quiet_stderr}"
    );
    assert!(
        !quiet_stderr.contains("Project model was stale; synced"),
        "{quiet_stderr}"
    );

    // Even when stderr is a terminal, `--format agent` emits structured
    // records instead of raw build-tool progress lines.
    std::fs::write(root.join("settings.gradle"), "// tty agent edit\n").unwrap();
    let agent = crate::without_daemon(crate::vlied_beside(&crate::vlie_bin()))
        .env("XDG_CONFIG_HOME", config.path())
        .args([
            "--oneshot",
            "--client-stderr-terminal=true",
            "check",
            "--all",
            "--format",
            "agent",
            "--project",
            dir,
        ])
        .output()
        .expect("failed to run vlied binary");
    let agent_stderr = String::from_utf8_lossy(&agent.stderr);
    assert!(agent.status.success(), "{agent_stderr}");
    assert!(
        !agent_stderr.contains("Build compiler diagnostics are not captured (capture is off)"),
        "terminal --format agent should not relay raw progress lines: {agent_stderr}"
    );
    assert!(
        agent_stderr.contains(r#""kind":"sync_started""#),
        "{agent_stderr}"
    );
    assert!(
        agent_stderr.contains(r#""kind":"sync_finished""#),
        "{agent_stderr}"
    );
}
