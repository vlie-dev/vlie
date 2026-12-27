// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Static registry table of the 15 supported coding agents (`REQ-6225`).

use super::AgentAdapter;
use super::DetectionProbe;
use super::EntryShape;
use super::HookShape;
use super::HookTarget;
use super::McpTarget;
use super::PatchStrategy;
use super::ProjectMcpTarget;
use super::UserMcpPath;
use super::UserMcpTarget;
use super::UserPathKind;
use crate::agent_setup::patch::Format;

const KEY_MCP_SERVERS: &[&str] = &["mcpServers", "vlie"];
const KEY_MCP_SERVERS_SNAKE: &[&str] = &["mcp_servers", "vlie"];
const KEY_MCP_SERVERS_KEBAB: &[&str] = &["mcp-servers", "vlie"];
const KEY_SERVERS: &[&str] = &["servers", "vlie"];
const KEY_MCP: &[&str] = &["mcp", "vlie"];
const KEY_AMP_MCP_SERVERS: &[&str] = &["amp.mcpServers", "vlie"];
const KEY_CONTEXT_SERVERS: &[&str] = &["context_servers", "vlie"];
const KEY_EXTENSIONS: &[&str] = &["extensions", "vlie"];

const CONTINUE_SEQ_KEY: &[&str] = &["mcpServers"];
const CONTINUE_STANDALONE_DEFAULTS: &[(&str, &str)] =
    &[("name", "vlie"), ("version", "0.0.1"), ("schema", "v1")];

