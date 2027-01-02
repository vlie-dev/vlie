// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::io;
use std::io::Cursor;
use std::path::Path;
use std::path::PathBuf;

use serde_json::json;

use vlie_agent_setup::agents;
use vlie_agent_setup::agents::HostEnv;
use vlie_agent_setup::agents::Scope;
use vlie_agent_setup::agents::TargetOs;
use vlie_agent_setup::agents::UserPathKind;
use vlie_agent_setup::atomic_output::NativeFileOps;
use vlie_agent_setup::cli::AgentApply;
use vlie_agent_setup::cli::AgentCommand;
use vlie_agent_setup::cli::AgentScope;
use vlie_agent_setup::cli::AgentTarget;
use vlie_agent_setup::command::Console;
use vlie_agent_setup::command::DaemonEnv;
use vlie_agent_setup::command::Host;
use vlie_agent_setup::command::run;
use vlie_agent_setup::daemon_target::EntryDaemon;

use super::patch_faults::CompetingWriter;

const REFUSED: i32 = 2;

pub(super) fn test_host(root: &Path) -> Host {
    Host {
        env: HostEnv::new(TargetOs::Linux, root.join("home"), Vec::new()),
        project_root: root.join("project"),
        daemon: DaemonEnv::default(),
        build_id: "agent-setup-test",
    }
}

