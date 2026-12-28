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
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    let wrapper = root.join("gradlew");
    std::fs::write(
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
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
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

/// The model runs the fake wrapper at `root` ran.
#[cfg(unix)]
fn model_runs(root: &Path) -> usize {
    std::fs::read_to_string(root.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// REQ-8698: `--resync` discards the model an interrupted sync left and
/// runs the build tool again, and a complete model is reported as synced.
#[cfg(unix)]
#[test]
fn a_resync_runs_the_build_tool_again() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/sync-output.json"), MODEL).unwrap();

    let output = sync(root, &["--resync"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(model_runs(root), 1, "{stderr}");
    assert!(stderr.contains("Success! Synced 1 module(s)"), "{stderr}");
    assert!(!root.join(".vlie/sync-output.json").exists());
}

/// REQ-8698, REQ-9907: `--resync` replaces the model an earlier sync wrote
/// with the build tool's alone, and keeps only the user's working set.
#[cfg(unix)]
#[test]
fn a_resync_keeps_the_working_set_and_nothing_else_of_the_old_model() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        concat!(
            r#"{"version": 2, "build_system": "gradle", "working_set": [":app"], "#,
            r#""modules": [{"id": ":stale", "path": "stale", "source_roots": []}]}"#,
        ),
    )
    .unwrap();

    let output = sync(root, &["--resync"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    let model: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".vlie/project.json")).unwrap())
            .unwrap();
    let ids: Vec<&str> = model["modules"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(ids, [":app"], "{model}");
    assert_eq!(model["working_set"], serde_json::json!([":app"]), "{model}");
}

/// REQ-8698: a `--resync` whose build tool writes no model fails and leaves
/// no model behind, not the one the earlier sync wrote.
#[cfg(unix)]
#[test]
fn a_failed_resync_leaves_no_stale_model() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    let wrapper = root.join("gradlew");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\necho '* What went wrong:' >&2\necho 'the build is broken' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), MODEL).unwrap();

    let output = sync(root, &["--resync"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(!root.join(".vlie/project.json").exists(), "{stderr}");
}

/// REQ-8698, REQ-1129: a model salvaged from a build that failed is written
/// and the sync exits 0, but it isn't reported as synced: the summary names
/// the build that failed and what it reported.
#[cfg(unix)]
#[test]
fn an_incomplete_model_is_reported_with_its_failures() {
    let tmp = gradle_build(1);
    let root = tmp.path();

    let output = sync(root, &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("Success!"), "{stderr}");
    assert!(
        stderr.contains("Synced 1 module(s) to .vlie/project.json with failures:"),
        "{stderr}"
    );
    assert!(stderr.contains("the build in . failed:"), "{stderr}");
    assert!(stderr.contains("a task failed after the model"), "{stderr}");
    assert!(root.join(".vlie/project.json").is_file());
}

/// REQ-8698: `--quiet` drops the success line of a complete sync and keeps
/// the report of an incomplete one, because its failed builds are errors.
#[cfg(unix)]
#[test]
fn a_quiet_sync_still_reports_an_incomplete_model() {
    let complete = gradle_build(0);
    let output = sync(complete.path(), &["--quiet"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(!stderr.contains("Synced"), "{stderr}");

    let incomplete = gradle_build(1);
    let output = sync(incomplete.path(), &["--quiet"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stderr.contains("Synced 1 module(s) to .vlie/project.json with failures:"),
        "{stderr}"
    );
    assert!(stderr.contains("the build in . failed:"), "{stderr}");
}

/// REQ-1128, REQ-1141: a build with neither a wrapper nor its tool on
/// `PATH` writes no model, exits non-zero and says how to get the tool.
#[test]
fn a_missing_build_tool_fails_with_how_to_get_one() {
    let empty = tempfile::TempDir::new().unwrap();
    for (file, suggestion) in [
        ("settings.gradle", "`gradle wrapper`"),
        ("pom.xml", "install Maven"),
    ] {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::write(tmp.path().join(file), "").unwrap();
        let output = crate::vlie_command()
            .args(["sync", "--trust", "--project-dir"])
            .arg(tmp.path())
            .env("XDG_CONFIG_HOME", empty.path())
            .env("PATH", empty.path())
            .env_remove("JAVA_HOME")
            .output()
            .expect("failed to run vlie binary");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{file}: {stderr}");
        assert!(stderr.contains(suggestion), "{file}: {stderr}");
        assert!(!tmp.path().join(".vlie/project.json").exists(), "{file}");
    }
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

/// REQ-1127, REQ-7514: `vlie check` on a project whose model doesn't parse says so
/// and checks the sources convention detection finds, reporting the unknown
/// classpath at the build descriptor.
#[test]
fn a_check_warns_of_a_model_that_doesnt_load() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(root.join("src/main/java")).unwrap();
    std::fs::write(root.join("src/main/java/Good.java"), "class Good {}").unwrap();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(root.join(".vlie/project.json"), r#"{"version": 2, "mod"#).unwrap();

    let output = crate::vlie_command()
        .args(["check", "--all", "--format", "json", "--project"])
        .arg(root)
        .output()
        .expect("failed to run vlie binary");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("warning: "), "{stderr}");
    assert!(stderr.contains("convention detection"), "{stderr}");
    assert!(stderr.contains("Indexed 1 file(s)"), "{stderr}");
    assert!(stderr.contains("Analyzed 1 file(s)"), "{stderr}");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let findings: Vec<serde_json::Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(findings.len(), 1, "{stdout}");
    assert_eq!(findings[0]["code"], "J33061");
    assert_eq!(findings[0]["severity"], "warning");
    assert_eq!(findings[0]["file"], "pom.xml");
    assert!(
        findings[0]["message"]
            .as_str()
            .unwrap()
            .contains("affected file count 1")
    );
}

#[cfg(unix)]
mod exit_status {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    fn vlie_with_config(xdg_config: &Path) -> Command {
        let mut cmd = crate::vlie_command();
        cmd.env("XDG_CONFIG_HOME", xdg_config);
        cmd.env("VLIE_STORE", "0");
        cmd
    }

    /// A `vlie` with no configuration directory to find.
    fn vlie_without_config() -> Command {
        let mut cmd = crate::vlie_command();
        cmd.env_remove("XDG_CONFIG_HOME")
            .env_remove("HOME")
            .env_remove("USERPROFILE")
            .env("VLIE_STORE", "0");
        cmd
    }

    fn write_wrapper(path: &Path, body: &str) {
        fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// REQ-0729: a trusted build whose wrapper fails and writes no model is a
    /// failed run, which exits 2; exit 1 stays the status of a check that found
    /// diagnostics. The failure is stated with the build tool's reason and no
    /// model is written.
    #[test]
    fn a_trusted_sync_that_fails_without_a_model_exits_2() {
        let xdg = tempfile::tempdir().unwrap();

        let gradle_ws = tempfile::tempdir().unwrap();
        fs::write(
            gradle_ws.path().join("build.gradle.kts"),
            "plugins { java }\n",
        )
        .unwrap();
        write_wrapper(
            &gradle_ws.path().join("gradlew"),
            "echo run >> runs.log\necho 'BUILD FAILED: broken script' >&2\nexit 1\n",
        );
        let out = vlie_with_config(xdg.path())
            .args([
                "sync",
                "--trust",
                "--project-dir",
                gradle_ws.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        assert!(stderr.contains("Error: Gradle failed"), "{stderr}");
        assert!(gradle_ws.path().join("runs.log").exists());
        assert!(!gradle_ws.path().join(".vlie/project.json").exists());

        let maven_ws = tempfile::tempdir().unwrap();
        fs::write(maven_ws.path().join("pom.xml"), "<project>BROKEN\n").unwrap();
        write_wrapper(
            &maven_ws.path().join("mvnw"),
            "echo '[ERROR] Non-parseable POM pom.xml' >&2\nexit 1\n",
        );
        let out = vlie_with_config(xdg.path())
            .args([
                "sync",
                "--trust",
                "--project-dir",
                maven_ws.path().to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        assert!(
            stderr.contains("Error: Maven failed: [ERROR] Non-parseable POM pom.xml"),
            "{stderr}"
        );
        assert!(!maven_ws.path().join(".vlie/project.json").exists());
    }

    /// REQ-0758: `vlie trust` lists the list where the user's configuration
    /// puts it and names no workspace, so with no configuration directory it
    /// prints nothing and exits 0. `vlie trust --revoke` changes the list for
    /// one workspace, so there it exits 2.
    #[test]
    fn listing_with_no_config_directory_is_empty_and_revoking_fails() {
        let ws = tempfile::tempdir().unwrap();

        let listed = vlie_without_config().arg("trust").output().unwrap();
        assert_eq!(
            listed.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&listed.stderr)
        );
        assert!(listed.stdout.is_empty());

        let revoked = vlie_without_config()
            .args(["trust", "--revoke", ws.path().to_str().unwrap()])
            .output()
            .unwrap();
        assert_eq!(revoked.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&revoked.stderr).starts_with("Error: "),
            "{}",
            String::from_utf8_lossy(&revoked.stderr)
        );
    }

    /// REQ-0758: a list that lies inside a workspace is never read to decide
    /// that workspace's trust and never changed for it, so revoking there exits
    /// 2 and leaves the file as it was. Listing decides nothing and names no
    /// workspace: it prints the configured file, wherever it lies, and exits 0.
    #[test]
    fn listing_reads_a_list_inside_a_workspace_that_revoking_refuses() {
        let ws = tempfile::tempdir().unwrap();
        let canonical = fs::canonicalize(ws.path()).unwrap();
        let inside = ws.path().join(".config");
        fs::create_dir_all(inside.join("vlie")).unwrap();
        let list = format!(
            "[[workspaces]]\nroot = \"{}\"\ntrusted_at = \"2026-12-19T00:00:00Z\"\n",
            canonical.display()
        );
        fs::write(inside.join("vlie/trust.toml"), &list).unwrap();

        let listed = vlie_with_config(&inside)
            .current_dir(ws.path())
            .arg("trust")
            .output()
            .unwrap();
        assert_eq!(
            listed.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&listed.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&listed.stdout).trim(),
            format!("{}\t2026-12-19T00:00:00Z", canonical.display())
        );

        let revoked = vlie_with_config(&inside)
            .current_dir(ws.path())
            .args(["trust", "--revoke"])
            .output()
            .unwrap();
        assert_eq!(revoked.status.code(), Some(2));
        assert_eq!(
            fs::read_to_string(inside.join("vlie/trust.toml")).unwrap(),
            list
        );
    }
}

/// REQ-6951: `--capture off` still syncs the model, and says in
/// `.vlie/captured.json` that capture was turned off, in place of an earlier
/// sync's diagnostics, without a warning that capture failed.
#[cfg(unix)]
#[test]
fn capture_off_syncs_the_model_and_records_that_capture_is_off() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/captured.json"),
        r#"{"version": 1, "compilations": [{"diagnostics": [
            {"key": "compiler.err.proc.messager", "kind": "ERROR", "message": "old"}]}]}"#,
    )
    .unwrap();

    let output = sync(root, &["--capture", "off"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(model_runs(root), 1, "{stderr}");
    assert!(stderr.contains("Success! Synced 1 module(s)"), "{stderr}");
    assert!(stderr.contains("capture is off"), "{stderr}");
    assert!(!stderr.contains("were not captured"), "{stderr}");
    let captured: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join(".vlie/captured.json")).unwrap())
            .unwrap();
    assert_eq!(captured["disabled"], true, "{captured}");
    assert_eq!(
        captured["compilations"],
        serde_json::json!([]),
        "{captured}"
    );
}

