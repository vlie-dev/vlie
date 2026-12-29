// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One agent's `vlie` entry on disk and the entry this binary writes.

use std::io;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Map;
use serde_json::Value;

use super::Host;
use super::format_error_chain;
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
                Err(error) => Err(format!(
                    "{}: {}",
                    path.display(),
                    format_error_chain(&error)
                )),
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
    /// arguments of `vlie mcp`, unrelated environment entries and the keys the
    /// shape doesn't set are the user's, and stay.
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
        let env_key = self.target.entry_shape.env_key();
        let mut merged_env = self
            .current
            .as_ref()
            .and_then(|current| current.get(env_key))
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new);
        if let Some(address) = &host.daemon.address {
            merged_env.remove(crate::daemon::ADDRESS_VAR);
            merged_env.insert(
                crate::daemon::ADDRESS_ALIAS_VAR.to_owned(),
                Value::String(address.clone()),
            );
        }
        if let Some(path_map) = &host.daemon.path_map {
            merged_env.insert(
                crate::daemon::PATH_MAP_VAR.to_owned(),
                Value::String(path_map.clone()),
            );
        }
        if let Some(token_file) = &host.daemon.token_file {
            merged_env.insert(
                crate::daemon::TOKEN_FILE_VAR.to_owned(),
                Value::String(token_file.clone()),
            );
        }
        merged_env.remove(crate::daemon::TOKEN_VAR);
        let mut entry = self.target.entry_shape.build_entry(&spec);
        if let Value::Object(built) = &mut entry {
            if !merged_env.is_empty() {
                built.insert(env_key.to_owned(), Value::Object(merged_env));
            }
            if let Some(Value::Object(current)) = &self.current {
                for (key, value) in current {
                    if key == env_key {
                        continue;
                    }
                    if matches!(key.as_str(), "enabled" | "tools") || !built.contains_key(key) {
                        built.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        entry
    }

    /// Whether the existing entry on disk contains `VLIE_DAEMON_TOKEN`.
    pub(super) fn has_raw_token(&self) -> bool {
        let Some(current) = &self.current else {
            return false;
        };
        current
            .get(self.target.entry_shape.env_key())
            .and_then(Value::as_object)
            .is_some_and(|env| env.contains_key(crate::daemon::TOKEN_VAR))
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

    /// Whether an existing entry differs from what this binary would write,
    /// independent of whether `vlie` is currently on `PATH`.
    pub(super) fn is_outdated(&self, host: &Host) -> bool {
        self.current
            .as_ref()
            .is_some_and(|current| *current != self.desired(host))
    }

    /// The daemon connection target configured on this entry itself.
    pub(super) fn daemon_target(&self, host: &Host) -> EntryDaemon {
        let Some(current) = &self.current else {
            return EntryDaemon::Local { daemon_dir: None };
        };
        self.daemon_target_for(host, current)
    }

    /// The daemon connection target for a rendered or on-disk entry value.
    pub(super) fn daemon_target_for(&self, host: &Host, value: &Value) -> EntryDaemon {
        let args = self
            .target
            .entry_shape
            .launch(value)
            .map(|(_, args)| args)
            .unwrap_or_default();
        let env = self.target.entry_shape.env(value);
        let no_daemon_flag = args.iter().any(|arg| arg == "--no-daemon");
        let no_daemon_env = env
            .get("VLIE_NO_DAEMON")
            .is_some_and(|value| !value.is_empty() && value != "0");
        let disabled_env = env
            .get("VLIE_DAEMON_ENABLED")
            .is_some_and(|value| value == "false" || value == "0");
        if no_daemon_flag || no_daemon_env || disabled_env {
            return EntryDaemon::Disabled;
        }
        let arg_value = |flag: &str| -> Option<String> {
            let prefix = format!("{flag}=");
            let mut iter = args.iter();
            while let Some(arg) = iter.next() {
                if arg == flag {
                    return iter.next().cloned();
                }
                if let Some(value) = arg.strip_prefix(&prefix) {
                    return Some(value.to_owned());
                }
            }
            None
        };
        let env_non_empty = |key: &str| env.get(key).filter(|value| !value.is_empty()).cloned();
        // A set address (even empty) takes precedence over aliases and the local daemon.
        let address = arg_value("--daemon-addr")
            .or_else(|| env.get(crate::daemon::ADDRESS_VAR).cloned())
            .or_else(|| env.get(crate::daemon::ADDRESS_ALIAS_VAR).cloned());
        if let Some(address) = address {
            let token_file = arg_value("--token-file")
                .or_else(|| env_non_empty(crate::daemon::TOKEN_FILE_VAR))
                .map(|raw| {
                    let path = PathBuf::from(raw);
                    if path.is_relative() {
                        host.project_root.join(path)
                    } else {
                        path
                    }
                });
            let env_token = env_non_empty(crate::daemon::TOKEN_VAR);
            return EntryDaemon::Addressed {
                address,
                token_file,
                env_token,
            };
        }
        let daemon_dir = env_non_empty(crate::daemon::DIRECTORY_VAR).map(PathBuf::from);
        EntryDaemon::Local { daemon_dir }
    }
}

/// The daemon target extracted from one configured MCP entry.
pub(super) enum EntryDaemon {
    /// The entry explicitly disables daemon forwarding.
    Disabled,
    /// The entry connects to the local per-user daemon (started on demand).
    Local { daemon_dir: Option<PathBuf> },
    /// The entry connects to an explicit daemon address.
    Addressed {
        address: String,
        token_file: Option<PathBuf>,
        env_token: Option<String>,
    },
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
