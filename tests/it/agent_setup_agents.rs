// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Golden, path-resolution, and detection tests for the 15 table-driven
//! coding agent adapters (`REQ-6225`).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use serde_json::json;
use vlie::agent_setup::agents::AGENTS;
use vlie::agent_setup::agents::AdapterError;
use vlie::agent_setup::agents::HostEnv;
use vlie::agent_setup::agents::McpServerSpec;
use vlie::agent_setup::agents::Scope;
use vlie::agent_setup::agents::TargetOs;
use vlie::agent_setup::agents::detect_all;
use vlie::agent_setup::agents::find;
use vlie::agent_setup::patch::ApplyMode;
use vlie::agent_setup::patch::backup_path;

struct AgentGolden {
    agent_id: &'static str,
    scope: Scope,
    before: &'static str,
    after: &'static str,
}

const GOLDENS: &[AgentGolden] = &[
    AgentGolden {
        agent_id: "claude-code",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/claude-code.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/claude-code.after.json"),
    },
    AgentGolden {
        agent_id: "codex",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/codex.before.toml"),
        after: include_str!("../fixtures/agent_setup_agents/codex.after.toml"),
    },
    AgentGolden {
        agent_id: "cursor",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/cursor.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/cursor.after.json"),
    },
    AgentGolden {
        agent_id: "copilot",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/copilot.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/copilot.after.json"),
    },
    AgentGolden {
        agent_id: "copilot",
        scope: Scope::Project,
        before: include_str!("../fixtures/agent_setup_agents/copilot-project.before.jsonc"),
        after: include_str!("../fixtures/agent_setup_agents/copilot-project.after.jsonc"),
    },
    AgentGolden {
        agent_id: "antigravity",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/antigravity.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/antigravity.after.json"),
    },
    AgentGolden {
        agent_id: "windsurf",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/windsurf.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/windsurf.after.json"),
    },
    AgentGolden {
        agent_id: "cline",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/cline.before.jsonc"),
        after: include_str!("../fixtures/agent_setup_agents/cline.after.jsonc"),
    },
    AgentGolden {
        agent_id: "opencode",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/opencode.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/opencode.after.json"),
    },
    AgentGolden {
        agent_id: "amp",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/amp.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/amp.after.json"),
    },
    AgentGolden {
        agent_id: "zed",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/zed.before.jsonc"),
        after: include_str!("../fixtures/agent_setup_agents/zed.after.jsonc"),
    },
    AgentGolden {
        agent_id: "pi",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/pi.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/pi.after.json"),
    },
    AgentGolden {
        agent_id: "continue",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/continue.before.yaml"),
        after: include_str!("../fixtures/agent_setup_agents/continue.after.yaml"),
    },
    AgentGolden {
        agent_id: "aider",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/aider.before.yaml"),
        after: include_str!("../fixtures/agent_setup_agents/aider.after.yaml"),
    },
    AgentGolden {
        agent_id: "goose",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/goose.before.yaml"),
        after: include_str!("../fixtures/agent_setup_agents/goose.after.yaml"),
    },
    AgentGolden {
        agent_id: "kiro",
        scope: Scope::User,
        before: include_str!("../fixtures/agent_setup_agents/kiro.before.json"),
        after: include_str!("../fixtures/agent_setup_agents/kiro.after.json"),
    },
];

