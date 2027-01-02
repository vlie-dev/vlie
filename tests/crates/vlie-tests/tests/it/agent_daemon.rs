// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared process fixtures and live daemon drift notices for agent status
//! (`REQ-6225`).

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