/// REQ-6951: `--capture` takes `on` or `off` and nothing else.
#[test]
fn capture_takes_on_or_off() {
    let output = crate::vlie_command()
        .args(["sync", "--capture", "sometimes"])
        .output()
        .expect("failed to run vlie binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.lines().next(),
        Some("vlie: invalid value 'sometimes' for '--capture <CAPTURE>': expected one of: on, off"),
        "{stderr}"
    );
}

/// REQ-6951: the sync `vlie check` starts when a build file changed keeps
/// the capture choice of the last sync: after `--capture off` it runs with
/// capture off, and the record still says so.
#[cfg(unix)]
#[test]
fn a_checks_automatic_sync_keeps_capture_off() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    let config = tempfile::TempDir::new().unwrap();
    let vlie = |args: &[&str]| {
        crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .args(args)
            .output()
            .expect("failed to run vlie binary")
    };
    let dir = root.to_str().unwrap();
    let synced = vlie(&["sync", "--trust", "--project-dir", dir, "--capture", "off"]);
    assert!(synced.status.success());
    std::fs::write(root.join("settings.gradle"), "// changed\n").unwrap();

    let checked = vlie(&["check", "--all", "--project", dir]);
    let stderr = String::from_utf8_lossy(&checked.stderr);
    assert!(stderr.contains("synced 1 module(s)"), "{stderr}");
    assert_eq!(model_runs(root), 2, "{stderr}");
    let run = std::fs::read_to_string(root.join(".vlie/sync-run.json")).unwrap();
    assert!(run.contains(r#""capture": "disabled""#), "{run}");
    let captured = std::fs::read_to_string(root.join(".vlie/captured.json")).unwrap();
    assert!(captured.contains(r#""disabled": true"#), "{captured}");
}

/// REQ-8661, REQ-1129: a build that exits 0 with a model naming unresolved
/// dependencies writes the model, exits 0, and reports it incomplete with
/// the module's dependencies, even under `--quiet`.
#[cfg(unix)]
#[test]
fn unresolved_dependencies_are_reported_even_when_quiet() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("settings.gradle"), "").unwrap();
    let model = concat!(
        r#"{"version": 2, "build_system": "gradle", "#,
        r#""modules": [{"id": ":app", "path": "app", "source_roots": []}], "#,
        r#""failed_builds": [{"path": ".", "error": "module :app: 1 unresolved or skipped "#,
        r#"dependency: org.missing:lib:1.0 (main)", "unresolved_only": true}]}"#,
    );
    let wrapper = root.join("gradlew");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\ncase \"$*\" in *vlieProjectModel*) ;; *) exit 0;; esac\n\
             mkdir -p .vlie && printf '%s' '{model}' > .vlie/sync-output.json\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    for args in [&[][..], &["--quiet"][..]] {
        let output = sync(root, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {stderr}");
        assert!(root.join(".vlie/project.json").exists(), "{stderr}");
        assert!(!stderr.contains("Success!"), "{args:?}: {stderr}");
        assert_eq!(stderr.matches("org.missing:lib:1.0").count(), 1, "{stderr}");
        assert!(stderr.contains("module :app"), "{stderr}");
        assert!(stderr.contains("left dependencies unresolved"), "{stderr}");
        assert!(!stderr.contains("failed:"), "{stderr}");
    }

    // A later check of that model says what it lacks.
    let output = crate::vlie_command()
        .args(["check", "--all", "--no-sync", "--quiet", "--project"])
        .arg(root)
        .output()
        .expect("failed to run vlie binary");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("the synced model is incomplete").count(),
        1,
        "{stderr}"
    );
    assert_eq!(stderr.matches("org.missing:lib:1.0").count(), 1, "{stderr}");
}

