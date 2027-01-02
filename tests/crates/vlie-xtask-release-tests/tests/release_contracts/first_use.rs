// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::{fs::PermissionsExt, process::CommandExt};

use anyhow::Result;
use serde_json::{Value, json};
use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};
use vlie_xtask_release::release::first_use::*;
use vlie_xtask_release::release::server::{Framing, JsonRpcServer};

#[test]
fn first_use_checks_require_installation_trust_and_diagnostic_order() {
    let report = json!({
        "installed": true, "trusted": true, "sync_accept_event": 1,
        "sync_start_event": 2, "first_syntax_event": 3, "sync_end_event": 4,
        "first_correct_semantic_event": 5,
    });
    assert!(validate_checks(&report).is_ok());
    for (field, value) in [
        ("installed", json!(false)),
        ("trusted", json!(false)),
        ("sync_accept_event", Value::Null),
        ("sync_start_event", Value::Null),
        ("sync_accept_event", json!(0)),
        ("sync_accept_event", json!(3)),
        ("sync_start_event", json!(1)),
        ("sync_start_event", json!(4)),
        ("first_syntax_event", json!(0)),
        ("first_syntax_event", json!(2)),
        ("first_syntax_event", json!(5)),
        ("first_correct_semantic_event", json!(3)),
    ] {
        let mut invalid = report.clone();
        invalid[field] = value;
        assert!(validate_checks(&invalid).is_err(), "{field}");
    }
}

#[test]
fn first_use_gate_checks_cached_budget_and_syntax_order() {
    let mut report = json!({
        "cache":"cached", "install_s":1, "trust_s":2,
        "sync_accept_s":3, "sync_start_s":4,
        "first_syntax_s":5, "sync_end_s":59, "first_correct_semantic_s":60
    });
    assert!(validate(&report).is_ok());
    report["sync_end_s"] = json!(61);
    report["first_correct_semantic_s"] = json!(62);
    assert!(
        validate(&report)
            .unwrap_err()
            .to_string()
            .contains("exceeded 60 seconds")
    );
    report["cache"] = json!("cold");
    assert!(validate(&report).is_ok());
    report["first_syntax_s"] = json!(61);
    assert!(
        validate(&report)
            .unwrap_err()
            .to_string()
            .contains("syntax diagnostic")
    );
}

#[test]
fn first_use_measurement_requires_complete_ordered_nonnegative_phase_times() {
    let report = json!({
        "cache":"cold","install_s":1.0,"trust_s":2.0,"sync_accept_s":3.0,
        "sync_start_s":4.0,"sync_end_s":5.0,"first_syntax_s":3.5,
        "first_correct_semantic_s":6.0,
    });
    validate(&report).unwrap();
    for field in [
        "install_s",
        "trust_s",
        "sync_accept_s",
        "sync_start_s",
        "sync_end_s",
        "first_syntax_s",
        "first_correct_semantic_s",
    ] {
        for invalid in [Value::Null, json!(-0.1), json!("4")] {
            let mut row = report.clone();
            row[field] = invalid;
            assert!(validate(&row).is_err(), "{field}");
        }
    }
    for (field, invalid) in [
        ("cache", json!("unknown")),
        ("install_s", json!(3)),
        ("trust_s", json!(4)),
        ("sync_accept_s", json!(4.5)),
        ("sync_start_s", json!(6)),
        ("first_correct_semantic_s", json!(5)),
    ] {
        let mut row = report.clone();
        row[field] = invalid;
        assert!(validate(&row).is_err(), "{field}");
    }
}

