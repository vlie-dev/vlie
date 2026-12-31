// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Recovery of a live editor when the daemon ends.

use super::*;

fn refresh_capabilities() -> Value {
    json!({
        "textDocument": {"publishDiagnostics": {"versionSupport": true}},
        "workspace": {
            "diagnostics": {"refreshSupport": true},
            "semanticTokens": {"refreshSupport": true},
            "inlayHint": {"refreshSupport": true}
        }
    })
}

fn bridge_refresh(message: &Value) -> bool {
    message["id"]
        .as_str()
        .is_some_and(|id| id.ends_with("-refresh"))
}

#[test]
fn daemon_management_reports_and_restarts_open_lsp() {
    let home = Home::new();
    let root = workspace();
    let mut server = LspClient::start(home.vlie());
    server.initialize_with_capabilities(root.path(), &Value::Null, &refresh_capabilities());
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let status = home
        .vlie()
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    assert!(status.status.success());
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    let root = root.path().canonicalize().unwrap().display().to_string();
    assert!(
        status["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|session| session["kind"] == "lsp" && session["root"] == root)
    );
    let pid = home.only_daemon();
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    crate::daemon::eventually("editor daemon stops", || {
        !crate::daemon::process::is_running(pid)
    });
    server.receive_until(|message| {
        bridge_refresh(message) && message["method"] == "workspace/diagnostic/refresh"
    });
    assert!(!server.has_exited());
    server.send(&json!({"jsonrpc":"2.0","id":9,"method":"shutdown"}));
    server.receive_until(|message| message["id"] == 9);
    server.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// REQ-0761, REQ-0767, REQ-0771: a killed daemon loses its overlays, but
/// the same editor connection restores the latest buffer and refreshes it.
#[test]
fn daemon_kill_replays_unsaved_document() {
    let home = Home::new();
    let root = workspace();
    std::fs::write(root.path().join("B.kt"), "class B").unwrap();
    let mut server = LspClient::start(home.vlie());
    server.initialize_with_capabilities(root.path(), &Value::Null, &refresh_capabilities());
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let documents = [
        (
            "A.java",
            "java",
            "class A { int saved; }",
            "unsavedJava",
            "unsavedJava; int broken = ",
        ),
        (
            "B.kt",
            "kotlin",
            "class B { val saved = 1 }",
            "unsavedKotlin",
            "unsavedKotlin = 1; val ",
        ),
    ];
    for (name, language, buffer, _, inserted) in documents {
        let uri = file_uri(&root.path().join(name));
        server.send(&json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":uri,"languageId":language,"version":1,"text":buffer}}}));
        server.send(&json!({"jsonrpc":"2.0","method":"textDocument/didChange",
            "params":{"textDocument":{"uri":uri,"version":2},"contentChanges":[
                {"range":{"start":{"line":0,"character":14},"end":{"line":0,"character":19}},"text":inserted}]}}));
        server.receive_until(|message| {
            message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri
                && message["params"]["version"] == 2
                && message["params"]["diagnostics"]
                    .as_array()
                    .is_some_and(|items| !items.is_empty())
        });
    }
    crate::daemon::process::kill(home.only_daemon());
    let mut refreshes = std::collections::BTreeSet::new();
    let mut collected = false;
    let mut diagnostics = std::collections::BTreeSet::new();
    server.receive_until(|message| {
        if bridge_refresh(message) {
            refreshes.insert(message["method"].as_str().unwrap().to_owned());
        }
        collected |= message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished";
        if message["method"] == "textDocument/publishDiagnostics"
            && message["params"]["version"] == 2
            && message["params"]["diagnostics"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        {
            diagnostics.insert(message["params"]["uri"].as_str().unwrap().to_owned());
        }
        collected && diagnostics.len() == documents.len() && refreshes.len() == 3
    });
    assert!(refreshes.contains("workspace/diagnostic/refresh"));
    for (index, (name, _, _, replacement, _)) in documents.into_iter().enumerate() {
        let uri = file_uri(&root.path().join(name));
        let id = index + 3;
        server.send(
            &json!({"jsonrpc":"2.0","id":id,"method":"textDocument/hover",
            "params":{"textDocument":{"uri":uri},"position":{"line":0,"character":15}}}),
        );
        let hover = server.receive_until(|message| message["id"] == id);
        assert!(hover["result"].to_string().contains(replacement), "{hover}");
    }
    let status = home
        .vlie()
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    let status: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(status["reconnects"], 1, "{status}");
    server.send(&json!({"jsonrpc":"2.0","id":9,"method":"shutdown"}));
    server.receive_until(|message| message["id"] == 9);
    server.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(server.exit_code(), 0);
}

/// A private installation loses its engine after the editor has started.
/// The bridge reports its crash after three failed restarts.
#[test]
fn daemon_reconnect_exhaustion_exits_with_error() {
    let home = Home::new();
    let installation = tempfile::tempdir().unwrap();
    let binary = crate::vlie_bin();
    let client = installation
        .path()
        .join(format!("vlie{}", std::env::consts::EXE_SUFFIX));
    let engine = installation
        .path()
        .join(format!("vlied{}", std::env::consts::EXE_SUFFIX));
    for (source, destination) in [
        (std::path::PathBuf::from(&binary), &client),
        (crate::vlied_beside(&binary), &engine),
    ] {
        if std::fs::hard_link(&source, destination).is_err() {
            vlie_test_support::copy_executable(&source, destination).unwrap();
        }
    }
    let root = workspace();
    let log = installation.path().join("bridge.log");
    let mut server = LspClient::start_with_stderr(
        home.configured(&client),
        Stdio::from(std::fs::File::create(&log).unwrap()),
    );
    server.initialize(root.path(), &Value::Null);
    let pid = home.only_daemon();
    #[cfg(unix)]
    std::fs::remove_file(&engine).unwrap();
    crate::daemon::process::kill(pid);
    crate::daemon::eventually("the killed daemon exits", || {
        !crate::daemon::process::is_running(pid)
    });
    #[cfg(windows)]
    std::fs::remove_file(engine).unwrap();
    assert_eq!(
        server
            .exit_within(SESSION_BOUND, "the reconnect limit did not end the bridge")
            .code(),
        Some(1)
    );
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(
        log.matches("reconnecting the language server to the daemon")
            .count(),
        3,
        "{log}"
    );
    assert!(
        log.contains("three language server reconnects failed"),
        "{log}"
    );
    assert!(log.contains("; its log is "), "{log}");
}

fn daemon_pid(home: &Home) -> u32 {
    let status = home
        .vlie()
        .args(["daemon", "status", "--format", "json"])
        .output()
        .unwrap();
    u32::try_from(
        serde_json::from_slice::<Value>(&status.stdout).unwrap()["pid"]
            .as_u64()
            .unwrap(),
    )
    .unwrap()
}

/// The replay barrier answers before background analysis begins. A crash
/// after that barrier still consumes the retry budget.
#[test]
fn three_crashes_after_successful_replay_end_the_bridge() {
    let home = Home::new();
    let root = workspace();
    let mut server = LspClient::start(home.vlie());
    server.initialize_with_capabilities(root.path(), &Value::Null, &refresh_capabilities());
    server.receive_until(|message| {
        message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
    });
    let mut pid = home.only_daemon();
    crate::daemon::process::kill(pid);
    for _ in 0..3 {
        server.receive_until(|message| {
            bridge_refresh(message) && message["method"] == "workspace/diagnostic/refresh"
        });
        let replacement = daemon_pid(&home);
        assert_ne!(replacement, pid);
        pid = replacement;
        crate::daemon::process::kill(pid);
    }
    assert_eq!(server.exit_code(), 1);
}

/// Leave a finite check admitted while stopping the daemon. The bridge must
/// wait for that check instead of treating its refusals as failed restarts.
fn draining_check(home: &Home, root: &std::path::Path) -> Child {
    let mut check = home
        .vlie()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--session-probe",
            "drain",
            "--project",
        ])
        .arg(root)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(check.stderr.take().unwrap());
    loop {
        let mut line = String::new();
        assert_ne!(stderr.read_line(&mut line).unwrap(), 0, "check ended early");
        if line.contains("session probe entered") {
            break;
        }
    }
    std::thread::spawn(move || {
        std::io::copy(&mut stderr, &mut std::io::sink()).unwrap();
    });
    assert!(
        home.vlie()
            .args(["daemon", "stop"])
            .status()
            .unwrap()
            .success()
    );
    check
}

fn bridge_log(root: &std::path::Path) -> (std::path::PathBuf, Stdio) {
    let path = root.join("bridge.log");
    let output = Stdio::from(std::fs::File::create(&path).unwrap());
    (path, output)
}

#[test]
fn editor_survives_a_daemon_drain_with_a_finite_check() {
    let home = Home::new();
    let root = workspace();
    let other = workspace();
    let (log, stderr) = bridge_log(other.path());
    let mut server = LspClient::start_with_stderr(home.vlie(), stderr);
    server.initialize_with_capabilities(root.path(), &Value::Null, &refresh_capabilities());
    let pid = home.only_daemon();
    let mut check = draining_check(&home, other.path());
    crate::daemon::eventually("bridge waits for the drain", || {
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("waiting for the daemon to drain")
    });
    assert!(crate::daemon::process::is_running(pid));
    assert!(!server.has_exited());
    std::fs::write(other.path().join(".vlie-probe-release"), "").unwrap();
    assert!(check.wait().unwrap().success());
    server.receive_until(|message| {
        bridge_refresh(message) && message["method"] == "workspace/diagnostic/refresh"
    });
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(
        log.matches("waiting for the daemon to drain").count(),
        1,
        "{log}"
    );
    assert_eq!(
        log.matches("reconnecting the language server to the daemon")
            .count(),
        1,
        "{log}"
    );
    assert_ne!(daemon_pid(&home), pid);
    server.send(&json!({"jsonrpc":"2.0","id":9,"method":"shutdown"}));
    server.receive_until(|message| message["id"] == 9);
    server.send(&json!({"jsonrpc":"2.0","method":"exit"}));
    assert_eq!(server.exit_code(), 0);
}

#[test]
fn editor_eof_ends_a_bridge_waiting_for_a_drain() {
    let home = Home::new();
    let root = workspace();
    let other = workspace();
    let (log, stderr) = bridge_log(other.path());
    let mut server = LspClient::start_with_stderr(home.vlie(), stderr);
    server.initialize(root.path(), &Value::Null);
    let mut check = draining_check(&home, other.path());
    crate::daemon::eventually("bridge waits for the drain", || {
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("waiting for the daemon to drain")
    });
    server.close_input();
    assert_eq!(server.exit_code(), 1);
    std::fs::write(other.path().join(".vlie-probe-release"), "").unwrap();
    assert!(check.wait().unwrap().success());
}

#[cfg(unix)]
#[test]
fn editor_pid_death_ends_a_bridge_waiting_for_a_drain() {
    let home = Home::new();
    let root = workspace();
    let other = workspace();
    let (log, stderr) = bridge_log(other.path());
    let mut client = Command::new("sleep").arg("60").spawn().unwrap();
    let mut server = LspClient::start_with_stderr(home.vlie(), stderr);
    server.initialize(root.path(), &json!(client.id()));
    let mut check = draining_check(&home, other.path());
    crate::daemon::eventually("bridge waits for the drain", || {
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("waiting for the daemon to drain")
    });
    client.kill().unwrap();
    client.wait().unwrap();
    assert_eq!(server.exit_code(), 1);
    std::fs::write(other.path().join(".vlie-probe-release"), "").unwrap();
    assert!(check.wait().unwrap().success());
}

/// Selection ranges are a recursive chain of enclosing syntax nodes. Read
/// the result as raw JSON and walk it iteratively, so the test itself does
/// not impose the default Value recursion limit on a valid response.
#[test]
fn deep_java_and_kotlin_selection_ranges_survive_the_bridge() {
    use serde_json::value::RawValue;
    #[derive(serde::Deserialize)]
    struct Reply<'a> {
        id: Option<Value>,
        #[serde(borrow)]
        result: Option<&'a RawValue>,
    }
    #[derive(serde::Deserialize)]
    struct Selection<'a> {
        #[serde(borrow)]
        parent: Option<&'a RawValue>,
    }
    let home = Home::new();
    let root = workspace();
    let expression = ["\"a\""; 210].join(" + ");
    let java = format!("class A {{ String value = {expression}; }}");
    let kotlin = format!("val value = {expression}");
    std::fs::write(root.path().join("A.java"), &java).unwrap();
    std::fs::write(root.path().join("B.kt"), &kotlin).unwrap();
    let mut child = home
        .vlie()
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let (send, receive) = channel();
    std::thread::spawn(move || {
        while let Ok(Some(body)) = read_message_body(&mut stdout) {
            if send.send(body).is_err() {
                break;
            }
        }
    });
    let mut send = |message: Value| {
        let body = message.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        stdin.flush().unwrap();
    };
    let response = |id: usize| {
        let deadline = Instant::now() + SESSION_BOUND;
        loop {
            let body = receive
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap();
            let reply: Reply<'_> = serde_json::from_slice(&body).unwrap();
            if reply.id == Some(json!(id)) {
                return body;
            }
        }
    };
    send(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":file_uri(root.path()),"capabilities":{},"trace":"messages"}}),
    );
    response(1);
    send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}));
    let pid = home.only_daemon();
    let deadline = Instant::now() + SESSION_BOUND;
    loop {
        let body = receive
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap();
        let message: Value = serde_json::from_slice(&body).unwrap();
        if message["method"] == "$/logTrace"
            && message["params"]["message"] == "usage collection finished"
        {
            break;
        }
    }
    for (index, (name, language, text, character)) in
        [("A.java", "java", java, 26), ("B.kt", "kotlin", kotlin, 13)]
            .into_iter()
            .enumerate()
    {
        let uri = file_uri(&root.path().join(name));
        send(
            json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":language,"version":1,"text":text}}}),
        );
        let id = index + 2;
        send(
            json!({"jsonrpc":"2.0","id":id,"method":"textDocument/selectionRange","params":{"textDocument":{"uri":uri},"positions":[{"line":0,"character":character}]}}),
        );
        let body = response(id);
        let reply: Reply<'_> = serde_json::from_slice(&body).unwrap();
        let results: Vec<&RawValue> =
            serde_json::from_str(reply.result.expect("selection range result").get()).unwrap();
        let mut depth = 1;
        let mut selection: Selection<'_> = serde_json::from_str(results[0].get()).unwrap();
        while let Some(parent) = selection.parent {
            depth += 1;
            selection = serde_json::from_str(parent.get()).unwrap();
        }
        assert!(depth > 128, "{language}: {depth} nested selection ranges");
    }
    assert_eq!(home.only_daemon(), pid);
    send(json!({"jsonrpc":"2.0","id":9,"method":"shutdown"}));
    response(9);
    send(json!({"jsonrpc":"2.0","method":"exit"}));
    drop(stdin);
    assert_eq!(
        wait_within(&mut child, EXIT_BOUND, "the bridge did not exit").code(),
        Some(0)
    );
}
