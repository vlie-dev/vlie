// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon-wide analysis scheduling across editor and command sessions.

use super::*;

/// REQ-1300: a check holds every batch permit while a different session
/// completes requests before the held batch lane is released.
#[test]
fn daemon_completion_bypasses_a_saturated_check() {
    let home = Home::new();
    let batch = tempfile::tempdir().unwrap();
    std::fs::write(batch.path().join("Batch.java"), "class Batch {}\n").unwrap();
    let mut editors = Vec::new();
    #[cfg(target_os = "linux")]
    let mut thread_count = None;
    for (name, language, text) in [
        (
            "A.java",
            "java",
            "class A { int alpha; void f() { int x = al; } }\n",
        ),
        (
            "A.kt",
            "kotlin",
            "class A { val alpha = 1; fun f() { val x = al } }\n",
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join(name);
        std::fs::write(&file, text).unwrap();
        let mut server = LspClient::start(home.vlie());
        server.initialize(root.path(), &Value::Null);
        server.receive_until(|message| {
            message["method"] == "$/logTrace"
                && message["params"]["message"] == "usage collection finished"
        });
        let uri = file_uri(&file.canonicalize().unwrap());
        server.send(&json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {"uri": uri, "languageId": language, "version": 1, "text": text}}
        }));
        let position = text.find("= al").unwrap() + "= al".len();
        #[cfg(target_os = "linux")]
        {
            let count = analysis_threads(home.only_daemon());
            if let Some(first) = thread_count {
                assert_eq!(count, first);
            }
            thread_count = Some(count);
        }
        editors.push((root, server, uri, position));
    }
    let completion = |server: &mut LspClient, uri: &str, position: usize, id: u32| {
        for attempt in 0..5 {
            let id = id * 10 + attempt;
            server.send(&json!({
                "jsonrpc": "2.0", "id": id, "method": "textDocument/completion",
                "params": {"textDocument": {"uri": uri}, "position": {"line": 0, "character": position}}
            }));
            let answer = server.receive_until(|message| message["id"] == id);
            if attempt < 4 && matches!(answer["error"]["code"].as_i64(), Some(-32801 | -32802)) {
                continue;
            }
            assert!(
                answer["result"]["items"]
                    .as_array()
                    .is_some_and(|items| { items.iter().any(|item| item["label"] == "alpha") }),
                "{answer}"
            );
            break;
        }
    };
    for (_, server, uri, position) in &mut editors {
        completion(server, uri, *position, 2);
        completion(server, uri, *position, 3);
    }
    #[cfg(target_os = "linux")]
    let threads_before = analysis_threads(home.only_daemon());
    let mut check = home
        .vlie()
        .args([
            "check",
            "--all",
            "--no-sync",
            "--jobs",
            "0",
            "--session-probe",
            "saturate",
            "--project",
        ])
        .arg(batch.path())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let (ready, wait) = channel();
    let stderr = check.stderr.take().unwrap();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if line.contains("session batch saturated") {
                let _ = ready.send(());
            }
        }
    });
    wait.recv_timeout(SESSION_BOUND)
        .expect("the batch saturated its lane");
    for (_, server, uri, position) in &mut editors {
        completion(server, uri, *position, 4);
        assert!(
            check.try_wait().unwrap().is_none(),
            "the check still holds its lane"
        );
    }
    let mut sweep = home
        .vlie()
        .args([
            "eval",
            "workspace.diagnostics().items",
            "--no-sync",
            "--root",
        ])
        .arg(batch.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut short = home
        .vlie()
        .args(["eval", "api('Diagnostic')['fields']", "--no-sync", "--root"])
        .arg(batch.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_within(
        &mut short,
        SESSION_BOUND,
        "the short script waited behind the check",
    );
    let short = short.wait_with_output().unwrap();
    assert!(short.status.success(), "{short:?}");
    assert!(
        serde_json::from_slice::<Value>(&short.stdout)
            .unwrap()
            .is_object()
    );
    // A caller-authored script resolves its path relative to the client's
    // directory and shares the same interactive admission as inline exploration.
    let scripts = tempfile::tempdir().unwrap();
    std::fs::write(
        scripts.path().join("query.star"),
        "api('Diagnostic')['fields']\n",
    )
    .unwrap();
    let mut run = home
        .vlie()
        .current_dir(scripts.path())
        .args(["run", "query.star", "--no-sync", "--root"])
        .arg(batch.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_within(
        &mut run,
        SESSION_BOUND,
        "the short script file waited behind the check",
    );
    let run = run.wait_with_output().unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(run.stdout, short.stdout);
    if sweep.try_wait().unwrap().is_some() {
        panic!(
            "workspace sweep ended while the batch lane was saturated: {:?}",
            sweep.wait_with_output().unwrap()
        );
    }
    assert!(
        check.try_wait().unwrap().is_none(),
        "the check is still holding its lane"
    );
    let children = crate::daemon::process::children(home.only_daemon());
    // The log relay runs separately. Wait for call-start records, then check
    // all six calls used the shared scheduler, including completed commands
    // that no longer appear in a process list.
    crate::daemon::eventually("the daemon logged all six calls", || home.answered() >= 6);
    let log = home.log();
    assert_eq!(
        log.matches("this process runs a lsp call").count(),
        2,
        "{log}"
    );
    assert_eq!(
        log.matches("this process runs a command call").count(),
        4,
        "{log}"
    );
    assert!(!log.contains("a worker runs a "), "{log}");
    assert!(children.is_empty(), "daemon children: {children:?}\n{log}");
    #[cfg(target_os = "linux")]
    {
        let threads_after = analysis_threads(home.only_daemon());
        eprintln!("analysis workers before {threads_before}, saturated {threads_after}");
        assert_eq!(threads_after, threads_before);
    }
    std::fs::write(batch.path().join(".vlie-probe-release"), "").unwrap();
    assert!(wait_within(&mut check, SESSION_BOUND, "the check did not finish").success());
    wait_within(&mut sweep, SESSION_BOUND, "the script sweep did not finish");
    let sweep = sweep.wait_with_output().unwrap();
    assert!(sweep.status.success(), "{sweep:?}");
    assert!(
        serde_json::from_slice::<Value>(&sweep.stdout)
            .unwrap()
            .is_array()
    );
    reader.join().unwrap();
    for (_, mut server, _, _) in editors {
        server.close_input();
        assert_eq!(server.exit_code(), 1);
    }
}

/// Count actual analysis and prefetch threads of the daemon on Linux.
#[cfg(target_os = "linux")]
fn analysis_threads(pid: u32) -> usize {
    let count = std::fs::read_dir(format!("/proc/{pid}/task"))
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|task| std::fs::read_to_string(task.path().join("comm")).ok())
        .filter(|name| {
            name.starts_with("vlie-analysis")
                || name.starts_with("vlie-prefetch")
                || name.starts_with("vlie-check")
        })
        .count();
    assert!(count > 0);
    count
}
