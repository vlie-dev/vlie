// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `vlie agent detect` and `status`, which write nothing.

use std::io;

use super::ALL_AGENTS;
use super::Console;
use super::DONE;
use super::Host;
use super::REFUSED;
use super::UNHEALTHY;
use super::entry::Entry;
use super::entry::McpState;
use super::named;
use super::skills_dirs;
use crate::agent_setup::agents;
use crate::agent_setup::agents::Scope;
use crate::agent_setup::skills;
use crate::agent_setup::skills::SkillsStatus;
use crate::cli::AgentScope;
use crate::cli::AgentTarget;

pub(super) fn detect(host: &Host, console: &mut Console<'_>) -> io::Result<i32> {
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
                    writeln!(console.errors, "vlie: {error}")?;
                    "unreadable"
                }
                None => "not supported",
            };
            writeln!(console.output, "  {name}: MCP entry {mcp}, skills {skills}")?;
        }
    }
    Ok(DONE)
}

pub(super) fn status(
    host: &Host,
    target: &AgentTarget,
    console: &mut Console<'_>,
) -> io::Result<i32> {
    let agents = named(target.agent.as_deref().unwrap_or(ALL_AGENTS));
    let scopes: &[Scope] = match target.scope {
        Some(AgentScope::User) => &[Scope::User],
        Some(AgentScope::Project) => &[Scope::Project],
        None => &[Scope::User, Scope::Project],
    };
    let mut found = false;
    let mut unhealthy = false;
    let mut failed = false;
    for &scope in scopes {
        for agent in &agents {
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
                    writeln!(console.errors, "vlie: {}: {error}", dir.path.display())?;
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