#[test]
fn first_use_report_retains_every_trial_after_a_slow_sync() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let args = FirstUseArgs {
        assets: scratch.path().to_owned(),
        version: "0.0.4-pre-alpha".to_owned(),
        report: scratch.path().join("report.json"),
        checks_only: false,
    };
    let measure = |input: &Trial<'_>, report: &mut Value| {
        // The daemon refuses a directory below one that others can change.
        for private in [input.base, input.base.parent().unwrap()] {
            let mode = fs::metadata(private)?.permissions().mode();
            assert_eq!(mode & 0o777, 0o700, "{}", private.display());
        }
        report["install_s"] = json!(1);
        report["trust_s"] = json!(2);
        report["sync_accept_s"] = json!(3);
        report["sync_start_s"] = json!(4);
        report["first_syntax_s"] = json!(5);
        report["sync_end_s"] = json!(10);
        report["first_correct_semantic_s"] = json!(11);
        if input.name == "android" && input.mode == "cached" {
            report["sync_end_s"] = json!(61);
            report["first_correct_semantic_s"] = json!(62);
        }
        validate(report)
    };
    let mut summary = String::new();
    let result = report_rows(&args, scratch.path(), measure, |text| {
        summary.push_str(text);
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(
        summary,
        "### First use of an installed release\n\n\
         | Project | Caches | Installed | First syntax error | Synced | First correct diagnostic | Result |\n\
         | --- | --- | --- | --- | --- | --- | --- |\n\
         | maven | cold | 1.0 s | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | maven | cached | 1.0 s | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | gradle | cold | 1.0 s | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | gradle | cached | 1.0 s | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | android | cold | 1.0 s | 5.0 s | 10.0 s | 11.0 s | passed |\n\
         | android | cached | 1.0 s | 5.0 s | 61.0 s | 62.0 s | failed |\n\n\
         Errors:\n\n\
         - android, cached: cached first correct diagnostic exceeded 60 seconds\n"
    );
    let rows: Vec<Value> = serde_json::from_slice(&fs::read(args.report)?)?;
    assert_eq!(rows.len(), 6);
    assert_eq!(
        rows.iter().filter(|row| row.get("error").is_some()).count(),
        1
    );
    assert!(
        rows[5]["error"]
            .as_str()
            .unwrap()
            .contains("exceeded 60 seconds")
    );
    Ok(())
}

#[test]
fn first_use_summary_names_each_error_on_one_line() {
    let passed = json!({"project": "maven", "cache": "cold", "install_s": 1.26});
    let text = markdown(std::slice::from_ref(&passed));
    assert!(text.ends_with("| maven | cold | 1.3 s | – | – | – | passed |\n"));

    let failed = json!({
        "project": "gradle", "cache": "cached",
        "error": "sync failed:\n  <a> | b & C:\\d\n", "cleanup_error": "busy",
    });
    let text = markdown(&[passed, failed]);
    let (_, rows) = text.split_once("| passed |\n").unwrap();
    assert_eq!(
        rows,
        "| gradle | cached | – | – | – | – | failed |\n\nErrors:\n\n\
         - gradle, cached: sync failed: &lt;a> \\| b &amp; C:\\\\d\n\
         - gradle, cached: busy\n"
    );
}

#[test]
fn first_use_silent_lsp_times_out() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", "while IFS= read -r line; do :; done"])
        .process_group(0);
    let mut server = JsonRpcServer::spawn_command(&mut command, Framing::ContentLength, TIMEOUT)?;
    let result = session(
        &mut server,
        scratch.path(),
        Some(Instant::now()),
        &mut json!({}),
        Duration::from_millis(100),
    );
    server.stop_group();
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("LSP session timed out")
    );
    Ok(())
}

#[test]
fn first_use_diagnostic_requires_exact_complete_error() {
    let diagnostic = json!({"code":"J08001", "severity":1, "range":{"start":{"line":9}}});
    assert!(diagnostic_matches(&json!([diagnostic]), "J08001", 9));
    assert!(!diagnostic_matches(
        &json!([diagnostic, diagnostic]),
        "J08001",
        9
    ));
    for (field, value) in [
        ("code", json!("J01022")),
        ("severity", json!(2)),
        ("message", json!("error [partial analysis]")),
        ("range", json!({"start":{"line":8}})),
    ] {
        let mut wrong = diagnostic.clone();
        wrong[field] = value;
        assert!(!diagnostic_matches(&json!([wrong]), "J08001", 9));
    }
}

#[test]
fn first_use_timed_out_command_is_reaped() {
    let mut command = Command::new("/bin/sh");
    command.args(["-c", "exec sleep 60"]).process_group(0);
    let error = wait_for(&mut command, false, Duration::from_millis(100)).unwrap_err();
    assert!(error.to_string().contains("timed out"));
}

