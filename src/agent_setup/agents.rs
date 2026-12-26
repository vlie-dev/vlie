// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Table-driven adapters for detecting and wiring the 15 supported coding
//! agents (`REQ-6225`).
//!
//! Each supported agent is defined as one static row in [`AGENTS`]. Detection,
//! scope and OS path resolution, skills directory lookup, and format-preserving
//! MCP configuration patching all run through the same generic methods on
//! [`AgentAdapter`].

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use serde_json::Map;
use serde_json::Value;
use thiserror::Error;

use super::patch::ApplyMode;
use super::patch::FilePatchResult;
use super::patch::Format;
use super::patch::PatchError;
use super::patch::PatchOp;
use super::patch::PatchResult;
use super::patch::apply_file;
use super::patch::read_segments;
use super::patch::remove_segments;
use super::patch::upsert_segments;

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
    /// GitHub Copilot CLI user config shape:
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

/// Format, key path, and entry shape for one scope of an agent's MCP config.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct McpTarget {
    /// Serialization format of the configuration file.
    pub format: Format,
    /// Literal key segments leading to the `vlie` entry.
    pub key_segments: &'static [&'static str],
    /// Schema shape of the `vlie` server entry.
    pub entry_shape: EntryShape,
}

/// User-scope MCP configuration descriptor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct UserMcpTarget {
    /// OS-aware user-level path template.
    pub path: UserPathKind,
    /// Format, key segments, and entry shape.
    pub target: McpTarget,
}

