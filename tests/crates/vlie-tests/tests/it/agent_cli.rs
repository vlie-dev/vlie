// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end tests of `vlie agent` over a fake `HOME` and project
//! (`REQ-6225`).

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io::BufRead;
use std::io::Cursor;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Output;
use std::process::Stdio;

use clap::Parser as _;
use vlie::cli::Cli;
use vlie::cli::Commands;
use vlie_agent_setup::agents::HostEnv;
use vlie_agent_setup::agents::TargetOs;
use vlie_agent_setup::command;
use vlie_agent_setup::command::Console;
use vlie_agent_setup::command::DaemonEnv;
use vlie_agent_setup::command::Host;
use vlie_agent_setup::skills::LOCK_FILE_NAME;

struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        for dir in ["home", "project", "bin"] {
            std::fs::create_dir(root.path().join(dir)).unwrap();
        }
        let fixture = Self { root };
        fixture.install_vlie();
        fixture
    }

    fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    fn project(&self) -> PathBuf {
        self.root.path().join("project")
    }

    fn vlie_on_path(&self) -> PathBuf {
        self.root
            .path()
            .join("bin")
            .join(format!("vlie{}", std::env::consts::EXE_SUFFIX))
    }

    fn install_vlie(&self) {
        std::fs::write(self.vlie_on_path(), "stub").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(self.vlie_on_path(), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.path().join(path)).unwrap()
    }

    /// Every file under the home and the project, with its bytes.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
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

    /// Locks stay in place across uninstall so concurrent callers serialize.
    fn skill_locks(&self) -> impl Iterator<Item = (PathBuf, Vec<u8>)> {
        self.files()
            .into_iter()
            .filter(|(path, _)| path.file_name().is_some_and(|name| name == LOCK_FILE_NAME))
    }

    /// Every file and directory under the home and the project.
    fn tree(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut tree = BTreeMap::new();
        let mut pending = vec![self.home(), self.project()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    tree.insert(path.clone(), None);
                    pending.push(path);
                } else {
                    tree.insert(path.clone(), Some(std::fs::read(path).unwrap()));
                }
            }
        }
        tree
    }

    /// Runs `args` with `--yes` and checks that the preview named every file
    /// that was created, changed or deleted, and no other.
    #[track_caller]
    fn apply_as_previewed(&self, args: &[&str]) -> String {
        let before = self.files();
        let preview = self.ok(&[args, &["--yes"]].concat());
        let after = self.files();
        let mut expected = BTreeSet::new();
        for path in before.keys().chain(after.keys()) {
            let verb = match (before.get(path), after.get(path)) {
                (None, _) => "create",
                (_, None) => "delete",
                (old, new) if old != new => "change",
                _ => continue,
            };
            expected.insert(format!("{verb} {}", path.display()));
        }
        let root = self.root.path().display().to_string();
        let named: BTreeSet<String> = preview
            .lines()
            .filter(|line| {
                ["create ", "change ", "delete "]
                    .iter()
                    .any(|verb| line.starts_with(&format!("{verb}{root}")))
            })
            .map(|line| line.split(", a copy of ").next().unwrap().to_owned())
            .collect();
        assert_eq!(named, expected, "{args:?}\n{preview}");
        let count = |verb: &str| {
            expected
                .iter()
                .filter(|line| line.starts_with(verb))
                .count()
        };
        let summary = format!(
            "Summary: {} to create, {} to change, {} to delete.",
            count("create"),
            count("change"),
            count("delete")
        );
        assert!(preview.contains(&summary), "{summary}\n{preview}");
        preview
    }

    /// `vlie agent ARGS` with no terminal on stdin.
    fn run(&self, args: &[&str]) -> Output {
        self.run_with_env(args, &[])
    }

    /// `vlie agent ARGS` with additional environment variables.
    fn run_with_env(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
        self.run_vlie(
            &["agent"]
                .into_iter()
                .chain(args.iter().copied())
                .collect::<Vec<_>>(),
            extra_env,
        )
    }

    /// `vlie ARGS` in this fixture's fake `HOME`, project, and `PATH`.
    fn run_vlie(&self, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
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

    #[track_caller]
    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// `vlie agent ARGS` at a terminal that answers `answer`.
    fn answer(&self, args: &[&str], answer: &str) -> i32 {
        self.converse(args, &mut Cursor::new(answer.to_owned())).0
    }

    /// `vlie agent ARGS` at a terminal that reads `input`, with what it wrote
    /// to stderr.
    fn converse(&self, args: &[&str], input: &mut dyn BufRead) -> (i32, String) {
        let cli = Cli::try_parse_from(["vlie", "agent"].iter().chain(args)).unwrap();
        let Some(Commands::Agent { command }) = cli.command else {
            panic!("an agent command");
        };
        let host = Host {
            env: HostEnv::new(
                TargetOs::current(),
                self.home(),
                vec![self.root.path().join("bin")],
            ),
            project_root: self.project(),
            daemon: DaemonEnv::default(),
            build_id: vlie::BUILD_ID,
        };
        let mut errors = Vec::new();
        let code = command::run(
            &command,
            &host,
            &mut Console {
                input,
                interactive: true,
                output: &mut Vec::new(),
                errors: &mut errors,
            },
        );
        (code, String::from_utf8(errors).unwrap())
    }
}