#[test]
fn first_use_daemon_stop_waits_for_exit() -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let binary = scratch.path().join("vlie");
    vlie_test_support::write_executable(
        &binary,
        r#"#!/bin/sh
case "$2" in
    status) printf '{"pid":%s}\n' "$FIRST_USE_CHILD_PID" ;;
    stop) kill -TERM "$FIRST_USE_CHILD_PID" ;;
    *) exit 1 ;;
esac
"#,
    )?;
    let mut child = Command::new("/bin/sh")
        .args(["-c", "exec sleep 60"])
        .spawn()?;
    let environment =
        Environment::from([("FIRST_USE_CHILD_PID".into(), child.id().to_string().into())]);
    let result = stop_daemon(&binary, scratch.path(), &environment);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    assert!(!status.success());
    Ok(())
}

mod conversation {
    use anyhow::Result;
    use serde_json::{Map, Value, json};
    use std::{
        io,
        path::Path,
        time::{Duration, Instant},
    };
    use vlie_test_mocks::xtask_external::{MemoryTree, ScriptedCalls};
    use vlie_xtask_release::release::{file_uri, first_use::*};

    const PROJECT: &str = "/project";
    const APP: &str = "/project/src/main/java/example/App.java";
    const PROBE: &str = "/project/src/main/java/example/Syntax.java";
    const MODEL: &str = "/project/.vlie/project.json";
    const REASON: &str =
        "module :: 1 unresolved or skipped dependency: Android SDK android-36 unavailable (main)";

    struct Conversation {
        files: MemoryTree,
        replies: ScriptedCalls<Instant, Result<Value>>,
        sent: Vec<Value>,
        start: Instant,
        arrival: u64,
    }

    impl Conversation {
        fn new(replies: impl IntoIterator<Item = Result<Value>>) -> Self {
            let mut files = MemoryTree::default();
            files.write(Path::new(APP), "package example;\nclass App {}\n");
            Self {
                files,
                replies: ScriptedCalls::new(replies),
                sent: Vec::new(),
                start: Instant::now(),
                arrival: 0,
            }
        }

        fn observe(&mut self, measured: bool, report: &mut Value) -> Result<()> {
            let started = measured.then_some(self.start);
            let options = SessionOptions {
                project: Path::new(PROJECT),
                started,
                timeout: Duration::from_secs(5),
            };
            observe_session(self, &options, report)
        }
    }

    impl SessionIo for Conversation {
        fn send(&mut self, mut fields: Map<String, Value>) -> Result<()> {
            fields.insert("jsonrpc".to_owned(), json!("2.0"));
            self.sent.push(Value::Object(fields));
            Ok(())
        }

        fn receive(&mut self, deadline: Instant) -> Result<(Instant, Value)> {
            self.arrival += 1;
            let message = self.replies.call(deadline).unwrap()?;
            Ok((self.start + Duration::from_millis(self.arrival), message))
        }

        fn read(&self, path: &Path) -> io::Result<String> {
            self.files.read(path)
        }

        fn is_file(&self, path: &Path) -> bool {
            self.files.is_file(path)
        }

        fn now(&self) -> Instant {
            self.start
        }

        fn process_id(&self) -> u32 {
            100
        }
    }

    fn initialize() -> Value {
        json!({"jsonrpc":"2.0", "id":1, "result":{}})
    }

    fn sync(status: &str) -> Value {
        json!({"jsonrpc":"2.0", "method":"vlie/syncStatus", "params":{"folderUri":file_uri(Path::new(PROJECT)).unwrap(), "status":status}})
    }

    #[test]
    fn first_use_incomplete_sync_reports_server_reason() {
        let warning = json!({"jsonrpc":"2.0","method":"window/showMessage","params":{"type":2,"message":format!("Project sync of {PROJECT} wrote an incomplete model. Failed builds:\n.: {REASON}")}});
        let mut conversation =
            Conversation::new([initialize(), warning, sync("incomplete")].map(Ok));
        let mut report = json!({});
        let error = conversation
            .observe(true, &mut report)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Android SDK android-36 unavailable"));
        assert!(report["sync_reason"].as_str().unwrap().contains(REASON));
    }

