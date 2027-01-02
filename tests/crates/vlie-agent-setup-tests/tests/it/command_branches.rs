// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Isolated command lifecycle, hook shape, planning, and report contracts.

use std::io::Cursor;
use std::path::PathBuf;

use serde_json::Value;
use serde_json::json;
use vlie_agent_setup::atomic_output::NativeFileOps;
use vlie_agent_setup::cli::AgentApply;
use vlie_agent_setup::cli::AgentCommand;
use vlie_agent_setup::cli::AgentScope;
use vlie_agent_setup::cli::AgentTarget;
use vlie_agent_setup::command::Console;
use vlie_agent_setup::command::Host;
use vlie_agent_setup::command::run;

use super::command_contract::run_cmd;
use super::command_contract::test_host;

const REFUSED: i32 = 2;

fn named_target(agent: &str, scope: AgentScope) -> AgentTarget {
    AgentTarget {
        agent: Some(agent.to_owned()),
        scope: Some(scope),
    }
}

fn approved_apply() -> AgentApply {
    AgentApply {
        dry_run: false,
        yes: true,
    }
}

fn setup_mcp_and_hook(agent: &str, scope: AgentScope) -> AgentCommand {
    AgentCommand::Setup {
        target: named_target(agent, scope),
        skills_only: false,
        mcp_only: true,
        hooks: true,
        apply: approved_apply(),
    }
}

fn create_vlie_on_path(host: &mut Host) -> PathBuf {
    let bin = host.project_root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let executable = bin.join("vlie");
    std::fs::write(&executable, "stub").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    host.env.path_dirs.push(bin);
    executable
}

