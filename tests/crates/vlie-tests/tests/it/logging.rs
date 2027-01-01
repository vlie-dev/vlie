// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The startup log is filtered consistently for each command (REQ-8874).

#[test]
fn every_command_uses_the_environment_and_verbose_filter() {
    let root = tempfile::tempdir().unwrap();
    let cases: &[&[&str]] = &[
        &["check", "--no-sync"],
        &["sync"],
        &["bench", "query", ".", "symbols"],
        &["fmt", "--stdin", "--language", "java"],
        &["lsp"],
        &["lsp", "--settings-schema"],
        &["version"],
    ];
    for args in cases {
        let run = |filter: Option<&str>, rust_log: &str, verbose: bool| {
            let mut command = crate::vlie_command();
            command
                .current_dir(root.path())
                .env("XDG_CONFIG_HOME", root.path().join("config"))
                .args(*args)
                .env_remove("VLIE_LOG")
                .env("RUST_LOG", rust_log)
                .env_remove("VLIE_STACK_SIZE")
                .env_remove("VLIE_PHASES");
            if let Some(filter) = filter {
                command.env("VLIE_LOG", filter);
            }
            if verbose {
                command.arg("-v");
            }
            command.output().unwrap()
        };
        for (filter, rust_log, verbose, info, invalid) in [
            (Some("warn"), "info", false, false, false),
            (Some("info"), "off", false, true, false),
            (None, "info", false, true, false),
            (Some("["), "info", false, false, true),
            (Some("["), "off", true, true, true),
            (Some("warn"), "off", true, true, false),
            (Some("warn,vlied=off,vlie=off"), "info", true, false, false),
        ] {
            let output = run(filter, rust_log, verbose);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let startup = stderr
                .lines()
                .find(|line| line.contains("INFO") && line.ends_with("running command"));
            assert_eq!(startup.is_some(), info, "{args:?}: {stderr}");
            if args[0] == "lsp"
                && let Some(line) = startup
            {
                assert!(line.contains("INFO vlied:"), "{line}");
                let timestamp = line.split_whitespace().next().unwrap();
                assert!(
                    timestamp.contains('T') && timestamp.ends_with('Z'),
                    "{line}"
                );
            }
            assert_eq!(
                stderr.matches("Ignoring the log filter").count(),
                usize::from(invalid),
                "{args:?}: {stderr}"
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(!stdout.contains("running command"), "{args:?}: {stdout}");
            assert!(
                !stdout.contains("Ignoring the log filter"),
                "{args:?}: {stdout}"
            );
            assert!(!stderr.contains('\u{1b}'), "{args:?}: {stderr}");
        }
    }
}

#[test]
fn invalid_stack_size_is_logged_once() {
    let output = crate::vlie_command()
        .args(["fmt", "--stdin", "--language", "java"])
        .env("VLIE_LOG", "off")
        .env("VLIE_STACK_SIZE", "invalid")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("VLIE_STACK_SIZE=invalid").count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains("WARN"), "{stderr}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("VLIE_STACK_SIZE"));
}

/// Verbosity is local to a call, even when the daemon has a shared subscriber.
#[test]
fn verbose_calls_keep_the_daemon_filter_for_other_clients() {
    let home = crate::daemon::Home::new();
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A {}\n").unwrap();
    let check = |verbose: bool, json_logs: bool| {
        let mut command = home.vlie();
        command
            .args([
                "check",
                "--all",
                "--no-sync",
                "--format",
                "json",
                "--project",
            ])
            .arg(root.path())
            .env_remove("VLIE_PHASES");
        if json_logs {
            command.args(["--log-format", "json"]);
        }
        if verbose {
            command.arg("-v");
        }
        let output = command.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        assert_eq!(stderr.contains("INFO running command"), verbose, "{stderr}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            assert!(
                serde_json::from_str::<serde_json::Value>(line).is_ok(),
                "{line}"
            );
        }
    };
    check(false, false);
    check(true, false);
    check(false, true);
    check(false, false);
    assert_eq!(
        home.log()
            .matches("this process runs a command call")
            .count(),
        2,
        "{}",
        home.log()
    );
    assert_eq!(
        home.log().matches("a worker runs a command call").count(),
        2,
        "{}",
        home.log()
    );
    assert_eq!(home.answered(), 4, "{}", home.log());
}