/// A user who edits a file while the question is on screen, then agrees.
struct EditThenAgree<F: FnMut()> {
    edit: Option<F>,
    answer: Cursor<&'static str>,
}

impl<F: FnMut()> EditThenAgree<F> {
    fn new(edit: F) -> Self {
        Self {
            edit: Some(edit),
            answer: Cursor::new("y\n"),
        }
    }
}

impl<F: FnMut()> Read for EditThenAgree<F> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.answer.read(buffer)
    }
}

impl<F: FnMut()> BufRead for EditThenAgree<F> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if let Some(mut edit) = self.edit.take() {
            edit();
        }
        self.answer.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.answer.consume(amount);
    }
}

const CURSOR: &str =
    "{\n  // mine\n  \"mcpServers\": {\n    \"other\": { \"command\": \"x\" }\n  }\n}\n";

/// A home with agents in several formats: an existing file with entries of its
/// own, one without the parent key, and one with no configuration yet.
fn populated() -> Fixture {
    let fixture = Fixture::new();
    fixture.write(
        "home/.cursor/mcp.json",
        "{\n  \"mcpServers\": {\n    \"other\": { \"command\": \"x\" }\n  }\n}\n",
    );
    fixture.write("home/.claude.json", "{\n  \"theme\": \"dark\"\n}\n");
    fixture.write("home/.codex/config.toml", "# mine\nmodel = \"m\"\n");
    fixture.write("home/.continue/keep", "");
    fixture.write("home/.cursor/skills/mine/SKILL.md", "mine\n");
    fixture
}

#[test]
fn setup_twice_changes_nothing_the_second_time() {
    let fixture = populated();
    fixture.ok(&["setup", "--yes"]);
    assert!(fixture.read("home/.cursor/mcp.json").contains("\"vlie\""));
    assert!(
        fixture
            .read("home/.codex/config.toml")
            .contains("[mcp_servers.vlie]")
    );
    assert!(
        fixture
            .home()
            .join(".cursor/skills/vlie-cli/SKILL.md")
            .is_file()
    );
    let first = fixture.files();

    let second = fixture.ok(&["setup", "--yes"]);

    assert_eq!(second, "Nothing to change.\n");
    assert_eq!(fixture.files(), first);
}