/// REQ-0678: off a terminal, the automatic sync inside `vlie check` prints one
/// line when it starts and one when it ends (without verbose progress lines),
/// and `--quiet` suppresses both.
#[cfg(unix)]
#[test]
fn automatic_sync_in_check_reports_start_and_end_off_terminal_and_none_when_quiet() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    let config = tempfile::TempDir::new().unwrap();
    let vlie = |args: &[&str]| {
        crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .args(args)
            .output()
            .expect("failed to run vlie binary")
    };
    let dir = root.to_str().unwrap();

    // Trust and run an initial sync with `--capture off` so a later automatic
    // sync would emit the capture-disabled progress line if `with_progress`
    // were attached.
    let synced = vlie(&["sync", "--trust", "--project-dir", dir, "--capture", "off"]);
    assert!(
        synced.status.success(),
        "{}",
        String::from_utf8_lossy(&synced.stderr)
    );

    // Edit build files -> off-terminal `vlie check` prints start + end lines,
    // and suppresses per-phase progress lines.
    std::fs::write(root.join("settings.gradle"), "// edit 1\n").unwrap();
    let checked = vlie(&["check", "--all", "--project", dir]);
    let stderr = String::from_utf8_lossy(&checked.stderr);
    assert!(checked.status.success(), "{stderr}");
    assert!(
        stderr.contains("vlie: build files changed; syncing Gradle model…"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Build files changed; synced 1 module(s) to .vlie/project.json."),
        "{stderr}"
    );
    assert!(
        !stderr.contains("Build compiler diagnostics are not captured (capture is off)"),
        "off-terminal check should not relay per-phase progress lines: {stderr}"
    );

    // Edit build files again -> `--quiet` suppresses both start and end lines.
    std::fs::write(root.join("settings.gradle"), "// edit 2\n").unwrap();
    let quiet = vlie(&["check", "--all", "--quiet", "--project", dir]);
    let quiet_stderr = String::from_utf8_lossy(&quiet.stderr);
    assert!(quiet.status.success(), "{quiet_stderr}");
    assert!(
        !quiet_stderr.contains("syncing Gradle model"),
        "{quiet_stderr}"
    );
    assert!(
        !quiet_stderr.contains("Build files changed; synced"),
        "{quiet_stderr}"
    );
    assert_eq!(model_runs(root), 3, "{quiet_stderr}");
}

