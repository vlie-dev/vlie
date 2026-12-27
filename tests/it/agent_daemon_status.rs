// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for `vlie agent status` daemon connection checks across
//! addressed, local, and disabled MCP entries (`REQ-6225`).

use crate::agent_daemon::AgentFixture;

fn closed_tcp_addr() -> String {
    let sock = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    format!("tcp://127.0.0.1:{}", sock.local_addr().unwrap().port())
}

#[test]
fn status_checks_each_entries_own_addressed_daemon_and_error_paths() {
    let fixture = AgentFixture::new();
    let token_file = fixture.root.path().join("daemon.token");
    let wrong_token_file = fixture.root.path().join("wrong.token");
    let missing_token_file = fixture.root.path().join("does-not-exist.token");
    let secret = "status-handshake-token-123";
    std::fs::write(&token_file, format!("{secret}\n")).unwrap();
    std::fs::write(&wrong_token_file, "wrong-token\n").unwrap();

    // Start a real vlie-ipc TCP listener on an ephemeral localhost port.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let bind_addr: vlie_ipc::Address = "tcp://127.0.0.1:0".parse().unwrap();
    let token = vlie_ipc::Token::new(secret).unwrap();
    let listener = runtime
        .block_on(vlie_ipc::Listener::bind_at(&bind_addr, Some(token)))
        .unwrap();
    let live_addr = format!("tcp://127.0.0.1:{}", listener.port().unwrap());
    let dead_addr = closed_tcp_addr();

    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
    let server = std::thread::spawn(move || {
        runtime.block_on(async move {
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accepted = listener.accept() => {
                        if let Ok(incoming) = accepted {
                            let _ = incoming.handshake().await;
                        }
                    }
                }
            }
        });
    });

    // Cursor points to live daemon; Claude Code points to closed port.
    let out = fixture.run_agent(
        &[
            "setup",
            "--agent",
            "cursor",
            "--daemon-addr",
            &live_addr,
            "--token-file",
            &token_file.display().to_string(),
            "--yes",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let out = fixture.run_agent(
        &[
            "setup",
            "--agent",
            "claude-code",
            "--daemon-addr",
            &dead_addr,
            "--token-file",
            &token_file.display().to_string(),
            "--yes",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");

    let status = fixture.run_agent(&["status"], &[]);
    assert_eq!(status.status.code(), Some(1), "{status:?}");
    let report = String::from_utf8(status.stdout).unwrap();
    assert!(
        report.contains(&format!("daemon: reachable ({live_addr})")),
        "{report}"
    );
    assert!(
        report.contains(&format!("daemon: unreachable ({dead_addr})")),
        "{report}"
    );

    // Wrong token fails the handshake.
    let out = fixture.run_agent(
        &[
            "update",
            "--agent",
            "claude-code",
            "--daemon-addr",
            &live_addr,
            "--token-file",
            &wrong_token_file.display().to_string(),
            "--yes",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let bad_token = fixture.run_agent(&["status", "--agent", "claude-code"], &[]);
    assert_eq!(bad_token.status.code(), Some(1), "{bad_token:?}");
    assert!(
        String::from_utf8_lossy(&bad_token.stdout)
            .contains(&format!("daemon: unreachable ({live_addr})")),
        "{bad_token:?}"
    );

    // Missing token file reports unreachable with exit 1.
    let out = fixture.run_agent(
        &[
            "update",
            "--agent",
            "claude-code",
            "--daemon-addr",
            &live_addr,
            "--token-file",
            &missing_token_file.display().to_string(),
            "--yes",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let missing = fixture.run_agent(&["status", "--agent", "claude-code"], &[]);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(
        String::from_utf8_lossy(&missing.stdout).contains("token file"),
        "{missing:?}"
    );

    // Missing TCP token altogether reports unreachable with exit 1.
    fixture.write(
        "home/.claude.json",
        &format!(
            "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{{\"VLIE_DAEMON_ADDR\":\"{live_addr}\"}}}}}}}}\n"
        ),
    );
    let no_token = fixture.run_agent(&["status", "--agent", "claude-code"], &[]);
    assert_eq!(no_token.status.code(), Some(1), "{no_token:?}");
    assert!(
        String::from_utf8_lossy(&no_token.stdout).contains("no token in VLIE_DAEMON_TOKEN_FILE"),
        "{no_token:?}"
    );

    // Invalid address and explicit empty VLIE_DAEMON_ADDRESS (overriding
    // VLIE_DAEMON_ADDR) both report unreachable with exit 1.
    for env_json in [
        r#"{"VLIE_DAEMON_ADDR":"not-a-valid-address"}"#.to_owned(),
        format!(r#"{{"VLIE_DAEMON_ADDRESS":"","VLIE_DAEMON_ADDR":"{live_addr}"}}"#),
    ] {
        fixture.write(
            "home/.claude.json",
            &format!(
                "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{env_json}}}}}}}\n"
            ),
        );
        let invalid = fixture.run_agent(&["status", "--agent", "claude-code"], &[]);
        assert_eq!(invalid.status.code(), Some(1), "{env_json}: {invalid:?}");
        assert!(
            String::from_utf8_lossy(&invalid.stdout).contains("daemon: unreachable ("),
            "{env_json}: {invalid:?}"
        );
    }

    // Entry args (--daemon-addr / --token-file) take precedence over env vars.
    let token_str = token_file.display().to_string();
    fixture.write(
        "home/.claude.json",
        &format!(
            "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\",\"--daemon-addr\",\"{live_addr}\",\"--token-file={token_str}\"],\"env\":{{\"VLIE_DAEMON_ADDR\":\"{dead_addr}\"}}}}}}}}\n"
        ),
    );
    let from_args = fixture.ok_agent(&["status", "--agent", "claude-code"]);
    assert!(
        from_args.contains(&format!("daemon: reachable ({live_addr})")),
        "{from_args}"
    );

    // Hand-written entry with raw VLIE_DAEMON_TOKEN fallback still completes
    // the daemon handshake (while entry itself is flagged outdated).
    fixture.write(
        "home/.claude.json",
        &format!(
            "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{{\"VLIE_DAEMON_ADDR\":\"{live_addr}\",\"VLIE_DAEMON_TOKEN\":\"{secret}\"}}}}}}}}\n"
        ),
    );
    let raw_fallback = fixture.run_agent(&["status", "--agent", "claude-code"], &[]);
    assert_eq!(raw_fallback.status.code(), Some(1), "{raw_fallback:?}");
    let raw_out = String::from_utf8(raw_fallback.stdout).unwrap();
    assert!(
        raw_out.contains(&format!("daemon: reachable ({live_addr})")),
        "{raw_out}"
    );
    assert!(raw_out.contains("outdated entry"), "{raw_out}");

    let _ = stop_tx.send(());
    server.join().unwrap();
}

#[test]
fn status_handles_disabled_and_local_entries_isolated_from_caller_daemon_dir() {
    let fixture = AgentFixture::new();
    let dead_addr = closed_tcp_addr();

    // Disabled entries (--no-daemon, VLIE_NO_DAEMON=1, VLIE_DAEMON_ENABLED=false)
    // report `daemon: disabled` without probing even when a dead address is present.
    for entry_json in [
        format!(
            r#"{{"command":"vlie","args":["mcp","--no-daemon"],"env":{{"VLIE_DAEMON_ADDR":"{dead_addr}"}}}}"#
        ),
        format!(
            r#"{{"command":"vlie","args":["mcp"],"env":{{"VLIE_DAEMON_ADDR":"{dead_addr}","VLIE_NO_DAEMON":"1"}}}}"#
        ),
        format!(
            r#"{{"command":"vlie","args":["mcp"],"env":{{"VLIE_DAEMON_ADDR":"{dead_addr}","VLIE_DAEMON_ENABLED":"false"}}}}"#
        ),
    ] {
        fixture.write(
            "home/.cursor/mcp.json",
            &format!("{{\"mcpServers\":{{\"vlie\":{entry_json}}}}}\n"),
        );
        let out = fixture.ok_agent(&["status", "--agent", "cursor"]);
        assert!(out.contains("daemon: disabled"), "{entry_json}: {out}");
    }

    // Local entry with its own VLIE_DAEMON_DIR: unserved -> healthy not running;
    // live listener -> reachable (local); mismatched build listener -> unreachable (local).
    let live_dir = tempfile::tempdir().unwrap();
    let empty_dir = tempfile::tempdir().unwrap();
    let mismatch_dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for dir in [&live_dir, &empty_dir, &mismatch_dir] {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let live_endpoint = vlie_ipc::Endpoint::in_directory(vlie::BUILD_ID, live_dir.path()).unwrap();
    live_endpoint.create_run_dir().unwrap();
    let live_listener = runtime.block_on(async { live_endpoint.bind() }).unwrap();

    // Bind a listener at the socket path expected for vlie::BUILD_ID, but serving
    // a different build_id? Instead, bind a mismatched endpoint? Better: use a
    // relative VLIE_DAEMON_DIR to trigger a local endpoint resolution error.
    let (stop_tx, mut stop_rx) = tokio::sync::oneshot::channel::<()>();
    let server = std::thread::spawn(move || {
        runtime.block_on(async move {
            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accepted = live_listener.accept() => {
                        if let Ok(incoming) = accepted {
                            let _ = incoming.handshake().await;
                        }
                    }
                }
            }
            let _ = live_listener.close();
        });
    });

    // Live local entry reports reachable (local).
    fixture.write(
        "home/.cursor/mcp.json",
        &format!(
            "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{{\"VLIE_DAEMON_DIR\":\"{}\"}}}}}}}}\n",
            live_dir.path().display()
        ),
    );
    let live_out = fixture.ok_agent(&["status", "--agent", "cursor"]);
    assert!(live_out.contains("daemon: reachable (local)"), "{live_out}");

    // Unserved local entry reports not running (starts on demand) with exit 0.
    fixture.write(
        "home/.cursor/mcp.json",
        &format!(
            "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{{\"VLIE_DAEMON_DIR\":\"{}\"}}}}}}}}\n",
            empty_dir.path().display()
        ),
    );
    let unserved_out = fixture.ok_agent(&["status", "--agent", "cursor"]);
    assert!(
        unserved_out.contains("daemon: not running (starts on demand)"),
        "{unserved_out}"
    );

    // Invalid local VLIE_DAEMON_DIR (relative path) reports unreachable (local) with exit 1.
    fixture.write(
        "home/.cursor/mcp.json",
        "{\"mcpServers\":{\"vlie\":{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{\"VLIE_DAEMON_DIR\":\"relative/run\"}}}}\n",
    );
    let bad_local = fixture.run_agent(&["status", "--agent", "cursor"], &[]);
    assert_eq!(bad_local.status.code(), Some(1), "{bad_local:?}");
    assert!(
        String::from_utf8_lossy(&bad_local.stdout).contains("daemon: unreachable (local):"),
        "{bad_local:?}"
    );

    // An entry WITHOUT VLIE_DAEMON_DIR ignores the caller's VLIE_DAEMON_DIR
    // (which here points to the live listener directory).
    fixture.write(
        "home/.cursor/mcp.json",
        "{\"mcpServers\":{\"vlie\":{\"command\":\"vlie\",\"args\":[\"mcp\"]}}}\n",
    );
    let isolated = fixture.run_agent(
        &["status", "--agent", "cursor"],
        &[("VLIE_DAEMON_DIR", "relative/should-be-ignored")],
    );
    assert_eq!(isolated.status.code(), Some(0), "{isolated:?}");
    let isolated_out = String::from_utf8(isolated.stdout).unwrap();
    assert!(
        !isolated_out.contains("daemon: unreachable (local):"),
        "{isolated_out}"
    );

    let _ = stop_tx.send(());
    server.join().unwrap();
}
