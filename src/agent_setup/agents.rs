// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Table-driven adapters for detecting and wiring the 15 supported coding
//! agents (`REQ-6225`).
//!
//! Each supported agent is defined as one static row in [`AGENTS`]. Detection,
//! scope and OS path resolution, skills directory lookup, and format-preserving
//! MCP configuration patching all run through the same generic methods on
//! [`AgentAdapter`].

mod registry;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Map;
use serde_json::Value;
use thiserror::Error;

pub use self::registry::AGENTS;
use super::patch::ApplyMode;
use super::patch::FilePatchResult;
use super::patch::Format;
use super::patch::PatchError;
use super::patch::PatchOp;
use super::patch::PatchResult;
use super::patch::apply_file;
use super::patch::read_segments;
use super::patch::read_yaml_named_seq;
use super::patch::remove_segments;
use super::patch::remove_yaml_named_seq;
use super::patch::upsert_segments;
use super::patch::upsert_yaml_named_seq;

/// Installation scope for an agent's MCP configuration or skills directory.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// User-wide configuration under the user's home or OS config directory.
    User,
    /// Project-local configuration under the workspace root.
    Project,
}

/// Operating system used to resolve platform-specific agent config paths.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TargetOs {
    /// Linux and other XDG-based Unix systems.
    Linux,
    /// macOS (`~/Library/Application Support` for VS Code storage, XDG or
    /// `~/.config` for CLI tools).
    MacOs,
    /// Windows (`%APPDATA%` / `%USERPROFILE%`).
    Windows,
}

impl TargetOs {
    /// Returns the operating system this binary was compiled for.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Snapshot of host environment paths used for agent detection and path
/// resolution.
///
/// Passing an explicit [`HostEnv`] lets callers and tests resolve Linux,
/// macOS, and Windows layouts or probe fake `HOME` and `PATH` directories
/// without mutating process environment variables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostEnv {
    /// Target operating system for path conventions.
    pub os: TargetOs,
    /// User home directory (`HOME` on Unix, `USERPROFILE` on Windows).
    pub home: Option<PathBuf>,
    /// Optional `XDG_CONFIG_HOME` override on Unix.
    pub xdg_config_home: Option<PathBuf>,
    /// Optional `APPDATA` roaming config directory on Windows.
    pub app_data: Option<PathBuf>,
    /// Directories searched when probing for agent executables on `PATH`.
    pub path_dirs: Vec<PathBuf>,
}

impl HostEnv {
    /// Captures the current process's OS, home/config directories, and `PATH`.
    #[must_use]
    pub fn from_process() -> Self {
        let os = TargetOs::current();
        let home = match os {
            TargetOs::Windows => std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
            TargetOs::Linux | TargetOs::MacOs => std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from),
        };
        let xdg_config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let app_data = std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
        let path_dirs = std::env::var_os("PATH")
            .map(|raw| std::env::split_paths(&raw).collect())
            .unwrap_or_default();
        Self {
            os,
            home,
            xdg_config_home,
            app_data,
            path_dirs,
        }
    }

    /// Constructs a [`HostEnv`] with an explicit OS, home directory, and
    /// `PATH` search directories.
    #[must_use]
    pub fn new(os: TargetOs, home: impl Into<PathBuf>, path_dirs: Vec<PathBuf>) -> Self {
        Self {
            os,
            home: Some(home.into()),
            xdg_config_home: None,
            app_data: None,
            path_dirs,
        }
    }

    fn xdg_config_dir(&self) -> Option<PathBuf> {
        if let Some(xdg) = &self.xdg_config_home {
            return Some(xdg.clone());
        }
        self.home.as_ref().map(|home| home.join(".config"))
    }

    fn windows_app_data_dir(&self) -> Option<PathBuf> {
        if let Some(app_data) = &self.app_data {
            return Some(app_data.clone());
        }
        self.home
            .as_ref()
            .map(|home| join_slash_path(home, "AppData/Roaming"))
    }
}

