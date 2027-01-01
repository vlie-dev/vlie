// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Cursor;
use std::path::{Path, PathBuf};

use serde_json::json;

use vlie_agent_setup::agents::{self, HostEnv, Scope, TargetOs, UserPathKind};
use vlie_agent_setup::cli::{AgentApply, AgentCommand, AgentScope, AgentTarget};
use vlie_agent_setup::command::{Console, DaemonEnv, Host, run};
use vlie_agent_setup::daemon_target::EntryDaemon;

const REFUSED: i32 = 2;

fn test_host(root: &Path) -> Host {
    Host {
        env: HostEnv::new(TargetOs::Linux, root.join("home"), Vec::new()),
        project_root: root.join("project"),
        daemon: DaemonEnv::default(),
        build_id: "agent-setup-test",
    }
}

fn run_cmd(command: &AgentCommand, host: &Host) -> (i32, String, String) {
    let mut input = Cursor::new(Vec::new());
    let mut output = Vec::new();
    let mut errors = Vec::new();
    let mut console = Console {
        input: &mut input,
        interactive: false,
        output: &mut output,
        errors: &mut errors,
    };
    let code = run(command, host, &mut console);
    (
        code,
        String::from_utf8(output).unwrap(),
        String::from_utf8(errors).unwrap(),
    )
}

#[test]
fn detect_and_status_report_malformed_record_to_stderr_and_exit_two() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    let record_path = UserPathKind::XdgOrAppData {
        unix: "vlie/agent-setup.json",
        windows: "vlie/agent-setup.json",
    }
    .resolve(&host.env)
    .unwrap();
    std::fs::create_dir_all(record_path.parent().unwrap()).unwrap();
    std::fs::write(&record_path, "{broken json").unwrap();

    let (detect_code, _, detect_err) = run_cmd(&AgentCommand::Detect, &host);
    assert_eq!(detect_code, REFUSED);
    assert!(
        detect_err.contains(&record_path.display().to_string()),
        "detect stderr: {detect_err}"
    );

    let status_cmd = AgentCommand::Status {
        target: AgentTarget {
            agent: None,
            scope: None,
        },
    };
    let (status_code, _, status_err) = run_cmd(&status_cmd, &host);
    assert_eq!(status_code, REFUSED);
    assert!(
        status_err.contains(&record_path.display().to_string()),
        "status stderr: {status_err}"
    );
}

#[test]
fn partial_plan_error_is_reported_once_during_apply() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    std::fs::create_dir_all(&host.project_root).unwrap();

    // Corrupt cursor's user MCP config while leaving zed valid.
    let cursor = agents::find("cursor").unwrap();
    let cursor_mcp = cursor
        .mcp_config_path(Scope::User, &host.env, Some(&host.project_root))
        .unwrap();
    std::fs::create_dir_all(cursor_mcp.parent().unwrap()).unwrap();
    std::fs::write(&cursor_mcp, "{invalid json").unwrap();

    let zed_dir = host.env.home.as_ref().unwrap().join(".config/zed");
    std::fs::create_dir_all(&zed_dir).unwrap();

    let setup = AgentCommand::Setup {
        target: AgentTarget {
            agent: None,
            scope: Some(AgentScope::User),
        },
        skills_only: false,
        mcp_only: true,
        hooks: false,
        apply: AgentApply {
            dry_run: false,
            yes: true,
        },
    };
    let (code, stdout, stderr) = run_cmd(&setup, &host);
    assert_eq!(code, REFUSED);
    assert!(
        stdout.contains("Applied 1 of 1."),
        "expected valid agent to be applied:\n{stdout}"
    );
    let needle = cursor_mcp.display().to_string();
    assert_eq!(
        stderr.matches(&needle).count(),
        1,
        "expected planning error once in stderr:\n{stderr}"
    );
}

#[test]
fn write_failure_surfaces_underlying_io_cause_on_stderr() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    std::fs::create_dir_all(&host.project_root).unwrap();

    // Place a regular file where cursor's skills directory must be created.
    let cursor = agents::find("cursor").unwrap();
    let skills_path = cursor
        .skills_dir(Scope::User, &host.env, Some(&host.project_root))
        .unwrap();
    std::fs::create_dir_all(skills_path.parent().unwrap()).unwrap();
    std::fs::write(&skills_path, "not a directory\n").unwrap();

    let setup = AgentCommand::Setup {
        target: AgentTarget {
            agent: Some("cursor".to_owned()),
            scope: Some(AgentScope::User),
        },
        skills_only: true,
        mcp_only: false,
        hooks: false,
        apply: AgentApply {
            dry_run: false,
            yes: true,
        },
    };
    let (code, _, stderr) = run_cmd(&setup, &host);
    assert_eq!(code, REFUSED);
    assert!(
        stderr.contains("skills root path is not a directory")
            || stderr.contains("Not a directory"),
        "expected underlying I/O cause in stderr:\n{stderr}"
    );
}

