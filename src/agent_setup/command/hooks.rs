// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Post-edit hook entries in agent configuration documents.

use std::path::PathBuf;

use serde_json::{Value, json};

use super::Host;
use super::entry::read_optional;
use super::format_error_chain;
use crate::agent_setup::agents::{AgentAdapter, HookShape, Scope};
use crate::agent_setup::patch::{self, Format};

pub(super) struct Hook {
    pub path: PathBuf,
    pub document: Option<String>,
    key: Vec<&'static str>,
    entry: Value,
    command: String,
    entries: Vec<Value>,
    version: Option<Value>,
    pub executable: bool,
}

impl Hook {
    pub(super) fn read(
        host: &Host,
        agent: &AgentAdapter,
        scope: Scope,
    ) -> Result<Option<Self>, String> {
        let Some(target) = agent.hook else {
            return Ok(None);
        };
        let path = match scope {
            Scope::User => target.user.and_then(|path| path.resolve(&host.env)),
            Scope::Project => Some(host.project_root.join(target.project)),
        };
        let Some(path) = path else {
            return Ok(None);
        };
        let document = read_optional(&path)?;
        let command = format!("vlie agent hook --agent {}", agent.id);
        let script = match target.shape {
            HookShape::ClineScript => Some(format!(
                concat!(
                    "#!/bin/sh\n",
                    "# SPDX-FileCopyrightText: 2026 Vlie Development Team\n",
                    "# SPDX-License-Identifier: Apache-2.0\n",
                    "exec {}\n"
                ),
                command
            )),
            HookShape::OpenCodePlugin => Some(include_str!("hooks/opencode.js").to_owned()),
            HookShape::PiExtension => Some(include_str!("hooks/pi.js").to_owned()),
            HookShape::AmpPlugin => Some(include_str!("hooks/amp.ts").to_owned()),
            _ => None,
        };
        if let Some(script) = script {
            return Ok(Some(Self {
                path,
                document,
                key: Vec::new(),
                entry: json!(script),
                command,
                entries: Vec::new(),
                version: None,
                executable: target.shape == HookShape::ClineScript,
            }));
        }
        let entry = match target.shape {
            HookShape::Kiro => {
                let matcher = concat!(
                    "^(edit|write|fs_write|write_file|edit_file|",
                    "str_replace|create_file|apply_patch|replace_file_content)$"
                );
                json!({
                    "name": "vlie-check",
                    "trigger": target.event,
                    "matcher": matcher,
                    "action": {"type": "command", "command": command}
                })
            }
            HookShape::Grouped => {
                json!({
                    "matcher": "Edit|Write|MultiEdit|apply_patch|edit|write|edit_file|write_file",
                    "hooks": [{"type": "command", "command": command}]
                })
            }
            HookShape::Antigravity => {
                json!({
                    "matcher": "edit_file|write_file",
                    "hooks": [{"type": "command", "command": command}]
                })
            }
            HookShape::Copilot => {
                json!({
                    "type": "command",
                    "matcher": "edit|create|apply_patch|Edit|Write",
                    "bash": command,
                    "powershell": command
                })
            }
            HookShape::Cursor => {
                json!({"command": command, "matcher": "Edit|Write|MultiEdit|edit_file|write_file"})
            }
            HookShape::ClineScript
            | HookShape::OpenCodePlugin
            | HookShape::PiExtension
            | HookShape::AmpPlugin => {
                return Ok(None);
            }
        };
        let key = match target.shape {
            HookShape::Kiro => vec!["hooks"],
            HookShape::Antigravity => vec!["vlie", target.event],
            _ => vec!["hooks", target.event],
        };
        let version = match target.shape {
            HookShape::Kiro => Some(json!("v1")),
            HookShape::Cursor | HookShape::Copilot => Some(json!(1)),
            _ => None,
        };
        let entries = match patch::read_segments(
            Format::Jsonc,
            document.as_deref().unwrap_or_default(),
            &key,
        )
        .map_err(|error| format!("{}: {}", path.display(), format_error_chain(&error)))?
        {
            None => Vec::new(),
            Some(Value::Array(entries)) => entries,
            Some(_) => {
                return Err(format!(
                    "{}: hook event must contain an array",
                    path.display()
                ));
            }
        };
        Ok(Some(Self {
            path,
            document,
            key,
            entry,
            command,
            entries,
            version,
            executable: false,
        }))
    }

    pub(super) fn current(&self) -> bool {
        if self.key.is_empty() {
            self.document.as_deref() == self.entry.as_str()
        } else {
            self.entries.contains(&self.entry)
        }
    }

    fn matching(&self) -> impl Iterator<Item = &Value> {
        let command = self.command.as_str();
        self.entries.iter().filter(move |entry| {
            ["command", "bash", "powershell"]
                .iter()
                .any(|key| entry[*key].as_str() == Some(command))
                || entry["action"]["command"].as_str() == Some(command)
                || entry["hooks"].as_array().is_some_and(|hooks| {
                    hooks
                        .iter()
                        .any(|hook| hook["command"].as_str() == Some(command))
                })
        })
    }

    pub(super) fn installed(&self, records: &crate::agent_setup::record::Records) -> bool {
        self.current()
            || if self.key.is_empty() {
                records.matches(&self.path, self.document.as_deref())
            } else {
                self.matching().next().is_some()
            }
    }

    pub(super) fn changed(&self, install: bool, refresh: bool) -> Result<String, String> {
        if self.key.is_empty() {
            if install && self.document.is_some() && !refresh {
                return Err(format!(
                    "{}: an existing hook script occupies this path",
                    self.path.display()
                ));
            }
            return Ok(if install {
                self.entry.as_str().unwrap_or_default().to_owned()
            } else {
                String::new()
            });
        }
        let format_patch = |error: patch::PatchError| {
            format!("{}: {}", self.path.display(), format_error_chain(&error))
        };
        let mut document = self.document.clone().unwrap_or_default();
        if install
            && let Some(version) = &self.version
            && patch::read(Format::Jsonc, &document, "version")
                .map_err(format_patch)?
                .is_none()
        {
            document = patch::upsert(Format::Jsonc, &document, "version", version)
                .map_err(format_patch)?
                .content;
        }
        if !install || refresh {
            for entry in self.matching() {
                document = patch::edit_json_array(&document, &self.key, entry, false)
                    .map_err(format_patch)?;
                if let Some(handlers) = entry["hooks"].as_array() {
                    let remaining: Vec<_> = handlers
                        .iter()
                        .filter(|handler| handler["command"].as_str() != Some(&self.command))
                        .cloned()
                        .collect();
                    if !remaining.is_empty() {
                        let mut group = entry.clone();
                        group["hooks"] = json!(remaining);
                        document = patch::edit_json_array(&document, &self.key, &group, true)
                            .map_err(format_patch)?;
                    }
                }
            }
        }
        if install {
            patch::edit_json_array(&document, &self.key, &self.entry, true).map_err(format_patch)
        } else {
            Ok(document)
        }
    }
}