/// REQ-0678: in `--format agent`, the automatic sync emits structured
/// `sync_started` and `sync_finished` JSON records on stderr (and none when
/// `--quiet` is set on success).
#[cfg(unix)]
#[test]
fn automatic_sync_in_check_emits_agent_records_for_start_and_end() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    let config = tempfile::TempDir::new().unwrap();
    let vlie = |args: &[&str]| {
        crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .args(args)
            .output()
            .expect("failed to run vlie binary")
    };
    let dir = root.to_str().unwrap();

    // First sync in a trusted workspace without a model.
    let trusted = vlie(&["trust", "--grant", dir]);
    assert!(trusted.status.success());
    let first = vlie(&["check", "--all", "--format", "agent", "--project", dir]);
    let first_stderr = String::from_utf8_lossy(&first.stderr);
    assert!(first.status.success(), "{first_stderr}");
    let first_records: Vec<serde_json::Value> = first_stderr
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let started = first_records
        .iter()
        .find(|r| r["kind"] == "sync_started")
        .unwrap_or_else(|| panic!("missing sync_started in {first_stderr}"));
    assert_eq!(started["schema_version"], 1);
    assert_eq!(started["build_tool"], "Gradle");
    assert_eq!(started["first_sync"], true);
    assert_eq!(started["message"], "vlie: syncing Gradle model…");
    let finished = first_records
        .iter()
        .find(|r| r["kind"] == "sync_finished")
        .unwrap_or_else(|| panic!("missing sync_finished in {first_stderr}"));
    assert_eq!(finished["schema_version"], 1);
    assert_eq!(finished["status"], "ok");
    assert_eq!(finished["first_sync"], true);
    assert_eq!(finished["modules"], 1);

    // Stale sync after editing a build file.
    std::fs::write(root.join("settings.gradle"), "// agent edit 1\n").unwrap();
    let stale = vlie(&["check", "--all", "--format", "agent", "--project", dir]);
    let stale_stderr = String::from_utf8_lossy(&stale.stderr);
    assert!(stale.status.success(), "{stale_stderr}");
    let stale_records: Vec<serde_json::Value> = stale_stderr
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let started = stale_records
        .iter()
        .find(|r| r["kind"] == "sync_started")
        .unwrap_or_else(|| panic!("missing sync_started in {stale_stderr}"));
    assert_eq!(started["build_tool"], "Gradle");
    assert_eq!(started["first_sync"], false);
    assert_eq!(
        started["message"],
        "vlie: build files changed; syncing Gradle model…"
    );
    let finished = stale_records
        .iter()
        .find(|r| r["kind"] == "sync_finished")
        .unwrap_or_else(|| panic!("missing sync_finished in {stale_stderr}"));
    assert_eq!(finished["status"], "ok");
    assert_eq!(finished["first_sync"], false);
    assert_eq!(finished["modules"], 1);

    // `--quiet` suppresses both agent records on success.
    std::fs::write(root.join("settings.gradle"), "// agent edit 2\n").unwrap();
    let quiet = vlie(&[
        "check",
        "--all",
        "--quiet",
        "--format",
        "agent",
        "--project",
        dir,
    ]);
    let quiet_stderr = String::from_utf8_lossy(&quiet.stderr);
    assert!(quiet.status.success(), "{quiet_stderr}");
    assert!(!quiet_stderr.contains("sync_started"), "{quiet_stderr}");
    assert!(!quiet_stderr.contains("sync_finished"), "{quiet_stderr}");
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
        stderr.contains("vlie: build files changed; syncing Gradle model…"),
        "{stderr}"
    );
    assert!(
        stderr.contains("Build compiler diagnostics are not captured (capture is off)"),
        "terminal stderr should relay vlie sync progress lines: {stderr}"
    );
    assert!(
        stderr.contains("Build files changed; synced 1 module(s) to .vlie/project.json."),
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
        !quiet_stderr.contains("Build files changed; synced"),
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

/// REQ-0678: a first automatic sync in text mode prints `vlie: syncing <tool> model…`
/// for both Gradle and Maven projects.
#[cfg(unix)]
#[test]
fn automatic_sync_first_sync_reports_start_line_for_gradle_and_maven() {
    use std::os::unix::fs::PermissionsExt;

    let config = tempfile::TempDir::new().unwrap();
    let vlie = |args: &[&str]| {
        crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .args(args)
            .output()
            .expect("failed to run vlie binary")
    };

    // Gradle first sync.
    let gradle = gradle_build(0);
    let gradle_dir = gradle.path().to_str().unwrap();
    assert!(vlie(&["trust", "--grant", gradle_dir]).status.success());
    let gradle_out = vlie(&["check", "--all", "--project", gradle_dir]);
    let gradle_stderr = String::from_utf8_lossy(&gradle_out.stderr);
    assert!(gradle_out.status.success(), "{gradle_stderr}");
    assert!(
        gradle_stderr.contains("vlie: syncing Gradle model…"),
        "{gradle_stderr}"
    );
    assert!(
        gradle_stderr.contains("Synced 1 module(s) to .vlie/project.json."),
        "{gradle_stderr}"
    );

    // Maven first sync.
    let maven = tempfile::TempDir::new().unwrap();
    let maven_root = maven.path();
    std::fs::write(maven_root.join("pom.xml"), "<project/>").unwrap();
    let mvnw = maven_root.join("mvnw");
    std::fs::write(
        &mvnw,
        "#!/bin/sh\n\
         case \"$*\" in *dependency:list*) mkdir -p .vlie && echo none > .vlie/dependencies.txt;; esac\n\
         case \"$1\" in help:effective-pom)\n\
           for arg in \"$@\"; do case \"$arg\" in -Doutput=*) out=\"${arg#-Doutput=}\";; esac; done\n\
           cat > \"$out\" <<EOF\n\
         <projects><project><groupId>g</groupId><artifactId>a</artifactId><version>1</version>\
         <build><directory>$PWD/target</directory><sourceDirectory>$PWD/src/main/java</sourceDirectory></build>\
         </project></projects>\n\
         EOF\n\
           ;;\n\
         esac\n\
         exit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&mvnw, std::fs::Permissions::from_mode(0o755)).unwrap();
    let maven_dir = maven_root.to_str().unwrap();
    assert!(vlie(&["trust", "--grant", maven_dir]).status.success());
    let maven_out = vlie(&["check", "--all", "--project", maven_dir]);
    let maven_stderr = String::from_utf8_lossy(&maven_out.stderr);
    assert!(maven_out.status.success(), "{maven_stderr}");
    assert!(
        maven_stderr.contains("vlie: syncing Maven model…"),
        "{maven_stderr}"
    );
    assert!(
        maven_stderr.contains("Synced 1 module(s) to .vlie/project.json."),
        "{maven_stderr}"
    );
}

/// REQ-0678: a failing automatic sync in `--format agent` emits `sync_finished`
/// with `status: "failed"`, `error`, and `message` both with and without
/// `--quiet`, while `--quiet` suppresses `sync_started`.
#[cfg(unix)]
#[test]
fn automatic_sync_in_check_emits_agent_failure_record_with_and_without_quiet() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("settings.gradle"), "// broken 1\n").unwrap();
    let wrapper = root.join("gradlew");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\necho 'BUILD FAILED: broken script' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let config = tempfile::TempDir::new().unwrap();
    let vlie = |args: &[&str]| {
        crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .args(args)
            .output()
            .expect("failed to run vlie binary")
    };
    let dir = root.to_str().unwrap();
    assert!(vlie(&["trust", "--grant", dir]).status.success());

    // Without `--quiet`: both `sync_started` and failed `sync_finished` appear.
    let failed = vlie(&["check", "--all", "--format", "agent", "--project", dir]);
    let failed_stderr = String::from_utf8_lossy(&failed.stderr);
    assert!(failed.status.success(), "{failed_stderr}");
    let records: Vec<serde_json::Value> = failed_stderr
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert!(
        records.iter().any(|r| r["kind"] == "sync_started"),
        "expected sync_started in {failed_stderr}"
    );
    let finished = records
        .iter()
        .find(|r| r["kind"] == "sync_finished")
        .unwrap_or_else(|| panic!("missing sync_finished in {failed_stderr}"));
    assert_eq!(finished["schema_version"], 1);
    assert_eq!(finished["status"], "failed");
    assert!(
        finished["error"]
            .as_str()
            .is_some_and(|e| e.contains("broken script")),
        "{finished}"
    );
    assert!(
        finished["message"]
            .as_str()
            .is_some_and(|m| m.starts_with("Warning: automatic sync failed (")),
        "{finished}"
    );

    // Edit build file so the failure isn't cached, then run with `--quiet`:
    // `sync_started` is dropped, but failed `sync_finished` is still emitted.
    std::fs::write(root.join("settings.gradle"), "// broken 2\n").unwrap();
    let quiet_failed = vlie(&[
        "check",
        "--all",
        "--quiet",
        "--format",
        "agent",
        "--project",
        dir,
    ]);
    let quiet_stderr = String::from_utf8_lossy(&quiet_failed.stderr);
    assert!(quiet_failed.status.success(), "{quiet_stderr}");
    let quiet_records: Vec<serde_json::Value> = quiet_stderr
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    assert!(
        !quiet_records.iter().any(|r| r["kind"] == "sync_started"),
        "expected --quiet to suppress sync_started in {quiet_stderr}"
    );
    let quiet_finished = quiet_records
        .iter()
        .find(|r| r["kind"] == "sync_finished")
        .unwrap_or_else(|| panic!("missing failed sync_finished under --quiet in {quiet_stderr}"));
    assert_eq!(quiet_finished["schema_version"], 1);
    assert_eq!(quiet_finished["status"], "failed");
    assert!(
        quiet_finished["error"]
            .as_str()
            .is_some_and(|e| e.contains("broken script")),
        "{quiet_finished}"
    );
    assert!(
        quiet_finished["message"]
            .as_str()
            .is_some_and(|m| m.starts_with("Warning: automatic sync failed (")),
        "{quiet_finished}"
    );
}