pub(super) fn run_cmd(command: &AgentCommand, host: &Host) -> (i32, String, String) {
    let mut input = Cursor::new(Vec::new());
    let mut output = Vec::new();
    let mut errors = Vec::new();
    let mut console = Console {
        input: &mut input,
        interactive: false,
        output: &mut output,
        errors: &mut errors,
    };
    let code = run(command, host, &mut console, &NativeFileOps);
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
        &NativeFileOps,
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

#[test]
fn daemon_target_preserves_address_and_token_precedence_over_local_daemon() {
    let shape = vlie_agent_setup::agents::find("cursor")
        .unwrap()
        .mcp_target(Scope::User)
        .unwrap()
        .entry_shape;
    let project = Path::new("workspace");
    let temp = tempfile::tempdir().unwrap();
    let absolute_token = temp.path().join("token");
    let value = json!({
        "command": "vlie",
        "args": ["mcp", "--daemon-addr", "flag", format!("--token-file={}", absolute_token.display())],
        "env": {
            "VLIE_DAEMON_ADDRESS": "primary",
            "VLIE_DAEMON_ADDR": "alias",
            "VLIE_DAEMON_TOKEN_FILE": "relative",
            "VLIE_DAEMON_TOKEN": "raw",
            "VLIE_DAEMON_DIR": "socket",
            "VLIE_NO_DAEMON": "0",
            "VLIE_DAEMON_ENABLED": "true"
        }
    });
    let EntryDaemon::Addressed {
        address,
        token_file,
        env_token,
    } = EntryDaemon::from_entry(shape, project, &value)
    else {
        panic!("expected addressed daemon");
    };
    assert_eq!(address, "flag");
    assert_eq!(token_file, Some(absolute_token));
    assert_eq!(env_token.as_deref(), Some("raw"));

    for (primary, expected) in [
        (Some(""), ""),
        (Some("primary"), "primary"),
        (None, "alias"),
    ] {
        let mut value = json!({
            "command": "vlie",
            "args": ["mcp"],
            "env": {
                "VLIE_DAEMON_ADDR": "alias",
                "VLIE_DAEMON_TOKEN_FILE": "relative",
                "VLIE_DAEMON_TOKEN": ""
            }
        });
        if let Some(primary) = primary {
            value["env"]["VLIE_DAEMON_ADDRESS"] = json!(primary);
        }
        let EntryDaemon::Addressed {
            address,
            token_file,
            env_token,
        } = EntryDaemon::from_entry(shape, project, &value)
        else {
            panic!("expected addressed daemon");
        };
        assert_eq!(address, expected);
        assert_eq!(token_file, Some(project.join("relative")));
        assert_eq!(env_token, None);
    }

    for env in [
        json!({"VLIE_NO_DAEMON": "1", "VLIE_DAEMON_ADDR": "alias"}),
        json!({"VLIE_DAEMON_ENABLED": "0", "VLIE_DAEMON_ADDR": "alias"}),
    ] {
        let value = json!({"command": "vlie", "args": ["mcp"], "env": env});
        assert!(matches!(
            EntryDaemon::from_entry(shape, project, &value),
            EntryDaemon::Disabled
        ));
    }

    for (env, expected) in [
        (json!({}), None),
        (json!({"VLIE_DAEMON_DIR": ""}), None),
        (
            json!({"VLIE_DAEMON_DIR": "socket"}),
            Some(PathBuf::from("socket")),
        ),
    ] {
        let value = json!({"command": "vlie", "args": ["mcp"], "env": env});
        let EntryDaemon::Local { daemon_dir } = EntryDaemon::from_entry(shape, project, &value)
        else {
            panic!("expected local daemon");
        };
        assert_eq!(daemon_dir, expected);
    }
}

#[derive(clap::Parser)]
struct AgentCli {
    #[command(subcommand)]
    command: AgentCommand,
}

#[test]
fn agent_cli_registry_scope_and_setup_part_flags_are_validated() {
    use clap::Parser as _;
    for agent in agents::all() {
        let upper = agent.id.to_ascii_uppercase();
        let parsed = AgentCli::try_parse_from([
            "agent",
            "setup",
            "--agent",
            &upper,
            "--scope",
            "project",
            "--skills-only",
            "--dry-run",
            "-y",
        ])
        .unwrap();
        let AgentCommand::Setup {
            target,
            skills_only,
            mcp_only,
            hooks,
            apply,
        } = parsed.command
        else {
            panic!("expected setup");
        };
        assert_eq!(
            agents::find(target.agent.as_deref().unwrap()).unwrap().id,
            agent.id
        );
        assert_eq!(target.scope, Some(AgentScope::Project));
        assert!(skills_only && !mcp_only && !hooks && apply.dry_run && apply.yes);
    }
    let parsed =
        AgentCli::try_parse_from(["agent", "setup", "--agent", "all", "--mcp-only", "--hooks"])
            .unwrap();
    assert!(
        matches!(parsed.command, AgentCommand::Setup { target: AgentTarget { agent: Some(name), scope: None }, mcp_only: true, hooks: true, skills_only: false, apply: AgentApply { dry_run: false, yes: false } } if name == "all")
    );
    for args in [
        &["agent", "setup", "--skills-only", "--mcp-only"][..],
        &["agent", "status", "--agent", "unknown"],
        &["agent", "setup", "--scope", "system"],
        &["agent", "status", "--force"],
        &["agent", "detect", "--agent", "all"],
        &["agent", "uninstall", "--hooks"],
    ] {
        assert!(AgentCli::try_parse_from(args).is_err(), "{args:?}");
    }
}

#[test]
fn agent_cli_hook_timeout_and_update_force_have_command_local_defaults() {
    use clap::Parser as _;
    let parse = |args: &[&str]| AgentCli::try_parse_from(args).unwrap().command;
    assert!(matches!(
        parse(&["agent", "hook"]),
        AgentCommand::Hook {
            timeout_ms: 2000,
            agent: None
        }
    ));
    assert!(
        matches!(parse(&["agent", "hook", "--timeout-ms", "0", "--agent", "cursor"]), AgentCommand::Hook { timeout_ms: 0, agent: Some(agent) } if agent == "cursor")
    );
    assert!(matches!(
        parse(&["agent", "update", "--force", "-y"]),
        AgentCommand::Update {
            force: true,
            apply: AgentApply {
                dry_run: false,
                yes: true
            },
            ..
        }
    ));
    assert!(matches!(
        parse(&["agent", "update"]),
        AgentCommand::Update { force: false, .. }
    ));
    for args in [
        &["agent", "hook", "--timeout-ms", "18446744073709551616"][..],
        &["agent", "hook", "--timeout-ms", "-1"],
        &["agent", "hook", "--scope", "project"],
        &["agent", "setup", "--force"],
    ] {
        assert!(AgentCli::try_parse_from(args).is_err(), "{args:?}");
    }
}

#[test]
fn daemon_environment_resolves_empty_primary_and_explicit_flag_precedence() {
    use std::ffi::OsString;
    let project = Path::new("workspace");
    let environment = |name: &str| match name {
        "VLIE_DAEMON_ADDRESS" => Some(OsString::new()),
        "VLIE_DAEMON_ADDR" => Some("alias".into()),
        "VLIE_PATH_MAP" => Some("env:target".into()),
        "VLIE_DAEMON_TOKEN_FILE" => Some("env-token".into()),
        "VLIE_DAEMON_TOKEN" => Some("secret".into()),
        _ => None,
    };
    let captured = DaemonEnv::from_environment(project, None, &[], None, environment);
    assert_eq!(captured.address.as_deref(), Some(""));
    assert_eq!(captured.path_map.as_deref(), Some("env:target"));
    assert_eq!(captured.token_file.as_deref(), Some("env-token"));
    assert!(captured.raw_token_present);
    let captured = DaemonEnv::from_environment(
        project,
        Some("explicit"),
        &["a:b".into(), "c:d".into()],
        Some(Path::new("token")),
        environment,
    );
    assert_eq!(captured.address.as_deref(), Some("explicit"));
    assert_eq!(captured.path_map.as_deref(), Some("a:b;c:d"));
    assert_eq!(
        captured.token_file,
        project.join("token").to_str().map(str::to_owned)
    );
    assert_eq!(
        DaemonEnv::from_environment(project, None, &[], None, |_| None),
        DaemonEnv::default()
    );
}

#[cfg(any(unix, windows))]
#[test]
fn daemon_environment_ignores_non_unicode_text_but_detects_a_native_token() {
    use std::ffi::OsString;
    #[cfg(unix)]
    let native = {
        use std::os::unix::ffi::OsStringExt as _;
        OsString::from_vec(vec![0xff])
    };
    #[cfg(windows)]
    let native = {
        use std::os::windows::ffi::OsStringExt as _;
        OsString::from_wide(&[0xd800])
    };
    let project = Path::new("workspace");
    let environment = |name: &str| match name {
        "VLIE_DAEMON_ADDRESS"
        | "VLIE_PATH_MAP"
        | "VLIE_DAEMON_TOKEN_FILE"
        | "VLIE_DAEMON_TOKEN" => Some(native.clone()),
        "VLIE_DAEMON_ADDR" => Some("alias".into()),
        _ => None,
    };
    let configuration = DaemonEnv::from_environment(project, None, &[], None, environment);
    assert_eq!(configuration.address, None);
    assert_eq!(configuration.path_map, None);
    assert_eq!(configuration.token_file, None);
    assert!(configuration.raw_token_present);

    let configuration = DaemonEnv::from_environment(
        project,
        None,
        &[],
        Some(Path::new(&native)),
        |name| match name {
            "VLIE_DAEMON_TOKEN_FILE" => Some("env-token".into()),
            _ => None,
        },
    );
    assert_eq!(configuration.token_file, None);
}

#[test]
fn no_agent_detection_and_setup_use_the_console_contract_without_home_or_path() {
    let host = Host {
        env: HostEnv {
            os: TargetOs::Linux,
            home: None,
            xdg_config_home: None,
            app_data: None,
            path_dirs: vec![],
        },
        project_root: "unused".into(),
        daemon: DaemonEnv::default(),
        build_id: "agent-setup-test",
    };
    assert_eq!(
        run_cmd(&AgentCommand::Detect, &host),
        (0, "No coding agent detected.\n".to_owned(), String::new())
    );
    let setup = |dry_run, yes| AgentCommand::Setup {
        target: AgentTarget {
            agent: None,
            scope: None,
        },
        skills_only: false,
        mcp_only: false,
        hooks: false,
        apply: AgentApply { dry_run, yes },
    };
    for (dry_run, yes, expected) in [(true, false, 0), (false, true, 0), (false, false, REFUSED)] {
        let (code, output, errors) = run_cmd(&setup(dry_run, yes), &host);
        assert_eq!(code, expected);
        assert_eq!(
            output,
            "No coding agent detected. Name one with --agent.\nNothing to change.\n"
        );
        assert_eq!(errors.contains("pass --yes to apply"), expected == REFUSED);
    }
    let mut input = Cursor::new(Vec::new());
    let mut errors = Vec::new();
    struct ClosedOutput;
    impl std::io::Write for ClosedOutput {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut console = Console {
        input: &mut input,
        interactive: false,
        output: &mut ClosedOutput,
        errors: &mut errors,
    };
    assert_eq!(
        run(&AgentCommand::Detect, &host, &mut console, &NativeFileOps),
        REFUSED
    );
}

#[test]
fn named_user_status_without_home_reports_a_refusal_instead_of_missing_installation() {
    let host = Host {
        env: HostEnv {
            os: TargetOs::Linux,
            home: None,
            xdg_config_home: None,
            app_data: None,
            path_dirs: vec![],
        },
        project_root: "unused".into(),
        daemon: DaemonEnv::default(),
        build_id: "agent-setup-test",
    };
    let command = AgentCommand::Status {
        target: AgentTarget {
            agent: Some("cursor".to_owned()),
            scope: Some(AgentScope::User),
        },
    };
    let (code, output, errors) = run_cmd(&command, &host);
    assert_eq!(code, REFUSED);
    assert!(output.is_empty());
    assert!(errors.contains("cursor: the home directory is unset"));
}

#[test]
fn command_entry_refresh_preserves_user_fields_and_removes_raw_token() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = test_host(temp.path());
    host.daemon.address = Some("new-address".into());
    host.daemon.path_map = Some("client:daemon".into());
    host.daemon.token_file = Some("token-path".into());
    let binary = host.project_root.join("bin").join("vlie");
    std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
    std::fs::write(&binary, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = host.project_root.join(".cursor/mcp.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = json!({"mcpServers": {
        "vlie": {
            "command": "bin/vlie",
            "args": ["mcp", "--no-daemon"],
            "enabled": false,
            "tools": ["lookup"],
            "custom": {"untouched": 3},
            "env": {
                "VLIE_DAEMON_ADDRESS": "old-address",
                "VLIE_DAEMON_TOKEN": "private-token",
                "USER_NUMBER": 3
            }
        },
        "other": {"command": "user-tool"}
    }});
    std::fs::write(&path, original.to_string()).unwrap();
    let target = || AgentTarget {
        agent: Some("cursor".into()),
        scope: Some(AgentScope::Project),
    };
    let setup = |dry_run| AgentCommand::Setup {
        target: target(),
        skills_only: false,
        mcp_only: true,
        hooks: false,
        apply: AgentApply { dry_run, yes: true },
    };
    assert!(
        vlie_agent_setup::command::drift_notice(&host)
            .unwrap()
            .contains("MCP entries")
    );
    let (code, preview, _) = run_cmd(&setup(true), &host);
    assert_eq!(code, 0);
    assert!(preview.contains("MCP entry"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        original.to_string()
    );

    let (code, _, errors) = run_cmd(&setup(false), &host);
    assert_eq!(code, 0, "{errors}");
    assert!(errors.contains("skipped backup"));
    assert!(
        !vlie_agent_setup::patch::backup_target(&path)
            .unwrap()
            .exists()
    );
    let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let entry = &after["mcpServers"]["vlie"];
    for field in ["command", "args", "enabled", "tools", "custom"] {
        assert_eq!(entry[field], original["mcpServers"]["vlie"][field]);
    }
    assert_eq!(
        after["mcpServers"]["other"],
        original["mcpServers"]["other"]
    );
    assert_eq!(
        entry["env"],
        json!({
            "VLIE_DAEMON_ADDR": "new-address",
            "VLIE_PATH_MAP": "client:daemon",
            "VLIE_DAEMON_TOKEN_FILE": "token-path",
            "USER_NUMBER": 3
        })
    );
    let record_path = vlie_agent_setup::record::Records::path(&host.env).unwrap();
    // A user-owned entry has no Vlie setup record, even after refresh.
    assert!(!record_path.exists());

    let (code, output, errors) = run_cmd(&AgentCommand::Status { target: target() }, &host);
    assert_eq!(code, 0, "{output}\n{errors}");
    assert!(output.contains(": ok"));
    assert!(output.contains("daemon: disabled"));
    assert_eq!(vlie_agent_setup::command::drift_notice(&host), None);
    assert_eq!(run_cmd(&setup(false), &host).1, "Nothing to change.\n");
}

#[test]
fn command_hook_removal_preserves_other_handlers_in_a_customized_group() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    let target = || AgentTarget {
        agent: Some("claude-code".into()),
        scope: Some(AgentScope::User),
    };
    let setup = AgentCommand::Setup {
        target: target(),
        skills_only: true,
        mcp_only: false,
        hooks: true,
        apply: AgentApply {
            dry_run: false,
            yes: true,
        },
    };
    let (code, _, errors) = run_cmd(&setup, &host);
    assert_eq!(code, 0, "{errors}");
    let path = host
        .env
        .home
        .as_ref()
        .unwrap()
        .join(".claude/settings.json");
    let mut document: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let group = &mut document["hooks"]["PostToolUse"][0];
    let other = json!({"type": "command", "command": "user-tool"});
    group["hooks"].as_array_mut().unwrap().push(other.clone());
    let customized = document.to_string();
    std::fs::write(&path, &customized).unwrap();

    let (code, _, errors) = run_cmd(&setup, &host);
    assert_eq!(code, 0, "{errors}");
    assert!(errors.contains("keeping customized hook"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), customized);
    let status = AgentCommand::Status { target: target() };
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 1);
    assert!(output.contains("post-edit hook"));
    assert!(output.contains("can't start"));

    let uninstall = AgentCommand::Uninstall {
        target: target(),
        apply: AgentApply {
            dry_run: false,
            yes: true,
        },
    };
    let (code, _, errors) = run_cmd(&uninstall, &host);
    assert_eq!(code, 0, "{errors}");
    let remaining: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let groups = remaining["hooks"]["PostToolUse"].as_array().unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0]["hooks"], json!([other]));
}