#[test]
fn command_hook_shapes_install_refresh_and_uninstall() {
    // Each adapter's path and entry are independently specified by its native format.
    let json_cases = [
        (
            "claude-code",
            ".claude/settings.json",
            &["hooks", "PostToolUse"][..],
            json!({"matcher":"Edit|Write|MultiEdit|apply_patch|edit|write|edit_file|write_file",
                "hooks":[{"type":"command","command":"vlie agent hook --agent claude-code"}]}),
            Value::Null,
        ),
        (
            "cursor",
            ".cursor/hooks.json",
            &["hooks", "postToolUse"][..],
            json!({"command":"vlie agent hook --agent cursor",
                "matcher":"Edit|Write|MultiEdit|edit_file|write_file"}),
            json!(1),
        ),
        (
            "copilot",
            ".github/hooks/vlie.json",
            &["hooks", "postToolUse"][..],
            json!({"type":"command","matcher":"edit|create|apply_patch|Edit|Write",
                "bash":"vlie agent hook --agent copilot",
                "powershell":"vlie agent hook --agent copilot"}),
            json!(1),
        ),
        (
            "antigravity",
            ".agents/hooks.json",
            &["vlie", "PostToolUse"][..],
            json!({"matcher":"edit_file|write_file",
                "hooks":[{"type":"command","command":"vlie agent hook --agent antigravity"}]}),
            Value::Null,
        ),
        (
            "kiro",
            ".kiro/hooks/vlie.json",
            &["hooks"][..],
            json!({"name":"vlie-check","trigger":"PostToolUse",
                "matcher":"^(edit|write|fs_write|write_file|edit_file|str_replace|create_file|apply_patch|replace_file_content)$",
                "action":{"type":"command","command":"vlie agent hook --agent kiro"}}),
            json!("v1"),
        ),
    ];
    for (agent, relative, key, expected, version) in json_cases {
        let temp = tempfile::tempdir().unwrap();
        let host = test_host(temp.path());
        let path = host.project_root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original_entry = json!({"command":"mine"});
        let mut fixture = json!({"unrelated": true});
        let mut event = &mut fixture;
        for segment in key {
            event = &mut event[*segment];
        }
        *event = json!([original_entry]);
        let original = format!("{}\n", serde_json::to_string_pretty(&fixture).unwrap());
        std::fs::write(&path, &original).unwrap();
        let setup = setup_mcp_and_hook(agent, AgentScope::Project);
        let (code, output, errors) = run_cmd(&setup, &host);
        assert_eq!(code, 0, "{agent}: {errors}");
        assert!(output.contains("post-edit hook"));
        let installed = std::fs::read_to_string(&path).unwrap();
        let after: Value = serde_json::from_str(&installed).unwrap();
        let mut event = &after;
        for segment in key {
            event = &event[*segment];
        }
        assert_eq!(event, &json!([original_entry, expected]), "{agent}");
        assert_eq!(after["version"], version);
        assert_eq!(after["unrelated"], true);
        let backup = vlie_agent_setup::patch::backup_target(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
        assert_eq!(run_cmd(&setup, &host).1, "Nothing to change.\n");
        let (code, output, errors) = run_cmd(
            &AgentCommand::Update {
                target: named_target(agent, AgentScope::Project),
                force: false,
                apply: approved_apply(),
            },
            &host,
        );
        assert_eq!(code, 0, "{agent}: {errors}");
        assert_eq!(output, "Nothing to change.\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), installed);
        let (code, _, errors) = run_cmd(
            &AgentCommand::Uninstall {
                target: named_target(agent, AgentScope::Project),
                apply: approved_apply(),
            },
            &host,
        );
        assert_eq!(code, 0, "{agent}: {errors}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
        assert!(!backup.exists());
    }

    for (agent, relative, marker, launch) in [
        (
            "cline",
            ".clinerules/hooks/PostToolUse",
            "#!/bin/sh",
            "exec vlie agent hook --agent cline",
        ),
        (
            "opencode",
            ".opencode/plugins/vlie-check.js",
            "tool.execute.after",
            r#"spawnSync("vlie", ["agent", "hook"]"#,
        ),
        (
            "pi",
            ".pi/extensions/vlie-check.js",
            "tool_result",
            r#"spawnSync("vlie", ["agent", "hook"]"#,
        ),
        (
            "amp",
            ".amp/plugins/vlie-check.ts",
            "tool.result",
            r#"spawnSync("vlie", ["agent", "hook"]"#,
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let mut host = test_host(temp.path());
        create_vlie_on_path(&mut host);
        let path = host.project_root.join(relative);
        let setup = setup_mcp_and_hook(agent, AgentScope::Project);
        let (code, _, errors) = run_cmd(&setup, &host);
        assert_eq!(code, 0, "{agent}: {errors}");
        assert!(!errors.contains("isn't on PATH"));
        let installed = std::fs::read_to_string(&path).unwrap();
        assert!(installed.contains(marker), "{agent}: {installed}");
        assert!(installed.contains(launch), "{agent}: {installed}");
        #[cfg(unix)]
        if agent == "cline" {
            use std::os::unix::fs::PermissionsExt as _;
            assert_ne!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o100,
                0
            );
        }
        assert_eq!(run_cmd(&setup, &host).1, "Nothing to change.\n");

        // Model the recorded bytes of an earlier installed hook template.
        let old = format!("{installed}\n// previous version\n");
        let records = vlie_agent_setup::record::Records::path(&host.env).unwrap();
        let mut tracked = vlie_agent_setup::record::Records::load(&host.env).unwrap();
        tracked.wrote(&path, Some(&installed), &old, true, false);
        std::fs::write(&path, &old).unwrap();
        std::fs::write(&records, tracked.render().unwrap()).unwrap();
        let (code, output, errors) = run_cmd(
            &AgentCommand::Update {
                target: named_target(agent, AgentScope::Project),
                force: false,
                apply: approved_apply(),
            },
            &host,
        );
        assert_eq!(code, 0, "{agent}: {errors}");
        assert!(output.contains("post-edit hook"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), installed);
        let (code, _, errors) = run_cmd(
            &AgentCommand::Uninstall {
                target: named_target(agent, AgentScope::Project),
                apply: approved_apply(),
            },
            &host,
        );
        assert_eq!(code, 0, "{agent}: {errors}");
        assert!(!path.exists());
        assert!(
            !vlie_agent_setup::patch::backup_target(&path)
                .unwrap()
                .exists()
        );
    }
}

#[test]
fn command_hook_plan_keeps_missing_modified_and_unowned_hooks() {
    let temp = tempfile::tempdir().unwrap();
    let host = test_host(temp.path());
    let setup = setup_mcp_and_hook("pi", AgentScope::User);
    assert_eq!(run_cmd(&setup, &host).0, 0);
    let path = host
        .env
        .home
        .as_ref()
        .unwrap()
        .join(".pi/agent/extensions/vlie-check.js");
    std::fs::remove_file(&path).unwrap();
    let (code, output, errors) = run_cmd(&setup, &host);
    assert_eq!(code, 0);
    assert_eq!(output, "Nothing to change.\n");
    assert!(errors.contains("keeping modified or missing hook"));
    assert!(!path.exists());

    std::fs::write(&path, "// user replacement").unwrap();
    let update = AgentCommand::Update {
        target: named_target("pi", AgentScope::User),
        force: true,
        apply: approved_apply(),
    };
    let (code, _, errors) = run_cmd(&update, &host);
    assert_eq!(code, 0);
    assert!(errors.contains("keeping modified or missing hook"));
    let uninstall = AgentCommand::Uninstall {
        target: named_target("pi", AgentScope::User),
        apply: approved_apply(),
    };
    let (code, _, errors) = run_cmd(&uninstall, &host);
    assert_eq!(code, 0);
    assert!(errors.contains("keeping hook with unverified ownership"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "// user replacement"
    );

    let cursor = host.project_root.join(".cursor/hooks.json");
    std::fs::create_dir_all(cursor.parent().unwrap()).unwrap();
    let original = json!({"version":1,"hooks":{"postToolUse":[{
        "command":"vlie agent hook --agent cursor",
        "matcher":"Edit|Write|MultiEdit|edit_file|write_file"
    }]}})
    .to_string();
    std::fs::write(&cursor, &original).unwrap();
    assert_eq!(
        run_cmd(&setup_mcp_and_hook("cursor", AgentScope::Project), &host).0,
        0
    );
    let (code, _, errors) = run_cmd(
        &AgentCommand::Uninstall {
            target: named_target("cursor", AgentScope::Project),
            apply: approved_apply(),
        },
        &host,
    );
    assert_eq!(code, 0);
    assert!(errors.contains("keeping hook with unverified ownership"));
    assert_eq!(std::fs::read_to_string(&cursor).unwrap(), original);
    let (code, _, errors) = run_cmd(&setup_mcp_and_hook("zed", AgentScope::Project), &host);
    assert_eq!(code, 0);
    assert!(errors.contains("post-edit hooks are unavailable in this scope"));
}

#[test]
fn command_confirmation_accepts_only_yes_and_warns_about_missing_executable() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = test_host(temp.path());
    let setup = AgentCommand::Setup {
        target: named_target("cursor", AgentScope::User),
        skills_only: false,
        mcp_only: true,
        hooks: false,
        apply: AgentApply {
            dry_run: false,
            yes: false,
        },
    };
    let path = host.env.home.as_ref().unwrap().join(".cursor/mcp.json");
    let run_terminal = |answer: &str, host: &Host| {
        let mut input = Cursor::new(answer.as_bytes());
        let mut output = Vec::new();
        let mut errors = Vec::new();
        let mut console = Console {
            input: &mut input,
            interactive: true,
            output: &mut output,
            errors: &mut errors,
        };
        let code = run(&setup, host, &mut console, &NativeFileOps);
        (
            code,
            String::from_utf8(output).unwrap(),
            String::from_utf8(errors).unwrap(),
        )
    };
    for answer in ["", "n\n", "no\n", "yes please\n"] {
        let (code, output, errors) = run_terminal(answer, &host);
        assert_eq!(code, REFUSED, "{answer:?}");
        assert!(output.contains("Summary: "));
        assert!(errors.contains("Apply these changes? [y/N]"));
        assert!(errors.contains("nothing was changed"));
        assert!(!path.exists());
    }
    let (code, output, errors) = run_terminal(" YeS \n", &host);
    assert_eq!(code, 0);
    assert!(output.contains("Applied 1 of 1."));
    assert!(errors.contains("isn't on PATH"));
    assert!(path.exists());
    let (code, output, errors) = run_terminal("n\n", &host);
    assert_eq!(code, 0);
    assert_eq!(output, "Nothing to change.\n");
    assert!(!errors.contains("Apply these changes?"));
    create_vlie_on_path(&mut host);
    let uninstall = AgentCommand::Uninstall {
        target: named_target("cursor", AgentScope::User),
        apply: approved_apply(),
    };
    assert_eq!(run_cmd(&uninstall, &host).0, 0);
    let (code, _, errors) = run_terminal("y\n", &host);
    assert_eq!(code, 0);
    assert!(!errors.contains("isn't on PATH"));
    assert!(path.exists());
}

#[test]
fn command_update_and_named_uninstall_observe_shared_skills_and_mcp_ownership() {
    use vlie_agent_setup::skills;

    let temp = tempfile::tempdir().unwrap();
    let mut host = test_host(temp.path());
    create_vlie_on_path(&mut host);
    let skill_dir = host.project_root.join(".agents/skills");
    let skill = skill_dir.join("vlie-cli/SKILL.md");
    let config = host.project_root.join(".codex/config.toml");

    // Updates and uninstall must not introduce absent configurations.
    for command in [
        AgentCommand::Update {
            target: named_target("codex", AgentScope::Project),
            force: false,
            apply: approved_apply(),
        },
        AgentCommand::Uninstall {
            target: named_target("codex", AgentScope::Project),
            apply: approved_apply(),
        },
    ] {
        let (code, output, _) = run_cmd(&command, &host);
        assert_eq!(code, 0);
        assert_eq!(output, "Nothing to change.\n");
    }
    assert!(!skill_dir.exists());
    assert!(!config.exists());

    for agent in ["codex", "kiro"] {
        let command = AgentCommand::Setup {
            target: named_target(agent, AgentScope::Project),
            skills_only: false,
            mcp_only: false,
            hooks: false,
            apply: approved_apply(),
        };
        let (code, _, errors) = run_cmd(&command, &host);
        assert_eq!(code, 0, "{agent}: {errors}");
    }
    let manifest = || skills::read_manifest(&skill_dir).unwrap().unwrap();
    assert_eq!(
        manifest()
            .agents
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["codex", "kiro"]
    );
    let shipped = std::fs::read(&skill).unwrap();
    let original_config = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&skill, "edited").unwrap();
    std::fs::write(
        &config,
        original_config.replace("\"vlie\"", "\"/gone/vlie\""),
    )
    .unwrap();

    let update = |force, dry_run| AgentCommand::Update {
        target: named_target("codex", AgentScope::Project),
        force,
        apply: AgentApply { dry_run, yes: true },
    };
    let (code, _, errors) = run_cmd(&update(false, false), &host);
    assert_eq!(code, 0, "{errors}");
    assert!(errors.contains("modified locally"));
    assert_eq!(std::fs::read(&skill).unwrap(), b"edited");
    let refreshed = std::fs::read_to_string(&config).unwrap();
    assert!(refreshed.contains("command = \"vlie\""));
    assert!(!refreshed.contains("/gone/vlie"));
    let (code, preview, _) = run_cmd(&update(true, true), &host);
    assert_eq!(code, 0);
    assert!(preview.contains("-edited"));
    assert_eq!(std::fs::read(&skill).unwrap(), b"edited");
    assert_eq!(run_cmd(&update(true, false), &host).0, 0);
    assert_eq!(std::fs::read(&skill).unwrap(), shipped);

    let uninstall = |agent| AgentCommand::Uninstall {
        target: named_target(agent, AgentScope::Project),
        apply: approved_apply(),
    };
    let (code, _, errors) = run_cmd(&uninstall("codex"), &host);
    assert_eq!(code, 0, "{errors}");
    assert!(errors.contains("skills stay, set up for kiro too"));
    assert_eq!(
        manifest()
            .agents
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["kiro"]
    );
    assert_eq!(std::fs::read(&skill).unwrap(), shipped);
    assert!(
        !std::fs::read_to_string(&config)
            .unwrap()
            .contains("[mcp_servers.vlie]")
    );
    assert_eq!(run_cmd(&uninstall("amp"), &host).1, "Nothing to change.\n");
    assert!(skill.is_file());
    assert_eq!(run_cmd(&uninstall("kiro"), &host).0, 0);
    assert!(!skill.exists());
    assert!(skills::read_manifest(&skill_dir).unwrap().is_none());
    assert!(skill_dir.join(skills::LOCK_FILE_NAME).exists());
}

#[test]
fn command_detect_status_and_drift_cover_entry_hook_and_skill_states() {
    use vlie_agent_setup::command::drift_notice;
    use vlie_agent_setup::skills;

    let temp = tempfile::tempdir().unwrap();
    let mut host = test_host(temp.path());
    let executable = create_vlie_on_path(&mut host);
    let home = host.env.home.as_ref().unwrap();
    let cursor = home.join(".cursor");
    let config = cursor.join("mcp.json");
    let hook = cursor.join("hooks.json");
    let skill_dir = cursor.join("skills");
    let skill = skill_dir.join("vlie-cli/SKILL.md");
    let setup = setup_mcp_and_hook("cursor", AgentScope::User);
    assert_eq!(run_cmd(&setup, &host).0, 0);
    let normal = |command: &str, mode: &str| {
        json!({"mcpServers":{"vlie":{
            "command": command, "args":[mode, "--no-daemon"]
        }}})
        .to_string()
    };
    std::fs::write(&config, normal("vlie", "mcp")).unwrap();
    let embedded = skills::embedded_bundle();
    skills::install_bundle(&skill_dir, &embedded).unwrap();

    let status = AgentCommand::Status {
        target: named_target("cursor", AgentScope::User),
    };
    let detect = AgentCommand::Detect;
    std::fs::create_dir_all(home.join(".config/goose")).unwrap();
    // An unreadable sibling is skipped by drift reporting but remains visible in detection.
    std::fs::write(home.join(".claude.json"), "{ broken").unwrap();
    let (code, output, errors) = run_cmd(&status, &host);
    assert_eq!(code, 0, "{errors}");
    assert!(output.contains("daemon: disabled"));
    assert!(output.contains(": ok"));
    assert!(output.contains(": installed"));
    assert!(output.contains("current (v"));
    let (code, output, _) = run_cmd(&detect, &host);
    assert_eq!(code, 0);
    assert!(output.contains("cursor (Cursor)"));
    assert!(output.contains("user: MCP entry current, skills current, post-edit hook installed"));
    assert!(output.contains("project: MCP entry missing, skills missing, post-edit hook missing"));
    assert!(output.contains("goose (Goose)"));
    assert!(output.contains(
        "project: MCP entry not supported, skills missing, post-edit hook not supported"
    ));
    assert!(output.contains("user: MCP entry unreadable"));
    assert_eq!(drift_notice(&host), None);

    let broken = normal("/gone/vlie", "mcp");
    std::fs::write(&config, broken).unwrap();
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 1);
    assert!(output.contains("isn't an executable vlie"));
    assert!(run_cmd(&detect, &host).1.contains("MCP entry can't start"));
    std::fs::write(&config, normal("vlie", "legacy")).unwrap();
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 1);
    assert!(output.contains("outdated entry"));
    assert_eq!(
        drift_notice(&host).as_deref(),
        Some("Notice: outdated Vlie MCP entries — run vlie agent update")
    );

    let older = skills::SkillBundle {
        version: "0.0.0",
        files: embedded.files.clone(),
    };
    skills::update_bundle(&skill_dir, &older, false).unwrap();
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 1);
    assert!(output.contains("installed v0.0.0 < binary"));
    assert!(
        run_cmd(&detect, &host)
            .1
            .contains("MCP entry outdated, skills outdated")
    );
    assert_eq!(
        drift_notice(&host).as_deref(),
        Some("Notice: outdated Vlie skills and MCP entries — run vlie agent update")
    );
    std::fs::write(&config, normal("vlie", "mcp")).unwrap();
    assert_eq!(
        drift_notice(&host).as_deref(),
        Some("Notice: outdated Vlie skills — run vlie agent update")
    );

    let newer = skills::SkillBundle {
        version: "9999.0.0",
        files: embedded.files.clone(),
    };
    skills::update_bundle(&skill_dir, &newer, false).unwrap();
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 0);
    assert!(output.contains("newer (installed v9999.0.0"));
    assert!(run_cmd(&detect, &host).1.contains("skills newer"));
    assert_eq!(drift_notice(&host), None);

    let different = skills::SkillBundle {
        version: embedded.version,
        files: vec![skills::EmbeddedSkillFile {
            path: "vlie-cli/SKILL.md",
            contents: "different",
        }],
    };
    skills::update_bundle(&skill_dir, &different, false).unwrap();
    assert!(run_cmd(&status, &host).1.contains("differs from binary"));
    std::fs::write(&skill, "modified").unwrap();
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 1);
    assert!(output.contains("modified (vlie-cli/SKILL.md)"));
    assert!(run_cmd(&detect, &host).1.contains("skills modified"));
    assert_eq!(drift_notice(&host), None);

    // An unavailable executable affects both the entry and the installed hook.
    std::fs::remove_file(executable).unwrap();
    let (code, output, _) = run_cmd(&status, &host);
    assert_eq!(code, 1);
    assert!(output.contains("can't start — install vlie on PATH"));
    create_vlie_on_path(&mut host);

    // Detection reports independent errors while status fails with exit 2.
    std::fs::write(&hook, "{ broken").unwrap();
    std::fs::write(&config, "{ broken").unwrap();
    std::fs::write(skills::manifest_path(&skill_dir), "{ broken").unwrap();
    let (code, output, errors) = run_cmd(&detect, &host);
    assert_eq!(code, 0);
    assert!(output.contains("MCP entry unreadable, skills unreadable, post-edit hook unreadable"));
    assert!(errors.contains("mcp.json"));
    assert!(errors.contains("hooks.json"));
    let (code, _, errors) = run_cmd(&status, &host);
    assert_eq!(code, REFUSED);
    assert!(errors.contains("mcp.json") && errors.contains("hooks.json"));
    assert!(errors.contains(skills::MANIFEST_FILE_NAME));
    assert_eq!(drift_notice(&host), None);
}