#[cfg(unix)]
#[test]
fn sync_cli_settings_override_workspace_arguments_for_one_run() {
    let tmp = gradle_build(0);
    let root = tmp.path();
    std::fs::write(root.join(".vlie.toml"), "[sync]\noffline = true\n[sync.gradle]\nproperties = { feature = 'config', keep = 'yes' }\ninit_scripts = ['configured.gradle']\n").unwrap();
    let output = sync(
        root,
        &[
            "--online",
            "--timeout-secs",
            "30",
            "--gradle-property",
            "feature=override",
            "--gradle-init-script",
            "override.gradle",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let args = std::fs::read_to_string(root.join("args.log")).unwrap();
    assert!(args.contains("-Pfeature=override"), "{args}");
    assert!(args.contains("-Pkeep=yes"), "{args}");
    assert!(args.contains("override.gradle"), "{args}");
    assert!(!args.contains("configured.gradle"), "{args}");
    assert!(!args.contains("--offline"), "{args}");
    std::fs::remove_file(root.join("args.log")).unwrap();
    assert!(sync(root, &[]).status.success());
    let args = std::fs::read_to_string(root.join("args.log")).unwrap();
    assert!(
        args.contains("-Pfeature=config")
            && args.contains("--offline")
            && args.contains("configured.gradle"),
        "{args}"
    );
}

#[cfg(unix)]
#[test]
fn sync_cli_settings_usage_errors_do_not_grant_trust() {
    let tmp = gradle_build(0);
    let config = tempfile::tempdir().unwrap();
    for (flag, value) in [
        ("--maven-profile", "a,b"),
        ("--maven-property", "bad name=value"),
        ("--gradle-property", "bad name=value"),
        ("--gradle-init-script", "../escape.gradle"),
    ] {
        let output = crate::vlie_command()
            .env("XDG_CONFIG_HOME", config.path())
            .args(["sync", "--trust", "--project-dir"])
            .arg(tmp.path())
            .args([flag, value])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(flag), "{stderr}");
        assert!(!config.path().join("vlie/trust.toml").exists());
    }
    for args in [
        vec!["--offline"],
        vec!["--online"],
        vec!["--timeout-secs", "5"],
        vec!["--maven-profile", "extra"],
        vec!["--maven-property", "feature=enabled"],
        vec!["--gradle-property", "feature=enabled"],
        vec!["--gradle-init-script", "setup.gradle"],
    ] {
        let output = crate::vlie_command()
            .args(["sync", "--if-stale"])
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
    assert_eq!(model_runs(tmp.path()), 0);
}

#[cfg(unix)]
#[test]
fn sync_cli_settings_override_maven_profiles_and_properties() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(root.join(".vlie.toml"), "[sync.maven]\nprofiles = ['configured']\nproperties = { feature = 'config', keep = 'yes' }\n").unwrap();
    let wrapper = root.join("mvnw");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\necho \"$*\" >> args.log\necho '[ERROR] fixture Maven failure' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let output = sync(
        root,
        &[
            "--maven-profile",
            "extra",
            "--maven-property",
            "feature=override",
        ],
    );
    assert_eq!(output.status.code(), Some(2));
    let args = std::fs::read_to_string(root.join("args.log")).unwrap();
    assert!(
        args.contains("-Pextra")
            && args.contains("-Dfeature=override")
            && args.contains("-Dkeep=yes"),
        "{args}"
    );
    assert!(!args.contains("-Pconfigured"), "{args}");
}