    #[test]
    fn first_use_incomplete_sync_reads_failed_builds_from_project_model() {
        let mut conversation = Conversation::new([initialize(), sync("incomplete")].map(Ok));
        conversation.files.write(
            Path::new(MODEL),
            json!({"version":2,"modules":[],"failed_builds":[
                {"path":".", "error":REASON},
                {"path":"ignored", "error":" "},
                {"error":"missing path"},
                {"path":"library", "error":" another failed build "},
            ]})
            .to_string(),
        );
        let mut report = json!({});
        let error = conversation
            .observe(true, &mut report)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Android SDK android-36 unavailable"));
        assert_eq!(
            report["sync_reason"],
            format!(".: {REASON}\nlibrary: another failed build")
        );
    }

    #[test]
    fn first_use_failed_sync_reports_show_message_request_reason() {
        let warning = json!({"jsonrpc":"2.0","method":"window/logMessage","params":{"type":2,"message":"unrelated warning"}});
        let failure = json!({"jsonrpc":"2.0","id":99,"method":"window/showMessageRequest","params":{"type":1,"message":"Gradle failed: could not resolve plugin","actions":[{"title":"Show Log"},{"title":"Retry"}]}});
        let mut conversation =
            Conversation::new([initialize(), warning, sync("failed"), failure].map(Ok));
        let mut report = json!({});
        let error = conversation
            .observe(true, &mut report)
            .unwrap_err()
            .to_string();
        assert!(error.contains("Gradle failed: could not resolve plugin"));
        assert!(!error.contains("unrelated warning"));
        assert_eq!(
            report["sync_reason"],
            "Gradle failed: could not resolve plugin"
        );
        assert_eq!(
            conversation.sent.last().unwrap(),
            &json!({"jsonrpc":"2.0","id":99,"result":null})
        );
        assert_eq!(
            conversation.replies.calls()[3],
            conversation.start + Duration::from_millis(250)
        );
    }

    fn diagnostic(uri: &str, code: &str, line: u64) -> Value {
        json!({"method":"textDocument/publishDiagnostics", "params":{"uri":uri,"diagnostics":[{"code":code,"severity":1,"range":{"start":{"line":line}}}]}})
    }

    #[test]
    fn first_use_session_observes_only_its_project_and_the_expected_diagnostics() {
        let uri = file_uri(Path::new(PROJECT)).unwrap();
        let app = file_uri(Path::new(APP)).unwrap();
        let probe = file_uri(Path::new(PROBE)).unwrap();
        let prompt = json!({"method":"window/showMessageRequest","id":7,"params":{"type":3,"actions":[{"title":"Cancel"},{"title":"Sync"}]}});
        let begin = json!({"method":"$/progress","params":{"value":{"kind":"begin","title":format!("Syncing {PROJECT}")}}});
        let mut conversation = Conversation::new([
            initialize(),
            json!({"method":"workspace/configuration","id":5,"params":{"items":[{}, {}]}}),
            json!({"method":"workspace/registerCapability","id":6}),
            json!({"method":"window/showMessageRequest","id":8,"params":{"type":3,"actions":[{"title":"Cancel"}]}}),
            prompt.clone(),
            prompt,
            json!({"method":"$/progress","params":{"value":{"kind":"begin","title":"Syncing /other"}}}),
            begin.clone(), begin,
            diagnostic(&probe, "J01022", 0),
            diagnostic(&app, "J08001", 9),
            diagnostic(&probe, "J01022", 1),
            diagnostic(&probe, "J01022", 1),
            json!({"method":"vlie/syncStatus","params":{"folderUri":"file:///other","status":"failed"}}),
            sync("succeeded"),
            sync("succeeded"),
            diagnostic(&app, "J08001", 8),
            diagnostic(&app, "J08001", 9),
        ].map(Ok));
        conversation.files.write(Path::new(MODEL), "{}");
        let mut report = json!({"installed":true,"trusted":true});
        conversation.observe(false, &mut report).unwrap();
        validate_checks(&report).unwrap();
        assert_eq!(report["sync_accept_event"], 5);
        assert_eq!(report["sync_start_event"], 8);
        assert_eq!(report["first_syntax_event"], 12);
        assert_eq!(report["sync_end_event"], 15);
        assert_eq!(report["first_correct_semantic_event"], 18);
        assert!(report.get("last_syntax_diagnostics").is_none());
        assert!(report.get("last_semantic_diagnostics").is_none());
        let sent = &conversation.sent;
        assert_eq!(sent[0]["params"]["rootUri"], uri);
        assert_eq!(sent[0]["params"]["processId"], 100);
        assert_eq!(sent[1]["method"], "initialized");
        assert_eq!(sent[2]["params"]["textDocument"]["uri"], app);
        assert_eq!(sent[3]["params"]["textDocument"]["uri"], probe);
        assert_eq!(
            sent[4],
            json!({"jsonrpc":"2.0","id":5,"result":[{"sync":"ask","captureBuildDiagnostics":false},{"sync":"ask","captureBuildDiagnostics":false}]})
        );
        assert_eq!(sent[5]["result"], Value::Null);
        assert_eq!(sent[6]["result"], Value::Null);
        assert_eq!(sent[7]["result"], json!({"title":"Sync"}));
        assert_eq!(sent[8]["result"], json!({"title":"Sync"}));
        assert_eq!(sent[9]["method"], "textDocument/didClose");
        assert_eq!(sent.len(), 10);
        assert!(
            conversation
                .replies
                .calls()
                .iter()
                .all(|deadline| *deadline == conversation.start + Duration::from_secs(5))
        );
    }