#[test]
fn dry_runs_and_refusals_write_nothing_whatever_the_flags() {
    let fixture = populated();
    let flags: [&[&str]; 4] = [
        &[],
        &["--skills-only"],
        &["--mcp-only"],
        &["--scope", "project"],
    ];
    let pristine = fixture.tree();
    for flags in flags {
        let preview = fixture.ok(&[&["setup", "--agent", "all", "--dry-run"], flags].concat());
        assert!(preview.contains("Summary: "), "{preview}");
        assert_eq!(fixture.tree(), pristine, "{flags:?}");
        let refused = fixture.run(&[&["setup"], flags].concat());
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert_eq!(fixture.tree(), pristine, "{flags:?}");
    }

    fixture.ok(&["setup", "--yes"]);
    fixture.write("home/.cursor/skills/vlie-cli/SKILL.md", "edited\n");
    fixture.write(
        "home/.cursor/mcp.json",
        "{\"mcpServers\":{\"vlie\":{\"command\":\"/gone/vlie\"}}}",
    );
    let installed = fixture.tree();
    for args in [
        &["update"][..],
        &["update", "--force"],
        &["uninstall"],
        &["uninstall", "--agent", "cursor"],
    ] {
        let preview = fixture.ok(&[args, &["--dry-run"]].concat());
        assert!(preview.contains("Summary: "), "{preview}");
        assert_eq!(fixture.tree(), installed, "{args:?}");
        let refused = fixture.run(args);
        assert_eq!(refused.status.code(), Some(2), "{args:?}: {refused:?}");
        assert_eq!(fixture.tree(), installed, "{args:?}");
    }
}

#[test]
fn setup_update_and_uninstall_preview_every_file_they_touch() {
    let fixture = populated();

    let setup = fixture.apply_as_previewed(&["setup"]);
    assert!(setup.contains("+    \"vlie\""), "{setup}");
    assert!(setup.contains("+vlie-skill-version: "), "{setup}");
    assert!(setup.contains("+  \"schema_version\": 1"), "{setup}");
    assert!(setup.contains("mcp.json.bak, a copy of "), "{setup}");

    fixture.write("home/.cursor/skills/vlie-cli/SKILL.md", "edited\n");
    let claude = fixture
        .read("home/.claude.json")
        .replace("\"command\": \"vlie\"", "\"command\": \"/gone/vlie\"");
    fixture.write("home/.claude.json", &claude);
    let update = fixture.apply_as_previewed(&["update", "--force"]);
    assert!(update.contains("-edited"), "{update}");
    assert!(update.contains("/gone/vlie"), "{update}");

    let uninstall = fixture.apply_as_previewed(&["uninstall"]);
    assert!(uninstall.contains("-vlie-skill-version: "), "{uninstall}");
    assert!(
        !uninstall
            .lines()
            .any(|line| { line.starts_with("delete ") && line.ends_with(LOCK_FILE_NAME) })
    );
}

#[test]
fn mcp_only_writes_no_skills() {
    let fixture = Fixture::new();

    fixture.apply_as_previewed(&["setup", "--agent", "cursor", "--mcp-only"]);

    assert!(fixture.read("home/.cursor/mcp.json").contains("\"vlie\""));
    assert!(!fixture.home().join(".cursor/skills").exists());
}

#[test]
fn an_identical_entry_written_by_hand_does_not_make_the_file_vlies() {
    let fixture = Fixture::new();
    fixture.ok(&["setup", "--agent", "cursor", "--mcp-only", "--yes"]);
    let generated = fixture.read("home/.cursor/mcp.json");

    let manual = Fixture::new();
    manual.write("home/.cursor/mcp.json", &generated);
    manual.ok(&["setup", "--agent", "cursor", "--yes"]);
    assert_eq!(manual.read("home/.cursor/mcp.json"), generated);
    manual.ok(&["uninstall", "--yes"]);

    let kept = manual.read("home/.cursor/mcp.json");
    assert!(
        kept.contains("mcpServers") && !kept.contains("vlie"),
        "{kept}"
    );
}

#[test]
fn a_file_changed_during_the_confirmation_is_left_alone() {
    let fixture = Fixture::new();
    let config = "home/.cursor/mcp.json";
    fixture.write(config, "{}\n");

    let edit = "{\"mine\": true}\n";
    let (code, errors) = fixture.converse(
        &["setup", "--agent", "cursor", "--mcp-only"],
        &mut EditThenAgree::new(|| fixture.write(config, edit)),
    );
    assert_eq!(code, 2);
    assert!(errors.contains("changed since the preview"), "{errors}");
    assert_eq!(fixture.read(config), edit);

    // A file that appears where setup would create one.
    let other = "home/.claude.json";
    let (code, _) = fixture.converse(
        &["setup", "--agent", "claude-code", "--mcp-only"],
        &mut EditThenAgree::new(|| fixture.write(other, edit)),
    );
    assert_eq!(code, 2);
    assert_eq!(fixture.read(other), edit);
}

