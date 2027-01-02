// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for the end-to-end harness library (`EndToEnd`, `Running`,
//! `LspClient`, `McpClient`, `RuntimeDir`, framing helpers, and daemon log
//! diagnostics) exercised exclusively through its public API.

use std::io::Cursor;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};
use vlie_testsuite::{
    EndToEnd, LspClient, McpClient, RuntimeDir, file_uri, read_message, read_message_body,
    wait_within,
};

const FAIL_MODE_VAR: &str = "VLIE_TEST_FAILING_SCENARIO_MODE";
const FAIL_META_VAR: &str = "VLIE_TEST_FAILING_SCENARIO_META";

/// Helper test invoked as a subprocess by the failure-dump tests below.
/// Does nothing in a normal test run.
#[test]
fn failing_scenario() {
    let Ok(mode) = std::env::var(FAIL_MODE_VAR) else {
        return;
    };
    let workspace = EndToEnd::new("no-such-vlie", &[]);
    let logs = workspace.daemon_directory().join("vlie");
    if let Ok(meta) = std::env::var(FAIL_META_VAR) {
        std::fs::write(
            meta,
            format!("{}\n{}", workspace.root().display(), logs.display()),
        )
        .unwrap();
    }
    match mode.as_str() {
        "generations" => {
            std::fs::create_dir_all(&logs).unwrap();
            std::fs::write(logs.join("vlied-a.log"), b"newest \xff bytes").unwrap();
            std::fs::write(logs.join("vlied-a.log.1"), b"older\n").unwrap();
            std::fs::write(logs.join("vlied-a.log.2"), b"oldest\n").unwrap();
            std::fs::write(logs.join("vlied-a.log.writers"), b"a lock").unwrap();
            std::fs::write(logs.join("vlied-a.sock"), b"a socket").unwrap();
            std::fs::write(logs.join("vlied-b.log"), b"").unwrap();
        }
        "empty_dir" => {
            std::fs::create_dir_all(&logs).unwrap();
            std::fs::write(logs.join("vlied-a.sock"), b"").unwrap();
        }
        "missing_dir" => {}
        other => panic!("unexpected mode: {other}"),
    }
    panic!("the scenario fails");
}

fn run_failing_scenario(mode: &str) -> (String, std::path::PathBuf) {
    let meta_dir = tempfile::tempdir().unwrap();
    let meta_file = meta_dir.path().join("meta");
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "harness_helpers::failing_scenario"])
        .env(FAIL_MODE_VAR, mode)
        .env(FAIL_META_VAR, &meta_file)
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let meta = std::fs::read_to_string(&meta_file).unwrap();
    let (root, logs) = meta.split_once('\n').unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    let header = format!("the log of the daemon for {root}:\n");
    let (_, after) = stderr
        .split_once(&header)
        .unwrap_or_else(|| panic!("missing header {header:?} in stderr:\n{stderr}"));
    let dump = after
        .strip_suffix('\n')
        .unwrap_or_else(|| panic!("missing trailing newline after dump:\n{after:?}"))
        .to_owned();
    (dump, std::path::PathBuf::from(logs))
}

#[test]
fn a_failed_scenario_dumps_every_generation_in_order_and_any_bytes() {
    let (dump, logs) = run_failing_scenario("generations");
    let path = |name: &str| logs.join(name).display().to_string();
    assert_eq!(
        dump,
        format!(
            "--- {}\noldest\n--- {}\nolder\n--- {}\nnewest \u{fffd} bytes\n--- {}\n",
            path("vlied-a.log.2"),
            path("vlied-a.log.1"),
            path("vlied-a.log"),
            path("vlied-b.log"),
        )
    );
}

#[test]
fn a_failed_scenario_without_a_log_says_so() {
    for mode in ["empty_dir", "missing_dir"] {
        let (dump, logs) = run_failing_scenario(mode);
        assert_eq!(dump, format!("no daemon log in {}\n", logs.display()));
    }
}

#[test]
fn logged_and_calls_run_count_each_current_log_file_by_itself() {
    let workspace = EndToEnd::new("no-such-vlie", &[]);
    assert_eq!(workspace.logged("runs"), 0);
    assert_eq!(workspace.calls_run(), 0);

    let logs = workspace.daemon_directory().join("vlie");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("vlied-a.log"), b"runs runs \xff ru").unwrap();
    std::fs::write(logs.join("vlied-b.log"), b"ns runs\ndaemon runs a check\n").unwrap();
    std::fs::write(logs.join("vlied-a.log.0"), b"runs").unwrap();
    std::fs::write(logs.join("vlied-a.log.1"), b"runs").unwrap();

    assert_eq!(workspace.logged("runs"), 4);
    assert_eq!(workspace.calls_run(), 1);
}

