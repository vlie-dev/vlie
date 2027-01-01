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
        before: include_str!("../../../../fixtures/agent_setup_agents/claude-code.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/claude-code.after.json"),
    },
    AgentGolden {
        agent_id: "codex",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/codex.before.toml"),
        after: include_str!("../../../../fixtures/agent_setup_agents/codex.after.toml"),
    },
    AgentGolden {
        agent_id: "cursor",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/cursor.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/cursor.after.json"),
    },
    AgentGolden {
        agent_id: "copilot",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/copilot.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/copilot.after.json"),
    },
    AgentGolden {
        agent_id: "copilot",
        scope: Scope::Project,
        before: include_str!(
            "../../../../fixtures/agent_setup_agents/copilot-project.before.jsonc"
        ),
        after: include_str!("../../../../fixtures/agent_setup_agents/copilot-project.after.jsonc"),
    },
    AgentGolden {
        agent_id: "antigravity",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/antigravity.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/antigravity.after.json"),
    },
    AgentGolden {
        agent_id: "windsurf",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/windsurf.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/windsurf.after.json"),
    },
    AgentGolden {
        agent_id: "cline",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/cline.before.jsonc"),
        after: include_str!("../../../../fixtures/agent_setup_agents/cline.after.jsonc"),
    },
    AgentGolden {
        agent_id: "opencode",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/opencode.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/opencode.after.json"),
    },
    AgentGolden {
        agent_id: "amp",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/amp.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/amp.after.json"),
    },
    AgentGolden {
        agent_id: "zed",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/zed.before.jsonc"),
        after: include_str!("../../../../fixtures/agent_setup_agents/zed.after.jsonc"),
    },
    AgentGolden {
        agent_id: "pi",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/pi.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/pi.after.json"),
    },
    AgentGolden {
        agent_id: "continue",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/continue.before.yaml"),
        after: include_str!("../../../../fixtures/agent_setup_agents/continue.after.yaml"),
    },
    AgentGolden {
        agent_id: "continue",
        scope: Scope::Project,
        before: include_str!(
            "../../../../fixtures/agent_setup_agents/continue-project.before.yaml"
        ),
        after: include_str!("../../../../fixtures/agent_setup_agents/continue-project.after.yaml"),
    },
    AgentGolden {
        agent_id: "aider",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/aider.before.yaml"),
        after: include_str!("../../../../fixtures/agent_setup_agents/aider.after.yaml"),
    },
    AgentGolden {
        agent_id: "goose",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/goose.before.yaml"),
        after: include_str!("../../../../fixtures/agent_setup_agents/goose.after.yaml"),
    },
    AgentGolden {
        agent_id: "kiro",
        scope: Scope::User,
        before: include_str!("../../../../fixtures/agent_setup_agents/kiro.before.json"),
        after: include_str!("../../../../fixtures/agent_setup_agents/kiro.after.json"),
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

    // Creating a brand-new standalone Continue project file populates required
    // `name`, `version`, and `schema` metadata alongside `mcpServers`.
    let continue_adapter = find("continue").unwrap();
    let created = continue_adapter
        .patch_mcp_doc(Scope::Project, "", &spec)
        .unwrap();
    assert!(created.changed);
    assert!(created.content.contains("name: vlie"));
    assert!(created.content.contains("version: 0.0.1"));
    assert!(created.content.contains("schema: v1"));
    assert_eq!(
        continue_adapter
            .read_mcp_doc(Scope::Project, &created.content)
            .unwrap(),
        Some(json!({
            "name": "vlie",
            "command": "vlie",
            "args": ["mcp"]
        }))
    );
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

    // Devin-only installation resolves and patches `$XDG_CONFIG_HOME/devin/mcp_config.json`
    // rather than legacy `~/.codeium/windsurf/mcp_config.json`.
    let devin_home = tempfile::tempdir().unwrap();
    let devin_xdg = devin_home.path().join("xdg");
    let devin_dir = devin_xdg.join("devin");
    std::fs::create_dir_all(&devin_dir).unwrap();
    let devin_env = HostEnv {
        os: TargetOs::Linux,
        home: Some(devin_home.path().to_path_buf()),
        xdg_config_home: Some(devin_xdg),
        app_data: None,
        path_dirs: Vec::new(),
    };
    let windsurf = find("windsurf").unwrap();
    assert!(windsurf.detect(&devin_env));
    let expected_devin_file = devin_dir.join("mcp_config.json");
    assert_eq!(
        windsurf.mcp_config_path(Scope::User, &devin_env, None),
        Some(expected_devin_file.clone())
    );
    let patched = windsurf
        .patch_mcp(Scope::User, &devin_env, None, &spec, ApplyMode::Write)
        .unwrap();
    assert!(patched.changed);
    assert!(expected_devin_file.is_file());
    assert!(
        !devin_home
            .path()
            .join(".codeium/windsurf/mcp_config.json")
            .exists(),
        "Devin-only install must not write legacy Windsurf path"
    );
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

    // Independent expected config probes (including alternate probes) per agent.
    let expected_config_probes: &[(&str, &[&str])] = &[
        ("claude-code", &[".claude", ".claude.json"]),
        ("codex", &[".codex"]),
        ("cursor", &[".cursor"]),
        ("copilot", &[".copilot"]),
        ("antigravity", &[".gemini/antigravity", ".gemini/config"]),
        ("windsurf", &[".codeium/windsurf", ".config/devin"]),
        (
            "cline",
            &[
                ".cline",
                ".config/Code/User/globalStorage/saoudrizwan.claude-dev",
            ],
        ),
        ("opencode", &[".config/opencode"]),
        ("amp", &[".config/amp"]),
        ("zed", &[".config/zed"]),
        ("pi", &[".pi/agent", ".pi"]),
        ("continue", &[".continue"]),
        ("aider", &[".aider", ".aider.conf.yml"]),
        ("goose", &[".config/goose"]),
        ("kiro", &[".kiro"]),
    ];
    assert_eq!(expected_config_probes.len(), AGENTS.len());

    for &(id, rel_paths) in expected_config_probes {
        let adapter = find(id).unwrap();
        for &rel in rel_paths {
            let fake_home = tempfile::tempdir().unwrap();
            let env = HostEnv::new(TargetOs::Linux, fake_home.path(), Vec::new());
            assert!(!adapter.detect(&env), "fresh home for {id}");

            let probe_path = fake_home.path().join(rel);
            std::fs::create_dir_all(&probe_path).unwrap();
            assert!(
                adapter.detect(&env),
                "agent {id} must be detected when {} exists",
                probe_path.display()
            );
            assert!(detect_all(&env).contains(&adapter));
        }
    }

    // Independent expected binary probes (including all aliases and Windows suffixes).
    let expected_binaries: &[(&str, &[&str])] = &[
        ("claude-code", &["claude"]),
        ("codex", &["codex"]),
        ("cursor", &["cursor"]),
        ("copilot", &["copilot"]),
        ("antigravity", &["agy", "antigravity"]),
        ("windsurf", &["windsurf"]),
        ("cline", &[]),
        ("opencode", &["opencode"]),
        ("amp", &["amp"]),
        ("zed", &["zed"]),
        ("pi", &["pi"]),
        ("continue", &["cn"]),
        ("aider", &["aider"]),
        ("goose", &["goose"]),
        ("kiro", &["kiro", "kiro-cli"]),
    ];
    assert_eq!(expected_binaries.len(), AGENTS.len());

    for &(id, binaries) in expected_binaries {
        let adapter = find(id).unwrap();
        for &binary in binaries {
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
                std::fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o644))
                    .unwrap();
                assert!(
                    !adapter.detect(&bin_env),
                    "non-executable {} must not detect {id}",
                    bin_path.display()
                );
                std::fs::set_permissions(&bin_path, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }

            assert!(
                adapter.detect(&bin_env),
                "executable {} on PATH must detect {id}",
                bin_path.display()
            );

            for suffix in [".exe", ".cmd", ".bat"] {
                let win_home = tempfile::tempdir().unwrap();
                let win_bin = tempfile::tempdir().unwrap();
                let win_env = HostEnv::new(
                    TargetOs::Windows,
                    win_home.path(),
                    vec![win_bin.path().to_path_buf()],
                );
                std::fs::write(win_bin.path().join(format!("{binary}{suffix}")), "").unwrap();
                assert!(
                    adapter.detect(&win_env),
                    "{binary}{suffix} on Windows PATH must detect {id}"
                );
            }
        }
    }
}

