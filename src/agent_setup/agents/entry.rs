// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The launch specification of `vlie mcp` and the shape each agent's
//! configuration gives it.

use std::collections::BTreeMap;

use serde_json::Map;
use serde_json::Value;

/// Command, arguments, and optional environment variables for launching Vlie's
/// MCP server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpServerSpec {
    /// Executable name or absolute path (for example `"vlie"`).
    pub command: String,
    /// Arguments passed to `command` (for example `["mcp"]`).
    pub args: Vec<String>,
    /// Optional environment variables passed to the server process.
    pub env: BTreeMap<String, String>,
}

impl McpServerSpec {
    /// Returns the default stdio specification (`vlie mcp`) with no extra
    /// environment variables.
    #[must_use]
    pub fn default_vlie() -> Self {
        Self {
            command: "vlie".to_owned(),
            args: vec!["mcp".to_owned()],
            env: BTreeMap::new(),
        }
    }
}

/// Shape of the MCP server entry expected by an agent's configuration schema.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum EntryShape {
    /// Standard `{ "command": ..., "args": [...], ["env": {...}] }` shape.
    Standard,
    /// Local CLI MCP config shape with explicit `"type": "local"` and wildcard
    /// tool allowlist:
    /// `{ "type": "local", "command": ..., "args": [...], "tools": ["*"], ["env": {...}] }`.
    TypedLocal,
    /// VS Code `.vscode/mcp.json` shape:
    /// `{ "type": "stdio", "command": ..., "args": [...], ["env": {...}] }`.
    TypedStdio,
    /// OpenCode shape with command and arguments combined into one list:
    /// `{ "type": "local", "command": [cmd, ...args], ["environment": {...}] }`.
    CommandArrayLocal,
    /// Goose extension shape:
    /// `{ "name": "vlie", "type": "stdio", "enabled": true, "cmd": ..., "args": [...], ["envs": {...}] }`.
    GooseExtension,
    /// Continue YAML sequence entry shape:
    /// `{ "name": "vlie", "command": ..., "args": [...], ["env": {...}] }`.
    ContinueServer,
}

impl EntryShape {
    /// The object key this shape uses for environment variables (`env`,
    /// `environment`, or `envs`).
    #[must_use]
    pub const fn env_key(self) -> &'static str {
        match self {
            Self::Standard | Self::TypedLocal | Self::TypedStdio | Self::ContinueServer => "env",
            Self::CommandArrayLocal => "environment",
            Self::GooseExtension => "envs",
        }
    }

    /// The environment map an existing entry of this shape sets, if any.
    #[must_use]
    pub fn env(self, entry: &Value) -> BTreeMap<String, String> {
        entry
            .get(self.env_key())
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
            .collect()
    }

    /// Renders `spec` into the JSON value shape expected by this agent.
    #[must_use]
    pub fn build_entry(self, spec: &McpServerSpec) -> Value {
        let mut obj = Map::new();
        let args_val = Value::Array(spec.args.iter().cloned().map(Value::String).collect());
        match self {
            Self::Standard => {
                obj.insert("command".to_owned(), Value::String(spec.command.clone()));
                obj.insert("args".to_owned(), args_val);
                insert_env(&mut obj, "env", &spec.env);
            }
            Self::TypedLocal => {
                obj.insert("type".to_owned(), Value::String("local".to_owned()));
                obj.insert("command".to_owned(), Value::String(spec.command.clone()));
                obj.insert("args".to_owned(), args_val);
                obj.insert(
                    "tools".to_owned(),
                    Value::Array(vec![Value::String("*".to_owned())]),
                );
                insert_env(&mut obj, "env", &spec.env);
            }
            Self::TypedStdio => {
                obj.insert("type".to_owned(), Value::String("stdio".to_owned()));
                obj.insert("command".to_owned(), Value::String(spec.command.clone()));
                obj.insert("args".to_owned(), args_val);
                insert_env(&mut obj, "env", &spec.env);
            }
            Self::CommandArrayLocal => {
                let mut command_line = Vec::with_capacity(1 + spec.args.len());
                command_line.push(Value::String(spec.command.clone()));
                command_line.extend(spec.args.iter().cloned().map(Value::String));
                obj.insert("type".to_owned(), Value::String("local".to_owned()));
                obj.insert("command".to_owned(), Value::Array(command_line));
                insert_env(&mut obj, "environment", &spec.env);
            }
            Self::GooseExtension => {
                obj.insert("name".to_owned(), Value::String("vlie".to_owned()));
                obj.insert("type".to_owned(), Value::String("stdio".to_owned()));
                obj.insert("enabled".to_owned(), Value::Bool(true));
                obj.insert("cmd".to_owned(), Value::String(spec.command.clone()));
                obj.insert("args".to_owned(), args_val);
                insert_env(&mut obj, "envs", &spec.env);
            }
            Self::ContinueServer => {
                obj.insert("name".to_owned(), Value::String("vlie".to_owned()));
                obj.insert("command".to_owned(), Value::String(spec.command.clone()));
                obj.insert("args".to_owned(), args_val);
                insert_env(&mut obj, "env", &spec.env);
            }
        }
        Value::Object(obj)
    }
}

impl EntryShape {
    /// The command and arguments an existing entry of this shape launches, or
    /// `None` when it names no command.
    #[must_use]
    pub fn launch(self, entry: &Value) -> Option<(String, Vec<String>)> {
        let strings = |value: Option<&Value>| -> Vec<String> {
            value
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let command = match self {
            Self::CommandArrayLocal => {
                let mut line = strings(entry.get("command")).into_iter();
                return line.next().map(|command| (command, line.collect()));
            }
            Self::GooseExtension => entry.get("cmd"),
            Self::Standard | Self::TypedLocal | Self::TypedStdio | Self::ContinueServer => {
                entry.get("command")
            }
        };
        let command = command.and_then(Value::as_str)?;
        Some((command.to_owned(), strings(entry.get("args"))))
    }
}

fn insert_env(obj: &mut Map<String, Value>, key: &str, env: &BTreeMap<String, String>) {
    if env.is_empty() {
        return;
    }
    let map: Map<String, Value> = env
        .iter()
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    obj.insert(key.to_owned(), Value::Object(map));
}
