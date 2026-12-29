// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie agent detect` and `status`, which write nothing.

use std::io;
use std::path::Path;

use vlie_ipc::Address;
use vlie_ipc::Endpoint;
use vlie_ipc::Token;

use super::ALL_AGENTS;
use super::Console;
use super::DONE;
use super::Host;
use super::REFUSED;
use super::UNHEALTHY;
use super::entry::Entry;
use super::entry::EntryDaemon;
use super::entry::McpState;
use super::format_error_chain;
use super::named;
use super::skills_dirs;
use crate::agent_setup::agents;
use crate::agent_setup::agents::Scope;
use crate::agent_setup::skills;
use crate::agent_setup::skills::SkillsStatus;
use crate::cli::AgentScope;
use crate::cli::AgentTarget;

pub(super) fn detect(host: &Host, console: &mut Console<'_>) -> io::Result<i32> {
    let records = match crate::agent_setup::record::Records::load(&host.env) {
        Ok(records) => records,
        Err(error) => {
            writeln!(console.errors, "vlie: {error}")?;
            return Ok(REFUSED);
        }
    };
    let detected = agents::detect_all(&host.env);
    if detected.is_empty() {
        writeln!(console.output, "No coding agent detected.")?;
    }
    for agent in detected {
        writeln!(console.output, "{} ({})", agent.id, agent.display_name)?;
        for (name, scope) in [("user", Scope::User), ("project", Scope::Project)] {
            let mcp = match Entry::read(host, agent, scope) {
                Some(Ok(entry)) => match entry.state(host) {
                    McpState::Missing => "missing",
                    McpState::Current => "current",
                    McpState::Outdated => "outdated",
                    McpState::Broken(_) => "can't start",
                },
                Some(Err(error)) => {
                    writeln!(console.errors, "vlie: {error}")?;
                    "unreadable"
                }
                None => "not supported",
            };
            let dir = agent.skills_dir(scope, &host.env, Some(&host.project_root));
            let skills = match dir.map(|dir| skills::status(&dir)) {
                Some(Ok(SkillsStatus::NotInstalled)) => "missing",
                Some(Ok(SkillsStatus::Current { .. })) => "current",
                Some(Ok(SkillsStatus::Outdated { .. })) => "outdated",
                Some(Ok(SkillsStatus::Newer { .. })) => "newer",
                Some(Ok(SkillsStatus::Modified { .. })) => "modified",
                Some(Err(error)) => {
                    writeln!(console.errors, "vlie: {}", format_error_chain(&error))?;
                    "unreadable"
                }
                None => "not supported",
            };
            let hook = match super::hooks::Hook::read(host, agent, scope) {
                Ok(Some(hook)) if hook.installed(&records) => "installed",
                Ok(Some(_)) => "missing",
                Ok(None) => "not supported",
                Err(error) => {
                    writeln!(console.errors, "vlie: {error}")?;
                    "unreadable"
                }
            };
            writeln!(
                console.output,
                "  {name}: MCP entry {mcp}, skills {skills}, post-edit hook {hook}"
            )?;
        }
    }
    Ok(DONE)
}