#[test]
fn json_script_logs_use_a_worker() {
    let home = crate::daemon::Home::new();
    let root = tempfile::tempdir().unwrap();
    let output = home
        .vlie()
        .env("VLIE_LOG", "info,vlied::daemon=debug")
        .env_remove("VLIE_PHASES")
        .args(["eval", "40 + 2", "--no-sync", "--root"])
        .arg(root.path())
        .args(["--log-format", "json"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
    let records: Vec<serde_json::Value> = stderr
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}")))
        .collect();
    assert!(
        records
            .iter()
            .any(|record| record["fields"]["message"] == "running command"),
        "{stderr}"
    );
    assert!(
        home.log().contains("a worker runs a command call"),
        "{}",
        home.log()
    );
}

#[test]
fn json_check_logs_preserve_stdout() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("A.java"), "class A { int x = ; }\n").unwrap();
    let run = |format: Option<&str>| {
        let mut command = crate::vlie_command();
        command
            .current_dir(root.path())
            .env("XDG_CONFIG_HOME", root.path().join("config"))
            .args(["check", "--no-sync", "--format", "json", "--quiet"])
            .env("VLIE_LOG", "debug")
            .env_remove("VLIE_PHASES")
            .env_remove("VLIE_STACK_SIZE")
            .env_remove("VLIE_MEMORY")
            .env_remove("VLIE_TIMINGS");
        if let Some(format) = format {
            command.args(["--log-format", format]);
        }
        command.output().unwrap()
    };
    let default = run(None);
    let human = run(Some("human"));
    let json = run(Some("json"));
    assert!(!default.stdout.is_empty());
    assert_eq!(default.stdout, json.stdout);
    assert_eq!(human.stdout, json.stdout);
    assert_eq!(default.status, json.status);
    assert!(String::from_utf8_lossy(&human.stderr).contains("INFO running command"));
    let stderr = String::from_utf8(json.stderr).unwrap();
    assert!(!stderr.is_empty());
    for line in stderr.lines() {
        let event: serde_json::Value =
            serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
        assert!(event["level"].is_string(), "{event}");
        assert!(event["target"].is_string(), "{event}");
        assert!(event["fields"].is_object(), "{event}");
    }
}

#[test]
fn human_version_logging_is_the_default() {
    let run = |format: Option<&str>| {
        let mut command = crate::vlie_command();
        command.args(["version"]).env("VLIE_LOG", "debug");
        if let Some(format) = format {
            command.args(["--log-format", format]);
        }
        command.output().unwrap()
    };
    let default = run(None);
    let explicit = run(Some("human"));
    assert_eq!(default.stderr, b" INFO running command\n");
    assert_eq!(default.stderr, explicit.stderr);
    assert_eq!(default.stdout, explicit.stdout);
    let json = run(Some("json"));
    assert_eq!(default.stdout, json.stdout);
    let record: serde_json::Value = serde_json::from_slice(&json.stderr).unwrap();
    assert_eq!(record["fields"]["message"], "running command");
    assert_eq!(record["level"], "INFO");
}

/// Whether stderr contains the completed stage with the expected fields and duration.
pub(crate) fn stage_closed(
    stderr: &str,
    name: &str,
    stage: &str,
    root: &std::path::Path,
    count: usize,
) -> bool {
    let fields = format!(
        "{name}{{stage=\"{stage}\" root={} file_count={count}}}",
        root.display()
    );
    stderr
        .lines()
        .any(|line| line.contains(&fields) && line.contains("close") && line.contains("time.busy="))
}

/// The formatting walker counts Java and Kotlin sources in the requested root.
#[test]
fn fmt_logs_vfs_scan() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    std::fs::write(path.join("A.java"), "class A {}\n").unwrap();
    std::fs::write(path.join("B.kt"), "class B\n").unwrap();
    std::fs::write(path.join("README.md"), "not a source\n").unwrap();
    let output = crate::vlie_command()
        .args(["fmt", "--check"])
        .arg(&path)
        .env("XDG_CONFIG_HOME", path.join("config"))
        .env("VLIE_LOG", "debug")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(
        stage_closed(&stderr, "walk_unignored_sources", "vfs_scan", &path, 2),
        "{stderr}"
    );
}

