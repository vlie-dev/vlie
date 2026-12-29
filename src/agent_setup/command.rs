// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie agent` (`REQ-6225`, `SPC-0750`): detection, the preview of every
//! change, the confirmation and the apply step, over the agent adapters, the
//! configuration patcher and the skills installer.

mod entry;
mod hooks;
mod plan;
mod report;

use std::io;
use std::io::BufRead;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;

use self::plan::Plan;
use self::plan::plan;
use self::report::detect;
pub use self::report::drift_notice;
use self::report::status;
use super::agents;
use super::agents::AgentAdapter;
use super::agents::HostEnv;
use super::agents::Scope;
use crate::cli::AgentApply;
use crate::cli::AgentCommand;
use crate::cli::AgentScope;
use crate::cli::AgentTarget;

/// Formats an error together with its full `Error::source` chain so I/O causes
/// are never dropped when reporting failures to stderr.
pub(super) fn format_error_chain(error: &dyn std::error::Error) -> String {
    use std::fmt::Write as _;

    let mut out = error.to_string();
    let mut current = error.source();
    while let Some(source) = current {
        let _ = write!(out, ": {source}");
        current = source.source();
    }
    out
}

/// The `--agent` value that names every supported agent.
pub const ALL_AGENTS: &str = "all";

/// The exit code of a run that did what it was asked.
const DONE: i32 = 0;
/// The exit code of `status` when something needs attention.
const UNHEALTHY: i32 = 1;
/// The exit code of a refusal or a failed run (`REQ-0729`).
const REFUSED: i32 = 2;

/// Daemon connection settings passed into generated MCP entries (`REQ-6225`).
///
/// Only the address, path mapping, and token-file path are carried here;
/// `VLIE_DAEMON_TOKEN` is never written to any file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DaemonEnv {
    /// Daemon address (`--daemon-addr`, `VLIE_DAEMON_ADDRESS`, or `VLIE_DAEMON_ADDR`).
    pub address: Option<String>,
    /// Semicolon-separated client:daemon path mappings (`--path-map` or `VLIE_PATH_MAP`).
    pub path_map: Option<String>,
    /// Path to the TCP bearer token file (`--token-file` or `VLIE_DAEMON_TOKEN_FILE`).
    pub token_file: Option<String>,
    /// Whether `VLIE_DAEMON_TOKEN` is set in the caller's environment without a
    /// token file; used only to emit a warning, never written.
    pub raw_token_present: bool,
}

impl DaemonEnv {
    /// Captures daemon passthrough settings from CLI flags and the current
    /// process environment.
    #[must_use]
    pub fn from_process(
        project_root: &Path,
        daemon_addr: Option<&str>,
        path_map: &[String],
        token_file: Option<&Path>,
    ) -> Self {
        let env_non_empty = |key: &str| std::env::var(key).ok().filter(|value| !value.is_empty());
        let address = daemon_addr
            .map(str::to_owned)
            .or_else(|| std::env::var(crate::daemon::ADDRESS_VAR).ok())
            .or_else(|| std::env::var(crate::daemon::ADDRESS_ALIAS_VAR).ok());
        let path_map = if path_map.is_empty() {
            env_non_empty(crate::daemon::PATH_MAP_VAR)
        } else {
            Some(path_map.join(";"))
        };
        let token_file = token_file
            .filter(|path| !path.as_os_str().is_empty())
            .map(|path| {
                if path.is_relative() {
                    project_root.join(path)
                } else {
                    path.to_path_buf()
                }
            })
            .and_then(|path| path.to_str().map(str::to_owned))
            .or_else(|| env_non_empty(crate::daemon::TOKEN_FILE_VAR));
        let raw_token_present =
            std::env::var_os(crate::daemon::TOKEN_VAR).is_some_and(|value| !value.is_empty());
        Self {
            address,
            path_map,
            token_file,
            raw_token_present,
        }
    }
}

/// The machine and project an agent command works on.
#[derive(Clone, Debug)]
pub struct Host {
    /// Home directories and `PATH`.
    pub env: HostEnv,
    /// The root of `--scope project`.
    pub project_root: PathBuf,
    /// Daemon connection settings to write into MCP entries.
    pub daemon: DaemonEnv,
}

/// The streams an agent command talks through.
pub struct Console<'a> {
    /// Where the answer to the confirmation question is read.
    pub input: &'a mut dyn BufRead,
    /// Whether `input` is a terminal someone can answer at.
    pub interactive: bool,
    /// Previews and reports.
    pub output: &'a mut dyn Write,
    /// Questions, warnings and errors.
    pub errors: &'a mut dyn Write,
}