/// Relative path template rooted at a user-level directory.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UserPathKind {
    /// Path relative to the user's home directory on all operating systems.
    Home(&'static str),
    /// Path relative to `$XDG_CONFIG_HOME` (default `~/.config`) on Linux and
    /// macOS, and `%APPDATA%` (default `%USERPROFILE%\AppData\Roaming`) on
    /// Windows.
    XdgOrAppData {
        /// Slash-separated path under `$XDG_CONFIG_HOME` / `~/.config`.
        unix: &'static str,
        /// Slash-separated path under `%APPDATA%`.
        windows: &'static str,
    },
    /// Path with distinct Linux, macOS, and Windows roots (for example VS Code
    /// global extension storage).
    PlatformSpecific {
        /// Slash-separated path under `$XDG_CONFIG_HOME` / `~/.config` on Linux.
        linux_xdg: &'static str,
        /// Slash-separated path under `~` on macOS.
        macos_home: &'static str,
        /// Slash-separated path under `%APPDATA%` on Windows.
        windows_appdata: &'static str,
    },
}

impl UserPathKind {
    /// Resolves this template against `env`, returning `None` if the required
    /// base directory is unavailable.
    #[must_use]
    pub fn resolve(self, env: &HostEnv) -> Option<PathBuf> {
        match self {
            Self::Home(rel) => env.home.as_deref().map(|base| join_slash_path(base, rel)),
            Self::XdgOrAppData { unix, windows } => match env.os {
                TargetOs::Linux | TargetOs::MacOs => env
                    .xdg_config_dir()
                    .map(|base| join_slash_path(&base, unix)),
                TargetOs::Windows => env
                    .windows_app_data_dir()
                    .map(|base| join_slash_path(&base, windows)),
            },
            Self::PlatformSpecific {
                linux_xdg,
                macos_home,
                windows_appdata,
            } => match env.os {
                TargetOs::Linux => env
                    .xdg_config_dir()
                    .map(|base| join_slash_path(&base, linux_xdg)),
                TargetOs::MacOs => env
                    .home
                    .as_deref()
                    .map(|base| join_slash_path(base, macos_home)),
                TargetOs::Windows => env
                    .windows_app_data_dir()
                    .map(|base| join_slash_path(&base, windows_appdata)),
            },
        }
    }
}

/// Strategy for resolving a user-scope MCP configuration file path.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UserMcpPath {
    /// Single deterministic OS-aware user path.
    Fixed(UserPathKind),
    /// Selects the first `(probe, target)` pair whose `probe` path exists on
    /// disk, falling back to `default` when no variant is installed yet.
    FirstExistingOrDefault {
        /// Ordered `(installed_probe, mcp_config_target)` pairs.
        candidates: &'static [(UserPathKind, UserPathKind)],
        /// Default target used when none of `candidates` exist yet.
        default: UserPathKind,
    },
}

impl UserMcpPath {
    /// Resolves the active user-scope MCP configuration path under `env`.
    #[must_use]
    pub fn resolve(self, env: &HostEnv) -> Option<PathBuf> {
        match self {
            Self::Fixed(kind) => kind.resolve(env),
            Self::FirstExistingOrDefault {
                candidates,
                default,
            } => {
                for &(probe, target) in candidates {
                    if probe.resolve(env).is_some_and(|p| p.exists()) {
                        return target.resolve(env);
                    }
                }
                default.resolve(env)
            }
        }
    }
}

/// Signals used to detect whether an agent is installed on the host.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DetectionProbe {
    /// User-level configuration files or directories whose existence indicates
    /// the agent is installed.
    pub config_paths: &'static [UserPathKind],
    /// Executable names on `PATH` whose presence indicates the agent is
    /// installed.
    pub binaries: &'static [&'static str],
}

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

/// How an agent's MCP entry is located and patched inside its config file.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum PatchStrategy {
    /// Object, table, or mapping entry addressed by literal key segments.
    KeySegments(&'static [&'static str]),
    /// Named element inside a YAML sequence (for example Continue's
    /// `mcpServers` list matched by `name == "vlie"`).
    YamlNamedSequence {
        /// Literal mapping segments leading to the YAML sequence.
        seq_segments: &'static [&'static str],
        /// Field name identifying the target sequence element.
        match_field: &'static str,
        /// Field value identifying the target sequence element.
        match_value: &'static str,
        /// Top-level scalar metadata defaults written only when creating a new
        /// standalone YAML file from empty content.
        empty_doc_defaults: &'static [(&'static str, &'static str)],
    },
}