#[test]
fn command_injected_publication_failure_on_backup_preserves_original_and_record() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    let path = host
        .env
        .home
        .as_ref()
        .unwrap()
        .join(".cursor")
        .join("mcp.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let original = "{\"mcpServers\":{\"other\":{\"command\":\"mine\"}}}\n";
    std::fs::write(&path, original).unwrap();
    let backup = vlie_agent_setup::patch::backup_target(&path).unwrap();
    let adapter = CompetingWriter(RefCell::new(|target: &Path| {
        if target == backup {
            Err(io::Error::other("backup publication refused"))
        } else {
            Ok(())
        }
    }));

    let command = AgentCommand::Setup {
        target: AgentTarget {
            agent: Some("cursor".into()),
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
    let mut input = Cursor::new(Vec::new());
    let mut output = Vec::new();
    let mut errors = Vec::new();
    let mut console = Console {
        input: &mut input,
        interactive: false,
        output: &mut output,
        errors: &mut errors,
    };
    assert_eq!(run(&command, &host, &mut console, &adapter), REFUSED);
    assert!(
        String::from_utf8(errors)
            .unwrap()
            .contains("backup publication refused")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    assert!(!backup.exists());
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );
    let records = vlie_agent_setup::record::Records::path(&host.env).unwrap();
    assert!(!records.exists());
}