pub(super) fn status(
    host: &Host,
    target: &AgentTarget,
    console: &mut Console<'_>,
) -> io::Result<i32> {
    let records = match crate::agent_setup::record::Records::load(&host.env) {
        Ok(records) => records,
        Err(error) => {
            writeln!(console.errors, "vlie: {error}")?;
            return Ok(REFUSED);
        }
    };
    let agents = named(target.agent.as_deref().unwrap_or(ALL_AGENTS));
    let scopes: &[Scope] = match target.scope {
        Some(AgentScope::User) => &[Scope::User],
        Some(AgentScope::Project) => &[Scope::Project],
        None => &[Scope::User, Scope::Project],
    };
    let mut found = false;
    let mut unhealthy = false;
    let mut failed = false;
    let mut runtime: Option<tokio::runtime::Runtime> = None;
    for &scope in scopes {
        for agent in &agents {
            match super::hooks::Hook::read(host, agent, scope) {
                Ok(Some(hook)) if hook.installed(&records) || records.contains(&hook.path) => {
                    let state = if host.env.find_executable("vlie").is_none() {
                        "can't start — install vlie on PATH"
                    } else if !hook.current() {
                        "outdated or modified — run vlie agent update"
                    } else {
                        "installed"
                    };
                    unhealthy |= state != "installed";
                    found = true;
                    writeln!(
                        console.output,
                        "{}: post-edit hook in {}: {state}",
                        agent.id,
                        hook.path.display()
                    )?;
                }
                Err(error) => {
                    failed = true;
                    writeln!(console.errors, "vlie: {error}")?;
                }
                _ => {}
            }
            let entry = match Entry::read(host, agent, scope) {
                Some(Ok(entry)) if entry.current.is_some() => entry,
                Some(Err(error)) => {
                    failed = true;
                    writeln!(console.errors, "vlie: {error}")?;
                    continue;
                }
                Some(Ok(_)) | None => continue,
            };
            found = true;
            let state = match entry.state(host) {
                McpState::Missing => continue,
                McpState::Current => "ok".to_owned(),
                McpState::Outdated => "outdated entry — run vlie agent update".to_owned(),
                McpState::Broken(command) => format!(
                    "`{command}` isn't an executable vlie — install vlie on PATH or run vlie agent update"
                ),
            };
            unhealthy |= state != "ok";
            writeln!(
                console.output,
                "{}: MCP entry in {}: {state}",
                agent.id,
                entry.path.display()
            )?;
            let daemon_check = probe_daemon(&entry.daemon_target(host), &mut runtime);
            match daemon_check {
                DaemonCheck::Reachable(target) => {
                    writeln!(console.output, "  daemon: reachable ({target})")?;
                }
                DaemonCheck::NotRunning => {
                    writeln!(console.output, "  daemon: not running (starts on demand)")?;
                }
                DaemonCheck::Disabled => {
                    writeln!(console.output, "  daemon: disabled")?;
                }
                DaemonCheck::Unreachable { target, reason } => {
                    unhealthy = true;
                    writeln!(console.output, "  daemon: unreachable ({target}): {reason}")?;
                }
            }
        }
        for dir in skills_dirs(host, &agents, scope) {
            let state = match skills::status(&dir.path) {
                Ok(SkillsStatus::NotInstalled) => continue,
                Ok(SkillsStatus::Current { version }) => format!("current (v{version})"),
                Ok(SkillsStatus::Outdated {
                    installed_version,
                    binary_version,
                }) => {
                    unhealthy = true;
                    let relation = if installed_version == binary_version {
                        "differs from"
                    } else {
                        "<"
                    };
                    format!(
                        "installed v{installed_version} {relation} binary v{binary_version} — run vlie agent update"
                    )
                }
                Ok(newer @ SkillsStatus::Newer { .. }) => newer.to_string(),
                Ok(modified @ SkillsStatus::Modified { .. }) => {
                    unhealthy = true;
                    format!("{modified} — vlie agent update --force restores them")
                }
                Err(error) => {
                    failed = true;
                    writeln!(
                        console.errors,
                        "vlie: {}: {}",
                        dir.path.display(),
                        format_error_chain(&error)
                    )?;
                    continue;
                }
            };
            found = true;
            writeln!(console.output, "skills in {}: {state}", dir.path.display())?;
        }
    }
    if !found && !failed {
        writeln!(console.output, "Vlie isn't set up for any coding agent.")?;
    }
    Ok(if failed {
        REFUSED
    } else if unhealthy {
        UNHEALTHY
    } else {
        DONE
    })
}

/// Returns a one-line notice when installed Vlie skills or MCP entries are
/// outdated, or `None` when everything installed is current or nothing is
/// installed.
///
/// Unreadable configuration files or skills directories are skipped so callers
/// such as `vlie daemon status` remain non-intrusive.
#[must_use]
pub fn drift_notice(host: &Host) -> Option<String> {
    let all = agents::all();
    let all_refs: Vec<_> = all.iter().collect();
    let mut outdated_mcp = false;
    let mut outdated_skills = false;
    for scope in [Scope::User, Scope::Project] {
        if !outdated_mcp {
            for agent in &all_refs {
                if let Some(Ok(entry)) = Entry::read(host, agent, scope)
                    && entry.is_outdated(host)
                {
                    outdated_mcp = true;
                    break;
                }
            }
        }
        if !outdated_skills {
            for dir in skills_dirs(host, &all_refs, scope) {
                if matches!(skills::status(&dir.path), Ok(SkillsStatus::Outdated { .. })) {
                    outdated_skills = true;
                    break;
                }
            }
        }
    }
    match (outdated_skills, outdated_mcp) {
        (true, true) => {
            Some("Notice: outdated Vlie skills and MCP entries — run vlie agent update".to_owned())
        }
        (true, false) => Some("Notice: outdated Vlie skills — run vlie agent update".to_owned()),
        (false, true) => {
            Some("Notice: outdated Vlie MCP entries — run vlie agent update".to_owned())
        }
        (false, false) => None,
    }
}