struct ExpectedPaths {
    id: &'static str,
    linux_default_mcp: &'static str,
    linux_xdg_mcp: &'static str,
    macos_mcp: &'static str,
    windows_default_mcp: &'static str,
    windows_appdata_mcp: &'static str,
    project_mcp: Option<&'static str>,
    linux_default_skills: &'static str,
    linux_xdg_skills: &'static str,
    windows_appdata_skills: &'static str,
    project_skills: &'static str,
}

const EXPECTED_MATRIX: &[ExpectedPaths] = &[
    ExpectedPaths {
        id: "claude-code",
        linux_default_mcp: "/home/dev/.claude.json",
        linux_xdg_mcp: "/home/dev/.claude.json",
        macos_mcp: "/Users/dev/.claude.json",
        windows_default_mcp: "C:/Users/dev/.claude.json",
        windows_appdata_mcp: "C:/Users/dev/.claude.json",
        project_mcp: Some("/work/repo/.mcp.json"),
        linux_default_skills: "/home/dev/.claude/skills",
        linux_xdg_skills: "/home/dev/.claude/skills",
        windows_appdata_skills: "C:/Users/dev/.claude/skills",
        project_skills: "/work/repo/.claude/skills",
    },
    ExpectedPaths {
        id: "codex",
        linux_default_mcp: "/home/dev/.codex/config.toml",
        linux_xdg_mcp: "/home/dev/.codex/config.toml",
        macos_mcp: "/Users/dev/.codex/config.toml",
        windows_default_mcp: "C:/Users/dev/.codex/config.toml",
        windows_appdata_mcp: "C:/Users/dev/.codex/config.toml",
        project_mcp: Some("/work/repo/.codex/config.toml"),
        linux_default_skills: "/home/dev/.agents/skills",
        linux_xdg_skills: "/home/dev/.agents/skills",
        windows_appdata_skills: "C:/Users/dev/.agents/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "cursor",
        linux_default_mcp: "/home/dev/.cursor/mcp.json",
        linux_xdg_mcp: "/home/dev/.cursor/mcp.json",
        macos_mcp: "/Users/dev/.cursor/mcp.json",
        windows_default_mcp: "C:/Users/dev/.cursor/mcp.json",
        windows_appdata_mcp: "C:/Users/dev/.cursor/mcp.json",
        project_mcp: Some("/work/repo/.cursor/mcp.json"),
        linux_default_skills: "/home/dev/.cursor/skills",
        linux_xdg_skills: "/home/dev/.cursor/skills",
        windows_appdata_skills: "C:/Users/dev/.cursor/skills",
        project_skills: "/work/repo/.cursor/skills",
    },
    ExpectedPaths {
        id: "copilot",
        linux_default_mcp: "/home/dev/.copilot/mcp-config.json",
        linux_xdg_mcp: "/home/dev/.copilot/mcp-config.json",
        macos_mcp: "/Users/dev/.copilot/mcp-config.json",
        windows_default_mcp: "C:/Users/dev/.copilot/mcp-config.json",
        windows_appdata_mcp: "C:/Users/dev/.copilot/mcp-config.json",
        project_mcp: Some("/work/repo/.vscode/mcp.json"),
        linux_default_skills: "/home/dev/.copilot/skills",
        linux_xdg_skills: "/home/dev/.copilot/skills",
        windows_appdata_skills: "C:/Users/dev/.copilot/skills",
        project_skills: "/work/repo/.github/skills",
    },
    ExpectedPaths {
        id: "antigravity",
        linux_default_mcp: "/home/dev/.gemini/antigravity/mcp_config.json",
        linux_xdg_mcp: "/home/dev/.gemini/antigravity/mcp_config.json",
        macos_mcp: "/Users/dev/.gemini/antigravity/mcp_config.json",
        windows_default_mcp: "C:/Users/dev/.gemini/antigravity/mcp_config.json",
        windows_appdata_mcp: "C:/Users/dev/.gemini/antigravity/mcp_config.json",
        project_mcp: None,
        linux_default_skills: "/home/dev/.gemini/config/skills",
        linux_xdg_skills: "/home/dev/.gemini/config/skills",
        windows_appdata_skills: "C:/Users/dev/.gemini/config/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "windsurf",
        linux_default_mcp: "/home/dev/.codeium/windsurf/mcp_config.json",
        linux_xdg_mcp: "/home/dev/.codeium/windsurf/mcp_config.json",
        macos_mcp: "/Users/dev/.codeium/windsurf/mcp_config.json",
        windows_default_mcp: "C:/Users/dev/.codeium/windsurf/mcp_config.json",
        windows_appdata_mcp: "C:/Users/dev/.codeium/windsurf/mcp_config.json",
        project_mcp: Some("/work/repo/.devin/mcp_config.json"),
        linux_default_skills: "/home/dev/.codeium/windsurf/skills",
        linux_xdg_skills: "/home/dev/.codeium/windsurf/skills",
        windows_appdata_skills: "C:/Users/dev/.codeium/windsurf/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "cline",
        linux_default_mcp: "/home/dev/.config/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
        linux_xdg_mcp: "/home/dev/.xdg/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
        macos_mcp: "/Users/dev/Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
        windows_default_mcp: "C:/Users/dev/AppData/Roaming/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
        windows_appdata_mcp: "C:/CustomAppData/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
        project_mcp: None,
        linux_default_skills: "/home/dev/.cline/skills",
        linux_xdg_skills: "/home/dev/.cline/skills",
        windows_appdata_skills: "C:/Users/dev/.cline/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "opencode",
        linux_default_mcp: "/home/dev/.config/opencode/opencode.json",
        linux_xdg_mcp: "/home/dev/.xdg/opencode/opencode.json",
        macos_mcp: "/Users/dev/.config/opencode/opencode.json",
        windows_default_mcp: "C:/Users/dev/AppData/Roaming/opencode/opencode.json",
        windows_appdata_mcp: "C:/CustomAppData/opencode/opencode.json",
        project_mcp: Some("/work/repo/opencode.json"),
        linux_default_skills: "/home/dev/.config/opencode/skills",
        linux_xdg_skills: "/home/dev/.xdg/opencode/skills",
        windows_appdata_skills: "C:/CustomAppData/opencode/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "amp",
        linux_default_mcp: "/home/dev/.config/amp/settings.json",
        linux_xdg_mcp: "/home/dev/.xdg/amp/settings.json",
        macos_mcp: "/Users/dev/.config/amp/settings.json",
        windows_default_mcp: "C:/Users/dev/AppData/Roaming/amp/settings.json",
        windows_appdata_mcp: "C:/CustomAppData/amp/settings.json",
        project_mcp: Some("/work/repo/.amp/settings.json"),
        linux_default_skills: "/home/dev/.config/amp/skills",
        linux_xdg_skills: "/home/dev/.xdg/amp/skills",
        windows_appdata_skills: "C:/CustomAppData/amp/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "zed",
        linux_default_mcp: "/home/dev/.config/zed/settings.json",
        linux_xdg_mcp: "/home/dev/.xdg/zed/settings.json",
        macos_mcp: "/Users/dev/.config/zed/settings.json",
        windows_default_mcp: "C:/Users/dev/AppData/Roaming/Zed/settings.json",
        windows_appdata_mcp: "C:/CustomAppData/Zed/settings.json",
        project_mcp: Some("/work/repo/.zed/settings.json"),
        linux_default_skills: "/home/dev/.config/zed/skills",
        linux_xdg_skills: "/home/dev/.xdg/zed/skills",
        windows_appdata_skills: "C:/CustomAppData/Zed/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "pi",
        linux_default_mcp: "/home/dev/.pi/agent/mcp.json",
        linux_xdg_mcp: "/home/dev/.pi/agent/mcp.json",
        macos_mcp: "/Users/dev/.pi/agent/mcp.json",
        windows_default_mcp: "C:/Users/dev/.pi/agent/mcp.json",
        windows_appdata_mcp: "C:/Users/dev/.pi/agent/mcp.json",
        project_mcp: Some("/work/repo/.pi/mcp.json"),
        linux_default_skills: "/home/dev/.pi/agent/skills",
        linux_xdg_skills: "/home/dev/.pi/agent/skills",
        windows_appdata_skills: "C:/Users/dev/.pi/agent/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "continue",
        linux_default_mcp: "/home/dev/.continue/config.yaml",
        linux_xdg_mcp: "/home/dev/.continue/config.yaml",
        macos_mcp: "/Users/dev/.continue/config.yaml",
        windows_default_mcp: "C:/Users/dev/.continue/config.yaml",
        windows_appdata_mcp: "C:/Users/dev/.continue/config.yaml",
        project_mcp: Some("/work/repo/.continue/mcpServers/vlie.yaml"),
        linux_default_skills: "/home/dev/.continue/skills",
        linux_xdg_skills: "/home/dev/.continue/skills",
        windows_appdata_skills: "C:/Users/dev/.continue/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "aider",
        linux_default_mcp: "/home/dev/.aider.conf.yml",
        linux_xdg_mcp: "/home/dev/.aider.conf.yml",
        macos_mcp: "/Users/dev/.aider.conf.yml",
        windows_default_mcp: "C:/Users/dev/.aider.conf.yml",
        windows_appdata_mcp: "C:/Users/dev/.aider.conf.yml",
        project_mcp: Some("/work/repo/.aider.conf.yml"),
        linux_default_skills: "/home/dev/.aider/skills",
        linux_xdg_skills: "/home/dev/.aider/skills",
        windows_appdata_skills: "C:/Users/dev/.aider/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "goose",
        linux_default_mcp: "/home/dev/.config/goose/config.yaml",
        linux_xdg_mcp: "/home/dev/.xdg/goose/config.yaml",
        macos_mcp: "/Users/dev/.config/goose/config.yaml",
        windows_default_mcp: "C:/Users/dev/AppData/Roaming/Block/goose/config/config.yaml",
        windows_appdata_mcp: "C:/CustomAppData/Block/goose/config/config.yaml",
        project_mcp: None,
        linux_default_skills: "/home/dev/.config/goose/skills",
        linux_xdg_skills: "/home/dev/.xdg/goose/skills",
        windows_appdata_skills: "C:/CustomAppData/Block/goose/skills",
        project_skills: "/work/repo/.agents/skills",
    },
    ExpectedPaths {
        id: "kiro",
        linux_default_mcp: "/home/dev/.kiro/settings/mcp.json",
        linux_xdg_mcp: "/home/dev/.kiro/settings/mcp.json",
        macos_mcp: "/Users/dev/.kiro/settings/mcp.json",
        windows_default_mcp: "C:/Users/dev/.kiro/settings/mcp.json",
        windows_appdata_mcp: "C:/Users/dev/.kiro/settings/mcp.json",
        project_mcp: Some("/work/repo/.kiro/settings/mcp.json"),
        linux_default_skills: "/home/dev/.kiro/skills",
        linux_xdg_skills: "/home/dev/.kiro/skills",
        windows_appdata_skills: "C:/Users/dev/.kiro/skills",
        project_skills: "/work/repo/.agents/skills",
    },
];