/// Runs an agent configuration command and returns its exit code. The client
/// dispatches the diagnostic hook through its daemon connection.
pub fn run(command: &AgentCommand, host: &Host, console: &mut Console<'_>) -> i32 {
    let ran = match command {
        AgentCommand::Hook { .. } => return REFUSED,
        AgentCommand::Detect => detect(host, console),
        AgentCommand::Status { target } => status(host, target, console),
        AgentCommand::Setup {
            target,
            skills_only,
            mcp_only,
            hooks,
            apply,
        } => {
            let parts = Parts {
                mcp: !skills_only,
                skills: !mcp_only,
                hooks: *hooks,
            };
            change(host, &Request::setup(host, target, parts), *apply, console)
        }
        AgentCommand::Update {
            target,
            force,
            apply,
        } => change(
            host,
            &Request::installed(target, Action::Update { force: *force }),
            *apply,
            console,
        ),
        AgentCommand::Uninstall { target, apply } => change(
            host,
            &Request::installed(target, Action::Uninstall),
            *apply,
            console,
        ),
    };
    // A closed stream leaves nothing to report the failure to.
    ran.unwrap_or(REFUSED)
}

#[derive(Copy, Clone)]
struct Parts {
    mcp: bool,
    skills: bool,
    hooks: bool,
}

#[derive(Copy, Clone)]
enum Action {
    Setup(Parts),
    Update { force: bool },
    Uninstall,
}

struct Request {
    agents: Vec<&'static AgentAdapter>,
    /// Whether `--agent` named one agent, so `uninstall` releases only its
    /// hold on shared skills.
    named: bool,
    scope: Scope,
    action: Action,
}

impl Request {
    /// `setup` acts on the detected agents unless `--agent` names some.
    fn setup(host: &Host, target: &AgentTarget, parts: Parts) -> Self {
        let agents = match &target.agent {
            Some(name) => named(name),
            None => agents::detect_all(&host.env),
        };
        Self {
            agents,
            named: true,
            scope: scope_of(target),
            action: Action::Setup(parts),
        }
    }

    /// `update` and `uninstall` act on whatever is installed, whether or not
    /// its agent is still detected.
    fn installed(target: &AgentTarget, action: Action) -> Self {
        let name = target.agent.as_deref().unwrap_or(ALL_AGENTS);
        Self {
            agents: named(name),
            named: !name.eq_ignore_ascii_case(ALL_AGENTS),
            scope: scope_of(target),
            action,
        }
    }
}

fn named(name: &str) -> Vec<&'static AgentAdapter> {
    if name.eq_ignore_ascii_case(ALL_AGENTS) {
        agents::all().iter().collect()
    } else {
        agents::find(name).into_iter().collect()
    }
}

fn scope_of(target: &AgentTarget) -> Scope {
    match target.scope {
        Some(AgentScope::Project) => Scope::Project,
        Some(AgentScope::User) | None => Scope::User,
    }
}

/// A skills directory and the agents among the requested ones that read it.
struct SkillsDir {
    path: PathBuf,
    agents: Vec<&'static str>,
}