/// Project-scope MCP configuration descriptor.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProjectMcpTarget {
    /// Slash-separated path relative to the project root.
    pub relative_path: &'static str,
    /// Format, key segments, and entry shape.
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

    /// Returns the MCP target descriptor (format, key segments, entry shape)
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
        Ok(read_segments(target.format, doc, target.key_segments)?)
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
        Ok(upsert_segments(
            target.format,
            doc,
            target.key_segments,
            &entry,
        )?)
    }

    /// Removes the `vlie` MCP entry from an in-memory document `doc`.
    ///
    /// # Errors
    ///
    /// Returns [`AdapterError::UnsupportedScope`] if `scope` has no MCP target
    /// or [`AdapterError::Patch`] if parsing or patching fails.
    pub fn unpatch_mcp_doc(&self, scope: Scope, doc: &str) -> Result<PatchResult, AdapterError> {
        let target = self.require_target(scope)?;
        Ok(remove_segments(target.format, doc, target.key_segments)?)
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
        Ok(apply_file(
            &path,
            target.format,
            PatchOp::UpsertSegments {
                segments: target.key_segments,
                entry: &entry,
            },
            mode,
        )?)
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
        Ok(apply_file(
            &path,
            target.format,
            PatchOp::RemoveSegments {
                segments: target.key_segments,
            },
            mode,
        )?)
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

const KEY_MCP_SERVERS: &[&str] = &["mcpServers", "vlie"];
const KEY_MCP_SERVERS_SNAKE: &[&str] = &["mcp_servers", "vlie"];
const KEY_MCP_SERVERS_KEBAB: &[&str] = &["mcp-servers", "vlie"];
const KEY_SERVERS: &[&str] = &["servers", "vlie"];
const KEY_MCP: &[&str] = &["mcp", "vlie"];
const KEY_AMP_MCP_SERVERS: &[&str] = &["amp.mcpServers", "vlie"];
const KEY_CONTEXT_SERVERS: &[&str] = &["context_servers", "vlie"];
const KEY_EXTENSIONS: &[&str] = &["extensions", "vlie"];

const CLINE_STORAGE_DIR: UserPathKind = UserPathKind::PlatformSpecific {
    linux_xdg: "Code/User/globalStorage/saoudrizwan.claude-dev",
    macos_home: "Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev",
    windows_appdata: "Code/User/globalStorage/saoudrizwan.claude-dev",
};

const CLINE_MCP_PATH: UserPathKind = UserPathKind::PlatformSpecific {
    linux_xdg: "Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
    macos_home: "Library/Application Support/Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
    windows_appdata: "Code/User/globalStorage/saoudrizwan.claude-dev/settings/cline_mcp_settings.json",
};

/// The 15 supported coding agents in canonical order.
pub const AGENTS: &[AgentAdapter] = &[
    // 1. Claude Code
    AgentAdapter {
        id: "claude-code",
        display_name: "Claude Code",
        probe: DetectionProbe {
            config_paths: &[
                UserPathKind::Home(".claude"),
                UserPathKind::Home(".claude.json"),
            ],
            binaries: &["claude"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".claude.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".mcp.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".claude/skills"),
        project_skills_dir: ".claude/skills",
    },
    // 2. OpenAI Codex CLI
    AgentAdapter {
        id: "codex",
        display_name: "OpenAI Codex CLI",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".codex")],
            binaries: &["codex"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".codex/config.toml"),
            target: McpTarget {
                format: Format::Toml,
                key_segments: KEY_MCP_SERVERS_SNAKE,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".codex/config.toml",
            target: McpTarget {
                format: Format::Toml,
                key_segments: KEY_MCP_SERVERS_SNAKE,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".agents/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 3. Cursor
    AgentAdapter {
        id: "cursor",
        display_name: "Cursor",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".cursor")],
            binaries: &["cursor"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".cursor/mcp.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".cursor/mcp.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".cursor/skills"),
        project_skills_dir: ".cursor/skills",
    },
    // 4. GitHub Copilot (VS Code & CLI)
    AgentAdapter {
        id: "copilot",
        display_name: "GitHub Copilot",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".copilot")],
            binaries: &["copilot"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".copilot/mcp-config.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::TypedLocal,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".vscode/mcp.json",
            target: McpTarget {
                format: Format::Jsonc,
                key_segments: KEY_SERVERS,
                entry_shape: EntryShape::TypedStdio,
            },
        }),
        user_skills_dir: UserPathKind::Home(".copilot/skills"),
        project_skills_dir: ".github/skills",
    },
    // 5. Google Antigravity
    AgentAdapter {
        id: "antigravity",
        display_name: "Google Antigravity",
        probe: DetectionProbe {
            config_paths: &[
                UserPathKind::Home(".gemini/antigravity"),
                UserPathKind::Home(".gemini/config"),
            ],
            binaries: &["agy", "antigravity"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".gemini/antigravity/mcp_config.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: None,
        user_skills_dir: UserPathKind::Home(".gemini/config/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 6. Devin Desktop / Windsurf
    AgentAdapter {
        id: "windsurf",
        display_name: "Devin Desktop / Windsurf",
        probe: DetectionProbe {
            config_paths: &[
                UserPathKind::Home(".codeium/windsurf"),
                UserPathKind::XdgOrAppData {
                    unix: "devin",
                    windows: "devin",
                },
            ],
            binaries: &["windsurf"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".codeium/windsurf/mcp_config.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".devin/mcp_config.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".codeium/windsurf/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 7. Cline (VS Code)
    AgentAdapter {
        id: "cline",
        display_name: "Cline (VS Code)",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".cline"), CLINE_STORAGE_DIR],
            binaries: &[],
        },
        user_mcp: UserMcpTarget {
            path: CLINE_MCP_PATH,
            target: McpTarget {
                format: Format::Jsonc,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: None,
        user_skills_dir: UserPathKind::Home(".cline/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 8. OpenCode
    AgentAdapter {
        id: "opencode",
        display_name: "OpenCode",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::XdgOrAppData {
                unix: "opencode",
                windows: "opencode",
            }],
            binaries: &["opencode"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::XdgOrAppData {
                unix: "opencode/opencode.json",
                windows: "opencode/opencode.json",
            },
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP,
                entry_shape: EntryShape::CommandArrayLocal,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: "opencode.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP,
                entry_shape: EntryShape::CommandArrayLocal,
            },
        }),
        user_skills_dir: UserPathKind::XdgOrAppData {
            unix: "opencode/skills",
            windows: "opencode/skills",
        },
        project_skills_dir: ".agents/skills",
    },
    // 9. Amp
    AgentAdapter {
        id: "amp",
        display_name: "Amp",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::XdgOrAppData {
                unix: "amp",
                windows: "amp",
            }],
            binaries: &["amp"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::XdgOrAppData {
                unix: "amp/settings.json",
                windows: "amp/settings.json",
            },
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_AMP_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".amp/settings.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_AMP_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::XdgOrAppData {
            unix: "amp/skills",
            windows: "amp/skills",
        },
        project_skills_dir: ".agents/skills",
    },
    // 10. Zed
    AgentAdapter {
        id: "zed",
        display_name: "Zed",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::XdgOrAppData {
                unix: "zed",
                windows: "Zed",
            }],
            binaries: &["zed"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::XdgOrAppData {
                unix: "zed/settings.json",
                windows: "Zed/settings.json",
            },
            target: McpTarget {
                format: Format::Jsonc,
                key_segments: KEY_CONTEXT_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".zed/settings.json",
            target: McpTarget {
                format: Format::Jsonc,
                key_segments: KEY_CONTEXT_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::XdgOrAppData {
            unix: "zed/skills",
            windows: "Zed/skills",
        },
        project_skills_dir: ".agents/skills",
    },
    // 11. Pi (pi-coding-agent)
    AgentAdapter {
        id: "pi",
        display_name: "Pi",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".pi/agent"), UserPathKind::Home(".pi")],
            binaries: &["pi"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".pi/agent/mcp.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".pi/mcp.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".pi/agent/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 12. Continue
    AgentAdapter {
        id: "continue",
        display_name: "Continue",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".continue")],
            binaries: &["cn"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".continue/config.yaml"),
            target: McpTarget {
                format: Format::Yaml,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".continue/mcpServers/vlie.yaml",
            target: McpTarget {
                format: Format::Yaml,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".continue/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 13. Aider
    AgentAdapter {
        id: "aider",
        display_name: "Aider",
        probe: DetectionProbe {
            config_paths: &[
                UserPathKind::Home(".aider"),
                UserPathKind::Home(".aider.conf.yml"),
            ],
            binaries: &["aider"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".aider.conf.yml"),
            target: McpTarget {
                format: Format::Yaml,
                key_segments: KEY_MCP_SERVERS_KEBAB,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".aider.conf.yml",
            target: McpTarget {
                format: Format::Yaml,
                key_segments: KEY_MCP_SERVERS_KEBAB,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".aider/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 14. Goose
    AgentAdapter {
        id: "goose",
        display_name: "Goose",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::XdgOrAppData {
                unix: "goose",
                windows: "Block/goose/config",
            }],
            binaries: &["goose"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::XdgOrAppData {
                unix: "goose/config.yaml",
                windows: "Block/goose/config/config.yaml",
            },
            target: McpTarget {
                format: Format::Yaml,
                key_segments: KEY_EXTENSIONS,
                entry_shape: EntryShape::GooseExtension,
            },
        },
        project_mcp: None,
        user_skills_dir: UserPathKind::XdgOrAppData {
            unix: "goose/skills",
            windows: "Block/goose/skills",
        },
        project_skills_dir: ".agents/skills",
    },
    // 15. Kiro
    AgentAdapter {
        id: "kiro",
        display_name: "Kiro",
        probe: DetectionProbe {
            config_paths: &[UserPathKind::Home(".kiro")],
            binaries: &["kiro", "kiro-cli"],
        },
        user_mcp: UserMcpTarget {
            path: UserPathKind::Home(".kiro/settings/mcp.json"),
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".kiro/settings/mcp.json",
            target: McpTarget {
                format: Format::Json,
                key_segments: KEY_MCP_SERVERS,
                entry_shape: EntryShape::Standard,
            },
        }),
        user_skills_dir: UserPathKind::Home(".kiro/skills"),
        project_skills_dir: ".agents/skills",
    },
];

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