    #[test]
    fn measured_first_use_records_actual_phase_arrivals_in_seconds() {
        let uri = file_uri(Path::new(PROJECT)).unwrap();
        let app = file_uri(Path::new(APP)).unwrap();
        let probe = file_uri(Path::new(PROBE)).unwrap();
        let prompt = json!({"method":"window/showMessageRequest","id":7,"params":{"type":3,"actions":[{"title":"Sync"}]}});
        let begin = json!({"method":"$/progress","params":{"value":{"kind":"begin","title":format!("Syncing {PROJECT}")}}});
        let mut conversation = Conversation::new(
            [
                initialize(),
                prompt,
                begin,
                diagnostic(&app, "J08001", 9),
                diagnostic(&probe, "J01022", 1),
                sync("succeeded"),
                diagnostic(&app, "J08001", 8),
                diagnostic(&app, "J08001", 9),
            ]
            .map(Ok),
        );
        conversation.files.write(Path::new(MODEL), "{}");
        let mut report = json!({"cache":"cached","install_s":0.0005,"trust_s":0.001});
        conversation.observe(true, &mut report).unwrap();
        validate(&report).unwrap();
        for (phase, seconds) in [
            ("sync_accept_s", 0.002),
            ("sync_start_s", 0.003),
            ("first_syntax_s", 0.005),
            ("sync_end_s", 0.006),
            ("first_correct_semantic_s", 0.008),
        ] {
            assert_eq!(report[phase].as_f64(), Some(seconds), "{phase}");
        }
        assert!(report.get("sync_accept_event").is_none());
        assert!(report.get("last_semantic_diagnostics").is_none());
        assert_eq!(conversation.sent[0]["params"]["rootUri"], uri);
        assert_eq!(
            conversation.sent.last().unwrap()["method"],
            "textDocument/didClose"
        );
    }

    #[test]
    fn first_use_rejects_an_unrepresentable_deadline_or_arrival_before_the_trial() {
        let mut conversation = Conversation::new([]);
        let options = SessionOptions {
            project: Path::new(PROJECT),
            started: Some(conversation.start),
            timeout: Duration::MAX,
        };
        assert!(
            observe_session(&mut conversation, &options, &mut json!({}))
                .unwrap_err()
                .to_string()
                .contains("timeout is out of range")
        );
        assert!(conversation.sent.is_empty());
        let mut conversation = Conversation::new([Ok(initialize())]);
        let options = SessionOptions {
            project: Path::new(PROJECT),
            started: Some(conversation.start + Duration::from_secs(1)),
            timeout: Duration::from_secs(5),
        };
        assert!(
            observe_session(&mut conversation, &options, &mut json!({}))
                .unwrap_err()
                .to_string()
                .contains("predates first-use start")
        );
        assert_eq!(conversation.sent.len(), 1);
    }

