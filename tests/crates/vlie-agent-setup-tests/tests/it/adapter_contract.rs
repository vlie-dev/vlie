// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;

use vlie_agent_setup::agents::*;
use vlie_agent_setup::patch::ApplyMode;
use vlie_test_mocks::agent_setup::EntryKind;
use vlie_test_mocks::agent_setup::MemoryProbe;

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

    let home = Path::new("home");
    let env = HostEnv::new(TargetOs::Linux, home, Vec::new());
    let mut probe = MemoryProbe::default();
    let alpha = home.join(".alpha");
    let alpha_mcp = alpha.join("mcp.json");
    let beta_mcp = home.join(".beta/mcp.json");
    assert_eq!(STRATEGY.resolve_with(&env, &probe), Some(beta_mcp.clone()));
    probe.insert(alpha, EntryKind::Directory);
    assert_eq!(STRATEGY.resolve_with(&env, &probe), Some(alpha_mcp.clone()));
    probe.insert(beta_mcp.clone(), EntryKind::File);
    assert_eq!(STRATEGY.resolve_with(&env, &probe), Some(beta_mcp));
    probe.insert(alpha_mcp.clone(), EntryKind::File);
    assert_eq!(STRATEGY.resolve_with(&env, &probe), Some(alpha_mcp));
}

#[test]
fn path_probe_preserves_filesystem_contract() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("dir");
    let file = temp.path().join("file");
    let executable = temp.path().join("executable");
    let missing = temp.path().join("missing");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&file, "plain").unwrap();
    std::fs::write(&executable, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut memory = MemoryProbe::default();
    memory.insert(dir.clone(), EntryKind::Directory);
    memory.insert(file.clone(), EntryKind::File);
    memory.insert(executable.clone(), EntryKind::Executable);
    #[cfg(unix)]
    let (link, dangling) = {
        let link = temp.path().join("link");
        let dangling = temp.path().join("dangling");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        std::os::unix::fs::symlink(&missing, &dangling).unwrap();
        memory.insert(link.clone(), EntryKind::File);
        memory.insert(dangling.clone(), EntryKind::DanglingSymlink);
        (link, dangling)
    };
    for probe in [&FilesystemProbe as &dyn AgentPathProbe, &memory] {
        #[cfg(unix)]
        {
            assert!(probe.exists(&link));
            assert!(probe.is_file(&link));
            assert!(!probe.exists(&dangling));
            assert!(!probe.is_file(&dangling));
            assert!(!probe.is_executable(&dangling, TargetOs::Windows));
        }
        for path in [&dir, &file, &executable] {
            assert!(probe.exists(path));
        }
        assert!(!probe.exists(&missing));
        assert!(!probe.is_file(&dir));
        assert!(probe.is_file(&file));
        assert!(probe.is_file(&executable));
        assert!(!probe.is_file(&missing));
        assert!(!probe.is_executable(&dir, TargetOs::Windows));
        assert!(probe.is_executable(&file, TargetOs::Windows));
        assert!(probe.is_executable(&executable, TargetOs::Windows));
        assert!(!probe.is_executable(&missing, TargetOs::Windows));
        #[cfg(unix)]
        for os in [TargetOs::Linux, TargetOs::MacOs] {
            assert!(!probe.is_executable(&dir, os));
            assert!(!probe.is_executable(&file, os));
            assert!(probe.is_executable(&executable, os));
            assert!(!probe.is_executable(&missing, os));
        }
    }
}

#[test]
fn executable_search_prefers_earlier_path_directory_and_windows_suffix() {
    let env = HostEnv::new(
        TargetOs::Windows,
        "home",
        vec!["bin1".into(), "bin2".into()],
    );
    let mut probe = MemoryProbe::default();
    assert_eq!(env.find_executable_with("agent", &probe), None);
    probe.insert("bin1/agent".into(), EntryKind::Directory);
    probe.insert("bin2/agent".into(), EntryKind::File);
    probe.insert("bin1/agent.cmd".into(), EntryKind::File);
    assert_eq!(
        env.find_executable_with("agent", &probe),
        Some("bin1/agent.cmd".into())
    );
    probe.insert("bin1/agent.exe".into(), EntryKind::File);
    assert_eq!(
        env.find_executable_with("agent", &probe),
        Some("bin1/agent.exe".into())
    );
    probe.insert("bin1/agent".into(), EntryKind::File);
    assert_eq!(
        env.find_executable_with("agent", &probe),
        Some("bin1/agent".into())
    );
}