#[test]
fn skills_changed_during_the_confirmation_are_left_alone() {
    let fixture = Fixture::new();
    fixture.ok(&["setup", "--agent", "cursor", "--skills-only", "--yes"]);
    let skill = "home/.cursor/skills/vlie-cli/SKILL.md";
    let other = "home/.cursor/skills/vlie-mcp/SKILL.md";
    for args in [
        &["update", "--force", "--agent", "cursor"][..],
        &["uninstall", "--agent", "cursor"],
    ] {
        fixture.write(skill, "first\n");
        let kept = fixture.read(other);
        // A forced update previews overwriting the edited file; an uninstall
        // previews deleting the untouched one.
        let edited = if args[0] == "update" { skill } else { other };
        let (code, errors) = fixture.converse(
            args,
            &mut EditThenAgree::new(|| fixture.write(edited, "second\n")),
        );
        assert_eq!(code, 2, "{args:?}: {errors}");
        assert!(errors.contains("changed since the preview"), "{errors}");
        assert_eq!(fixture.read(edited), "second\n", "{args:?}");
        if args[0] == "update" {
            assert_eq!(fixture.read(other), kept);
        }
    }
}

#[test]
fn the_engine_refuses_agent_commands() {
    let out = std::process::Command::new(crate::vlied_beside(&crate::vlie_bin()))
        .args(["--oneshot", "agent", "status"])
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(2), "{out:?}");
}

#[test]
fn a_terminal_confirms_or_refuses() {
    let fixture = populated();
    let before = fixture.files();

    assert_eq!(fixture.answer(&["setup", "--agent", "cursor"], "n\n"), 2);
    assert_eq!(fixture.files(), before);

    assert_eq!(fixture.answer(&["setup", "--agent", "cursor"], "y\n"), 0);
    assert!(fixture.read("home/.cursor/mcp.json").contains("\"vlie\""));
}