    #[test]
    fn first_use_session_refuses_initialization_and_missing_project_files() {
        let mut bad_report = Conversation::new([]);
        assert!(
            bad_report
                .observe(false, &mut json!("not a report"))
                .is_err()
        );
        assert!(bad_report.sent.is_empty());
        for (frame, expected) in [
            (
                json!({"id":1,"error":{"code":1}}),
                "LSP initialization failed",
            ),
            (json!({"id":1}), "missing LSP initialize result"),
        ] {
            let mut conversation = Conversation::new([Ok(frame)]);
            assert!(
                conversation
                    .observe(false, &mut json!({}))
                    .unwrap_err()
                    .to_string()
                    .contains(expected)
            );
            assert_eq!(conversation.sent.len(), 1);
        }
        let mut conversation = Conversation::new([Ok(initialize())]);
        conversation.files.remove(Path::new(APP));
        assert!(conversation.observe(false, &mut json!({})).is_err());
        let mut conversation = Conversation::new([initialize(), sync("succeeded")].map(Ok));
        let error = conversation
            .observe(false, &mut json!({}))
            .unwrap_err()
            .to_string();
        assert!(error.contains("sync did not create its project model"));
    }
}

#[test]
fn first_use_isolated_environment_and_cache_modes_ignore_caller_overrides() {
    use std::{ffi::OsString, path::Path};
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::ReadFileSystem;
    let vars = [
        ("PATH", "/tools"),
        ("HOME", "/caller"),
        ("VLIE_NO_DAEMON", "1"),
        ("XDG_CACHE_HOME", "/caller/cache"),
        ("GRADLE_OPTS", "bad"),
        ("MAVEN_OPTS", "bad"),
        ("_JAVA_OPTIONS", "bad"),
        ("JAVA_TOOL_OPTIONS", "bad"),
        ("JAVA_HOME", "/jdk"),
    ]
    .map(|(key, value)| (OsString::from(key), OsString::from(value)));
    let mut environment = trial_environment(
        Path::new("/trial/home"),
        Path::new("/trial/daemon"),
        Path::new("/cache"),
        vars,
    )
    .unwrap();
    for key in [
        "VLIE_NO_DAEMON",
        "GRADLE_OPTS",
        "MAVEN_OPTS",
        "_JAVA_OPTIONS",
    ] {
        assert!(!environment.contains_key(std::ffi::OsStr::new(key)));
    }
    for (key, value) in [
        ("HOME", "/trial/home"),
        ("TMPDIR", "/trial/tmp"),
        ("PATH", "/trial/home/.local/bin:/tools"),
        ("JAVA_TOOL_OPTIONS", "-Duser.home=/trial/home"),
        ("JAVA_HOME", "/jdk"),
        ("XDG_CACHE_HOME", "/trial/home/.cache"),
        ("GRADLE_USER_HOME", "/cache/gradle"),
        ("MAVEN_ARGS", "-Dmaven.repo.local=/cache/maven"),
        ("VLIE_DAEMON_DIR", "/trial/daemon"),
    ] {
        assert_eq!(environment[std::ffi::OsStr::new(key)], value);
    }
    let input = |name, mode| Trial {
        name,
        mode,
        assets: Path::new("/dist"),
        version: "1.2.3",
        base: Path::new("/trial"),
        caches: Path::new("/cache"),
        fixtures: Path::new("/fixtures"),
    };
    let mut files = MemoryFileSystem::default();
    configure_cache(&mut files, &mut environment, &input("gradle", "cold")).unwrap();
    assert!(
        files
            .read_text(Path::new("/cache/gradle/init.d/first-use-offline.gradle"))
            .is_err()
    );
    configure_cache(&mut files, &mut environment, &input("maven", "cached")).unwrap();
    assert_eq!(
        environment[std::ffi::OsStr::new("MAVEN_ARGS")],
        "-Dmaven.repo.local=/cache/maven -o"
    );
    for name in ["gradle", "android"] {
        configure_cache(&mut files, &mut environment, &input(name, "cached")).unwrap();
        assert_eq!(
            files
                .read_text(Path::new("/cache/gradle/init.d/first-use-offline.gradle"))
                .unwrap(),
            "gradle.startParameter.offline = true\n"
        );
    }
    environment.remove(std::ffi::OsStr::new("MAVEN_ARGS"));
    assert!(configure_cache(&mut files, &mut environment, &input("maven", "cached")).is_err());
}
