// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One agent's `vlie` entry on disk and the entry this binary writes.

use std::io;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Value;

use super::Host;
use crate::agent_setup::agents::AgentAdapter;
use crate::agent_setup::agents::McpServerSpec;
use crate::agent_setup::agents::McpTarget;
use crate::agent_setup::agents::Scope;

/// The text of the file at `path`, `None` when there is none.
pub(super) fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// One agent's `vlie` entry as it is on disk.
pub(super) struct Entry {
    pub target: McpTarget,
    pub path: PathBuf,
    /// The configuration file's text, `None` when there is no file.
    pub document: Option<String>,
    pub current: Option<Value>,
}

impl Entry {
    /// `None` when the agent has no MCP configuration at `scope`.
    pub(super) fn read(
        host: &Host,
        agent: &'static AgentAdapter,
        scope: Scope,
    ) -> Option<Result<Self, String>> {
        let target = agent.mcp_target(scope)?;
        let Some(path) = agent.mcp_config_path(scope, &host.env, Some(&host.project_root)) else {
            return Some(Err(format!("{}: the home directory is unset", agent.id)));
        };
        let document = match read_optional(&path) {
            Ok(document) => document,
            Err(error) => return Some(Err(error)),
        };
        Some(
            match agent.read_mcp_doc(scope, document.as_deref().unwrap_or_default()) {
                Ok(current) => Ok(Self {
                    target,
                    path,
                    document,
                    current,
                }),
                Err(error) => Err(format!("{}: {error}", path.display())),
            },
        )
    }

    /// The command the current entry runs.
    fn command(&self) -> Option<String> {
        let current = self.current.as_ref()?;
        self.target
            .entry_shape
            .launch(current)
            .map(|(command, _)| command)
    }

    /// The entry this binary writes. A command that runs a `vlie`, the
    /// arguments of `vlie mcp` and the keys the shape doesn't set are the
    /// user's, and stay.
    pub(super) fn desired(&self, host: &Host) -> Value {
        let mut spec = McpServerSpec::default_vlie();
        let launch = self
            .current
            .as_ref()
            .and_then(|current| self.target.entry_shape.launch(current));
        if let Some((command, args)) = launch {
            if resolve_vlie(host, &command).is_some() {
                spec.command = command;
            }
            if args.first() == spec.args.first() {
                spec.args = args;
            }
        }
        let mut entry = self.target.entry_shape.build_entry(&spec);
        if let (Some(Value::Object(current)), Value::Object(built)) = (&self.current, &mut entry) {
            for (key, value) in current {
                if matches!(key.as_str(), "enabled" | "tools") || !built.contains_key(key) {
                    built.insert(key.clone(), value.clone());
                }
            }
        }
        entry
    }

    pub(super) fn state(&self, host: &Host) -> McpState {
        let Some(current) = &self.current else {
            return McpState::Missing;
        };
        match self.command() {
            Some(command) if resolve_vlie(host, &command).is_none() => McpState::Broken(command),
            _ if *current == self.desired(host) => McpState::Current,
            _ => McpState::Outdated,
        }
    }
}

pub(super) enum McpState {
    Missing,
    Current,
    Outdated,
    /// The command doesn't resolve to an executable `vlie`.
    Broken(String),
}

/// The executable `command` runs, when it is a `vlie`.
fn resolve_vlie(host: &Host, command: &str) -> Option<PathBuf> {
    let path = Path::new(command);
    if path.file_stem()? != "vlie" {
        return None;
    }
    if path.components().count() > 1 {
        let path = host.project_root.join(path);
        host.env.is_executable(&path).then_some(path)
    } else {
        host.env.find_executable(command)
    }
}