fn skills_dirs(host: &Host, agents: &[&'static AgentAdapter], scope: Scope) -> Vec<SkillsDir> {
    let mut dirs: Vec<SkillsDir> = Vec::new();
    for agent in agents {
        let Some(path) = agent.skills_dir(scope, &host.env, Some(&host.project_root)) else {
            continue;
        };
        match dirs.iter_mut().find(|dir| dir.path == path) {
            Some(dir) => dir.agents.push(agent.id),
            None => dirs.push(SkillsDir {
                path,
                agents: vec![agent.id],
            }),
        }
    }
    dirs
}

/// Previews `request`, asks for confirmation and applies it.
fn change(
    host: &Host,
    request: &Request,
    apply: AgentApply,
    console: &mut Console<'_>,
) -> io::Result<i32> {
    if request.agents.is_empty() {
        writeln!(
            console.output,
            "No coding agent detected. Name one with --agent."
        )?;
    }
    let Plan {
        steps,
        records,
        notes,
        warn_raw_token,
        errors,
    } = match plan(host, request) {
        Ok(plan) => plan,
        Err(error) => {
            writeln!(console.errors, "vlie: {error}")?;
            return Ok(REFUSED);
        }
    };
    for note in &notes {
        writeln!(console.errors, "{note}")?;
    }
    if warn_raw_token {
        writeln!(
            console.errors,
            "warning: {} is never written to agent configs; pass --token-file or set {}",
            crate::daemon::TOKEN_VAR,
            crate::daemon::TOKEN_FILE_VAR
        )?;
    }
    for step in &steps {
        for warning in step.warnings() {
            writeln!(console.errors, "warning: {warning}")?;
        }
        write!(console.output, "{}", step.preview())?;
    }
    write!(console.output, "{}", records.preview(&steps))?;
    for error in &errors {
        writeln!(console.errors, "vlie: {error}")?;
    }
    let finished = if errors.is_empty() { DONE } else { REFUSED };
    if steps.is_empty() {
        writeln!(console.output, "Nothing to change.")?;
    } else {
        writeln!(console.output, "{}", records.summary(&steps))?;
    }
    if apply.dry_run {
        return Ok(finished);
    }
    if !apply.yes && !console.interactive {
        writeln!(
            console.errors,
            "vlie: nothing was changed: stdin isn't a terminal, so pass --yes to apply"
        )?;
        return Ok(REFUSED);
    }
    if steps.is_empty() {
        return Ok(finished);
    }
    console.output.flush()?;
    if !apply.yes && !confirmed(console)? {
        writeln!(console.errors, "vlie: nothing was changed")?;
        return Ok(REFUSED);
    }

    let mut records = records;
    let mut applied = 0;
    let mut apply_errors = Vec::new();
    for step in &steps {
        match step.apply(&mut records) {
            Ok(warnings) => {
                applied += 1;
                for warning in warnings {
                    writeln!(console.errors, "warning: {warning}")?;
                }
            }
            Err(error) => apply_errors.push(error),
        }
    }
    for error in &apply_errors {
        writeln!(console.errors, "vlie: {error}")?;
    }
    writeln!(console.output, "Applied {applied} of {}.", steps.len())?;
    if matches!(request.action, Action::Setup(parts) if parts.mcp || parts.hooks)
        && host.env.find_executable("vlie").is_none()
    {
        writeln!(
            console.errors,
            "warning: `vlie` isn't on PATH, so an agent can't start it"
        )?;
    }
    Ok(if errors.is_empty() && apply_errors.is_empty() {
        DONE
    } else {
        REFUSED
    })
}

fn confirmed(console: &mut Console<'_>) -> io::Result<bool> {
    write!(console.errors, "Apply these changes? [y/N] ")?;
    console.errors.flush()?;
    let mut answer = String::new();
    console.input.read_line(&mut answer)?;
    let answer = answer.trim();
    Ok(answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes"))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::json;

    use super::entry::Entry;
    use super::entry::EntryDaemon;
    use super::*;
    use crate::agent_setup::agents::TargetOs;
    use crate::agent_setup::record::Records;

    fn test_host(root: &Path) -> Host {
        Host {
            env: HostEnv::new(TargetOs::Linux, root.join("home"), Vec::new()),
            project_root: root.join("project"),
            daemon: DaemonEnv::default(),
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
        let record_path = Records::path(&host.env).unwrap();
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

        let request = Request::setup(
            &host,
            &AgentTarget {
                agent: Some("cursor".to_owned()),
                scope: Some(AgentScope::User),
            },
            Parts {
                mcp: true,
                skills: false,
                hooks: false,
            },
        );
        let mut planned = plan(&host, &request).unwrap();
        assert_eq!(planned.steps.len(), 1);

        // Create a competing .bak after preview and before apply.
        let bak = crate::agent_setup::patch::backup_path(&cursor_mcp);
        std::fs::write(&bak, "competing backup\n").unwrap();

        let warnings = planned.steps[0].apply(&mut planned.records).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("a backup appeared since the preview and was kept")),
            "expected competing-backup warning, got: {warnings:?}"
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
        let host = test_host(temp.path());
        let cursor = agents::find("cursor").unwrap();
        let entry = Entry {
            target: cursor.mcp_target(Scope::User).unwrap(),
            path: temp.path().join("mcp.json"),
            document: None,
            current: None,
        };

        let addressed = json!({
            "command": "vlie",
            "args": ["mcp", "--daemon-addr=127.0.0.1:9999", "--token-file", "tok.txt"]
        });
        match entry.daemon_target_for(&host, &addressed) {
            EntryDaemon::Addressed {
                address,
                token_file,
                env_token,
            } => {
                assert_eq!(address, "127.0.0.1:9999");
                assert_eq!(token_file, Some(host.project_root.join("tok.txt")));
                assert_eq!(env_token, None);
            }
            _ => panic!("expected Addressed daemon target"),
        }

        let disabled_flag = json!({
            "command": "vlie",
            "args": ["mcp", "--no-daemon"]
        });
        assert!(matches!(
            entry.daemon_target_for(&host, &disabled_flag),
            EntryDaemon::Disabled
        ));

        let disabled_env = json!({
            "command": "vlie",
            "args": ["mcp"],
            "env": { "VLIE_DAEMON_ENABLED": "false" }
        });
        assert!(matches!(
            entry.daemon_target_for(&host, &disabled_env),
            EntryDaemon::Disabled
        ));
    }
}
