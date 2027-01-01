// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Integration tests for `vlie agent` daemon passthrough, preservation,
//! raw-token migration/warnings, and `vlie daemon status` drift notices
//! (`REQ-6225`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::{Output, Stdio};

pub(crate) struct AgentFixture {
    pub(crate) root: tempfile::TempDir,
}

impl AgentFixture {
    pub(crate) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home", "project", "bin"] {
            std::fs::create_dir(root.path().join(dir)).unwrap();
        }
        let fixture = Self { root };
        fixture.install_vlie();
        fixture
    }

    pub(crate) fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    pub(crate) fn project(&self) -> PathBuf {
        self.root.path().join("project")
    }

    fn install_vlie(&self) {
        let vlie_path = self
            .root
            .path()
            .join("bin")
            .join(format!("vlie{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&vlie_path, "stub").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&vlie_path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    pub(crate) fn write(&self, path: &str, text: &str) {
        let path = self.root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub(crate) fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.path().join(path)).unwrap()
    }

    /// A file of the user's configuration directory, which is `%APPDATA%` on
    /// Windows, where an agent may use another path.
    fn read_config(&self, unix: &str, windows: &str) -> String {
        self.read(&if cfg!(windows) {
            format!("home/AppData/Roaming/{windows}")
        } else {
            format!("home/.config/{unix}")
        })
    }

    pub(crate) fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut pending = vec![self.home(), self.project()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    pending.push(entry.path());
                } else {
                    files.insert(entry.path(), std::fs::read(entry.path()).unwrap());
                }
            }
        }
        files
    }

    pub(crate) fn run_vlie(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
        let home = self.home();
        let mut command = crate::vlie_command();
        command
            .args(args)
            .current_dir(self.project())
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("APPDATA", home.join("AppData/Roaming"))
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("VLIE_DAEMON_ADDRESS")
            .env_remove("VLIE_DAEMON_ADDR")
            .env_remove("VLIE_DAEMON_DIR")
            .env_remove("VLIE_PATH_MAP")
            .env_remove("VLIE_DAEMON_TOKEN")
            .env_remove("VLIE_DAEMON_TOKEN_FILE")
            .env("PATH", self.root.path().join("bin"))
            .stdin(Stdio::null());
        for &(key, value) in extra_env {
            command.env(key, value);
        }
        command.output().unwrap()
    }

    pub(crate) fn run_agent(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
        let full: Vec<&str> = ["agent"].into_iter().chain(args.iter().copied()).collect();
        self.run_vlie(&full, extra_env)
    }

    #[track_caller]
    pub(crate) fn ok_agent(&self, args: &[&str]) -> String {
        let out = self.run_agent(args, &[]);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
}