#[test]
fn golden_patch_idempotency_and_unpatch_roundtrip_for_all_15_agents() {
    assert_eq!(AGENTS.len(), 15, "expected exactly 15 supported agents");

    let table_ids: BTreeSet<&str> = AGENTS.iter().map(|a| a.id).collect();
    assert_eq!(table_ids.len(), 15, "agent IDs must be unique");

    let covered_ids: BTreeSet<&str> = GOLDENS
        .iter()
        .filter(|g| g.scope == Scope::User)
        .map(|g| g.agent_id)
        .collect();
    assert_eq!(
        covered_ids, table_ids,
        "every row in AGENTS must have a golden fixture"
    );

    let spec = McpServerSpec::default_vlie();

    for case in GOLDENS {
        let adapter = find(case.agent_id).expect("golden agent must exist in AGENTS");
        assert_eq!(
            find(&case.agent_id.to_ascii_uppercase()),
            Some(adapter),
            "find() should match ASCII case-insensitively"
        );

        let expected_entry = adapter.render_mcp_entry(case.scope, &spec).unwrap();

        let patched = adapter
            .patch_mcp_doc(case.scope, case.before, &spec)
            .unwrap();
        assert!(
            patched.changed,
            "agent {} ({:?}) should report changed on first patch",
            case.agent_id, case.scope
        );
        assert!(
            !patched.diff.is_empty(),
            "agent {} ({:?}) should emit a non-empty unified diff",
            case.agent_id,
            case.scope
        );
        assert_eq!(
            patched.content, case.after,
            "golden snapshot mismatch for {} ({:?})",
            case.agent_id, case.scope
        );
        assert_eq!(
            adapter.read_mcp_doc(case.scope, &patched.content).unwrap(),
            Some(expected_entry),
            "read_mcp_doc mismatch for {} ({:?})",
            case.agent_id,
            case.scope
        );

        // Patching twice gives a zero diff.
        let second = adapter
            .patch_mcp_doc(case.scope, &patched.content, &spec)
            .unwrap();
        assert!(
            !second.changed,
            "agent {} ({:?}) must be idempotent on second patch",
            case.agent_id, case.scope
        );
        assert!(
            second.diff.is_empty(),
            "agent {} ({:?}) must yield an empty diff on second patch",
            case.agent_id,
            case.scope
        );
        assert_eq!(second.content, patched.content);

        // Unpatching restores the original bytes verbatim.
        let unpatched = adapter
            .unpatch_mcp_doc(case.scope, &patched.content)
            .unwrap();
        assert!(
            unpatched.changed,
            "agent {} ({:?}) should report changed on unpatch",
            case.agent_id, case.scope
        );
        assert_eq!(
            unpatched.content, case.before,
            "unpatch round-trip mismatch for {} ({:?})",
            case.agent_id, case.scope
        );
        assert_eq!(
            adapter
                .read_mcp_doc(case.scope, &unpatched.content)
                .unwrap(),
            None
        );
    }
}

#[test]
fn disk_patch_and_unpatch_roundtrip_through_adapter_and_patcher() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let env = HostEnv::new(TargetOs::Linux, home.path(), Vec::new());
    let spec = McpServerSpec::default_vlie();

    for case in GOLDENS {
        let adapter = find(case.agent_id).unwrap();
        let path = adapter
            .mcp_config_path(case.scope, &env, Some(project.path()))
            .unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, case.before).unwrap();

        let dry = adapter
            .patch_mcp(
                case.scope,
                &env,
                Some(project.path()),
                &spec,
                ApplyMode::DryRun,
            )
            .unwrap();
        assert!(dry.changed, "case {} ({:?})", case.agent_id, case.scope);
        assert!(!dry.diff.is_empty());
        assert!(dry.backup_created.is_none());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), case.before);

        let applied = adapter
            .patch_mcp(
                case.scope,
                &env,
                Some(project.path()),
                &spec,
                ApplyMode::Write,
            )
            .unwrap();
        assert!(applied.changed);
        assert_eq!(applied.backup_created, Some(backup_path(&path)));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), case.after);

        let again = adapter
            .patch_mcp(
                case.scope,
                &env,
                Some(project.path()),
                &spec,
                ApplyMode::Write,
            )
            .unwrap();
        assert!(!again.changed);
        assert!(again.diff.is_empty());

        let removed = adapter
            .unpatch_mcp(case.scope, &env, Some(project.path()), ApplyMode::Write)
            .unwrap();
        assert!(removed.changed);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), case.before);
    }
}