#[test]
fn os_and_scope_full_matrix_path_resolution_and_shared_skills_dir() {
    assert_eq!(EXPECTED_MATRIX.len(), AGENTS.len());

    let linux_default = HostEnv::new(TargetOs::Linux, "/home/dev", Vec::new());
    let linux_xdg = HostEnv {
        os: TargetOs::Linux,
        home: Some(PathBuf::from("/home/dev")),
        xdg_config_home: Some(PathBuf::from("/home/dev/.xdg")),
        app_data: None,
        path_dirs: Vec::new(),
    };
    let macos = HostEnv::new(TargetOs::MacOs, "/Users/dev", Vec::new());
    let windows_default = HostEnv::new(TargetOs::Windows, "C:/Users/dev", Vec::new());
    let windows_appdata = HostEnv {
        os: TargetOs::Windows,
        home: Some(PathBuf::from("C:/Users/dev")),
        xdg_config_home: None,
        app_data: Some(PathBuf::from("C:/CustomAppData")),
        path_dirs: Vec::new(),
    };
    let project = Path::new("/work/repo");

    for row in EXPECTED_MATRIX {
        let adapter = find(row.id).unwrap();
        assert_eq!(
            adapter.mcp_config_path(Scope::User, &linux_default, None),
            Some(PathBuf::from(row.linux_default_mcp)),
            "linux default user MCP for {}",
            row.id
        );
        assert_eq!(
            adapter.mcp_config_path(Scope::User, &linux_xdg, None),
            Some(PathBuf::from(row.linux_xdg_mcp)),
            "linux XDG user MCP for {}",
            row.id
        );
        assert_eq!(
            adapter.mcp_config_path(Scope::User, &macos, None),
            Some(PathBuf::from(row.macos_mcp)),
            "macOS user MCP for {}",
            row.id
        );
        assert_eq!(
            adapter.mcp_config_path(Scope::User, &windows_default, None),
            Some(PathBuf::from(row.windows_default_mcp)),
            "windows default user MCP for {}",
            row.id
        );
        assert_eq!(
            adapter.mcp_config_path(Scope::User, &windows_appdata, None),
            Some(PathBuf::from(row.windows_appdata_mcp)),
            "windows APPDATA user MCP for {}",
            row.id
        );
        assert_eq!(
            adapter.mcp_config_path(Scope::Project, &linux_default, Some(project)),
            row.project_mcp.map(PathBuf::from),
            "project MCP for {}",
            row.id
        );
        assert_eq!(
            adapter.skills_dir(Scope::User, &linux_default, None),
            Some(PathBuf::from(row.linux_default_skills)),
            "linux default user skills for {}",
            row.id
        );
        assert_eq!(
            adapter.skills_dir(Scope::User, &linux_xdg, None),
            Some(PathBuf::from(row.linux_xdg_skills)),
            "linux XDG user skills for {}",
            row.id
        );
        assert_eq!(
            adapter.skills_dir(Scope::User, &windows_appdata, None),
            Some(PathBuf::from(row.windows_appdata_skills)),
            "windows APPDATA user skills for {}",
            row.id
        );
        assert_eq!(
            adapter.skills_dir(Scope::Project, &linux_default, Some(project)),
            Some(PathBuf::from(row.project_skills)),
            "project skills for {}",
            row.id
        );
    }

    // Shared project-scope `.agents/skills` deduplication count.
    let shared_agents_dir = project.join(".agents").join("skills");
    let shared_count = AGENTS
        .iter()
        .filter(|a| {
            a.skills_dir(Scope::Project, &linux_default, Some(project))
                .as_deref()
                == Some(shared_agents_dir.as_path())
        })
        .count();
    assert_eq!(shared_count, 12);

    // UnsupportedScope, MissingHome, and MissingProjectRoot error contracts.
    let spec = McpServerSpec::default_vlie();
    for id in ["antigravity", "cline", "goose"] {
        let adapter = find(id).unwrap();
        assert!(adapter.mcp_target(Scope::Project).is_none());
        assert!(matches!(
            adapter.patch_mcp(
                Scope::Project,
                &linux_default,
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
        cursor.patch_mcp(
            Scope::Project,
            &linux_default,
            None,
            &spec,
            ApplyMode::DryRun
        ),
        Err(AdapterError::MissingProjectRoot { agent: "cursor" })
    ));

    // Optional `env` renders for every EntryShape variant.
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
        find("copilot")
            .unwrap()
            .render_mcp_entry(Scope::User, &spec_with_env)
            .unwrap(),
        json!({
            "type": "local",
            "command": "/usr/local/bin/vlie",
            "args": ["mcp"],
            "tools": ["*"],
            "env": { "VLIE_LOG": "debug" }
        })
    );
    assert_eq!(
        find("copilot")
            .unwrap()
            .render_mcp_entry(Scope::Project, &spec_with_env)
            .unwrap(),
        json!({
            "type": "stdio",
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
    assert_eq!(
        find("continue")
            .unwrap()
            .render_mcp_entry(Scope::User, &spec_with_env)
            .unwrap(),
        json!({
            "name": "vlie",
            "command": "/usr/local/bin/vlie",
            "args": ["mcp"],
            "env": { "VLIE_LOG": "debug" }
        })
    );
}

#[test]
fn windsurf_prefers_existing_mcp_file_over_xdg_devin_probe_dir() {
    let temp = tempfile::tempdir().unwrap();
    let xdg = temp.path().join("xdg");
    let mut env = HostEnv::new(TargetOs::Linux, temp.path(), Vec::new());
    env.xdg_config_home = Some(xdg.clone());

    std::fs::create_dir_all(xdg.join("devin")).unwrap();
    let windsurf_mcp = temp.path().join(".codeium/windsurf/mcp_config.json");
    std::fs::create_dir_all(windsurf_mcp.parent().unwrap()).unwrap();
    std::fs::write(&windsurf_mcp, "{}\n").unwrap();

    let adapter = find("windsurf").expect("windsurf adapter");
    assert_eq!(
        adapter.mcp_config_path(Scope::User, &env, None),
        Some(windsurf_mcp)
    );
}
