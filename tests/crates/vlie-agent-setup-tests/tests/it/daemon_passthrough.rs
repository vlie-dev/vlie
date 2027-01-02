// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon environment passthrough across each native agent entry shape.

use std::ffi::OsString;
use std::path::Path;

use vlie_agent_setup::command::DaemonEnv;

use super::command_lifecycle::CommandOutcome;
use super::command_lifecycle::Fixture;

fn environment_value(environment: &[(&str, &str)], key: &str) -> Option<OsString> {
    environment
        .iter()
        .find_map(|(name, value)| (*name == key).then(|| OsString::from(*value)))
}

fn run_agent(fixture: &Fixture, args: &[&str], environment: &[(&str, &str)]) -> CommandOutcome {
    let daemon = DaemonEnv::from_environment(&fixture.project(), None, &[], None, |key| {
        environment_value(environment, key)
    });
    fixture.run_with_daemon(args, daemon)
}

fn read_config(fixture: &Fixture, unix: &str, windows: &str) -> String {
    fixture.read(&if cfg!(windows) {
        format!("home/AppData/Roaming/{windows}")
    } else {
        format!("home/.config/{unix}")
    })
}

#[test]
fn setup_and_update_pass_daemon_env_into_each_shape_and_never_write_token() {
    let fixture = Fixture::new();
    let token_file = fixture.project().parent().unwrap().join("vlie.token");
    let secret = "super-secret-token-value-do-not-leak";
    std::fs::write(&token_file, format!("{secret}\n")).unwrap();
    let token_path = token_file.display().to_string();

    // Without daemon settings, the environment block is omitted across shapes.
    for (agent, scope) in [
        ("cursor", "user"),
        ("copilot", "user"),
        ("copilot", "project"),
        ("opencode", "user"),
        ("goose", "user"),
        ("continue", "user"),
    ] {
        let out = run_agent(
            &fixture,
            &["setup", "--agent", agent, "--scope", scope, "--yes"],
            &[],
        );
        assert_eq!(out.code, 0, "{agent}/{scope}: {out:?}");
    }
    let cursor_plain: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    assert!(cursor_plain["mcpServers"]["vlie"].get("env").is_none());
    let opencode_plain: serde_json::Value = serde_json::from_str(&read_config(
        &fixture,
        "opencode/opencode.json",
        "opencode/opencode.json",
    ))
    .unwrap();
    assert!(opencode_plain["mcp"]["vlie"].get("environment").is_none());
    let goose_plain = read_config(
        &fixture,
        "goose/config.yaml",
        "Block/goose/config/config.yaml",
    );
    assert!(!goose_plain.contains("envs:"), "{goose_plain}");

    // With VLIE_DAEMON_ADDRESS taking precedence over VLIE_DAEMON_ADDR, update
    // writes all 6 shapes' native environment blocks and never writes VLIE_DAEMON_TOKEN.
    let env = [
        ("VLIE_DAEMON_ADDRESS", "tcp://127.0.0.1:41234"),
        ("VLIE_DAEMON_ADDR", "tcp://127.0.0.1:9999"),
        ("VLIE_PATH_MAP", "/workspace:/host/workspace"),
        ("VLIE_DAEMON_TOKEN_FILE", token_path.as_str()),
        ("VLIE_DAEMON_TOKEN", secret),
    ];
    for (agent, scope) in [
        ("cursor", "user"),
        ("copilot", "user"),
        ("copilot", "project"),
        ("opencode", "user"),
        ("goose", "user"),
        ("continue", "user"),
    ] {
        let out = run_agent(
            &fixture,
            &["update", "--agent", agent, "--scope", scope, "--yes"],
            &env,
        );
        assert_eq!(out.code, 0, "{agent}/{scope}: {out:?}");
    }

    // Standard (`env`)
    let cursor: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    assert_eq!(
        cursor["mcpServers"]["vlie"]["env"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:41234"
    );
    assert_eq!(
        cursor["mcpServers"]["vlie"]["env"]["VLIE_PATH_MAP"],
        "/workspace:/host/workspace"
    );
    assert_eq!(
        cursor["mcpServers"]["vlie"]["env"]["VLIE_DAEMON_TOKEN_FILE"],
        token_path
    );

    // TypedLocal (`env`) and TypedStdio (`env`)
    let copilot_user: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.copilot/mcp-config.json")).unwrap();
    assert_eq!(
        copilot_user["mcpServers"]["vlie"]["env"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:41234"
    );
    let copilot_proj: serde_json::Value =
        serde_json::from_str(&fixture.read("project/.vscode/mcp.json")).unwrap();
    assert_eq!(
        copilot_proj["servers"]["vlie"]["env"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:41234"
    );

    // CommandArrayLocal (`environment`)
    let opencode: serde_json::Value = serde_json::from_str(&read_config(
        &fixture,
        "opencode/opencode.json",
        "opencode/opencode.json",
    ))
    .unwrap();
    assert_eq!(
        opencode["mcp"]["vlie"]["environment"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:41234"
    );

    // GooseExtension (`envs`)
    let goose = read_config(
        &fixture,
        "goose/config.yaml",
        "Block/goose/config/config.yaml",
    );
    assert!(goose.contains("envs:"), "{goose}");
    assert!(
        goose.contains("VLIE_DAEMON_ADDR: tcp://127.0.0.1:41234"),
        "{goose}"
    );

    // ContinueServer (`env`)
    let cont = fixture.read("home/.continue/config.yaml");
    assert!(
        cont.contains("VLIE_DAEMON_ADDR: tcp://127.0.0.1:41234"),
        "{cont}"
    );

    // The secret token value must never appear in any file written by setup/update.
    for (path, bytes) in fixture.files() {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(secret),
            "token value leaked into {}",
            path.display()
        );
        assert!(
            !text.contains("VLIE_DAEMON_TOKEN\""),
            "VLIE_DAEMON_TOKEN key written into {}",
            path.display()
        );
    }

    // Running setup again with the same daemon settings is a no-op.
    let second = run_agent(&fixture, &["setup", "--agent", "cursor", "--yes"], &env);
    assert_eq!(second.code, 0, "{second:?}");
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("Nothing to change."),
        "{second:?}"
    );

    // Explicit CLI flags (including relative --token-file) override env vars on update.
    fixture.write("project/secrets/rel.token", "relative-token\n");
    let expected_rel = fixture.project().join("secrets/rel.token");
    for agent in ["cursor", "opencode", "goose"] {
        let daemon = DaemonEnv::from_environment(
            &fixture.project(),
            Some("tcp://127.0.0.1:45678"),
            &["/a:/host/a".into(), "/b:/host/b".into()],
            Some(Path::new("secrets/rel.token")),
            |key| environment_value(&env, key),
        );
        let updated = fixture.run_with_daemon(&["update", "--agent", agent, "--yes"], daemon);
        assert_eq!(updated.code, 0, "{agent}: {updated:?}");
    }
    let cursor: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    assert_eq!(
        cursor["mcpServers"]["vlie"]["env"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:45678"
    );
    assert_eq!(
        cursor["mcpServers"]["vlie"]["env"]["VLIE_PATH_MAP"],
        "/a:/host/a;/b:/host/b"
    );
    assert_eq!(
        cursor["mcpServers"]["vlie"]["env"]["VLIE_DAEMON_TOKEN_FILE"],
        expected_rel.display().to_string()
    );
    let opencode: serde_json::Value = serde_json::from_str(&read_config(
        &fixture,
        "opencode/opencode.json",
        "opencode/opencode.json",
    ))
    .unwrap();
    assert_eq!(
        opencode["mcp"]["vlie"]["environment"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:45678"
    );
    let goose = read_config(
        &fixture,
        "goose/config.yaml",
        "Block/goose/config/config.yaml",
    );
    assert!(
        goose.contains("VLIE_DAEMON_ADDR: tcp://127.0.0.1:45678"),
        "{goose}"
    );
}