#[test]
fn uninstall_gives_back_the_original_files_of_every_agent() {
    for scope in ["user", "project"] {
        let fixture = populated();
        fixture.write(
            "project/.cursor/mcp.json",
            CURSOR.replace("// mine\n  ", "").as_str(),
        );
        fixture.write("project/.zed/settings.json", CURSOR);
        let mut before = fixture.files();

        fixture.ok(&[
            "setup", "--agent", "all", "--scope", scope, "--hooks", "--yes",
        ]);
        let report = fixture.ok(&["status", "--scope", scope]);
        for id in [
            "claude-code",
            "codex",
            "cursor",
            "copilot",
            "antigravity",
            "windsurf",
            "cline",
            "kiro",
            "opencode",
            "pi",
            "amp",
            "continue",
        ] {
            assert!(
                report.contains(&format!("{id}: post-edit hook")),
                "{scope}: {id}: {report}"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let script = if scope == "user" {
                fixture.home().join(".cline/hooks/PostToolUse")
            } else {
                fixture.project().join(".clinerules/hooks/PostToolUse")
            };
            assert_ne!(script.metadata().unwrap().permissions().mode() & 0o100, 0);
        }
        assert_ne!(fixture.files(), before, "{scope}");
        before.extend(fixture.skill_locks());
        fixture.ok(&["uninstall", "--scope", scope, "--yes"]);

        assert_eq!(fixture.files(), before, "{scope}");
    }
}

#[test]
fn uninstall_keeps_what_changed_after_setup() {
    let fixture = populated();
    fixture.ok(&["setup", "--agent", "cursor", "--yes"]);
    let edited = fixture
        .read("home/.cursor/mcp.json")
        .replace("\"x\"", "\"y\"");
    fixture.write("home/.cursor/mcp.json", &edited);

    fixture.ok(&["uninstall", "--agent", "cursor", "--yes"]);

    let after = fixture.read("home/.cursor/mcp.json");
    assert!(
        after.contains("\"y\"") && !after.contains("vlie"),
        "{after}"
    );
    assert_eq!(fixture.read("home/.cursor/skills/mine/SKILL.md"), "mine\n");
}

#[test]
fn uninstalling_one_agent_keeps_skills_another_was_set_up_with() {
    for second in [&[][..], &["--skills-only"]] {
        let fixture = Fixture::new();
        let project = ["--scope", "project", "--yes"];
        fixture.ok(&[&["setup", "--agent", "codex"][..], &project].concat());
        fixture.ok(&[&["setup", "--agent", "kiro"][..], second, &project].concat());
        let skill = fixture.project().join(".agents/skills/vlie-cli/SKILL.md");

        fixture.apply_as_previewed(&["uninstall", "--agent", "codex", "--scope", "project"]);
        assert!(skill.is_file(), "{second:?}");
        // An agent that was never set up releases nothing.
        fixture.ok(&[&["uninstall", "--agent", "amp"][..], &project].concat());
        assert!(skill.is_file(), "{second:?}");

        fixture.apply_as_previewed(&["uninstall", "--agent", "kiro", "--scope", "project"]);
        assert!(!skill.exists(), "{second:?}");
    }
}

#[test]
fn status_reports_an_outdated_skill_and_a_missing_executable() {
    let fixture = populated();
    fixture.ok(&["setup", "--agent", "cursor", "--yes"]);
    let healthy = fixture.ok(&["status"]);
    assert!(healthy.contains("mcp.json: ok"), "{healthy}");

    let manifest = "home/.cursor/skills/.vlie-skills.manifest.json";
    let version = format!("\"version\": \"{}\"", vlie::version());
    let older = fixture
        .read(manifest)
        .replacen(&version, "\"version\": \"0.0.1\"", usize::MAX);
    fixture.write(manifest, &older);
    std::fs::remove_file(fixture.vlie_on_path()).unwrap();

    let out = fixture.run(&["status"]);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let report = String::from_utf8(out.stdout).unwrap();
    let outdated = format!(
        "installed v0.0.1 < binary v{} — run vlie agent update",
        vlie::version()
    );
    assert!(report.contains(&outdated), "{report}");
    assert!(
        report.contains("`vlie` isn't an executable vlie"),
        "{report}"
    );

    fixture.install_vlie();
    fixture.ok(&["update", "--yes"]);
    fixture.ok(&["status"]);
}

#[test]
fn status_reports_a_modified_skill_and_only_force_overwrites_it() {
    let fixture = Fixture::new();
    fixture.ok(&["setup", "--agent", "cursor", "--skills-only", "--yes"]);
    let skill = "home/.cursor/skills/vlie-cli/SKILL.md";
    let shipped = fixture.read(skill);
    fixture.write(skill, "edited\n");

    let out = fixture.run(&["status"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("modified (vlie-cli/SKILL.md)"));
    fixture.ok(&["update", "--yes"]);
    assert_eq!(fixture.read(skill), "edited\n");

    let preview = fixture.ok(&["update", "--force", "--dry-run"]);
    assert!(preview.contains("-edited"), "{preview}");
    fixture.ok(&["update", "--force", "--yes"]);
    assert_eq!(fixture.read(skill), shipped);
}

#[test]
fn a_shape_refresh_keeps_the_users_command_arguments_and_keys() {
    let fixture = Fixture::new();
    let command = fixture.vlie_on_path().display().to_string();
    let config = "home/.copilot/mcp-config.json";
    // Copilot's shape also has `type` and `tools`.
    let entry = serde_json::json!({
        "command": command,
        "args": ["mcp", "--root", "w"],
        "timeout": 5,
    });
    fixture.write(
        config,
        &serde_json::json!({ "mcpServers": { "vlie": entry } }).to_string(),
    );

    fixture.ok(&["update", "--yes"]);

    let written: serde_json::Value = serde_json::from_str(&fixture.read(config)).unwrap();
    assert_eq!(
        written["mcpServers"]["vlie"],
        serde_json::json!({
            "type": "local",
            "command": command,
            "args": ["mcp", "--root", "w"],
            "tools": ["*"],
            "timeout": 5,
        })
    );
}

#[test]
fn update_replaces_a_command_that_no_longer_runs() {
    let fixture = Fixture::new();
    fixture.write(
        "home/.config/opencode/opencode.json",
        "{\"mcp\":{\"vlie\":{\"type\":\"local\",\"command\":[\"/gone/vlie\",\"mcp\"]}}}",
    );

    fixture.ok(&["update", "--yes"]);

    let config = fixture.read("home/.config/opencode/opencode.json");
    assert!(!config.contains("/gone/vlie"), "{config}");
    // Update refreshes what is installed; it adds no skills.
    assert!(!fixture.home().join(".config/opencode/skills").exists());
}

#[test]
fn detect_lists_each_installed_agent_with_its_state() {
    let fixture = populated();
    fixture.ok(&["setup", "--agent", "cursor", "--yes"]);

    let report = fixture.ok(&["detect"]);

    assert!(
        report.contains("cursor (Cursor)\n  user: MCP entry current, skills current, post-edit hook missing\n  project: MCP entry missing, skills missing, post-edit hook missing\n"),
        "{report}"
    );
    assert!(
        report.contains("codex (OpenAI Codex CLI)\n  user: MCP entry missing, skills missing, post-edit hook missing\n"),
        "{report}"
    );
    assert!(!report.contains("goose"), "{report}");
}

#[test]
fn a_config_that_does_not_parse_fails_alone() {
    let fixture = populated();
    fixture.write("home/.claude.json", "{ not json");

    let out = fixture.run(&["setup", "--yes"]);

    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert_eq!(fixture.read("home/.claude.json"), "{ not json");
    assert!(fixture.read("home/.cursor/mcp.json").contains("\"vlie\""));
}

#[test]
fn the_command_line_is_checked() {
    let fixture = Fixture::new();
    for args in [
        &["setup", "--agent", "nobody"][..],
        &["setup", "--skills-only", "--mcp-only"][..],
        &["status", "--format", "json"][..],
    ] {
        let out = fixture.run(args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
    assert!(
        Path::new(&fixture.home())
            .read_dir()
            .unwrap()
            .next()
            .is_none()
    );
}

#[test]
fn hooks_are_opt_in_previewed_and_round_trip() {
    for scope in ["user", "project"] {
        let fixture = populated();
        let prefix = if scope == "user" { "home" } else { "project" };
        let path = format!("{prefix}/.cursor/hooks.json");
        fixture.write(
            &path,
            "{\"version\":1,\"hooks\":{\"postToolUse\":[{\"command\":\"mine\"}]}}\n",
        );
        let mut before = fixture.files();
        fixture.ok(&["setup", "--agent", "cursor", "--scope", scope, "--yes"]);
        assert!(!fixture.read(&path).contains("vlie agent hook"));
        let preview = fixture.ok(&[
            "setup",
            "--agent",
            "cursor",
            "--scope",
            scope,
            "--hooks",
            "--dry-run",
        ]);
        assert!(preview.contains("post-edit hook"));
        assert!(!fixture.read(&path).contains("vlie agent hook"));
        fixture.ok(&[
            "setup", "--agent", "cursor", "--scope", scope, "--hooks", "--yes",
        ]);
        assert!(fixture.read(&path).contains("vlie agent hook"));
        assert!(fixture.read(&path).contains("mine"));
        let installed = fixture.files();
        fixture.ok(&[
            "setup", "--agent", "cursor", "--scope", scope, "--hooks", "--yes",
        ]);
        assert_eq!(fixture.files(), installed);
        assert!(
            fixture
                .ok(&["status", "--agent", "cursor", "--scope", scope])
                .contains("post-edit hook")
        );
        before.extend(fixture.skill_locks());
        fixture.ok(&["uninstall", "--scope", scope, "--yes"]);
        assert_eq!(fixture.files(), before);
    }
}

#[test]
fn uninstall_keeps_a_hook_that_was_present_before_setup() {
    let fixture = Fixture::new();
    let path = "home/.cursor/hooks.json";
    fixture.write(path, "{\"version\":1,\"hooks\":{\"postToolUse\":[{\"command\":\"vlie agent hook --agent cursor\",\"matcher\":\"Edit|Write|MultiEdit|edit_file|write_file\"}]}}\n");
    let mut before = fixture.files();
    fixture.ok(&["setup", "--agent", "cursor", "--hooks", "--yes"]);
    before.extend(fixture.skill_locks());
    fixture.ok(&["uninstall", "--agent", "cursor", "--yes"]);
    assert_eq!(fixture.files(), before);
}

#[test]
fn uninstall_removes_only_the_hook_after_other_configuration_changes() {
    let fixture = Fixture::new();
    let path = "home/.cursor/hooks.json";
    fixture.write(path, "{\n  \"version\": 1,\n  \"hooks\": {\n    \"postToolUse\": [\n      // user hook\n      {\"command\": \"mine\"}\n    ]\n  }\n}\n");
    fixture.ok(&["setup", "--agent", "cursor", "--hooks", "--yes"]);
    let edited = fixture.read(path).replace("\"mine\"", "\"mine-updated\"");
    fixture.write(path, &edited);
    fixture.ok(&["uninstall", "--agent", "cursor", "--yes"]);
    let after = fixture.read(path);
    assert!(
        after.contains("// user hook") && after.contains("mine-updated"),
        "{after}"
    );
    assert!(!after.contains("vlie agent hook"), "{after}");
}

#[test]
fn customized_hook_is_recognized_and_uninstall_removes_it() {
    let fixture = Fixture::new();
    let path = "home/.cursor/hooks.json";
    fixture.ok(&["setup", "--agent", "cursor", "--hooks", "--yes"]);
    let text = fixture
        .read(path)
        .replace("\"command\":", "\"timeout\": 5, \"command\":");
    fixture.write(path, &text);
    fixture.ok(&["setup", "--agent", "cursor", "--hooks", "--yes"]);
    assert_eq!(fixture.read(path), text);
    fixture.ok(&["uninstall", "--agent", "cursor", "--yes"]);
    assert!(!fixture.read(path).contains("vlie agent hook"));
}

#[test]
fn hook_status_checks_executable_without_mcp_entry() {
    let fixture = Fixture::new();
    fixture.ok(&[
        "setup",
        "--agent",
        "cursor",
        "--skills-only",
        "--hooks",
        "--yes",
    ]);
    std::fs::remove_file(fixture.vlie_on_path()).unwrap();
    let output = fixture.run(&["status", "--agent", "cursor"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stdout).contains("can't start"));
}

#[test]
fn recorded_old_hook_script_can_be_updated_and_uninstalled() {
    use sha2::{Digest, Sha256};
    let fixture = Fixture::new();
    fixture.ok(&["setup", "--agent", "pi", "--hooks", "--yes"]);
    let script_path = fixture.home().join(".pi/agent/extensions/vlie-check.js");
    let current = std::fs::read_to_string(&script_path).unwrap();
    let old = format!("{current}\n// Previous version\n");
    std::fs::write(&script_path, &old).unwrap();
    let record_path = if cfg!(windows) {
        fixture.home().join("AppData/Roaming/vlie/agent-setup.json")
    } else {
        fixture.home().join(".config/vlie/agent-setup.json")
    };
    let mut record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&record_path).unwrap()).unwrap();
    record["configs"][script_path.to_string_lossy().as_ref()]["written"] =
        serde_json::json!(format!("{:x}", Sha256::digest(old.as_bytes())));
    std::fs::write(&record_path, record.to_string()).unwrap();
    let status = fixture.run(&["status", "--agent", "pi"]);
    assert_eq!(status.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&status.stdout).contains("outdated"));
    fixture.ok(&["update", "--agent", "pi", "--yes"]);
    assert_eq!(std::fs::read_to_string(&script_path).unwrap(), current);
    fixture.ok(&["uninstall", "--agent", "pi", "--yes"]);
    assert!(!script_path.exists());
}