/// Minimal valid JVM `.class` file (Java 8) for `this_name` extending `java/lang/Object`.
#[cfg(unix)]
fn minimal_public_class_bytes(this_name: &str) -> Vec<u8> {
    let push_utf8 = |buf: &mut Vec<u8>, s: &str| {
        buf.push(1);
        buf.extend_from_slice(&(s.len() as u16).to_be_bytes());
        buf.extend_from_slice(s.as_bytes());
    };
    let push_class = |buf: &mut Vec<u8>, name_index: u16| {
        buf.push(7);
        buf.extend_from_slice(&name_index.to_be_bytes());
    };
    let mut buf = Vec::new();
    buf.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf.extend_from_slice(&52u16.to_be_bytes());
    buf.extend_from_slice(&5u16.to_be_bytes());
    push_utf8(&mut buf, this_name);
    push_class(&mut buf, 1);
    push_utf8(&mut buf, "java/lang/Object");
    push_class(&mut buf, 3);
    buf.extend_from_slice(&0x0021u16.to_be_bytes());
    buf.extend_from_slice(&2u16.to_be_bytes());
    buf.extend_from_slice(&4u16.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf.extend_from_slice(&0u16.to_be_bytes());
    buf
}

#[cfg(unix)]
fn write_single_class_jar(path: &Path, internal_name: &str) {
    use std::io::Write;
    let file = std::fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default();
    writer.start_file("META-INF/MANIFEST.MF", opts).unwrap();
    writer.write_all(b"Manifest-Version: 1.0\n").unwrap();
    writer
        .start_file(format!("{internal_name}.class"), opts)
        .unwrap();
    writer
        .write_all(&minimal_public_class_bytes(internal_name))
        .unwrap();
    writer.finish().unwrap();
}

/// Regression: a Maven module with `kotlin-maven-plugin` `test-kapt` keeps test
/// source roots out of `main` so Java and Kotlin test files resolve test-only
/// JAR imports without false unresolved-import diagnostics from the main view.
#[cfg(unix)]
#[test]
fn maven_kotlin_test_kapt_resolves_java_and_kotlin_test_only_imports() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for rel in [
        "src/main/java",
        "src/main/kotlin",
        "src/test/java",
        "src/test/kotlin",
    ] {
        std::fs::create_dir_all(root.join(rel)).unwrap();
    }
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    std::fs::write(
        root.join("src/main/java/Main.java"),
        "import mainonly.MainHelper;\nclass Main { MainHelper helper; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main/kotlin/MainKt.kt"),
        "import mainonly.MainHelper\nclass MainKt(val helper: MainHelper)\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/test/java/SampleTest.java"),
        "import testonly.TestHelper;\nclass SampleTest { TestHelper helper; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/test/kotlin/SampleTestKt.kt"),
        "import testonly.TestHelper\nclass SampleTestKt(val helper: TestHelper)\n",
    )
    .unwrap();

    let main_jar = root.join("main-lib.jar");
    let test_jar = root.join("test-lib.jar");
    write_single_class_jar(&main_jar, "mainonly/MainHelper");
    write_single_class_jar(&test_jar, "testonly/TestHelper");

    let d = root.display();
    std::fs::write(
        root.join("effective-pom.fixture"),
        format!(
            "<project><groupId>x</groupId><artifactId>app</artifactId>\
             <version>1</version><build><directory>{d}/target</directory>\
             <sourceDirectory>{d}/src/main/java</sourceDirectory>\
             <testSourceDirectory>{d}/src/test/java</testSourceDirectory>\
             <plugins>\
             <plugin><artifactId>maven-compiler-plugin</artifactId><executions>\
             <execution><id>default-compile</id><goals><goal>compile</goal></goals></execution>\
             <execution><id>default-testCompile</id><goals><goal>testCompile</goal></goals></execution>\
             </executions></plugin>\
             <plugin><artifactId>kotlin-maven-plugin</artifactId><executions>\
             <execution><id>compile</id><goals><goal>compile</goal></goals>\
             <configuration><sourceDirs>\
             <sourceDir>{d}/src/main/kotlin</sourceDir>\
             <sourceDir>{d}/src/main/java</sourceDir>\
             </sourceDirs></configuration></execution>\
             <execution><id>test-kapt</id><goals><goal>test-kapt</goal></goals>\
             <configuration><sourceDirs>\
             <sourceDir>{d}/src/test/kotlin</sourceDir>\
             <sourceDir>{d}/src/test/java</sourceDir>\
             </sourceDirs></configuration></execution>\
             <execution><id>test-compile</id><goals><goal>test-compile</goal></goals>\
             <configuration><sourceDirs>\
             <sourceDir>{d}/src/test/kotlin</sourceDir>\
             <sourceDir>{d}/src/test/java</sourceDir>\
             </sourceDirs></configuration></execution>\
             </executions></plugin>\
             </plugins></build></project>"
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("deps.fixture"),
        format!(
            "\nThe following files have been resolved:\n   \
             org.example:main-lib:jar:1.0:compile:{}\n   \
             org.example:test-lib:jar:1.0:test:{}\n",
            main_jar.display(),
            test_jar.display(),
        ),
    )
    .unwrap();
    let wrapper = root.join("mvnw");
    std::fs::write(
        &wrapper,
        "#!/bin/sh\nhere=\"$(dirname \"$0\")\"\n\
         case \"$*\" in *dependency:list*) mkdir -p .vlie; \
         cp \"$here/deps.fixture\" .vlie/dependencies.txt;; esac\n\
         case \"$1\" in help:effective-pom) mkdir -p .vlie; \
         cp \"$here/effective-pom.fixture\" .vlie/effective-pom.xml;; esac\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();

    let sync_out = sync(&root, &[]);
    let sync_stderr = String::from_utf8_lossy(&sync_out.stderr);
    assert!(sync_out.status.success(), "sync failed: {sync_stderr}");

    let check_out = crate::vlie_command()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--format",
            "json",
            "--project",
        ])
        .arg(&root)
        .env("VLIE_STORE", "0")
        .output()
        .expect("failed to run vlie check");
    let check_stderr = String::from_utf8_lossy(&check_out.stderr);
    assert!(
        !check_stderr.contains("project model") && !check_stderr.contains("convention detection"),
        "synced model must load cleanly: {check_stderr}"
    );
    let diagnostics: Vec<serde_json::Value> = String::from_utf8_lossy(&check_out.stdout)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).expect("JSON diagnostic"))
        .collect();
    let errors: Vec<&serde_json::Value> = diagnostics
        .iter()
        .filter(|d| d["severity"].as_str() == Some("error"))
        .collect();
    assert!(
        errors.is_empty(),
        "Java and Kotlin test-only imports must resolve without errors, got: {errors:#?}"
    );
}