/// Format, patch strategy, and entry shape for one scope of an agent's MCP
/// configuration.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct McpTarget {
    /// Serialization format of the configuration file.
    pub format: Format,
    /// Strategy locating the `vlie` entry inside the document.
    pub strategy: PatchStrategy,
    /// Schema shape of the `vlie` server entry.
    pub entry_shape: EntryShape,
}

/// User-scope MCP configuration descriptor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UserMcpTarget {
    /// OS-aware user-level path resolution rule.
    pub path: UserMcpPath,
    /// Format, patch strategy, and entry shape.
    pub target: McpTarget,
}

/// Project-scope MCP configuration descriptor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProjectMcpTarget {
    /// Slash-separated path relative to the project root.
    pub relative_path: &'static str,
    /// Format, patch strategy, and entry shape.
    pub target: McpTarget,
}

/// Errors returned by [`AgentAdapter`] operations.
#[derive(Debug, Error)]
pub enum AdapterError {
    /// The agent does not support MCP configuration at `scope`.
    #[error("agent `{agent}` does not support {scope:?} MCP configuration")]
    UnsupportedScope {
        /// Identifier of the agent.
        agent: &'static str,
        /// Unsupported scope that was requested.
        scope: Scope,
    },
    /// The user-scope path could not be resolved because `HOME` / OS config
    /// directory is unset.
    #[error("cannot resolve {scope:?} path for agent `{agent}`: home directory is unset")]
    MissingHome {
        /// Identifier of the agent.
        agent: &'static str,
        /// Scope that needed the home or config directory.
        scope: Scope,
    },
    /// A project-scope operation was invoked without a project root path.
    #[error("project root is required for project-scope operation on agent `{agent}`")]
    MissingProjectRoot {
        /// Identifier of the agent.
        agent: &'static str,
    },
    /// Underlying format-preserving patcher error.
    #[error(transparent)]
    Patch(#[from] PatchError),
}

/// One row in the table of supported coding agents.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentAdapter {
    /// Stable lowercase identifier used in CLI flags (`--agent <id>`).
    pub id: &'static str,
    /// Human-readable agent name.
    pub display_name: &'static str,
    /// Filesystem and `PATH` probes used to detect whether the agent is
    /// installed.
    pub probe: DetectionProbe,
    /// User-scope MCP configuration target.
    pub user_mcp: UserMcpTarget,
    /// Optional project-scope MCP configuration target (`None` when the agent
    /// only loads MCP servers from its user-level config).
    pub project_mcp: Option<ProjectMcpTarget>,
    /// User-scope skills directory template.
    pub user_skills_dir: UserPathKind,
    /// Project-scope skills directory relative to the project root.
    pub project_skills_dir: &'static str,
}

impl AgentAdapter {
    /// Returns `true` when any configured path or `PATH` binary for this agent
    /// is present in `env`.
    #[must_use]
    pub fn detect(&self, env: &HostEnv) -> bool {
        let has_config = self
            .probe
            .config_paths
            .iter()
            .filter_map(|template| template.resolve(env))
            .any(|path| path.exists());
        if has_config {
            return true;
        }
        self.probe
            .binaries
            .iter()
            .any(|bin| binary_on_path(bin, env))
    }

    /// Returns the MCP target descriptor (format, patch strategy, entry shape)
    /// for `scope`, or `None` if this agent does not support MCP configuration
    /// at `scope`.
    #[must_use]
    pub const fn mcp_target(&self, scope: Scope) -> Option<McpTarget> {
        match scope {
            Scope::User => Some(self.user_mcp.target),
            Scope::Project => match self.project_mcp {
                Some(project) => Some(project.target),
                None => None,
            },
        }
    }

    /// Resolves the MCP configuration file path for `scope`.
    ///
    /// Returns `None` if `scope` is unsupported for this agent, if `scope` is
    /// [`Scope::User`] and the required base directory is unset in `env`, or
    /// if `scope` is [`Scope::Project`] and `project_root` is `None`.
    #[must_use]
    pub fn mcp_config_path(
        &self,
        scope: Scope,
        env: &HostEnv,
        project_root: Option<&Path>,
    ) -> Option<PathBuf> {
        match scope {
            Scope::User => self.user_mcp.path.resolve(env),
            Scope::Project => {
                let project = self.project_mcp?;
                let root = project_root?;
                Some(join_slash_path(root, project.relative_path))
            }
        }
    }