#[test]
fn setup_and_update_pass_daemon_env_into_each_shape_and_never_write_token() {
    let fixture = AgentFixture::new();
    let token_file = fixture.root.path().join("vlie.token");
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
        let out = fixture.run_agent(&["setup", "--agent", agent, "--scope", scope, "--yes"], &[]);
        assert_eq!(out.status.code(), Some(0), "{agent}/{scope}: {out:?}");
    }
    let cursor_plain: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    assert!(cursor_plain["mcpServers"]["vlie"].get("env").is_none());
    let opencode_plain: serde_json::Value = serde_json::from_str(
        &fixture.read_config("opencode/opencode.json", "opencode/opencode.json"),
    )
    .unwrap();
    assert!(opencode_plain["mcp"]["vlie"].get("environment").is_none());
    let goose_plain = fixture.read_config("goose/config.yaml", "Block/goose/config/config.yaml");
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
        let out = fixture.run_agent(
            &["update", "--agent", agent, "--scope", scope, "--yes"],
            &env,
        );
        assert_eq!(out.status.code(), Some(0), "{agent}/{scope}: {out:?}");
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
    let opencode: serde_json::Value = serde_json::from_str(
        &fixture.read_config("opencode/opencode.json", "opencode/opencode.json"),
    )
    .unwrap();
    assert_eq!(
        opencode["mcp"]["vlie"]["environment"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:41234"
    );

    // GooseExtension (`envs`)
    let goose = fixture.read_config("goose/config.yaml", "Block/goose/config/config.yaml");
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
    let second = fixture.run_agent(&["setup", "--agent", "cursor", "--yes"], &env);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert!(
        String::from_utf8_lossy(&second.stdout).contains("Nothing to change."),
        "{second:?}"
    );

    // Explicit CLI flags (including relative --token-file) override env vars on update.
    fixture.write("project/secrets/rel.token", "relative-token\n");
    let expected_rel = fixture.project().join("secrets/rel.token");
    for agent in ["cursor", "opencode", "goose"] {
        let updated = fixture.run_agent(
            &[
                "update",
                "--agent",
                agent,
                "--daemon-addr",
                "tcp://127.0.0.1:45678",
                "--path-map",
                "/a:/host/a",
                "--path-map",
                "/b:/host/b",
                "--token-file",
                "secrets/rel.token",
                "--yes",
            ],
            &env,
        );
        assert_eq!(updated.status.code(), Some(0), "{agent}: {updated:?}");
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
    let opencode: serde_json::Value = serde_json::from_str(
        &fixture.read_config("opencode/opencode.json", "opencode/opencode.json"),
    )
    .unwrap();
    assert_eq!(
        opencode["mcp"]["vlie"]["environment"]["VLIE_DAEMON_ADDR"],
        "tcp://127.0.0.1:45678"
    );
    let goose = fixture.read_config("goose/config.yaml", "Block/goose/config/config.yaml");
    assert!(
        goose.contains("VLIE_DAEMON_ADDR: tcp://127.0.0.1:45678"),
        "{goose}"
    );
}

#[test]
fn empty_primary_address_takes_precedence_and_update_preserves_unrelated_env() {
    let fixture = AgentFixture::new();

    // Explicit empty VLIE_DAEMON_ADDRESS takes precedence over VLIE_DAEMON_ADDR.
    let out = fixture.run_agent(
        &["setup", "--agent", "cursor", "--yes"],
        &[
            ("VLIE_DAEMON_ADDRESS", ""),
            ("VLIE_DAEMON_ADDR", "tcp://127.0.0.1:41234"),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let cursor: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    assert_eq!(cursor["mcpServers"]["vlie"]["env"]["VLIE_DAEMON_ADDR"], "");

    // Unrelated env keys (including non-string JSON values) and non-overridden
    // daemon keys are preserved on update.
    fixture.write(
        "home/.cursor/mcp.json",
        r#"{
  "mcpServers": {
    "vlie": {
      "command": "vlie",
      "args": ["mcp"],
      "env": {
        "CUSTOM_STR": "keep-me",
        "CUSTOM_NUM": 42,
        "CUSTOM_BOOL": true,
        "VLIE_DAEMON_ADDR": "tcp://127.0.0.1:41234",
        "VLIE_PATH_MAP": "/old:/host/old"
      }
    }
  }
}
"#,
    );
    let updated = fixture.run_agent(
        &[
            "update",
            "--agent",
            "cursor",
            "--path-map",
            "/new:/host/new",
            "--yes",
        ],
        &[],
    );
    assert_eq!(updated.status.code(), Some(0), "{updated:?}");
    let cursor: serde_json::Value =
        serde_json::from_str(&fixture.read("home/.cursor/mcp.json")).unwrap();
    let env = &cursor["mcpServers"]["vlie"]["env"];
    assert_eq!(env["CUSTOM_STR"], "keep-me");
    assert_eq!(env["CUSTOM_NUM"], 42);
    assert_eq!(env["CUSTOM_BOOL"], true);
    assert_eq!(env["VLIE_DAEMON_ADDR"], "tcp://127.0.0.1:41234");
    assert_eq!(env["VLIE_PATH_MAP"], "/new:/host/new");
}

#[test]
fn raw_token_warns_on_dry_run_noop_and_existing_address_and_migration_skips_backup() {
    let fixture = AgentFixture::new();
    let secret = "ephemeral-shell-secret-999";
    let env = [
        ("VLIE_DAEMON_ADDR", "tcp://127.0.0.1:41234"),
        ("VLIE_DAEMON_TOKEN", secret),
    ];

    // --dry-run still emits the raw-token warning.
    let dry = fixture.run_agent(&["setup", "--agent", "cursor", "--dry-run"], &env);
    assert_eq!(dry.status.code(), Some(0), "{dry:?}");
    assert!(
        String::from_utf8_lossy(&dry.stderr).contains("VLIE_DAEMON_TOKEN is never written"),
        "{dry:?}"
    );

    // Apply writes VLIE_DAEMON_ADDR and warns without leaking the secret.
    let applied = fixture.run_agent(&["setup", "--agent", "cursor", "--yes"], &env);
    assert_eq!(applied.status.code(), Some(0), "{applied:?}");
    assert!(
        String::from_utf8_lossy(&applied.stderr).contains("VLIE_DAEMON_TOKEN is never written"),
        "{applied:?}"
    );

    // No-op repeated setup and update with an existing entry address (without
    // passing VLIE_DAEMON_ADDR in the invocation) still emit the warning.
    let noop = fixture.run_agent(&["setup", "--agent", "cursor", "--yes"], &env);
    assert_eq!(noop.status.code(), Some(0), "{noop:?}");
    assert!(
        String::from_utf8_lossy(&noop.stderr).contains("VLIE_DAEMON_TOKEN is never written"),
        "{noop:?}"
    );
    let existing_addr_only = fixture.run_agent(
        &["update", "--agent", "cursor", "--yes"],
        &[("VLIE_DAEMON_TOKEN", secret)],
    );
    assert_eq!(
        existing_addr_only.status.code(),
        Some(0),
        "{existing_addr_only:?}"
    );
    assert!(
        String::from_utf8_lossy(&existing_addr_only.stderr)
            .contains("VLIE_DAEMON_TOKEN is never written"),
        "{existing_addr_only:?}"
    );

    // Migrating a hand-written config that contains a raw VLIE_DAEMON_TOKEN
    // removes it and skips creating a .bak copy so the secret never lands in
    // any file.
    let leaked = "legacy-handwritten-secret-777";
    fixture.write(
        "home/.claude.json",
        &format!(
            "{{\"mcpServers\":{{\"vlie\":{{\"command\":\"vlie\",\"args\":[\"mcp\"],\"env\":{{\"VLIE_DAEMON_ADDR\":\"tcp://127.0.0.1:41234\",\"VLIE_DAEMON_TOKEN\":\"{leaked}\"}}}}}}}}\n"
        ),
    );
    let migrated = fixture.run_agent(&["update", "--agent", "claude-code", "--yes"], &[]);
    assert_eq!(migrated.status.code(), Some(0), "{migrated:?}");
    assert!(
        String::from_utf8_lossy(&migrated.stderr).contains("skipped backup"),
        "{migrated:?}"
    );
    assert!(!fixture.home().join(".claude.json.bak").exists());
    for (path, bytes) in fixture.files() {
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(secret) && !text.contains(leaked),
            "secret leaked into {}",
            path.display()
        );
    }
}

#[test]
fn daemon_status_prints_drift_notice_for_skills_mcp_project_unreadable_and_running_daemon() {
    let fixture = AgentFixture::new();
    let daemon_dir = tempfile::tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(daemon_dir.path(), std::fs::Permissions::from_mode(0o700))
            .unwrap();
    }
    let daemon_env = [("VLIE_DAEMON_DIR", daemon_dir.path().to_str().unwrap())];

    fixture.ok_agent(&["setup", "--agent", "cursor", "--yes"]);
    // An unreadable sibling config must not break `vlie daemon status`.
    fixture.write("home/.claude.json", "{ not valid json");

    // Current setup produces no drift notice.
    let clean = fixture.run_vlie(&["daemon", "status"], &daemon_env);
    assert_eq!(clean.status.code(), Some(0), "{clean:?}");
    assert!(
        !String::from_utf8_lossy(&clean.stdout).contains("Notice: outdated"),
        "{clean:?}"
    );
    let clean_json = fixture.run_vlie(&["daemon", "status", "--format", "json"], &daemon_env);
    assert_eq!(clean_json.status.code(), Some(0), "{clean_json:?}");
    let clean_val: serde_json::Value = serde_json::from_slice(&clean_json.stdout).unwrap();
    assert!(clean_val.get("agent_drift").is_none(), "{clean_val}");

    // MCP-only drift (user scope).
    fixture.write(
        "home/.cursor/mcp.json",
        "{\"mcpServers\":{\"vlie\":{\"command\":\"vlie\",\"args\":[\"legacy\"]}}}\n",
    );
    let mcp_only = fixture.run_vlie(&["daemon", "status"], &daemon_env);
    assert_eq!(mcp_only.status.code(), Some(0), "{mcp_only:?}");
    assert!(
        String::from_utf8_lossy(&mcp_only.stdout)
            .contains("Notice: outdated Vlie MCP entries — run vlie agent update"),
        "{mcp_only:?}"
    );
    let mcp_json = fixture.run_vlie(&["daemon", "status", "--format", "json"], &daemon_env);
    let mcp_val: serde_json::Value = serde_json::from_slice(&mcp_json.stdout).unwrap();
    assert_eq!(
        mcp_val["agent_drift"],
        "Notice: outdated Vlie MCP entries — run vlie agent update"
    );

    // Fix MCP, then trigger project-scope skills drift.
    fixture.ok_agent(&["update", "--agent", "cursor", "--yes"]);
    fixture.ok_agent(&[
        "setup",
        "--agent",
        "cursor",
        "--scope",
        "project",
        "--skills-only",
        "--yes",
    ]);
    let proj_manifest = "project/.cursor/skills/.vlie-skills.manifest.json";
    let version = format!("\"version\": \"{}\"", vlie::version());
    let older =
        fixture
            .read(proj_manifest)
            .replacen(&version, "\"version\": \"0.0.1\"", usize::MAX);
    fixture.write(proj_manifest, &older);

    let proj_skills = fixture.run_vlie(&["daemon", "status"], &daemon_env);
    assert_eq!(proj_skills.status.code(), Some(0), "{proj_skills:?}");
    assert!(
        String::from_utf8_lossy(&proj_skills.stdout)
            .contains("Notice: outdated Vlie skills — run vlie agent update"),
        "{proj_skills:?}"
    );

    // Combine with MCP drift and verify both text and JSON while a real daemon is running.
    fixture.write(
        "home/.cursor/mcp.json",
        "{\"mcpServers\":{\"vlie\":{\"command\":\"vlie\",\"args\":[\"legacy\"]}}}\n",
    );
    let started = fixture.run_vlie(&["daemon", "start"], &daemon_env);
    assert_eq!(started.status.code(), Some(0), "{started:?}");

    let running_text = fixture.run_vlie(&["daemon", "status"], &daemon_env);
    assert_eq!(running_text.status.code(), Some(0), "{running_text:?}");
    let running_out = String::from_utf8(running_text.stdout).unwrap();
    assert!(running_out.contains("PID:"), "{running_out}");
    assert!(
        running_out
            .contains("Notice: outdated Vlie skills and MCP entries — run vlie agent update"),
        "{running_out}"
    );

    let running_json = fixture.run_vlie(&["daemon", "status", "--format", "json"], &daemon_env);
    assert_eq!(running_json.status.code(), Some(0), "{running_json:?}");
    let running_val: serde_json::Value = serde_json::from_slice(&running_json.stdout).unwrap();
    assert!(running_val["pid"].is_u64(), "{running_val}");
    assert_eq!(
        running_val["agent_drift"],
        "Notice: outdated Vlie skills and MCP entries — run vlie agent update"
    );

    let stopped = fixture.run_vlie(&["daemon", "stop"], &daemon_env);
    assert_eq!(stopped.status.code(), Some(0), "{stopped:?}");
}
