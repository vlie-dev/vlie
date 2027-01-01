// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CLI release-check isolation using a terminal and a local HTTPS proxy stub.

use std::fs::File;
use std::io::{ErrorKind, Read as _};
use std::net::TcpListener;
use std::os::fd::FromRawFd as _;
use std::process::{Command, Stdio};

fn terminal() -> (File, File) {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both output pointers are writable and the optional terminal
    // name, attributes and size are null. On success both descriptors are owned.
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(result, 0);
    // SAFETY: openpty returned two distinct, owned descriptors.
    unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) }
}

fn command(dir: &std::path::Path, proxy: &str, terminal: File) -> Command {
    configure(crate::vlie_command(), dir, proxy, terminal)
}

fn configure(mut command: Command, dir: &std::path::Path, proxy: &str, terminal: File) -> Command {
    command
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("ALL_PROXY", proxy)
        .env("HTTPS_PROXY", proxy)
        .env("HTTP_PROXY", proxy)
        .env("all_proxy", proxy)
        .env("https_proxy", proxy)
        .env("http_proxy", proxy)
        .env("NO_PROXY", "")
        .env("no_proxy", "")
        .env_remove("CI")
        .env_remove("VLIE_NO_RELEASE_CHECK")
        .env_remove("VLIE_BUNDLED_SERVER")
        .env("VLIE_LOG", "off")
        .env_remove("RUST_LOG")
        .stdin(Stdio::null())
        .stderr(Stdio::from(terminal))
        .stdout(Stdio::piped());
    command
}

#[test]
fn release_notice_check_finishes_while_proxy_is_unanswered() {
    for (source, code) in [("class A {}", 0), ("class A { int x = \"bad\"; }", 1)] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("A.java"), source).unwrap();

        let (_baseline_terminal, slave) = terminal();
        let baseline = command(dir.path(), &proxy, slave)
            .env("VLIE_NO_RELEASE_CHECK", "1")
            .args(["check", "--no-sync", "--file", "A.java"])
            .output()
            .unwrap();
        assert_eq!(baseline.status.code(), Some(code), "{baseline:?}");
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);

        let (_terminal, slave) = terminal();
        let output = command(dir.path(), &proxy, slave)
            .args(["check", "--no-sync", "--file", "A.java"])
            .output()
            .unwrap();
        assert_eq!(output.status, baseline.status);
        assert_eq!(output.stdout, baseline.stdout);

        // The background worker can open the connection after the command exits.
        // The proxy never sends a response. The connection must still be live when
        // the command has returned.
        let mut connection = None;
        crate::daemon::eventually("release check reaches the local proxy", || {
            connection = listener.accept().ok().map(|(stream, _)| stream);
            connection.is_some()
        });
        let mut socket = connection.unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut bytes = [0; 4096];
        loop {
            match socket.read(&mut bytes) {
                Ok(0) => panic!("release request ended before the command returned"),
                Ok(_) => {}
                Err(error) => {
                    assert_eq!(error.kind(), ErrorKind::WouldBlock);
                    break;
                }
            }
        }
    }
}

fn terminal_text(mut master: File) -> String {
    let mut bytes = Vec::new();
    if let Err(error) = master.read_to_end(&mut bytes) {
        // Linux reports EIO when the last slave descriptor closes.
        assert_eq!(error.raw_os_error(), Some(libc::EIO));
    }
    String::from_utf8(bytes).unwrap()
}

fn seed_releases(dir: &std::path::Path) -> std::path::PathBuf {
    let config = dir.join("config/vlie");
    std::fs::create_dir_all(&config).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    std::fs::write(
        config.join("release-check.json"),
        serde_json::json!({
            "checked": now,
            "stable": "9999.0.0",
            "preview": "9999.0.0-rc",
        })
        .to_string(),
    )
    .unwrap();

    config
}

