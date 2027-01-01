// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::json;

use vlie_agent_setup::agents::*;
use vlie_agent_setup::patch::ApplyMode;

#[test]
fn adapter_errors_for_unsupported_scope_missing_home_and_missing_project_root() {
    let goose = find("goose").expect("goose adapter");
    let spec = McpServerSpec::default_vlie();
    let empty_env = HostEnv {
        os: TargetOs::Linux,
        home: None,
        xdg_config_home: None,
        app_data: None,
        path_dirs: Vec::new(),
    };

    assert!(matches!(
        goose.render_mcp_entry(Scope::Project, &spec),
        Err(AdapterError::UnsupportedScope {
            agent: "goose",
            scope: Scope::Project,
        })
    ));
    assert!(matches!(
        goose.patch_mcp(Scope::User, &empty_env, None, &spec, ApplyMode::DryRun),
        Err(AdapterError::MissingHome {
            agent: "goose",
            scope: Scope::User,
        })
    ));

    let cursor = find("cursor").expect("cursor adapter");
    assert!(matches!(
        cursor.patch_mcp(Scope::Project, &empty_env, None, &spec, ApplyMode::DryRun),
        Err(AdapterError::MissingProjectRoot { agent: "cursor" })
    ));
    assert!(matches!(
        cursor.unpatch_mcp(Scope::Project, &empty_env, None, ApplyMode::DryRun),
        Err(AdapterError::MissingProjectRoot { agent: "cursor" })
    ));
}

#[test]
fn entry_shape_launch_and_env_handle_all_shapes_and_malformed_entries() {
    let mut env = BTreeMap::new();
    env.insert("VLIE_DAEMON_ADDR".to_owned(), "127.0.0.1:7777".to_owned());
    let spec = McpServerSpec {
        command: "/opt/vlie".to_owned(),
        args: vec!["mcp".to_owned(), "--root".to_owned(), "/w".to_owned()],
        env: env.clone(),
    };

    for shape in [
        EntryShape::Standard,
        EntryShape::TypedLocal,
        EntryShape::TypedStdio,
        EntryShape::CommandArrayLocal,
        EntryShape::GooseExtension,
        EntryShape::ContinueServer,
    ] {
        let built = shape.build_entry(&spec);
        assert_eq!(
            shape.launch(&built),
            Some((spec.command.clone(), spec.args.clone())),
            "shape: {shape:?}"
        );
        assert_eq!(shape.env(&built), env, "shape: {shape:?}");
        assert_eq!(shape.launch(&json!({})), None, "shape: {shape:?}");
        assert_eq!(
            shape.env(&json!({ shape.env_key(): { "NUM": 123, "OK": "yes" } })),
            BTreeMap::from([("OK".to_owned(), "yes".to_owned())]),
            "shape: {shape:?}"
        );
    }
}

#[test]
fn first_existing_or_default_prefers_existing_mcp_file_over_probe_dir() {
    const ALPHA_DIR: UserPathKind = UserPathKind::Home(".alpha");
    const ALPHA_MCP: UserPathKind = UserPathKind::Home(".alpha/mcp.json");
    const BETA_DIR: UserPathKind = UserPathKind::Home(".beta");
    const BETA_MCP: UserPathKind = UserPathKind::Home(".beta/mcp.json");
    const STRATEGY: UserMcpPath = UserMcpPath::FirstExistingOrDefault {
        candidates: &[(ALPHA_DIR, ALPHA_MCP), (BETA_DIR, BETA_MCP)],
        default: BETA_MCP,
    };

    let temp = tempfile::tempdir().unwrap();
    let env = HostEnv::new(TargetOs::Linux, temp.path(), Vec::new());

    // Create the higher-priority probe directory AND an existing secondary MCP file.
    std::fs::create_dir_all(temp.path().join(".alpha")).unwrap();
    let beta_mcp = temp.path().join(".beta/mcp.json");
    std::fs::create_dir_all(beta_mcp.parent().unwrap()).unwrap();
    std::fs::write(&beta_mcp, "{}\n").unwrap();

    assert_eq!(STRATEGY.resolve(&env), Some(beta_mcp));
}