#[test]
fn malformed_and_non_array_hook_files_report_path_and_occupied_script_fails() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    std::fs::create_dir_all(&host.project_root).unwrap();

    // 1. Malformed cursor hooks.json includes the file path in stderr.
    let cursor_hooks = host.env.home.as_ref().unwrap().join(".cursor/hooks.json");
    std::fs::create_dir_all(cursor_hooks.parent().unwrap()).unwrap();
    std::fs::write(&cursor_hooks, "{broken jsonc").unwrap();
    let setup_cursor = AgentCommand::Setup {
        target: AgentTarget {
            agent: Some("cursor".to_owned()),
            scope: Some(AgentScope::User),
        },
        skills_only: true,
        mcp_only: false,
        hooks: true,
        apply: AgentApply {
            dry_run: true,
            yes: true,
        },
    };
    let (code, _, stderr) = run_cmd(&setup_cursor, &host);
    assert_eq!(code, REFUSED);
    assert!(
        stderr.contains(&cursor_hooks.display().to_string()),
        "expected hook path in stderr:\n{stderr}"
    );

    // 2. Non-array hook event reports the array requirement.
    std::fs::write(&cursor_hooks, "{\"hooks\":{\"postToolUse\":42}}\n").unwrap();
    let (code, _, stderr) = run_cmd(&setup_cursor, &host);
    assert_eq!(code, REFUSED);
    assert!(
        stderr.contains("hook event must contain an array"),
        "expected non-array hook error:\n{stderr}"
    );

    // 3. Existing script at cline's PostToolUse path refuses to overwrite.
    let cline_hook = host
        .env
        .home
        .as_ref()
        .unwrap()
        .join(".cline/hooks/PostToolUse");
    std::fs::create_dir_all(cline_hook.parent().unwrap()).unwrap();
    std::fs::write(&cline_hook, "#!/bin/sh\necho custom\n").unwrap();
    let setup_cline = AgentCommand::Setup {
        target: AgentTarget {
            agent: Some("cline".to_owned()),
            scope: Some(AgentScope::User),
        },
        skills_only: true,
        mcp_only: false,
        hooks: true,
        apply: AgentApply {
            dry_run: true,
            yes: true,
        },
    };
    let (code, _, stderr) = run_cmd(&setup_cline, &host);
    assert_eq!(code, REFUSED);
    assert!(
        stderr.contains("an existing hook script occupies this path"),
        "expected occupied hook script error:\n{stderr}"
    );
}

#[test]
fn backup_created_between_preview_and_apply_emits_warning_and_keeps_backup() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    std::fs::create_dir_all(&host.project_root).unwrap();

    let cursor = agents::find("cursor").unwrap();
    let cursor_mcp = cursor
        .mcp_config_path(Scope::User, &host.env, Some(&host.project_root))
        .unwrap();
    std::fs::create_dir_all(cursor_mcp.parent().unwrap()).unwrap();
    std::fs::write(&cursor_mcp, "{\n  \"mcpServers\": {}\n}\n").unwrap();

    struct PreviewOutput {
        bytes: Vec<u8>,
        backup: Option<PathBuf>,
    }

    impl std::io::Write for PreviewOutput {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.bytes.write(bytes)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            // The command flushes the approved preview before reading the
            // confirmation. A competing backup appears during that window.
            if let Some(path) = self.backup.take() {
                std::fs::write(path, "competing backup\n")?;
            }
            Ok(())
        }
    }

    let bak = vlie_agent_setup::patch::backup_path(&cursor_mcp);
    let mut output = PreviewOutput {
        bytes: Vec::new(),
        backup: Some(bak.clone()),
    };
    let mut input = Cursor::new(b"y\n".to_vec());
    let mut errors = Vec::new();
    let code = run(
        &AgentCommand::Setup {
            target: AgentTarget {
                agent: Some("cursor".to_owned()),
                scope: Some(AgentScope::User),
            },
            skills_only: false,
            mcp_only: true,
            hooks: false,
            apply: AgentApply {
                dry_run: false,
                yes: false,
            },
        },
        &host,
        &mut Console {
            input: &mut input,
            interactive: true,
            output: &mut output,
            errors: &mut errors,
        },
    );
    assert_eq!(code, 0);
    let stdout = String::from_utf8(output.bytes).unwrap();
    assert!(stdout.contains("Applied 1 of 1."), "{stdout}");
    let warnings = String::from_utf8(errors).unwrap();
    assert!(
        warnings.contains("a backup appeared since the preview and was kept"),
        "expected competing-backup warning, got: {warnings}"
    );
    assert_eq!(std::fs::read_to_string(&bak).unwrap(), "competing backup\n");
}

#[test]
fn hook_subcommand_is_refused_by_agent_setup_runner() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    let (code, _, _) = run_cmd(
        &AgentCommand::Hook {
            timeout_ms: 2000,
            agent: None,
        },
        &host,
    );
    assert_eq!(code, REFUSED);
}

#[test]
fn daemon_target_parses_flags_env_vars_and_disable_overrides() {
    let temp = tempfile::tempdir().unwrap();
    let project_root = temp.path().join("project");
    let cursor = vlie_agent_setup::agents::find("cursor").unwrap();
    let shape = cursor.mcp_target(Scope::User).unwrap().entry_shape;

    let addressed = json!({
        "command": "vlie",
        "args": ["mcp", "--daemon-addr=127.0.0.1:9999", "--token-file", "tok.txt"]
    });
    match EntryDaemon::from_entry(shape, &project_root, &addressed) {
        EntryDaemon::Addressed {
            address,
            token_file,
            env_token,
        } => {
            assert_eq!(address, "127.0.0.1:9999");
            assert_eq!(token_file, Some(project_root.join("tok.txt")));
            assert_eq!(env_token, None);
        }
        _ => panic!("expected Addressed daemon target"),
    }

    let disabled_flag = json!({
        "command": "vlie",
        "args": ["mcp", "--no-daemon"]
    });
    assert!(matches!(
        EntryDaemon::from_entry(shape, &project_root, &disabled_flag),
        EntryDaemon::Disabled
    ));

    let disabled_env = json!({
        "command": "vlie",
        "args": ["mcp"],
        "env": { "VLIE_DAEMON_ENABLED": "false" }
    });
    assert!(matches!(
        EntryDaemon::from_entry(shape, &project_root, &disabled_env),
        EntryDaemon::Disabled
    ));
}