const DEVIN_DIR: UserPathKind = UserPathKind::XdgOrAppData {
    unix: "devin",
    windows: "devin",
};
const DEVIN_MCP_PATH: UserPathKind = UserPathKind::XdgOrAppData {
    unix: "devin/mcp_config.json",
    windows: "devin/mcp_config.json",
};
const WINDSURF_DIR: UserPathKind = UserPathKind::Home(".codeium/windsurf");
const WINDSURF_MCP_PATH: UserPathKind = UserPathKind::Home(".codeium/windsurf/mcp_config.json");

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
            path: UserMcpPath::Fixed(UserPathKind::Home(".claude.json")),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".mcp.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".claude/settings.json")),
            project: ".claude/settings.json",
            event: "PostToolUse",
            shape: HookShape::Grouped,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".codex/config.toml")),
            target: McpTarget {
                format: Format::Toml,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS_SNAKE),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".codex/config.toml",
            target: McpTarget {
                format: Format::Toml,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS_SNAKE),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".codex/hooks.json")),
            project: ".codex/hooks.json",
            event: "PostToolUse",
            shape: HookShape::Grouped,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".cursor/mcp.json")),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".cursor/mcp.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".cursor/hooks.json")),
            project: ".cursor/hooks.json",
            event: "postToolUse",
            shape: HookShape::Cursor,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".copilot/mcp-config.json")),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::TypedLocal,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".vscode/mcp.json",
            target: McpTarget {
                format: Format::Jsonc,
                strategy: PatchStrategy::KeySegments(KEY_SERVERS),
                entry_shape: EntryShape::TypedStdio,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".copilot/hooks/vlie.json")),
            project: ".github/hooks/vlie.json",
            event: "postToolUse",
            shape: HookShape::Copilot,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".gemini/antigravity/mcp_config.json")),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: None,
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".gemini/config/hooks.json")),
            project: ".agents/hooks.json",
            event: "PostToolUse",
            shape: HookShape::Antigravity,
        }),
        user_skills_dir: UserPathKind::Home(".gemini/config/skills"),
        project_skills_dir: ".agents/skills",
    },
    // 6. Devin Desktop / Windsurf
    AgentAdapter {
        id: "windsurf",
        display_name: "Devin Desktop / Windsurf",
        probe: DetectionProbe {
            config_paths: &[WINDSURF_DIR, DEVIN_DIR],
            binaries: &["windsurf"],
        },
        user_mcp: UserMcpTarget {
            path: UserMcpPath::FirstExistingOrDefault {
                candidates: &[
                    (DEVIN_DIR, DEVIN_MCP_PATH),
                    (WINDSURF_DIR, WINDSURF_MCP_PATH),
                ],
                default: WINDSURF_MCP_PATH,
            },
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".devin/mcp_config.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::XdgOrAppData {
                unix: "devin/config.json",
                windows: "devin/config.json",
            }),
            project: ".devin/config.json",
            event: "PostToolUse",
            shape: HookShape::Grouped,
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
            path: UserMcpPath::Fixed(CLINE_MCP_PATH),
            target: McpTarget {
                format: Format::Jsonc,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: None,
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".cline/hooks/PostToolUse")),
            project: ".clinerules/hooks/PostToolUse",
            event: "PostToolUse",
            shape: HookShape::ClineScript,
        }),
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
            path: UserMcpPath::Fixed(UserPathKind::XdgOrAppData {
                unix: "opencode/opencode.json",
                windows: "opencode/opencode.json",
            }),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP),
                entry_shape: EntryShape::CommandArrayLocal,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: "opencode.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP),
                entry_shape: EntryShape::CommandArrayLocal,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::XdgOrAppData {
                unix: "opencode/plugins/vlie-check.js",
                windows: "opencode/plugins/vlie-check.js",
            }),
            project: ".opencode/plugins/vlie-check.js",
            event: "execute.after",
            shape: HookShape::OpenCodePlugin,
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
            path: UserMcpPath::Fixed(UserPathKind::XdgOrAppData {
                unix: "amp/settings.json",
                windows: "amp/settings.json",
            }),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_AMP_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".amp/settings.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_AMP_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::XdgOrAppData {
                unix: "amp/plugins/vlie-check.ts",
                windows: "amp/plugins/vlie-check.ts",
            }),
            project: ".amp/plugins/vlie-check.ts",
            event: "tool.result",
            shape: HookShape::AmpPlugin,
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
            path: UserMcpPath::Fixed(UserPathKind::XdgOrAppData {
                unix: "zed/settings.json",
                windows: "Zed/settings.json",
            }),
            target: McpTarget {
                format: Format::Jsonc,
                strategy: PatchStrategy::KeySegments(KEY_CONTEXT_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".zed/settings.json",
            target: McpTarget {
                format: Format::Jsonc,
                strategy: PatchStrategy::KeySegments(KEY_CONTEXT_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: None,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".pi/agent/mcp.json")),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".pi/mcp.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".pi/agent/extensions/vlie-check.js")),
            project: ".pi/extensions/vlie-check.js",
            event: "tool_result",
            shape: HookShape::PiExtension,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".continue/config.yaml")),
            target: McpTarget {
                format: Format::Yaml,
                strategy: PatchStrategy::YamlNamedSequence {
                    seq_segments: CONTINUE_SEQ_KEY,
                    match_field: "name",
                    match_value: "vlie",
                    empty_doc_defaults: &[],
                },
                entry_shape: EntryShape::ContinueServer,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".continue/mcpServers/vlie.yaml",
            target: McpTarget {
                format: Format::Yaml,
                strategy: PatchStrategy::YamlNamedSequence {
                    seq_segments: CONTINUE_SEQ_KEY,
                    match_field: "name",
                    match_value: "vlie",
                    empty_doc_defaults: CONTINUE_STANDALONE_DEFAULTS,
                },
                entry_shape: EntryShape::ContinueServer,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".continue/settings.json")),
            project: ".continue/settings.json",
            event: "PostToolUse",
            shape: HookShape::Grouped,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".aider.conf.yml")),
            target: McpTarget {
                format: Format::Yaml,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS_KEBAB),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".aider.conf.yml",
            target: McpTarget {
                format: Format::Yaml,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS_KEBAB),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: None,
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
            path: UserMcpPath::Fixed(UserPathKind::XdgOrAppData {
                unix: "goose/config.yaml",
                windows: "Block/goose/config/config.yaml",
            }),
            target: McpTarget {
                format: Format::Yaml,
                strategy: PatchStrategy::KeySegments(KEY_EXTENSIONS),
                entry_shape: EntryShape::GooseExtension,
            },
        },
        project_mcp: None,
        hook: None,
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
            path: UserMcpPath::Fixed(UserPathKind::Home(".kiro/settings/mcp.json")),
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        },
        project_mcp: Some(ProjectMcpTarget {
            relative_path: ".kiro/settings/mcp.json",
            target: McpTarget {
                format: Format::Json,
                strategy: PatchStrategy::KeySegments(KEY_MCP_SERVERS),
                entry_shape: EntryShape::Standard,
            },
        }),
        hook: Some(HookTarget {
            user: Some(UserPathKind::Home(".kiro/hooks/vlie.json")),
            project: ".kiro/hooks/vlie.json",
            event: "PostToolUse",
            shape: HookShape::Kiro,
        }),
        user_skills_dir: UserPathKind::Home(".kiro/skills"),
        project_skills_dir: ".agents/skills",
    },
];