#[test]
fn command_status_reports_unreachable_addresses_without_connecting() {
    let temp = tempfile::tempdir().unwrap();
    let mut host = test_host(temp.path());
    create_vlie_on_path(&mut host);
    let path = host.project_root.join(".cursor/mcp.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let status = AgentCommand::Status {
        target: named_target("cursor", AgentScope::Project),
    };
    for (env, expected) in [
        (
            json!({"VLIE_DAEMON_ADDR":"invalid-address"}),
            "daemon: unreachable (invalid-address)",
        ),
        (
            json!({"VLIE_DAEMON_ADDR":"tcp://127.0.0.1:41234",
            "VLIE_DAEMON_TOKEN_FILE":"missing.token"}),
            "token file",
        ),
        (
            json!({"VLIE_DAEMON_ADDR":"tcp://127.0.0.1:41234"}),
            "no token in VLIE_DAEMON_TOKEN_FILE or --token-file",
        ),
    ] {
        let config = json!({"mcpServers":{"vlie":{
            "command":"vlie","args":["mcp"],"env":env
        }}});
        std::fs::write(&path, config.to_string()).unwrap();
        let (code, output, errors) = run_cmd(&status, &host);
        assert_eq!(code, 1, "{output}\n{errors}");
        assert!(output.contains("daemon: unreachable"));
        assert!(output.contains(expected), "{output}");
    }
    #[cfg(unix)]
    let endpoint = {
        use std::os::unix::fs::PermissionsExt as _;
        tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap()
    };
    #[cfg(windows)]
    let endpoint = tempfile::tempdir().unwrap();
    let config = json!({"mcpServers":{"vlie":{
        "command":"vlie","args":["mcp"],"env":{
            "VLIE_DAEMON_DIR": endpoint.path().to_str().unwrap()
        }
    }}});
    std::fs::write(&path, config.to_string()).unwrap();
    let (code, output, errors) = run_cmd(&status, &host);
    assert_eq!(code, 0, "{output}\n{errors}");
    assert!(output.contains("daemon: not running (starts on demand)"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // An existing private run directory must be mode 0700, unlike its ancestor.
        let runtime = endpoint.path().join("vlie");
        std::fs::create_dir(&runtime).unwrap();
        std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (code, output, _) = run_cmd(&status, &host);
        assert_eq!(code, 1, "{output}");
        assert!(output.contains("daemon: unreachable (local)"));
        assert!(output.contains("IPC directory must be user-owned with mode 0700"));
    }
}