enum DaemonCheck {
    Reachable(String),
    NotRunning,
    Disabled,
    Unreachable { target: String, reason: String },
}

fn probe_daemon(
    target: &EntryDaemon,
    runtime: &mut Option<tokio::runtime::Runtime>,
) -> DaemonCheck {
    match target {
        EntryDaemon::Disabled => DaemonCheck::Disabled,
        EntryDaemon::Local { daemon_dir } => {
            let endpoint = match daemon_dir {
                Some(dir) => Endpoint::in_directory(crate::BUILD_ID, Path::new(dir)),
                None => Endpoint::for_build(crate::BUILD_ID),
            };
            let endpoint = match endpoint {
                Ok(endpoint) => endpoint,
                Err(error) => {
                    return DaemonCheck::Unreachable {
                        target: "local".to_owned(),
                        reason: error.to_string(),
                    };
                }
            };
            let rt = match ensure_runtime(runtime) {
                Ok(rt) => rt,
                Err(error) => {
                    return DaemonCheck::Unreachable {
                        target: "local".to_owned(),
                        reason: error.to_string(),
                    };
                }
            };
            match rt.block_on(endpoint.connect()) {
                Ok(_channel) => DaemonCheck::Reachable("local".to_owned()),
                Err(error) if error.is_unserved() => DaemonCheck::NotRunning,
                Err(error) => DaemonCheck::Unreachable {
                    target: "local".to_owned(),
                    reason: error.to_string(),
                },
            }
        }
        EntryDaemon::Addressed {
            address,
            token_file,
            env_token,
        } => {
            let parsed: Address = match address.parse() {
                Ok(parsed) => parsed,
                Err(error) => {
                    return DaemonCheck::Unreachable {
                        target: address.clone(),
                        reason: error.to_string(),
                    };
                }
            };
            let token = match token_file {
                Some(path) => match Token::from_file(path) {
                    Ok(token) => Some(token),
                    Err(error) => {
                        return DaemonCheck::Unreachable {
                            target: address.clone(),
                            reason: format!("token file {}: {error}", path.display()),
                        };
                    }
                },
                None => env_token.as_deref().and_then(Token::new),
            };
            let rt = match ensure_runtime(runtime) {
                Ok(rt) => rt,
                Err(error) => {
                    return DaemonCheck::Unreachable {
                        target: address.clone(),
                        reason: error.to_string(),
                    };
                }
            };
            match rt.block_on(vlie_ipc::connect_at(
                &parsed,
                crate::BUILD_ID,
                token.as_ref(),
            )) {
                Ok(_channel) => DaemonCheck::Reachable(address.clone()),
                Err(vlie_ipc::Error::Closed) => DaemonCheck::Unreachable {
                    target: address.clone(),
                    reason: "connection closed; is the token right?".to_owned(),
                },
                Err(vlie_ipc::Error::NoToken) => DaemonCheck::Unreachable {
                    target: address.clone(),
                    reason: format!(
                        "no token in {} or --token-file",
                        crate::daemon::TOKEN_FILE_VAR
                    ),
                },
                Err(error) => DaemonCheck::Unreachable {
                    target: address.clone(),
                    reason: error.to_string(),
                },
            }
        }
    }
}

fn ensure_runtime(
    slot: &mut Option<tokio::runtime::Runtime>,
) -> io::Result<&tokio::runtime::Runtime> {
    if slot.is_none() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        *slot = Some(rt);
    }
    Ok(slot.as_ref().expect("invariant: runtime initialized above"))
}