#[test]
fn release_notice_terminal_emits_cached_version_once() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config/vlie");
    std::fs::create_dir_all(&config).unwrap();

    for (name, value) in [
        ("CI", ""),
        ("VLIE_NO_RELEASE_CHECK", "1"),
        ("VLIE_BUNDLED_SERVER", "1"),
    ] {
        let (master, slave) = terminal();
        assert!(
            command(dir.path(), &proxy, slave)
                .env(name, value)
                .arg("version")
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(terminal_text(master).is_empty());
    }

    std::fs::write(config.join("config.toml"), "release_check = false").unwrap();
    let (master, slave) = terminal();
    assert!(
        command(dir.path(), &proxy, slave)
            .arg("version")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(terminal_text(master).is_empty());
    std::fs::remove_file(config.join("config.toml")).unwrap();

    let (master, slave) = terminal();
    let json = command(dir.path(), &proxy, slave)
        .args(["version", "--json"])
        .output()
        .unwrap();
    assert!(json.status.success());
    assert!(
        serde_json::from_slice::<serde_json::Value>(&json.stdout)
            .unwrap()
            .is_object()
    );
    assert!(terminal_text(master).is_empty());

    let (master, slave) = terminal();
    let _ = command(dir.path(), &proxy, slave)
        .args(["mcp", "--root"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!terminal_text(master).contains("Vlie 9999.0.0"));

    std::fs::write(dir.path().join(".vlie.toml"), "[sync]\noffline = true").unwrap();
    let (master, slave) = terminal();
    assert!(
        command(dir.path(), &proxy, slave)
            .arg("version")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(terminal_text(master).is_empty());
    std::fs::remove_file(dir.path().join(".vlie.toml")).unwrap();

    assert!(!config.join("release-check.json").exists());
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    for flag in ["version", "-V", "--version"] {
        seed_releases(dir.path());
        let (master, slave) = terminal();
        let first = command(dir.path(), &proxy, slave)
            .arg(flag)
            .output()
            .unwrap();
        assert!(first.status.success());
        let notice = terminal_text(master);
        assert_eq!(notice.matches("Vlie 9999.0.0").count(), 1, "{notice}");
        assert!(notice.contains("Changelog:"));
        assert!(notice.contains("Upgrade:"));

        let (master, slave) = terminal();
        let second = command(dir.path(), &proxy, slave)
            .arg(flag)
            .output()
            .unwrap();
        assert_eq!(second.status, first.status);
        assert_eq!(second.stdout, first.stdout);
        assert!(terminal_text(master).is_empty());
    }
    assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

#[test]
fn release_notice_language_server_shares_the_terminal_state() {
    use serde_json::{Value, json};
    use vlie_testsuite::LspClient;

    for daemon in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let dir = tempfile::tempdir().unwrap();
        let home = daemon.then(crate::daemon::Home::new);
        let config_root = home
            .as_ref()
            .map_or_else(|| dir.path(), |home| home.runtime().path());
        let config = seed_releases(config_root);
        let client = |slave| {
            if let Some(home) = &home {
                let mut command = configure(home.vlie(), config_root, &proxy, slave);
                command.env("VLIE_LOG", crate::daemon::LOG_FILTER);
                command
            } else {
                command(config_root, &proxy, slave)
            }
        };
        let workspace = dir.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        std::fs::write(workspace.join("A.java"), "class A {}").unwrap();

        let (_master, slave) = terminal();
        let mut server = LspClient::start(client(slave));
        server.initialize(&workspace, &Value::Null);
        let notice = server.receive_until(|message| {
            message["method"] == "window/showMessage"
                && message["params"]["message"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("Vlie 9999.0.0"))
        });
        assert_eq!(notice["params"]["type"], 3);
        crate::daemon::eventually("the LSP saves the release notice", || {
            let state = std::fs::read(config.join("release-check.json")).unwrap();
            let state: Value = serde_json::from_slice(&state).unwrap();
            state["notified_stable"].is_string() || state["notified_preview"].is_string()
        });
        server.send(&json!({"jsonrpc":"2.0","id":2,"method":"shutdown"}));
        server.receive_until(|message| message["id"] == 2);
        server.send(&json!({"jsonrpc":"2.0","method":"exit"}));
        assert_eq!(server.exit_code(), 0);

        let (master, slave) = terminal();
        let output = client(slave).arg("version").output().unwrap();
        assert!(output.status.success());
        assert!(terminal_text(master).is_empty());
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
        if let Some(home) = &home {
            assert!(home.answered() > 0, "{}", home.log());
        }
    }
}