    /// Resolves the skills directory for `scope`.
    ///
    /// Agents that share the project-scope `.agents/skills` convention resolve
    /// to the exact same path so callers can deduplicate installs cleanly.
    #[must_use]
    pub fn skills_dir(
        &self,
        scope: Scope,
        env: &HostEnv,
        project_root: Option<&Path>,
    ) -> Option<PathBuf> {
        match scope {
            Scope::User => self.user_skills_dir.resolve(env),
            Scope::Project => {
                project_root.map(|root| join_slash_path(root, self.project_skills_dir))
            }
        }
    }

    /// Renders `spec` into the MCP entry JSON value for `scope`.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`] when this agent has no MCP
    /// target at `scope`.
    pub fn render_mcp_entry(
        &self,
        scope: Scope,
        spec: &McpServerSpec,
    ) -> Result<Value, AdapterError> {
        let target = self.require_target(scope)?;
        Ok(target.entry_shape.build_entry(spec))
    }

    /// Reads the current `vlie` MCP entry from an in-memory document `doc`.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`] if `scope` has no MCP target
    /// or [`AdapterError::Patch`] if parsing or key lookup fails.
    pub fn read_mcp_doc(&self, scope: Scope, doc: &str) -> Result<Option<Value>, AdapterError> {
        let target = self.require_target(scope)?;
        match target.strategy {
            PatchStrategy::KeySegments(segments) => {
                Ok(read_segments(target.format, doc, segments)?)
            }
            PatchStrategy::YamlNamedSequence {
                seq_segments,
                match_field,
                match_value,
                ..
            } => Ok(read_yaml_named_seq(
                doc,
                seq_segments,
                match_field,
                match_value,
            )?),
        }
    }

    /// Upserts the `vlie` MCP entry into an in-memory document `doc`.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`] if `scope` has no MCP target
    /// or [`AdapterError::Patch`] if parsing or patching fails.
    pub fn patch_mcp_doc(
        &self,
        scope: Scope,
        doc: &str,
        spec: &McpServerSpec,
    ) -> Result<PatchResult, AdapterError> {
        let target = self.require_target(scope)?;
        let entry = target.entry_shape.build_entry(spec);
        match target.strategy {
            PatchStrategy::KeySegments(segments) => {
                Ok(upsert_segments(target.format, doc, segments, &entry)?)
            }
            PatchStrategy::YamlNamedSequence {
                seq_segments,
                match_field,
                match_value,
                empty_doc_defaults,
            } => Ok(upsert_yaml_named_seq(
                doc,
                seq_segments,
                match_field,
                match_value,
                &entry,
                empty_doc_defaults,
            )?),
        }
    }

    /// Removes the `vlie` MCP entry from an in-memory document `doc`.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`] if `scope` has no MCP target
    /// or [`AdapterError::Patch`] if parsing or patching fails.
    pub fn unpatch_mcp_doc(&self, scope: Scope, doc: &str) -> Result<PatchResult, AdapterError> {
        let target = self.require_target(scope)?;
        match target.strategy {
            PatchStrategy::KeySegments(segments) => {
                Ok(remove_segments(target.format, doc, segments)?)
            }
            PatchStrategy::YamlNamedSequence {
                seq_segments,
                match_field,
                match_value,
                ..
            } => Ok(remove_yaml_named_seq(
                doc,
                seq_segments,
                match_field,
                match_value,
            )?),
        }
    }