/// REQ-8875: debug logs expose startup stages, roots and completed work.
#[test]
fn check_logs_bootstrap_stages() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().canonicalize().unwrap();
    std::fs::write(path.join("A.java"), "class A {}\n").unwrap();
    let run = |filter| {
        crate::vlie_command()
            .args([
                "check",
                "--all",
                "--no-sync",
                "--format",
                "json",
                "--project",
            ])
            .arg(&path)
            .env("XDG_CONFIG_HOME", path.join("config"))
            .env("VLIE_LOG", filter)
            .env_remove("VLIE_STACK_SIZE")
            .env_remove("VLIE_PHASES")
            .output()
            .unwrap()
    };
    let debug = run("debug");
    let stderr = String::from_utf8_lossy(&debug.stderr);
    assert!(debug.status.success(), "{stderr}");
    for (name, stage, count) in [
        ("detect_project", "project_detection", 0),
        ("bootstrap_workspace", "workspace_bootstrap", 1),
        ("discover_workspace", "workspace_bootstrap", 1),
        ("read_workspace", "workspace_bootstrap", 1),
        ("apply_workspace_scan", "workspace_bootstrap", 1),
        ("walk_source_files", "vfs_scan", 1),
    ] {
        assert!(
            stage_closed(&stderr, name, stage, &path, count),
            "missing completed {name} span: {stderr}"
        );
    }
    let off = run("off");
    assert!(off.status.success());
    assert!(!String::from_utf8_lossy(&off.stderr).contains("stage="));
    assert_eq!(debug.stdout, off.stdout);
}

#[test]
fn check_traces_each_analysis_stage_for_java_and_kotlin() {
    for (name, source) in [
        (
            "Trace.java",
            "class Trace { int f(int x) { return x + 1; } int g() { return f(1); } }",
        ),
        (
            "Trace.kt",
            "class Trace { fun f(x: Int): Int { return x + 1 }; fun g(): Int = f(1) }",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(name), source).unwrap();
        let run = |filter| {
            crate::vlie_command()
                .current_dir(root.path())
                .args(["check", "--no-sync", "--jobs", "2", "--format", "json"])
                .env("XDG_CONFIG_HOME", root.path().join("config"))
                .env("VLIE_LOG", filter)
                .env_remove("RUST_LOG")
                .env_remove("VLIE_PHASES")
                .env("VLIE_STORE", "0")
                .output()
                .unwrap()
        };
        let enabled = run("debug");
        let disabled = run("off");
        let log = String::from_utf8_lossy(&enabled.stderr);
        assert!(enabled.status.success(), "{name}: {log}");
        assert_eq!(enabled.status, disabled.status);
        assert_eq!(enabled.stdout, disabled.stdout);
        let mut traced_file = None;
        for (stage, query, body) in [
            ("parse", "diet_cst", false),
            ("parse", "full_cst", false),
            ("item_tree", "item_tree", false),
            ("resolution", "file_import_map", false),
            ("lowering", "function_body", true),
            ("inference", "infer_measured", true),
            ("cfg", "flow_diagnostics", true),
            ("dataflow", "flow_diagnostics", true),
            ("collection", "compute_file_diagnostics", false),
        ] {
            let prefix = format!("stage=\"{stage}\" query=\"{query}\" file=\"");
            let mut completions = log
                .lines()
                .filter_map(|line| {
                    line.trim_start()
                        .strip_prefix("DEBUG analysis stage completed ")
                })
                .filter(|event| event.starts_with(&prefix))
                .peekable();
            assert!(
                completions.peek().is_some(),
                "{name}: {stage}/{query} completion missing from {log}"
            );
            let mut completed = Vec::new();
            for event in completions {
                let (fields, elapsed) = event.rsplit_once(" elapsed_ns=").unwrap();
                assert!(elapsed.parse::<u64>().is_ok(), "{event}");
                let (file, remaining) = fields
                    .strip_prefix(&prefix)
                    .unwrap()
                    .split_once('"')
                    .unwrap();
                assert!(file.ends_with(name), "{event}");
                assert_eq!(*traced_file.get_or_insert(file), file, "{event}");
                if body {
                    let function = remaining
                        .strip_prefix(" function=\"")
                        .and_then(|value| value.strip_suffix('"'))
                        .unwrap();
                    assert!(!function.is_empty(), "{event}");
                } else {
                    assert!(remaining.is_empty(), "{event}");
                }
                completed.push(fields);
            }
            // The CLI routes stage spans to a separate close formatter. Match
            // only the innermost span of each close record, including repeats
            // of the same identity, so parent spans cannot satisfy a stage's
            // assertion and concurrent completions need not be adjacent.
            let mut closed: Vec<_> = log
                .lines()
                .filter_map(|line| line.split_once(": close "))
                .filter(|(_, timing)| timing.contains("time.busy="))
                .filter_map(|(context, _)| context.rsplit_once("analysis_stage{"))
                .filter_map(|(_, fields)| fields.strip_suffix('}'))
                .filter(|fields| fields.starts_with(&prefix))
                .collect();
            completed.sort_unstable();
            closed.sort_unstable();
            assert_eq!(completed, closed, "{name}: {stage}/{query} spans in {log}");
        }
        let disabled_log = String::from_utf8_lossy(&disabled.stderr);
        assert!(!disabled_log.contains("elapsed_ns="));
        assert!(!disabled_log.contains("analysis_stage{"));
    }
}