#[test]
fn workspace_creation_and_write_populate_root() {
    let workspace = EndToEnd::new("no-such-vlie", &[("src/A.java", "class A {}")]);
    assert_eq!(
        std::fs::read_to_string(workspace.root().join("src/A.java")).unwrap(),
        "class A {}"
    );
    workspace.write("nested/dir/B.kt", "class B");
    assert_eq!(
        std::fs::read_to_string(workspace.root().join("nested/dir/B.kt")).unwrap(),
        "class B"
    );
}

#[test]
fn runtime_dir_isolation_and_usage_collection_lock() {
    let runtime = RuntimeDir::default();
    assert!(runtime.path().is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(runtime.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    let workspace = EndToEnd::new("no-such-vlie", &[]);
    let permit = workspace.hold_usage_collection();
    let locks_dir = workspace
        .daemon_directory()
        .join("cache/vlie/usage-collection");
    let lock_files: Vec<_> = std::fs::read_dir(&locks_dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(lock_files.len(), 1);
    let second = std::fs::File::options()
        .read(true)
        .write(true)
        .open(&lock_files[0])
        .unwrap();
    assert!(
        second.try_lock().is_err(),
        "usage collection permit must remain locked while held"
    );
    drop(permit);
    second
        .try_lock()
        .expect("permit must be released once dropped");
}

#[cfg(unix)]
#[test]
fn runtime_dir_configure_sets_and_clears_daemon_env() {
    const CLEARED: &[&str] = &[
        "VLIE_NO_DAEMON",
        "VLIE_DAEMON_ENABLED",
        "VLIE_DAEMON_IDLE_TIMEOUT_SECS",
        "VLIE_DAEMON_MAX_MEMORY_MB",
        "VLIE_DAEMON_ADDRESS",
        "VLIE_DAEMON_LOG_LEVEL",
        "VLIE_DAEMON_ADDR",
        "VLIE_DAEMON_TOKEN",
        "VLIE_PATH_MAP",
        "VLIE_DAEMON_IDLE_SECS",
    ];
    let runtime = RuntimeDir::new();
    let mut cmd = Command::new("sh");
    for var in CLEARED {
        cmd.env(var, "ambient");
    }
    cmd.env("VLIE_DAEMON_PRESSURE_FILE", "/ambient/pressure");
    runtime.configure(&mut cmd);
    cmd.args([
        "-c",
        "printf '%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s|%s' \
         \"$VLIE_DAEMON_DIR\" \"$VLIE_NO_RELEASE_CHECK\" \
         \"$XDG_CONFIG_HOME\" \"$XDG_CACHE_HOME\" \"$VLIE_DAEMON_PRESSURE_FILE\" \
         \"${VLIE_NO_DAEMON-unset}\" \"${VLIE_DAEMON_ENABLED-unset}\" \
         \"${VLIE_DAEMON_IDLE_TIMEOUT_SECS-unset}\" \"${VLIE_DAEMON_MAX_MEMORY_MB-unset}\" \
         \"${VLIE_DAEMON_ADDRESS-unset}\" \"${VLIE_DAEMON_LOG_LEVEL-unset}\" \
         \"${VLIE_DAEMON_ADDR-unset}\" \"${VLIE_DAEMON_TOKEN-unset}\" \
         \"${VLIE_PATH_MAP-unset}\" \"${VLIE_DAEMON_IDLE_SECS-unset}\"",
    ]);
    let output = cmd.output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let expected = format!(
        "{}|1|{}|{}|{}|unset|unset|unset|unset|unset|unset|unset|unset|unset|unset",
        runtime.path().display(),
        runtime.path().join("config").display(),
        runtime.path().join("cache").display(),
        runtime.path().join("pressure").display()
    );
    assert_eq!(stdout, expected);
}

#[cfg(unix)]
#[test]
fn end_to_end_runs_commands_and_reads_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("vlie-stub");
    vlie_test_support::write_executable(
        &stub,
        "#!/bin/sh\n\
         if [ \"$1\" = \"daemon\" ] && [ \"$2\" = \"list\" ]; then\n\
           printf '[{\"root\":\"/ok\"}]'\n\
           exit 0\n\
         fi\n\
         if [ \"$1\" = \"daemon\" ] && [ \"$2\" = \"stop\" ]; then\n\
           exit 0\n\
         fi\n\
         printf 'args:%s' \"$*\"\n",
    )
    .unwrap();
    let workspace = EndToEnd::new(&stub, &[]);
    assert_eq!(workspace.sessions(), json!([{"root": "/ok"}]));

    let output = workspace.run_on_root(&["check"]);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout, format!("args:check {}", workspace.root().display()));

    let running = workspace.start_on_root(&["version"]);
    let out = running.output();
    assert!(out.status.success());
    // Polling a finished process via another fast command verifies `has_exited`.
    let mut fast = workspace.start_on_root(&["fast"]);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !fast.has_exited() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(fast.has_exited());
    assert!(fast.output().status.success());
}

#[cfg(unix)]
#[test]
fn sessions_panics_with_stderr_when_command_exits_non_zero() {
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("vlie-stub");
    vlie_test_support::write_executable(&stub, "#!/bin/sh\necho 'boom on stderr' >&2\nexit 2\n")
        .unwrap();
    let workspace = EndToEnd::new(&stub, &[]);
    let panic = std::panic::catch_unwind(|| workspace.sessions())
        .expect_err("failing daemon list must panic");
    let msg = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(msg.contains("daemon list failed"), "{msg}");
    assert!(msg.contains("boom on stderr"), "{msg}");
}

#[cfg(unix)]
#[test]
fn dropping_clients_waits_for_the_server_to_finish_after_eof() {
    let directory = tempfile::tempdir().expect("a folder");
    for protocol in ["lsp", "mcp"] {
        let finished = directory.path().join(protocol);
        let mut stub = Command::new("sh");
        stub.args(["-c", "cat >/dev/null; printf done > \"$1\"", "--"])
            .arg(&finished);
        if protocol == "lsp" {
            drop(LspClient::start(stub));
        } else {
            drop(McpClient::launch(stub));
        }
        assert_eq!(
            std::fs::read(&finished).expect("server finished after EOF"),
            b"done"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_file_uri_escapes_the_bytes_of_the_path() {
    use std::os::unix::ffi::OsStrExt as _;

    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(b"/a b/c\\d\xff%"));
    assert_eq!(file_uri(path), "file:///a%20b/c%5Cd%FF%25");
}

#[test]
fn read_message_and_body_cover_valid_and_malformed_frames() {
    let mut empty: &[u8] = b"";
    assert_eq!(read_message_body(&mut empty), Ok(None));

    let mut with_ct: &[u8] =
        b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: 2\r\n\r\n{}";
    assert_eq!(read_message(&mut with_ct), Ok(Some(json!({}))));
    assert_eq!(read_message(&mut with_ct), Ok(None));

    let mut stray: &[u8] = b"Content-Length: 2\r\n\r\n{}x";
    assert_eq!(read_message(&mut stray), Ok(Some(json!({}))));
    assert!(read_message(&mut stray).is_err());

    let mut huge: &[u8] = b"Content-Length: 999999999999\r\n\r\n{}";
    assert!(read_message(&mut huge).is_err());

    let mut dup: &[u8] = b"Content-Length: 2\r\nContent-Length: 2\r\n\r\n{}";
    assert!(read_message(&mut dup).is_err());

    let mut missing_len: &[u8] = b"Content-Type: application/vscode-jsonrpc\r\n\r\n{}";
    assert!(read_message(&mut missing_len).is_err());

    let mut eof_in_headers: &[u8] = b"Content-Length: 2\r\n";
    let err = read_message_body(&mut eof_in_headers).unwrap_err();
    assert!(err.contains("ends inside a frame's headers"), "{err}");

    let mut no_crlf: &[u8] = b"Content-Length: 2\n\n{}";
    let err = read_message_body(&mut no_crlf).unwrap_err();
    assert!(err.contains("without CRLF"), "{err}");

    let mut bad_len: &[u8] = b"Content-Length: nope\r\n\r\n{}";
    let err = read_message_body(&mut bad_len).unwrap_err();
    assert!(err.contains("bad length"), "{err}");

    let mut short_body: &[u8] = b"Content-Length: 10\r\n\r\n{}";
    let err = read_message_body(&mut short_body).unwrap_err();
    assert!(err.contains("shorter than its length 10"), "{err}");

    let mut non_json = Cursor::new(b"Content-Length: 3\r\n\r\nfoo");
    let err = read_message(&mut non_json).unwrap_err();
    assert!(err.contains("isn't JSON"), "{err}");
}

#[cfg(unix)]
#[test]
fn lsp_client_round_trip_and_malformed_frame_handling() {
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("vlie-lsp-stub");
    vlie_test_support::write_executable(
        &stub,
        "#!/bin/sh\n\
         if [ \"$1\" = \"daemon\" ] && [ \"$2\" = \"stop\" ]; then exit 0; fi\n\
         body='{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"capabilities\":{}}}'\n\
         printf 'Content-Length: %d\\r\\n\\r\\n%s' \"${#body}\" \"$body\"\n\
         cat >/dev/null\n",
    )
    .unwrap();
    let workspace = EndToEnd::new(&stub, &[]);
    let mut editor = workspace.editor();
    editor.send_bytes(b"raw-ignored");
    editor.close_input();
    assert_eq!(editor.exit_code(), 0);
    assert!(editor.has_exited());

    let mut direct = LspClient::start_with_stderr(Command::new(&stub), Stdio::null());
    let first = direct.receive_within(Duration::from_secs(5));
    assert_eq!(first["id"], 1);
    direct.close_input();
    assert!(
        direct
            .exit_within(Duration::from_secs(5), "stub still runs")
            .success()
    );

    let mut bad = Command::new("sh");
    bad.args(["-c", "printf 'BadHeader\\r\\n\\r\\n'", "--"]);
    let client = LspClient::start(bad);
    let panic = std::panic::catch_unwind(|| client.receive_until(|_| true))
        .expect_err("malformed frame must fail receive_until");
    let msg = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(
        msg.contains("the server wrote a malformed frame") && msg.contains("not a frame header"),
        "{msg}"
    );
}

#[cfg(unix)]
#[test]
fn wait_within_kills_and_panics_on_timeout() {
    let mut child = Command::new("sh")
        .args(["-c", "exec sleep 30"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wait_within(&mut child, Duration::from_millis(20), "sleepy child");
    }))
    .expect_err("timed-out child must panic");
    let msg = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(msg.contains("sleepy child"), "{msg}");
    let status = child
        .try_wait()
        .expect("reaped child status can be queried")
        .expect("timed-out child must be killed and reaped");
    assert!(!status.success(), "killed child must not succeed: {status}");
}

#[cfg(unix)]
#[test]
fn mcp_client_eval_finish_and_malformed_stdout() {
    let dir = tempfile::tempdir().unwrap();
    let stub = dir.path().join("vlie-mcp-stub");
    vlie_test_support::write_executable(
        &stub,
        "#!/bin/sh\n\
         if [ \"$1\" = \"daemon\" ] && [ \"$2\" = \"stop\" ]; then exit 0; fi\n\
         while IFS= read -r line; do\n\
           case \"$line\" in\n\
             *'\"id\":1'*) printf '{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{\"ok\":true}}\\n' ;;\n\
           esac\n\
         done\n",
    )
    .unwrap();
    let workspace = EndToEnd::new(&stub, &[]);
    let mut agent = workspace.agent();
    agent.send(None, "notifications/initialized", json!({}));
    let result: Value = agent.eval(&json!({"script": "1"}));
    assert_eq!(result, json!({"ok": true}));
    agent.finish();

    let mut non_json_cmd = Command::new("sh");
    non_json_cmd.args(["-c", "printf 'not-json\\n'"]);
    let client = McpClient::launch_with_stderr(non_json_cmd, Stdio::null());
    let panic = std::panic::catch_unwind(|| client.receive())
        .expect_err("non-JSON stdout must panic in receive");
    let msg = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(msg.contains("a line that isn't JSON"), "{msg}");

    let mut invalid_utf8_cmd = Command::new("sh");
    invalid_utf8_cmd.args(["-c", "printf '\\377\\n'"]);
    let client = McpClient::launch(invalid_utf8_cmd);
    let panic = std::panic::catch_unwind(|| client.receive())
        .expect_err("invalid UTF-8 stdout must panic in receive");
    let msg = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .unwrap_or_default();
    assert!(msg.contains("unreadable line"), "{msg}");
}