    /// Patches this agent's MCP configuration file on disk through the
    /// format-preserving patcher.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`], [`AdapterError::MissingHome`],
    /// [`AdapterError::MissingProjectRoot`], or [`AdapterError::Patch`].
    pub fn patch_mcp(
        &self,
        scope: Scope,
        env: &HostEnv,
        project_root: Option<&Path>,
        spec: &McpServerSpec,
        mode: ApplyMode,
    ) -> Result<FilePatchResult, AdapterError> {
        let target = self.require_target(scope)?;
        let path = self.require_mcp_path(scope, env, project_root)?;
        let entry = target.entry_shape.build_entry(spec);
        let op = match target.strategy {
            PatchStrategy::KeySegments(segments) => PatchOp::UpsertSegments {
                segments,
                entry: &entry,
            },
            PatchStrategy::YamlNamedSequence {
                seq_segments,
                match_field,
                match_value,
                empty_doc_defaults,
            } => PatchOp::UpsertYamlNamedSeq {
                seq_segments,
                match_field,
                match_value,
                entry: &entry,
                empty_doc_defaults,
            },
        };
        Ok(apply_file(&path, target.format, op, mode)?)
    }

    /// Removes the `vlie` entry from this agent's MCP configuration file on
    /// disk through the format-preserving patcher.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`], [`AdapterError::MissingHome`],
    /// [`AdapterError::MissingProjectRoot`], or [`AdapterError::Patch`].
    pub fn unpatch_mcp(
        &self,
        scope: Scope,
        env: &HostEnv,
        project_root: Option<&Path>,
        mode: ApplyMode,
    ) -> Result<FilePatchResult, AdapterError> {
        let target = self.require_target(scope)?;
        let path = self.require_mcp_path(scope, env, project_root)?;
        let op = match target.strategy {
            PatchStrategy::KeySegments(segments) => PatchOp::RemoveSegments { segments },
            PatchStrategy::YamlNamedSequence {
                seq_segments,
                match_field,
                match_value,
                ..
            } => PatchOp::RemoveYamlNamedSeq {
                seq_segments,
                match_field,
                match_value,
            },
        };
        Ok(apply_file(&path, target.format, op, mode)?)
    }

    fn require_target(&self, scope: Scope) -> Result<McpTarget, AdapterError> {
        self.mcp_target(scope)
            .ok_or(AdapterError::UnsupportedScope {
                agent: self.id,
                scope,
            })
    }

    fn require_mcp_path(
        &self,
        scope: Scope,
        env: &HostEnv,
        project_root: Option<&Path>,
    ) -> Result<PathBuf, AdapterError> {
        match scope {
            Scope::User => self
                .user_mcp
                .path
                .resolve(env)
                .ok_or(AdapterError::MissingHome {
                    agent: self.id,
                    scope,
                }),
            Scope::Project => {
                let project = self.project_mcp.ok_or(AdapterError::UnsupportedScope {
                    agent: self.id,
                    scope,
                })?;
                let root =
                    project_root.ok_or(AdapterError::MissingProjectRoot { agent: self.id })?;
                Ok(join_slash_path(root, project.relative_path))
            }
        }
    }
}

/// Returns all supported coding agent adapters in canonical order.
#[must_use]
pub const fn all() -> &'static [AgentAdapter] {
    AGENTS
}

/// Looks up an adapter by its stable identifier (case-insensitive ASCII).
#[must_use]
pub fn find(id: &str) -> Option<&'static AgentAdapter> {
    AGENTS
        .iter()
        .find(|adapter| adapter.id.eq_ignore_ascii_case(id))
}

/// Returns all adapters detected as installed under `env`.
#[must_use]
pub fn detect_all(env: &HostEnv) -> Vec<&'static AgentAdapter> {
    AGENTS
        .iter()
        .filter(|adapter| adapter.detect(env))
        .collect()
}

fn join_slash_path(base: &Path, relative: &str) -> PathBuf {
    let mut out = base.to_path_buf();
    for segment in relative.split('/') {
        if !segment.is_empty() {
            out.push(segment);
        }
    }
    out
}

fn binary_on_path(binary: &str, env: &HostEnv) -> bool {
    for dir in &env.path_dirs {
        match env.os {
            TargetOs::Windows => {
                for suffix in ["", ".exe", ".cmd", ".bat"] {
                    let candidate = dir.join(format!("{binary}{suffix}"));
                    if candidate.is_file() {
                        return true;
                    }
                }
            }
            TargetOs::Linux | TargetOs::MacOs => {
                let candidate = dir.join(binary);
                if is_unix_executable(&candidate) {
                    return true;
                }
            }
        }
    }
    false
}

fn is_unix_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}