#[test]
fn detection_over_fake_home_and_path() {
    let empty_home = tempfile::tempdir().unwrap();
    let empty_bin = tempfile::tempdir().unwrap();
    let empty_env = HostEnv::new(
        TargetOs::Linux,
        empty_home.path(),
        vec![empty_bin.path().to_path_buf()],
    );
    assert!(
        detect_all(&empty_env).is_empty(),
        "empty fake HOME and PATH must detect zero agents"
    );

    for adapter in AGENTS {
        // 1. Config-path detection in an isolated fake HOME.
        let fake_home = tempfile::tempdir().unwrap();
        let env = HostEnv::new(TargetOs::Linux, fake_home.path(), Vec::new());
        assert!(!adapter.detect(&env), "fresh home for {}", adapter.id);

        let probe_path = adapter.probe.config_paths[0].resolve(&env).unwrap();
        std::fs::create_dir_all(&probe_path).unwrap();
        assert!(
            adapter.detect(&env),
            "agent {} must be detected when {} exists",
            adapter.id,
            probe_path.display()
        );
        assert!(detect_all(&env).contains(&adapter));

        // 2. PATH binary detection in an isolated fake PATH (for agents with CLI binaries).
        if let Some(binary) = adapter.probe.binaries.first() {
            let bin_home = tempfile::tempdir().unwrap();
            let bin_dir = tempfile::tempdir().unwrap();
            let bin_env = HostEnv::new(
                TargetOs::Linux,
                bin_home.path(),
                vec![bin_dir.path().to_path_buf()],
            );
            let bin_path = bin_dir.path().join(binary);
            std::fs::write(&bin_path, "#!/bin/sh\n").unwrap();

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                // Non-executable file on PATH must not trigger detection on Unix.
                std::fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o644))
                    .unwrap();
                assert!(
                    !adapter.detect(&bin_env),
                    "non-executable {} must not detect {}",
                    bin_path.display(),
                    adapter.id
                );
                std::fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }

            assert!(
                adapter.detect(&bin_env),
                "executable {} on PATH must detect {}",
                bin_path.display(),
                adapter.id
            );

            // Windows .exe resolution works regardless of host OS.
            let win_home = tempfile::tempdir().unwrap();
            let win_bin = tempfile::tempdir().unwrap();
            let win_env = HostEnv::new(
                TargetOs::Windows,
                win_home.path(),
                vec![win_bin.path().to_path_buf()],
            );
            std::fs::write(win_bin.path().join(format!("{binary}.exe")), "").unwrap();
            assert!(
                adapter.detect(&win_env),
                "{binary}.exe on Windows PATH must detect {}",
                adapter.id
            );
        }
    }
}

