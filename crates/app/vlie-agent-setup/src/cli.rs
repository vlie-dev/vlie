// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Agent setup command-line arguments.

use clap::Subcommand;

/// Operations on the coding agents' configuration.
#[derive(Subcommand)]
pub enum AgentCommand {
    /// Check files named by an agent hook event on standard input.
    Hook {
        /// Maximum elapsed time in milliseconds.
        #[arg(long, default_value_t = 2000)]
        timeout_ms: u64,
        /// Agent-specific hook response format.
        #[arg(long, value_parser = agent_names(), ignore_case = true)]
        agent: Option<String>,
    },
    /// List installed agents and what Vlie has in each.
    Detect,
    /// Add Vlie's MCP entry and skills.
    Setup {
        #[command(flatten)]
        target: AgentTarget,
        /// Install only the skills.
        #[arg(long, conflicts_with = "mcp_only")]
        skills_only: bool,
        /// Install post-edit diagnostic hooks where supported.
        #[arg(long)]
        hooks: bool,
        /// Write only the MCP entry.
        #[arg(long)]
        mcp_only: bool,
        #[command(flatten)]
        apply: AgentApply,
    },
    /// Refresh the installed MCP entry and skills.
    Update {
        #[command(flatten)]
        target: AgentTarget,
        /// Overwrite skill files that were modified.
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        apply: AgentApply,
    },
    /// Check installed MCP entries, hooks and skills.
    Status {
        #[command(flatten)]
        target: AgentTarget,
    },
    /// Remove Vlie's MCP entry, hooks and skills.
    Uninstall {
        #[command(flatten)]
        target: AgentTarget,
        #[command(flatten)]
        apply: AgentApply,
    },
}

/// Which agents and which configuration an agent command works on.
#[derive(clap::Args)]
pub struct AgentTarget {
    /// One agent, or all of them.
    #[arg(
        long,
        value_name = "NAME|all",
        value_parser = agent_names(),
        ignore_case = true
    )]
    pub agent: Option<String>,
    /// The user's configuration or the current project's.
    #[arg(long, value_enum)]
    pub scope: Option<AgentScope>,
}

/// How a mutating agent command applies its changes.
#[derive(Copy, Clone, clap::Args)]
pub struct AgentApply {
    /// Print the changes and write nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Apply without asking.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

/// The choices of `vlie agent --scope`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum AgentScope {
    /// Configuration of the user.
    User,
    /// Configuration of the project in the current directory.
    Project,
}

fn agent_names() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(
        crate::agents::all()
            .iter()
            .map(|agent| agent.id)
            .chain([crate::command::ALL_AGENTS]),
    )
}