#[test]
fn os_scope_path_resolution_shared_skills_dir_and_error_paths() {
    let linux = HostEnv {
        os: TargetOs::Linux,
        home: Some(PathBuf::from("/home/dev")),
        xdg_config_home: Some(PathBuf::from("/home/dev/.xdg")),
        app_data: None,
        path_dirs: Vec::new(),
    };
    let macos = HostEnv::new(TargetOs::MacOs, "/Users/dev", Vec::new());
    let windows = HostEnv {
        os: TargetOs::Windows,
        home: Some(PathBuf::from("C:/Users/dev")),
        xdg_config_home: None,
        app_data: Some(PathBuf::from("C:/Users/dev/AppData/Roaming")),
        path_dirs: Vec::new(),
    };
    let project = Path::new("/work/repo");

    // Cline resolves VS Code globalStorage per OS.
    let cline = find("cline").unwrap();
    assert_eq!(
        cline.mcp_config_path(Scope::User, &linux, None),
        Some(PathBuf::from(
            "/home/dev/.xdg/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
        ))
    );
    assert_eq!(
        cline.mcp_config_path(Scope::User, &macos, None),
        Some(PathBuf::from(
            "/Users/dev/Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
        ))
    );
    assert_eq!(
        cline.mcp_config_path(Scope::User, &windows, None),
        Some(PathBuf::from(
            "C:/Users/dev/AppData/Roaming/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json"
        ))
    );

    // XDG / APPDATA agents honor XDG_CONFIG_HOME on Unix and APPDATA on Windows.
    let goose = find("goose").unwrap();
    assert_eq!(
        goose.mcp_config_path(Scope::User, &linux, None),
        Some(PathBuf::from("/home/dev/.xdg/goose/config.yaml"))
    );
    assert_eq!(
        goose.mcp_config_path(Scope::User, &macos, None),
        Some(PathBuf::from("/Users/dev/.config/goose/config.yaml"))
    );
    assert_eq!(
        goose.mcp_config_path(Scope::User, &windows, None),
        Some(PathBuf::from(
            "C:/Users/dev/AppData/Roaming/Block/goose/config/config.yaml"
        ))
    );

    // Project-scope shared `.agents/skills` deduplication.
    let shared_agents_dir = project.join(".agents").join("skills");
    let expected_shared: BTreeSet<&str> = [
        "codex",
        "antigravity",
        "windsurf",
        "cline",
        "opencode",
        "amp",
        "zed",
        "pi",
        "continue",
        "aider",
        "goose",
        "kiro",
    ]
    .into_iter()
    .collect();
    for adapter in AGENTS {
        let dir = adapter
            .skills_dir(Scope::Project, &linux, Some(project))
            .unwrap();
        if expected_shared.contains(adapter.id) {
            assert_eq!(dir, shared_agents_dir, "agent {}", adapter.id);
        } else {
            assert_ne!(dir, shared_agents_dir, "agent {}", adapter.id);
        }
    }
    assert_eq!(
        find("claude-code")
            .unwrap()
            .skills_dir(Scope::Project, &linux, Some(project)),
        Some(project.join(".claude").join("skills"))
    );
    assert_eq!(
        find("cursor")
            .unwrap()
            .skills_dir(Scope::Project, &linux, Some(project)),
        Some(project.join(".cursor").join("skills"))
    );
    assert_eq!(
        find("copilot")
            .unwrap()
            .skills_dir(Scope::Project, &linux, Some(project)),
        Some(project.join(".github").join("skills"))
    );

    // UnsupportedScope, MissingHome, and MissingProjectRoot error contracts.
    let spec = McpServerSpec::default_vlie();
    for id in ["antigravity", "cline", "goose"] {
        let adapter = find(id).unwrap();
        assert!(adapter.mcp_target(Scope::Project).is_none());
        assert!(
            adapter
                .mcp_config_path(Scope::Project, &linux, Some(project))
                .is_none()
        );
        assert!(matches!(
            adapter.patch_mcp(
                Scope::Project,
                &linux,
                Some(project),
                &spec,
                ApplyMode::DryRun
            ),
            Err(AdapterError::UnsupportedScope {
                scope: Scope::Project,
                ..
            })
        ));
    }

    let no_home = HostEnv {
        os: TargetOs::Linux,
        home: None,
        xdg_config_home: None,
        app_data: None,
        path_dirs: Vec::new(),
    };
    let cursor = find("cursor").unwrap();
    assert!(matches!(
        cursor.patch_mcp(Scope::User, &no_home, None, &spec, ApplyMode::DryRun),
        Err(AdapterError::MissingHome {
            agent: "cursor",
            scope: Scope::User,
        })
    ));
    assert!(matches!(
        cursor.patch_mcp(Scope::Project, &linux, None, &spec, ApplyMode::DryRun),
        Err(AdapterError::MissingProjectRoot { agent: "cursor" })
    ));

    // Environment variables map to each agent's schema key (`env`, `environment`, `envs`).
    let mut env_vars = BTreeMap::new();
    env_vars.insert("VLIE_LOG".to_owned(), "debug".to_owned());
    let spec_with_env = McpServerSpec {
        command: "/usr/local/bin/vlie".to_owned(),
        args: vec!["mcp".to_owned()],
        env: env_vars,
    };
    assert_eq!(
        find("cursor")
            .unwrap()
            .render_mcp_entry(Scope::User, &spec_with_env)
            .unwrap(),
        json!({
            "command": "/usr/local/bin/vlie",
            "args": ["mcp"],
            "env": { "VLIE_LOG": "debug" }
        })
    );
    assert_eq!(
        find("opencode")
            .unwrap()
            .render_mcp_entry(Scope::User, &spec_with_env)
            .unwrap(),
        json!({
            "type": "local",
            "command": ["/usr/local/bin/vlie", "mcp"],
            "environment": { "VLIE_LOG": "debug" }
        })
    );
    assert_eq!(
        find("goose")
            .unwrap()
            .render_mcp_entry(Scope::User, &spec_with_env)
            .unwrap(),
        json!({
            "name": "vlie",
            "type": "stdio",
            "enabled": true,
            "cmd": "/usr/local/bin/vlie",
            "args": ["mcp"],
            "envs": { "VLIE_LOG": "debug" }
        })
    );
}
