// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `vlie` command line (`SPC-0750`), parsed by the `vlie` client and by
//! the `vlied` engine it runs, so both read one surface.

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::terminal::{ColorChoice, TerminalState};
use crate::usage::UsageError;

/// The parsed `vlie` command line.
#[derive(Parser)]
#[command(
    name = "vlie",
    about = "Vlie — JVM semantic platform",
    version,
    help_template = concat!(
        "{about}\n\n{usage-heading} {usage}\n\n{subcommands}\n\nGlobal options:\n",
        "  -f, --format FORMAT    --log-format FORMAT\n",
        "  --config PATH          --color WHEN\n",
        "  -q, --quiet            -v, --verbose\n",
        "  --no-daemon            --daemon-addr ADDR\n",
        "  --path-map MAP         --token-file PATH\n",
        "  -h, --help             -V, --version\n",
        "\nSee vlie <command> --help for details.\n"
    )
)]
pub struct Cli {
    /// Output format.
    #[arg(long, short = 'f', value_enum, default_value = "text", global = true)]
    pub format: OutputFormat,

    /// Stderr logs.
    #[arg(
        long,
        value_name = "FORMAT",
        value_enum,
        default_value = "human",
        global = true
    )]
    pub log_format: LogFormat,

    /// .vlie.toml path.
    #[arg(long, value_name = "PATH", global = true)]
    pub config: Option<PathBuf>,

    /// Color.
    #[arg(long, value_enum, default_value = "auto", global = true)]
    pub color: ColorChoice,

    /// Hide progress.
    #[arg(long, short = 'q', global = true, conflicts_with = "verbose")]
    pub quiet: bool,

    /// Verbose output.
    #[arg(long, short = 'v', global = true)]
    pub verbose: bool,

    /// Bypass daemon.
    #[arg(long, global = true)]
    pub no_daemon: bool,

    /// Daemon address.
    #[arg(long, value_name = "ADDR", global = true)]
    pub daemon_addr: Option<String>,

    /// Map client:daemon roots.
    #[arg(long, value_name = "MAP", global = true)]
    pub path_map: Vec<String>,

    /// TCP bearer token.
    #[arg(long, value_name = "PATH", global = true)]
    pub token_file: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

/// The project root for a human CLI command eligible for release notices.
pub fn release_notice_root(cli: &Cli) -> Option<&Path> {
    if cli.format != OutputFormat::Text || matches!(cli.log_format, LogFormat::Json) || cli.quiet {
        return None;
    }
    let root = match &cli.command {
        Some(Commands::Check(check)) if !check.agent_hook && !check.dump_cst => {
            Some(check.project.as_path())
        }
        Some(Commands::Sync { offline: true, .. }) => return None,
        Some(Commands::Sync { project_dir, .. } | Commands::Fix { project_dir, .. }) => {
            Some(project_dir.as_path())
        }
        Some(Commands::Doctor { .. }) => return None,
        Some(Commands::Rename { workspace, .. }) => Some(workspace.root.as_path()),
        Some(
            Commands::Def(query)
            | Commands::TypeDef(query)
            | Commands::Impls(query)
            | Commands::Refs(query)
            | Commands::Hierarchy { query, .. },
        ) => Some(query.workspace.root.as_path()),
        Some(Commands::Hover(query) | Commands::TypeAt(query)) => {
            Some(query.workspace.root.as_path())
        }
        Some(Commands::Symbols(query)) => Some(query.workspace.root.as_path()),
        Some(Commands::Outline(query)) => Some(query.workspace.root.as_path()),
        Some(Commands::Trust { grant, revoke }) => grant.as_deref().or(revoke.as_deref()),
        Some(Commands::Daemon {
            command: DaemonCommand::Logs { format, .. },
        }) if *format != OutputFormat::Text => return None,
        Some(Commands::Fmt {
            paths,
            stdin_filepath,
            ..
        }) => stdin_filepath
            .as_deref()
            .or_else(|| paths.first().map(PathBuf::as_path)),
        Some(Commands::Refactor { root, .. }) => root.as_deref(),
        Some(Commands::Run { .. } | Commands::Eval { .. }) => return None,
        Some(
            Commands::Version { json: true }
            | Commands::Lsp { .. }
            | Commands::Mcp { .. }
            | Commands::Agent {
                command: AgentCommand::Hook { .. },
            }
            | Commands::Bench { .. }
            | Commands::PanicProbe { .. },
        ) => return None,
        Some(Commands::Check(_)) => return None,
        _ => None,
    };
    Some(root.unwrap_or_else(|| Path::new(".")))
}

/// The `vlie` subcommands.
#[derive(Subcommand)]
pub enum Commands {
    /// Manage daemon.
    Daemon {
        /// Lifecycle or inspection operation.
        #[command(subcommand)]
        command: DaemonCommand,
    },
    /// Sync build model.
    Sync {
        /// Project root (default: current directory).
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,

        /// Override detected build system: gradle | maven | bazel.
        #[arg(long, value_parser = parse_build_system)]
        build_system: Option<BuildSystem>,

        /// Skip network dependency downloads (use local cache only).
        #[arg(long)]
        offline: bool,

        /// Allow downloads even when workspace sync is configured offline.
        #[arg(long, conflicts_with = "offline")]
        online: bool,

        /// Maximum seconds per build-tool invocation.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=u64::from(u32::MAX)))]
        timeout_secs: Option<u64>,

        /// Maven profile (repeatable, replaces configured profiles).
        #[arg(long, value_parser = parse_maven_profile)]
        maven_profile: Vec<String>,

        /// Maven user property (repeatable NAME=VALUE).
        #[arg(long, value_parser = parse_sync_property)]
        maven_property: Vec<(String, String)>,

        /// Gradle project property (repeatable NAME=VALUE).
        #[arg(long, value_parser = parse_sync_property)]
        gradle_property: Vec<(String, String)>,

        /// Workspace-relative Gradle init script (repeatable).
        #[arg(long, value_parser = parse_gradle_init_script)]
        gradle_init_script: Vec<PathBuf>,

        /// Bazel target pattern limiting import (repeatable, replaces configured
        /// targets; for example `//services/...`).
        #[arg(
            long,
            value_name = "PATTERN",
            allow_hyphen_values = true,
            value_parser = parse_bazel_target
        )]
        bazel_target: Vec<String>,

        /// Compile the whole Maven project, even one built since it last
        /// changed or with no annotation processor.
        #[arg(long)]
        build: bool,

        /// Discard the existing model and rebuild it from the build tool,
        /// reusing nothing an earlier or interrupted sync left.
        #[arg(long)]
        resync: bool,

        /// Whether the sync captures the diagnostics the build's own javac
        /// reports while it compiles: `on` captures them into
        /// .vlie/captured.json, `off` builds no capture plugin and
        /// replaces an earlier capture with a record that says it is off.
        /// The model is the same either way.
        #[arg(long, value_enum, default_value = "on")]
        capture: CaptureArg,

        /// Trust the workspace before syncing.
        #[arg(long)]
        trust: bool,

        /// Sync a missing or stale model before answering, using the last
        /// sync options. Staleness includes changed build files, missing
        /// hashes, or an older model feature level.
        #[arg(
            long,
            hide = true,
            conflicts_with_all = ["build_system", "offline", "online", "timeout_secs", "maven_profile", "maven_property", "gradle_property", "gradle_init_script", "bazel_target", "build", "resync", "capture", "trust"]
        )]
        if_stale: bool,
    },
    /// Write .vlie.toml.
    Init {
        /// Record the build system in the file: gradle | maven | bazel.
        #[arg(long, value_parser = parse_build_system)]
        build_system: Option<BuildSystem>,

        /// Set `[project] java_version` to N.
        #[arg(long, value_name = "N")]
        java_version: Option<u8>,

        /// Set `[project] kotlin_version` to the latest supported release.
        #[arg(long)]
        kotlin: bool,
    },
    /// Workspace trust.
    Trust {
        /// Revoke trust for DIR (default: current directory).
        #[arg(long, value_name = "DIR", num_args = 0..=1, default_missing_value = ".")]
        revoke: Option<PathBuf>,
        /// Grant trust for DIR (default: current directory) without running a build.
        #[arg(long, value_name = "DIR", num_args = 0..=1, default_missing_value = ".", conflicts_with = "revoke")]
        grant: Option<PathBuf>,
    },
    /// Diagnose setup.
    #[command(long_about = "Diagnose workspace setup. Supports --format text and --format json.")]
    Doctor {
        /// Workspace directory (defaults to the current directory).
        #[arg(long, default_value = ".", value_name = "DIR")]
        project: PathBuf,
    },
    /// Check sources.
    Check(Box<CheckArgs>),
    /// Rename.
    #[command(long_about = "Preview or apply a semantic rename.")]
    Rename {
        /// Declaration target.
        target: String,
        /// New declaration name.
        new_name: String,
        /// Write the rename atomically.
        #[arg(long)]
        apply: bool,
        /// Permit writes to dirty files or a workspace without git.
        #[arg(long, requires = "apply")]
        allow_dirty: bool,
        #[command(flatten)]
        workspace: QueryWorkspace,
    },
    /// Run Starlark.
    #[command(
        long_about = "Run a Starlark script over the workspace: a packaged one by its name, or a `.star` file. \
                            Transforms preview a unified diff by default; other results go to stdout as JSON. `print` goes to stderr."
    )]
    Run {
        /// A packaged script's name, or the path of a `.star` file.
        #[arg(value_name = "NAME|PATH")]
        script: String,

        /// Give the script's argument NAME a value; repeat it for a list.
        #[arg(long = "arg", value_name = "NAME=VALUE", value_parser = parse_script_arg)]
        args: Vec<(String, String)>,

        #[command(flatten)]
        workspace: ScriptWorkspace,
        #[command(flatten)]
        evaluation: EvaluationOptions,

        #[command(flatten)]
        transform: TransformOptions,
    },
    /// Eval Starlark.
    #[command(
        long_about = "Evaluate Starlark text over the workspace. The value of its last expression \
                            goes to stdout as JSON and `print` to stderr."
    )]
    Eval {
        /// The script text.
        code: String,

        #[command(flatten)]
        workspace: ScriptWorkspace,
        #[command(flatten)]
        evaluation: EvaluationOptions,
    },
    /// Find a definition.
    Def(NavigationArgs),
    /// Find a type definition.
    TypeDef(NavigationArgs),
    /// Find implementations.
    Impls(NavigationArgs),
    /// Find references.
    Refs(NavigationArgs),
    /// Explore a hierarchy.
    #[command(group(clap::ArgGroup::new("kind").required(true).args(["call", "type_hierarchy"])))]
    Hierarchy {
        #[command(flatten)]
        query: NavigationArgs,
        /// Call hierarchy.
        #[arg(long)]
        call: bool,
        /// Type hierarchy.
        #[arg(long = "type")]
        type_hierarchy: bool,
        /// Incoming calls or subtypes.
        #[arg(long = "in", conflicts_with = "outgoing")]
        incoming: bool,
        /// Outgoing calls or supertypes (default).
        #[arg(long = "out")]
        outgoing: bool,
    },
    /// Search symbols.
    Symbols(SymbolsArgs),
    /// Outline a file.
    Outline(OutlineArgs),
    /// Show hover text.
    Hover(TargetArgs),
    /// Show a type.
    TypeAt(TargetArgs),
    /// Format sources.
    Fmt {
        /// Files, directories, or glob patterns to format (default: current directory).
        paths: Vec<PathBuf>,

        /// Exit 1 if any file would be reformatted without writing changes.
        #[arg(long)]
        check: bool,

        /// Print a unified diff of formatting changes without writing files.
        #[arg(long)]
        diff: bool,

        /// Organize each file's imports before formatting it: remove duplicate
        /// imports (and, in Java, unused ones) and order the rest.
        #[arg(long)]
        organize_imports: bool,

        /// Bypass any format cache and reformat every target file.
        #[arg(long)]
        no_cache: bool,

        /// Format only files changed since this git ref (`git merge-base HEAD <REF>`).
        #[arg(long, value_name = "REF")]
        changed_since: Option<String>,

        /// Read source text from stdin and write formatted output to stdout.
        #[arg(long)]
        stdin: bool,

        /// Language for `--stdin` (`java` or `kotlin`).
        #[arg(long, value_name = "LANG")]
        language: Option<String>,

        /// Logical path of the `--stdin` input: settings resolve against it
        /// (it need not exist) and its extension names the language.
        #[arg(long, value_name = "PATH")]
        stdin_filepath: Option<PathBuf>,
    },
    /// Preview/apply fix.
    Fix {
        /// Target file (`<path>`) or diagnostic position (`<path>:<line>:<column>`).
        #[arg(
            value_name = "TARGET",
            required_unless_present_any = ["restore", "discard"],
            conflicts_with_all = ["restore", "discard"]
        )]
        target: Option<String>,

        /// Stable identifier of the fix to preview or apply.
        #[arg(
            long,
            value_name = "ID",
            required_unless_present_any = ["restore", "discard"],
            conflicts_with_all = ["restore", "discard"]
        )]
        fix: Option<String>,

        /// Write the fix to disk instead of printing a unified diff preview.
        #[arg(long, conflicts_with_all = ["restore", "discard"])]
        apply: bool,

        /// Allow writing to files with uncommitted changes or outside version control.
        #[arg(long, conflicts_with_all = ["restore", "discard"])]
        allow_dirty: bool,

        /// Restore an interrupted run from `.vlie/transactions/<RUN>`.
        #[arg(long, value_name = "RUN", conflicts_with = "discard")]
        restore: Option<String>,

        /// Discard the backup copies of an interrupted run under `.vlie/transactions/<RUN>`.
        #[arg(long, value_name = "RUN", conflicts_with = "restore")]
        discard: Option<String>,

        /// Project root (default: current directory).
        #[arg(long, value_name = "DIR", default_value = ".")]
        project_dir: PathBuf,

        /// Skip automatic sync and the missing-model hint.
        #[arg(long, conflicts_with_all = ["restore", "discard"])]
        no_sync: bool,

        /// Exercise interrupted-run recovery by stopping after commit before
        /// removing `.vlie/transactions/<run>/`.
        #[arg(long, hide = true, requires = "apply", conflicts_with_all = ["restore", "discard"])]
        inject_stop: bool,
    },
    /// Refactor source.
    #[command(
        long_about = "Preview or apply any registered range refactoring by provider identifier or kind.",
        override_usage = "vlie refactor [OPTIONS] [<KIND>] <RANGE>"
    )]
    Refactor {
        /// List refactorings offered for the range as commands.
        #[arg(long, conflicts_with_all = ["apply", "allow_dirty", "options"])]
        list: bool,

        /// Write the refactoring to disk instead of previewing a diff.
        #[arg(long)]
        apply: bool,

        /// Permit writes to dirty files or a workspace without git.
        #[arg(long, requires = "apply")]
        allow_dirty: bool,

        /// Pass a refactoring option as KEY=VALUE; repeat for multiple options.
        #[arg(
            long = "option",
            value_name = "KEY=VALUE",
            value_parser = parse_refactor_option
        )]
        options: Vec<(String, String)>,

        /// Workspace directory (default: enclosing workspace of the target file).
        #[arg(long, value_name = "DIR")]
        root: Option<PathBuf>,

        /// Skip automatic sync and the missing-model hint.
        #[arg(long)]
        no_sync: bool,

        /// Refactoring kind or provider identifier (or `<RANGE>` with `--list`).
        #[arg(value_name = "KIND|RANGE")]
        first: String,

        /// Target range `<path>:<line>:<col>[-<line>:<col>]` (omit with `--list`).
        #[arg(value_name = "RANGE")]
        second: Option<String>,
    },
    /// LSP server.
    Lsp {
        /// Print the editor settings the server reads as a JSON Schema
        /// document, and exit.
        #[arg(long)]
        settings_schema: bool,
    },
    /// Serve the Model Context Protocol over stdio.
    #[command(hide = true)]
    Mcp {
        /// Workspace directory (default: current directory).
        #[arg(long, value_name = "DIR", default_value = ".")]
        root: PathBuf,
    },
    /// Set up coding agents.
    #[command(
        long_about = "Connect coding agents to Vlie: its MCP server entry and its Agent Skills. \
                      Supports --format text only."
    )]
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
    /// Print version.
    Version {
        /// Emit version information as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Measure memory and latency in-process.
    #[command(hide = true)]
    Bench {
        #[command(subcommand)]
        scenario: BenchScenario,
    },
    /// Panic on a spawned thread, to test the process-wide panic hook.
    #[command(hide = true, name = "panic-probe")]
    PanicProbe {
        /// Panic inside an isolation boundary, which recovers from it.
        #[arg(long)]
        caught: bool,
    },
}

/// The language of source text that has no file name to tell it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum SourceLanguage {
    Java,
    Kotlin,
}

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
        crate::agent_setup::agents::all()
            .iter()
            .map(|agent| agent.id)
            .chain([crate::agent_setup::command::ALL_AGENTS]),
    )
}

/// Operations on the local daemon.
#[derive(Subcommand)]
pub enum DaemonCommand {
    /// Start the daemon if absent.
    Start {
        /// Keep the daemon attached to this terminal.
        #[arg(long)]
        foreground: bool,
        /// Also listen at this address, for clients of other builds and
        /// containers; a tcp:// address needs a token.
        #[arg(long, value_name = "ADDR")]
        listen: Option<String>,
        /// Serve only workspaces under this daemon-side directory (repeatable).
        #[arg(long = "allow-root", value_name = "DIR")]
        allow_roots: Vec<PathBuf>,
        /// Restrict the TCP bearer token to workspaces under this directory.
        #[arg(long = "token-root", value_name = "DIR")]
        token_roots: Vec<PathBuf>,
        /// Allow mapped library paths under this daemon-side directory.
        #[arg(long = "allow-library-root", value_name = "DIR")]
        library_roots: Vec<PathBuf>,
    },
    /// Report daemon resources and clients.
    Status,
    /// List retained workspace sessions.
    List,
    /// Release a workspace session.
    Evict {
        /// Workspace root.
        path: PathBuf,
    },
    /// Drain running calls and stop the daemon.
    Stop,
    /// Reclaim cached memory.
    Gc,
    /// Print the daemon's log.
    Logs {
        /// Takes the place of the global `--format`, without its short, so
        /// that `-f` follows. The log's lines have one format.
        #[arg(
            id = "format",
            long = "format",
            value_enum,
            default_value = "text",
            hide = true
        )]
        format: OutputFormat,
        /// Keep printing records as the daemon writes them.
        #[arg(short, long)]
        follow: bool,
        /// Print only the last N lines.
        #[arg(long, value_name = "N")]
        lines: Option<usize>,
    },
    /// Record a Chrome trace JSON file from the running daemon.
    Trace {
        /// Output path for the Chrome trace JSON file.
        #[arg(long, value_name = "FILE")]
        output: PathBuf,
        /// Stop recording after this many seconds.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..))]
        seconds: Option<u64>,
    },
}

/// Hidden probes used by the daemon integration tests.
#[derive(Copy, Clone, Debug, clap::ValueEnum)]
pub enum SessionProbe {
    /// Unwind after preparing the workspace.
    Panic,
    /// Wait at the prepared check boundary until the caller interrupts.
    Wait,
    /// Wait for a release file before finishing normally.
    Drain,
    /// Fill the session's batch admission and wait for a release file.
    Saturate,
}

/// Arguments shared by the semantic navigation commands.
#[derive(clap::Args)]
pub struct NavigationArgs {
    /// Declaration target: position, qualified name, file/name or simple name.
    pub target: String,
    /// Maximum results (default 50, 0 for all).
    #[arg(long)]
    pub limit: Option<usize>,
    #[command(flatten)]
    pub workspace: QueryWorkspace,
}

/// Arguments of a command that asks about one declaration or position.
#[derive(clap::Args)]
pub struct TargetArgs {
    /// Declaration target: position, qualified name, file/name or simple name.
    pub target: String,
    #[command(flatten)]
    pub workspace: QueryWorkspace,
}

/// Arguments of `check`.
#[derive(clap::Args)]
pub struct CheckArgs {
    /// Project root (default: current directory).
    #[arg(long, default_value = ".", value_name = "DIR")]
    pub project: PathBuf,

    /// Files or directories to check (all files under each path).
    #[arg(
        value_name = "PATHS",
        conflicts_with_all = ["all", "changed_since", "staged", "file", "stdin"]
    )]
    pub paths: Vec<PathBuf>,

    /// Check the whole workspace.
    #[arg(
        long,
        conflicts_with_all = ["changed_since", "staged", "file", "stdin"]
    )]
    pub all: bool,

    /// Check only files changed between `git merge-base HEAD <REF>` and HEAD.
    #[arg(
        long,
        value_name = "REF",
        conflicts_with_all = ["staged", "file", "stdin", "base", "watch"]
    )]
    pub changed_since: Option<String>,

    /// Check staged files and their dependents.
    #[arg(
        long,
        conflicts_with_all = ["file", "stdin", "base", "watch"]
    )]
    pub staged: bool,

    /// Watch for file changes and re-run diagnostics on each change.
    #[arg(long, short)]
    pub watch: bool,

    /// Write formatted diagnostics to a file instead of stdout.
    #[arg(long, short = 'o', value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Internal changed-path check for agent hooks.
    #[arg(long, hide = true, requires_all = ["paths", "no_sync", "disk"], conflicts_with_all = ["base", "watch", "fix"])]
    pub agent_hook: bool,

    /// Skip automatic sync and the missing-model hint.
    #[arg(long)]
    pub no_sync: bool,

    /// Analysis worker threads; 0 auto-detects. Overrides VLIE_JOBS and
    /// `[analysis] jobs` in .vlie.toml.
    #[arg(long, short = 'j')]
    pub jobs: Option<usize>,

    /// Analyse only this file. The workspace is still indexed in full, so
    /// the file's dependency cone resolves — this is what an editor does
    /// when a project is loaded and one file is opened.
    #[arg(long)]
    pub file: Option<PathBuf>,

    /// Check proposed source text from PATH=FILE (FILE may be - for stdin).
    #[arg(long, value_name = "PATH=FILE", value_parser = parse_overlay,
        conflicts_with_all = ["watch", "stdin", "dump_cst", "base"])]
    pub overlay: Vec<(PathBuf, PathBuf)>,

    /// Check the source text on stdin, reported as `<stdin>`, in the
    /// workspace around the current directory, or alone outside one.
    #[arg(
        long,
        requires = "language",
        conflicts_with_all = ["watch", "file", "output", "dump_cst"]
    )]
    pub stdin: bool,

    /// Language of the `--stdin` text.
    #[arg(long, value_name = "LANG", value_enum, requires = "stdin")]
    pub language: Option<SourceLanguage>,

    /// Analyze saved files even when an editor has an unsaved buffer.
    #[arg(long, conflicts_with_all = ["watch", "dump_cst"])]
    pub disk: bool,

    /// Analyze a Git ref through a read-only overlay without a worktree.
    #[arg(
        long,
        value_name = "REF",
        conflicts_with_all = ["watch", "dump_cst", "disk"]
    )]
    pub base: Option<String>,

    /// Suppress occurrences recorded in a JSON-lines check report.
    #[arg(long, value_name = "FILE", conflicts_with_all = ["dump_cst", "agent_hook"])]
    pub baseline: Option<PathBuf>,

    /// Report only diagnostics at least this severe.
    #[arg(long, value_enum)]
    pub min_severity: Option<SeverityFloor>,

    /// Print how many diagnostics each severity has, before `--min-severity`
    /// and `--limit` apply. The checks below the floor run too, to be counted.
    #[arg(
        long,
        conflicts_with_all = ["watch", "fix", "dump_cst", "list_groups", "agent_hook"]
    )]
    pub count_severities: bool,

    /// Print at most N diagnostics, the most severe first to be kept; 0
    /// prints all. Defaults to 50, and to all for sarif, github and gitlab.
    #[arg(long, value_name = "N")]
    pub limit: Option<usize>,

    /// Exit 1 when a reported diagnostic is at least this severe.
    /// Not valid with `--watch`, which never exits on a threshold.
    #[arg(long, value_enum, default_value = "error", conflicts_with = "watch")]
    pub fail_on: SeverityFloor,

    /// Fail with exit 2 if checked syntax or HIR violates structural invariants.
    #[arg(long, conflicts_with_all = ["dump_cst", "agent_hook"])]
    pub strict: bool,

    /// Print the CST of `--file` as JSON and exit, running no analysis.
    #[arg(
        long,
        requires = "file",
        conflicts_with_all = ["watch", "min_severity", "limit", "fail_on", "output"]
    )]
    pub dump_cst: bool,

    /// Apply safe quick fixes to a fixpoint and rewrite changed files.
    #[arg(long, conflicts_with_all = ["watch", "stdin", "dump_cst", "base", "overlay"])]
    pub fix: bool,

    /// Preview `--fix` edits as a unified diff without writing files, and
    /// exit 1 when any fix would apply.
    #[arg(long, requires = "fix")]
    pub dry_run: bool,

    /// Fix only files matching at least one glob (repeatable, workspace-relative).
    #[arg(long = "include", value_name = "GLOB", requires = "fix")]
    pub include: Vec<String>,

    /// Skip fixing files matching any glob (repeatable, workspace-relative).
    #[arg(long = "exclude", value_name = "GLOB", requires = "fix")]
    pub exclude: Vec<String>,

    /// Allow `--fix` to write to files with uncommitted changes or outside
    /// version control.
    #[arg(long, requires = "fix")]
    pub allow_dirty: bool,

    /// List each diagnostic group and theme with its codes, their state under
    /// `.vlie.toml` and the setting that decided it, and check nothing.
    #[arg(
        long,
        conflicts_with_all = [
            "paths", "all", "changed_since", "staged", "watch", "output", "agent_hook",
            "file", "overlay", "stdin", "disk", "base", "baseline", "min_severity",
            "limit", "fail_on", "dump_cst", "fix", "session_probe",
        ]
    )]
    pub list_groups: bool,

    /// Exercise a retained check's failure and interrupt boundaries.
    #[arg(long, value_enum, hide = true, conflicts_with_all = ["watch", "dump_cst"])]
    pub session_probe: Option<SessionProbe>,
}

/// Arguments of `symbols`.
#[derive(clap::Args)]
pub struct SymbolsArgs {
    /// Name to search for, matched as an editor's symbol search matches it.
    pub query: String,
    /// What to search.
    #[arg(long, value_enum, default_value = "workspace")]
    pub scope: SymbolScope,
    /// Directory of `--scope source-root`, relative to the workspace.
    #[arg(long, value_name = "DIR", required_if_eq("scope", "source-root"))]
    pub source_root: Option<PathBuf>,
    /// List only declarations of this kind.
    #[arg(long, value_enum)]
    pub kind: Option<KindFilter>,
    /// Maximum results (default 50, 0 for all).
    #[arg(long)]
    pub limit: Option<usize>,
    #[command(flatten)]
    pub workspace: QueryWorkspace,
}

/// Arguments of `outline`.
#[derive(clap::Args)]
pub struct OutlineArgs {
    /// Source file, relative to the workspace or absolute.
    pub path: PathBuf,
    /// Maximum results (default 50, 0 for all).
    #[arg(long)]
    pub limit: Option<usize>,
    #[command(flatten)]
    pub workspace: QueryWorkspace,
}

/// What `symbols` searches.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum SymbolScope {
    /// The workspace's own files.
    Workspace,
    /// The workspace and the classpath's dependencies.
    Deps,
    /// The workspace's files under `--source-root`.
    SourceRoot,
}

/// A kind of declaration `symbols` can list.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum KindFilter {
    Class,
    Interface,
    Enum,
    Record,
    Annotation,
    Object,
    Method,
    Field,
    Property,
    EnumConstant,
    Function,
    TypeAlias,
    Module,
}

impl Commands {
    /// The workspace flags of a command that queries symbols or types.
    pub fn query_workspace(&self) -> Option<&QueryWorkspace> {
        Some(match self {
            Commands::Def(query)
            | Commands::TypeDef(query)
            | Commands::Impls(query)
            | Commands::Refs(query)
            | Commands::Hierarchy { query, .. } => &query.workspace,
            Commands::Symbols(query) => &query.workspace,
            Commands::Outline(query) => &query.workspace,
            Commands::Hover(query) | Commands::TypeAt(query) => &query.workspace,
            _ => return None,
        })
    }
}

/// The semantic navigation service to invoke.
#[derive(Copy, Clone, Debug)]
pub enum NavigationOperation {
    /// Declaration.
    Definition,
    /// Type of a declaration.
    TypeDefinition,
    /// Implementations.
    Implementations,
    /// References.
    References,
    /// Incoming calls.
    IncomingCalls,
    /// Outgoing calls.
    OutgoingCalls,
    /// Subtypes.
    Subtypes,
    /// Supertypes.
    Supertypes,
}

/// How `vlie run` reports or applies a returned edit set.
#[derive(clap::Args, Default)]
pub struct TransformOptions {
    /// Apply the validated edits atomically.
    #[arg(long, conflicts_with = "base")]
    pub apply: bool,
    /// Write the complete preview to this file instead of stdout.
    #[arg(long, value_name = "FILE", conflicts_with = "apply")]
    pub diff: Option<PathBuf>,
}

/// Transaction modes accepted by the thin client's argument parser.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum TransactionMode {
    /// Reject edits.
    #[value(alias = "read_only")]
    ReadOnly,
    /// Preview staged edits.
    #[value(alias = "dry_run")]
    DryRun,
    /// Commit staged edits.
    Commit,
}

/// Verification options accepted by the thin client's argument parser.
#[derive(Copy, Clone, Debug, clap::ValueEnum)]
pub enum TransactionVerify {
    /// Check only structural invariants.
    None,
    /// Also check parse errors.
    #[value(name = "parse_ok", alias = "parse-ok")]
    ParseOk,
    /// Also refuse new error-level diagnostics in touched and dependent files.
    #[value(name = "no_new_errors", alias = "no-new-errors")]
    NoNewErrors,
}

/// Transaction and output options of a script evaluation.
#[derive(Copy, Clone, clap::Args)]
pub struct EvaluationOptions {
    /// Transaction mode (read-only, dry-run, or commit).
    #[arg(long, value_enum, default_value = "read-only")]
    pub mode: TransactionMode,

    /// Verify the staged edits (none, parse_ok, or no_new_errors).
    #[arg(long, value_enum, default_value = "parse_ok")]
    pub verify: TransactionVerify,

    /// Allow a commit or transform apply to modify uncommitted source files.
    #[arg(long)]
    pub allow_dirty: bool,

    /// Maximum JSON evaluation result size in bytes.
    #[arg(long, default_value_t = 262_144, value_parser = clap::value_parser!(u32).range(256..=262_144))]
    pub max_output_bytes: u32,
}

/// The workspace read by navigation commands and rename.
#[derive(clap::Args)]
pub struct QueryWorkspace {
    /// Workspace directory (default: current directory).
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// Skip automatic sync and the missing-model hint.
    #[arg(long)]
    pub no_sync: bool,
}

/// The workspace read by Starlark scripts.
#[derive(clap::Args)]
pub struct ScriptWorkspace {
    /// Workspace directory (default: current directory).
    #[arg(long, value_name = "DIR", default_value = ".")]
    pub root: PathBuf,

    /// Skip automatic sync and the missing-model hint.
    #[arg(long)]
    pub no_sync: bool,

    /// Analyze a Git ref through a read-only overlay without a worktree.
    #[arg(long, value_name = "REF")]
    pub base: Option<String>,
}

/// The `vlie bench` scenarios.
#[derive(Subcommand)]
pub enum BenchScenario {
    /// Execute one read-only workspace query for the daemon latency benchmark.
    #[command(hide = true)]
    Query {
        /// Workspace to query.
        project_dir: PathBuf,
        /// Service operation to measure.
        #[arg(value_enum)]
        operation: QueryOperation,
        /// Source file containing the referenced member.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Analyze saved files even when an editor has an unsaved buffer.
        #[arg(long)]
        disk: bool,
        /// Byte offset of the member's name.
        #[arg(long)]
        offset: Option<u32>,
    },
    /// Index one large workspace and report its memory and latency numbers.
    Workspace {
        /// The workspace root, holding `.vlie/project.json`.
        project_dir: PathBuf,
        /// Timing runs; the minimum and spread are reported.
        #[arg(long, default_value = "5")]
        runs: usize,
        /// Files sampled for the retained-memory measurement.
        #[arg(long, default_value = "500")]
        sample: usize,
        /// Run one measurement in this process: `timings` or `retained`.
        #[arg(long, hide = true)]
        child: Option<String>,
    },
}

/// Service operations measured by the warm daemon benchmark.
#[derive(Copy, Clone, Debug, clap::ValueEnum)]
pub enum QueryOperation {
    /// References to the symbol at a source byte offset.
    References,
    /// Preview a rename of the symbol at a source byte offset.
    Rename,
    /// Broad workspace symbol search.
    Symbols,
}

/// The format of stderr log records.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum LogFormat {
    #[default]
    Human,
    Json,
}

/// The output format `--format` selects.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
#[clap(rename_all = "lower")]
pub enum OutputFormat {
    /// Human-readable terminal output (1-indexed, optional ANSI color).
    #[value(help = None, alias = "plain")]
    Text,
    /// Single-line 1-indexed format with no ANSI sequences (`REQ-3214`).
    #[value(help = None)]
    Compact,
    /// Line-delimited JSON with 0-indexed LSP ranges (`REQ-3212`, `REQ-3213`).
    #[value(help = None)]
    Json,
    /// SARIF 2.1.0 document, one compact JSON line per watch batch on stdout (`REQ-3228`).
    #[value(help = None)]
    Sarif,
    /// Structured JSON format with CST/scope context (`REQ-3230`).
    #[value(help = None)]
    Agent,
    /// GitHub Actions workflow commands (`REQ-8857`).
    #[value(help = None)]
    Github,
    /// GitLab Code Quality JSON array, one compact line per watch batch on stdout (`REQ-8857`).
    #[value(help = None)]
    Gitlab,
}

/// A severity named on the command line: the `--min-severity` floor and the
/// `--fail-on` threshold.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum SeverityFloor {
    // Errors only.
    Error,
    // Warnings and errors.
    Warning,
    // Information and above.
    Information,
    // Every severity.
    Hint,
}

/// The choices of `vlie sync --capture`.
#[derive(Copy, Clone, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum CaptureArg {
    // Capture the build's javac diagnostics.
    On,
    // Build no capture plugin.
    Off,
}

/// The build systems `--build-system` names.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BuildSystem {
    /// Gradle.
    Gradle,
    /// Maven.
    Maven,
    /// Bazel.
    Bazel,
}

fn parse_build_system(value: &str) -> Result<BuildSystem, &'static str> {
    match value {
        "gradle" => Ok(BuildSystem::Gradle),
        "maven" => Ok(BuildSystem::Maven),
        "bazel" => Ok(BuildSystem::Bazel),
        _ => Err("expected 'gradle', 'maven', or 'bazel'"),
    }
}

fn parse_overlay(value: &str) -> Result<(PathBuf, PathBuf), &'static str> {
    match value.split_once('=') {
        Some((path, file)) if !path.is_empty() && !file.is_empty() => {
            let path = PathBuf::from(path);
            if !matches!(
                path.extension().and_then(OsStr::to_str),
                Some("java" | "kt")
            ) {
                return Err("overlay target must be a .java or .kt file");
            }
            Ok((path, PathBuf::from(file)))
        }
        _ => Err("expected PATH=FILE"),
    }
}

fn parse_maven_profile(value: &str) -> Result<String, &'static str> {
    vlie_config::sync::valid_profile(value)
        .then(|| value.to_owned())
        .ok_or("expected an individual nonempty Maven profile name")
}

fn parse_sync_property(value: &str) -> Result<(String, String), &'static str> {
    let (name, value) = parse_script_arg(value)?;
    if !vlie_config::sync::valid_property(&name, &value) {
        return Err("expected a valid build property NAME=VALUE");
    }
    Ok((name, value))
}

fn parse_gradle_init_script(value: &str) -> Result<PathBuf, &'static str> {
    vlie_config::sync::validate_init_script(value)?;
    Ok(PathBuf::from(value))
}

fn parse_bazel_target(value: &str) -> Result<String, &'static str> {
    vlie_config::sync::validate_bazel_target_pattern(value)?;
    Ok(value.to_owned())
}

fn parse_script_arg(value: &str) -> Result<(String, String), &'static str> {
    match value.split_once('=') {
        Some((name, value)) if !name.is_empty() => Ok((name.to_owned(), value.to_owned())),
        _ => Err("expected NAME=VALUE"),
    }
}

fn parse_refactor_option(value: &str) -> Result<(String, String), &'static str> {
    match value.split_once('=') {
        Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
        _ => Err("expected KEY=VALUE"),
    }
}

/// A parsed command line and the color decision taken for it.
pub struct Invocation {
    /// The command line.
    pub cli: Cli,
    /// Whether ANSI color may be written.
    pub color: bool,
    /// The `--color` request the decision came from.
    pub color_choice: ColorChoice,
}

/// Stack reservation for Clap's generated command construction, parsing, and
/// usage rendering. Debug builds can exhaust the 1 MiB Windows main stack;
/// this reservation is independent of the caller and the analysis stack.
const PARSER_STACK_SIZE: usize = 4 * 1024 * 1024;

fn on_parser_stack<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T, i32> {
    std::thread::scope(|scope| {
        // Unreachable in unit tests: OS thread creation fails only under
        // process or kernel resource exhaustion.
        let worker = std::thread::Builder::new()
            .stack_size(PARSER_STACK_SIZE)
            .spawn_scoped(scope, work)
            .map_err(|error| {
                let _ = writeln!(
                    std::io::stderr(),
                    "vlie: cannot start the argument parser: {error}"
                );
                2
            })?;
        Ok(worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
    })
}

/// Parses `args`, the program name first, for a standard output in the state
/// `terminal`.
///
/// # Errors
///
/// Returns the exit code of a run that ends here: `0` once help or the version
/// has been printed, `2` once a usage error has been reported on stderr
/// (`REQ-0731`) or the parser thread could not start.
pub fn parse(args: &[OsString], terminal: TerminalState) -> Result<Invocation, i32> {
    on_parser_stack(|| parse_on_stack(args, terminal))?
}

fn parse_on_stack(args: &[OsString], terminal: TerminalState) -> Result<Invocation, i32> {
    // The one color decision (REQ-0736), taken before clap renders anything.
    let color_choice = ColorChoice::from_args(args);
    let color = terminal.color(color_choice);
    let parsed = command(color)
        .try_get_matches_from(args)
        .and_then(|matches| Cli::from_arg_matches(&matches));
    match parsed {
        Ok(cli) => match validate(&cli) {
            Ok(()) => Ok(Invocation {
                cli,
                color,
                color_choice,
            }),
            Err(message) => Err(UsageError::new(&Cli::command(), &lossy(args), message).report()),
        },
        Err(err) if err.use_stderr() => {
            Err(UsageError::from_clap(&Cli::command(), &lossy(args), &err).report())
        }
        Err(help_or_version) => {
            // A closed stdout leaves nothing to report the failure to.
            let _ = help_or_version.print();
            Err(0)
        }
    }
}

/// The usage error for a command that reads source from stdin while stdin is a
/// terminal, where it would wait for someone to type (`REQ-0735`).
///
/// # Errors
/// Returns exit code `2` if the parser thread could not start.
pub fn terminal_input_error<S: AsRef<OsStr>>(
    args: &[S],
    cli: &Cli,
    stdin_terminal: bool,
) -> Result<Option<UsageError>, i32> {
    if let Some(Commands::Check(check)) = &cli.command {
        let count = check
            .overlay
            .iter()
            .filter(|(_, file)| file == Path::new("-"))
            .count();
        if count > 1 {
            return usage_error(args, "--overlay may read stdin only once").map(Some);
        }
        if stdin_terminal && check.stdin {
            return usage_error(
                args,
                "--stdin needs source text piped or redirected to stdin",
            )
            .map(Some);
        }
        if stdin_terminal && count == 1 {
            return usage_error(
                args,
                "--overlay needs source text piped or redirected to stdin",
            )
            .map(Some);
        }
    }
    Ok(None)
}

/// The usage error for `message` in the command `args` invoke.
///
/// # Errors
/// Returns exit code `2` if the parser thread could not start.
pub fn usage_error<S: AsRef<OsStr>>(
    args: &[S],
    message: impl Into<String>,
) -> Result<UsageError, i32> {
    let args = lossy(args);
    let message = message.into();
    on_parser_stack(|| UsageError::new(&Cli::command(), &args, message))
}

/// Reports a usage error or the failure to start the parser thread, returning `2`.
#[must_use]
pub fn report_usage_error<S: AsRef<OsStr>>(args: &[S], message: impl Into<String>) -> i32 {
    match usage_error(args, message) {
        Ok(error) => error.report(),
        Err(code) => code,
    }
}

fn lossy<S: AsRef<OsStr>>(args: &[S]) -> Vec<String> {
    args.iter()
        .map(|arg| arg.as_ref().to_string_lossy().into_owned())
        .collect()
}

/// The command line with clap's own styling pinned to the color decision, so
/// help follows it rather than clap's environment sniffing.
fn command(color: bool) -> clap::Command {
    Cli::command().color(if color {
        clap::ColorChoice::Always
    } else {
        clap::ColorChoice::Never
    })
}

/// Enforce cross-subcommand option invariants that `clap`'s per-level
/// `conflicts_with` cannot check on `global = true` flags (`SPC-0750`,
/// `REQ-0731`).
fn validate(cli: &Cli) -> Result<(), &'static str> {
    if cli.quiet && cli.verbose {
        return Err("the argument '--quiet' cannot be used with '--verbose'");
    }
    if cli.no_daemon && cli.daemon_addr.is_some() {
        return Err("the argument '--daemon-addr' cannot be used with '--no-daemon'");
    }
    if cli.no_daemon && !cli.path_map.is_empty() {
        return Err("the argument '--path-map' cannot be used with '--no-daemon'");
    }
    if matches!(cli.command, Some(Commands::Doctor { .. }))
        && !matches!(cli.format, OutputFormat::Text | OutputFormat::Json)
    {
        return Err("doctor supports only --format text or json");
    }
    if matches!(cli.command, Some(Commands::Daemon { .. }))
        && !matches!(cli.format, OutputFormat::Text | OutputFormat::Json)
    {
        return Err("daemon supports only --format text or json");
    }
    if matches!(cli.command, Some(Commands::Agent { .. })) && cli.format != OutputFormat::Text {
        return Err("agent supports only --format text");
    }
    if let Some(Commands::Refactor { list, second, .. }) = &cli.command {
        if *list {
            if second.is_some() {
                return Err(
                    "expected only <RANGE> (<path>:<line>:<col>[-<line>:<col>]) with '--list'",
                );
            }
        } else if second.is_none() {
            return Err("expected <KIND> and <RANGE> (<path>:<line>:<col>[-<line>:<col>])");
        }
    }
    Ok(())
}

/// Prints `vlie <version>`, or the JSON object with the version and the
/// build identity, sibling protocol, features and daemon state when `json` is set
/// (`REQ-9962`, `REQ-3681`).
pub fn print_version(json: bool, editor_features: Option<&serde_json::Value>, daemon_state: &str) {
    let mut stdout = std::io::stdout().lock();
    // A reader that closed the pipe wants no more output, and no panic.
    let _ = if json {
        let payload = serde_json::json!({
            "name": "vlie",
            "version": crate::version(),
            "build_id": crate::BUILD_ID,
            "editor_protocol": editor_features.and_then(|features| features.get("protocol")),
            "editor_features": editor_features,
            "daemon_state": daemon_state,
        });
        writeln!(stdout, "{payload}")
    } else {
        writeln!(stdout, "vlie {}", crate::version())
    };
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn release_notice_skips_machine_output_and_offline_commands() {
        for args in [
            vec!["vlie", "check", "--format", "json"],
            vec!["vlie", "check", "--dump-cst", "--file", "A.java"],
            vec!["vlie", "version", "--json"],
            vec!["vlie", "mcp"],
            vec!["vlie", "lsp"],
            vec!["vlie", "sync", "--offline"],
            vec!["vlie", "check", "--log-format", "json"],
            vec!["vlie", "check", "--quiet"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            assert!(release_notice_root(&cli).is_none());
        }
        let cli = Cli::try_parse_from(["vlie", "doctor"]).unwrap();
        assert!(release_notice_root(&cli).is_none());
    }

    #[test]
    fn sync_settings_flags_reject_invalid_values_and_if_stale_conflicts() {
        for (flag, value) in [
            ("--maven-profile", "a,b"),
            ("--maven-property", "bad name=value"),
            ("--gradle-property", "bad name=value"),
            ("--gradle-init-script", "../escape.gradle"),
            ("--bazel-target", "//services/*"),
            ("--bazel-target", "//services:"),
            ("--bazel-target", "--keep_going"),
        ] {
            let err = Cli::try_parse_from(["vlie", "sync", "--trust", flag, value])
                .err()
                .expect("invalid flag value must be rejected");
            if flag == "--bazel-target" {
                assert!(
                    err.to_string().contains(value),
                    "error must name invalid pattern {value:?}: {err}"
                );
            }
        }
        for (flag, value) in [
            ("--maven-profile", "extra"),
            ("--maven-property", "feature=enabled"),
            ("--gradle-property", "feature=enabled"),
            ("--gradle-init-script", "setup.gradle"),
            ("--bazel-target", "//services/..."),
            ("--bazel-target", "-//services/legacy/..."),
            ("--timeout-secs", "5"),
        ] {
            assert!(Cli::try_parse_from(["vlie", "sync", flag, value]).is_ok());
            assert!(Cli::try_parse_from(["vlie", "sync", "--if-stale", flag, value]).is_err());
        }
        let parsed = Cli::try_parse_from([
            "vlie",
            "sync",
            "--bazel-target",
            "//services/...",
            "--bazel-target",
            "-//services/legacy/...",
        ])
        .expect("repeatable positive and negative Bazel target patterns parse");
        assert!(matches!(
            parsed.command,
            Some(Commands::Sync { ref bazel_target, .. })
                if bazel_target == &["//services/...", "-//services/legacy/..."]
        ));
        let mut cmd = Cli::command();
        let sync_help = cmd
            .find_subcommand_mut("sync")
            .expect("sync subcommand")
            .render_long_help()
            .to_string();
        assert!(sync_help.contains("--bazel-target"), "{sync_help}");
        assert!(sync_help.contains("//services/..."), "{sync_help}");
        for flag in ["--offline", "--online", "--build"] {
            assert!(Cli::try_parse_from(["vlie", "sync", "--if-stale", flag]).is_err());
        }
        let build = Cli::try_parse_from(["vlie", "sync", "--build"]).expect("sync --build parses");
        assert!(matches!(
            build.command,
            Some(Commands::Sync { build: true, .. })
        ));
    }

    /// REQ-0735: a `--stdin` check at a terminal is refused, not waited on.
    #[test]
    fn a_stdin_check_at_a_terminal_is_a_usage_error() {
        let args = ["vlie", "check", "--stdin", "--language", "java"];
        let cli = Cli::try_parse_from(args).expect("the flags parse");
        assert!(terminal_input_error(&args, &cli, true).unwrap().is_some());
        assert!(terminal_input_error(&args, &cli, false).unwrap().is_none());
        let args = ["vlie", "check"];
        let cli = Cli::try_parse_from(args).expect("the flags parse");
        assert!(terminal_input_error(&args, &cli, true).unwrap().is_none());
    }

    #[test]
    fn overlay_stdin_terminal_and_duplicate_input_are_usage_errors() {
        let args = ["vlie", "check", "--overlay", "A.java=-"];
        let cli = Cli::try_parse_from(args).unwrap();
        assert!(terminal_input_error(&args, &cli, true).unwrap().is_some());
        assert!(terminal_input_error(&args, &cli, false).unwrap().is_none());
        let args = [
            "vlie",
            "check",
            "--overlay",
            "A.java=-",
            "--overlay",
            "B.kt=-",
        ];
        let cli = Cli::try_parse_from(args).unwrap();
        assert!(terminal_input_error(&args, &cli, false).unwrap().is_some());
    }

    /// `-f` follows the log, and is still `--format` elsewhere.
    #[test]
    fn the_log_takes_f_for_follow() {
        let cli = Cli::try_parse_from(["vlie", "daemon", "logs", "-f", "--lines", "3"])
            .expect("the flags parse");
        assert!(matches!(
            cli.command,
            Some(Commands::Daemon {
                command: DaemonCommand::Logs {
                    follow: true,
                    lines: Some(3),
                    ..
                }
            })
        ));
        let cli = Cli::try_parse_from(["vlie", "daemon", "status", "-f", "json"])
            .expect("the format parses");
        assert!(cli.format == OutputFormat::Json);
    }

    /// SPC-0750, REQ-0731: `--quiet` and `--verbose` conflict even when split
    /// across a subcommand boundary in either order.
    #[test]
    fn quiet_and_verbose_conflict_across_subcommand_boundaries() {
        for subcmd in ["version", "check", "sync"] {
            for argv in [["vlie", "-q", subcmd, "-v"], ["vlie", "-v", subcmd, "-q"]] {
                let cli = Cli::try_parse_from(argv).expect("cross-level flags parse");
                assert_eq!(
                    validate(&cli),
                    Err("the argument '--quiet' cannot be used with '--verbose'"),
                    "{argv:?}"
                );
            }
        }
        for argv in [["vlie", "-q", "version"], ["vlie", "-v", "sync"]] {
            let cli = Cli::try_parse_from(argv).expect("single flag parses");
            assert!(validate(&cli).is_ok(), "{argv:?}");
        }
    }

    #[test]
    fn refactor_parses_kind_range_list_and_options() {
        let cli = Cli::try_parse_from([
            "vlie",
            "refactor",
            "extract-local-variable",
            "Foo.java:4:10-4:15",
            "--apply",
            "--option",
            "name=sum",
            "--option",
            "declare_final=false",
        ])
        .expect("refactor parses");
        assert!(validate(&cli).is_ok());
        assert!(matches!(
            cli.command,
            Some(Commands::Refactor {
                list: false,
                apply: true,
                ref options,
                ref first,
                ref second,
                ..
            }) if options.len() == 2
                && options[0] == ("name".to_owned(), "sum".to_owned())
                && first == "extract-local-variable"
                && second.as_deref() == Some("Foo.java:4:10-4:15")
        ));

        let list = Cli::try_parse_from(["vlie", "refactor", "--list", "Foo.java:4:10-4:15"])
            .expect("refactor --list parses");
        assert!(validate(&list).is_ok());

        let missing_range = Cli::try_parse_from(["vlie", "refactor", "extract-local-variable"])
            .expect("clap accepts 1 positional before validate");
        assert!(validate(&missing_range).is_err());

        let extra_list = Cli::try_parse_from([
            "vlie",
            "refactor",
            "--list",
            "extract-local-variable",
            "Foo.java:4:10",
        ])
        .expect("clap accepts 2 positionals before validate");
        assert!(validate(&extra_list).is_err());

        assert!(
            Cli::try_parse_from(["vlie", "refactor", "--list", "--apply", "Foo.java:4:10"])
                .is_err()
        );
        let dirty = Cli::try_parse_from([
            "vlie",
            "refactor",
            "extract-local-variable",
            "Foo.java:4:10",
            "--apply",
            "--allow-dirty",
        ])
        .expect("refactor --apply --allow-dirty parses");
        assert!(matches!(
            dirty.command,
            Some(Commands::Refactor {
                apply: true,
                allow_dirty: true,
                ..
            })
        ));
        for rejected in [
            ["extract-local-variable", "Foo.java:4:10"],
            ["--list", "Foo.java:4:10"],
        ] {
            let args = ["vlie", "refactor", "--allow-dirty"]
                .into_iter()
                .chain(rejected);
            assert!(Cli::try_parse_from(args).is_err(), "{rejected:?}");
        }
        assert!(
            Cli::try_parse_from([
                "vlie",
                "refactor",
                "extract-local-variable",
                "Foo.java:4:10",
                "--option",
                "missing-equals",
            ])
            .is_err()
        );
    }

    #[test]
    fn every_visible_subcommand_and_option_has_help_text() {
        fn check(command: &clap::Command, path: &str) {
            for arg in command.get_arguments() {
                if arg.is_hide_set() || arg.get_id() == "help" || arg.get_id() == "version" {
                    continue;
                }
                assert!(
                    arg.get_help().is_some() || arg.get_long_help().is_some(),
                    "{path}: argument `{}` has no help text",
                    arg.get_id()
                );
            }
            for sub in command.get_subcommands() {
                if sub.is_hide_set() || sub.get_name() == "help" {
                    continue;
                }
                let next = format!("{path} {}", sub.get_name());
                assert!(
                    sub.get_about().is_some() || sub.get_long_about().is_some(),
                    "{next}: subcommand has no about text"
                );
                check(sub, &next);
            }
        }
        on_parser_stack(|| {
            let root = Cli::command();
            check(&root, "vlie");
        })
        .unwrap();
    }

    #[test]
    fn base_flag_is_rejected_on_navigation_and_rename_but_accepted_on_scripts() {
        let terminal = TerminalState::new(false, None);
        for argv in [
            &["vlie", "def", "Foo", "--base", "HEAD"][..],
            &["vlie", "rename", "Foo", "Bar", "--base", "HEAD"][..],
        ] {
            let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
            assert_eq!(parse(&args, terminal).err(), Some(2), "{argv:?}");
        }
        for argv in [
            &["vlie", "run", "script.star", "--base", "HEAD"][..],
            &["vlie", "eval", "1", "--base", "HEAD"][..],
        ] {
            let args: Vec<OsString> = argv.iter().map(OsString::from).collect();
            assert!(parse(&args, terminal).is_ok(), "{argv:?}");
        }
    }

    #[test]
    fn validate_enforces_global_conflicts_and_command_format_limits() {
        for argv in [
            vec![
                "vlie",
                "--no-daemon",
                "--daemon-addr",
                "tcp://127.0.0.1:9",
                "check",
            ],
            vec!["vlie", "--no-daemon", "--path-map", "/a:/b", "check"],
            vec!["vlie", "--format", "sarif", "doctor"],
            vec!["vlie", "--format", "sarif", "daemon", "status"],
            vec!["vlie", "daemon", "logs", "--format", "sarif"],
            vec!["vlie", "--format", "json", "agent", "detect"],
        ] {
            let cli = Cli::try_parse_from(&argv).expect("flags parse before validate");
            assert!(validate(&cli).is_err(), "{argv:?}");
        }
    }

    #[test]
    fn value_parsers_reject_malformed_inputs() {
        assert_eq!(parse_build_system("gradle"), Ok(BuildSystem::Gradle));
        assert_eq!(parse_build_system("maven"), Ok(BuildSystem::Maven));
        assert_eq!(parse_build_system("bazel"), Ok(BuildSystem::Bazel));
        assert!(parse_build_system("ant").is_err());

        assert!(parse_overlay("A.java=in.java").is_ok());
        assert!(parse_overlay("A.kt=-").is_ok());
        assert!(parse_overlay("A.txt=in.txt").is_err());
        assert!(parse_overlay("=in.java").is_err());
        assert!(parse_overlay("A.java=").is_err());
        assert!(parse_overlay("no-equals").is_err());

        assert_eq!(parse_script_arg("k=v"), Ok(("k".into(), "v".into())));
        assert_eq!(parse_script_arg("k="), Ok(("k".into(), String::new())));
        assert!(parse_script_arg("=v").is_err());
        assert!(parse_script_arg("plain").is_err());

        assert_eq!(parse_refactor_option("k=v"), Ok(("k".into(), "v".into())));
        assert!(parse_refactor_option("=v").is_err());
        assert!(parse_refactor_option("plain").is_err());
    }

    #[test]
    fn every_long_option_has_consistent_shape_across_commands() {
        use std::collections::BTreeMap;

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Shape {
            takes_values: bool,
            possible_values: Vec<String>,
        }

        // Deliberate cross-command option differences, each with its reason:
        // - `diff`: boolean flag in `vlie fmt` (print diff to stdout) vs
        //   `--diff <FILE>` in `vlie run` (write transform preview to a file).
        // - `fix`: boolean flag in `vlie check` (apply safe fixes to fixpoint)
        //   vs `--fix <ID>` in `vlie fix` (select one fix by stable identifier).
        // - `scope`: `workspace | deps | source-root` in `vlie symbols` vs
        //   `user | project` in `vlie agent {setup,update,status,uninstall}`.
        // - `language`: `java | kotlin` ValueEnum in `vlie check` vs free-form
        //   language string validated at runtime in `vlie fmt`.
        const DOCUMENTED_EXCEPTIONS: &[&str] = &["diff", "fix", "scope", "language"];

        fn collect(
            command: &clap::Command,
            path: &str,
            seen: &mut BTreeMap<String, Vec<(String, Shape)>>,
        ) {
            for arg in command.get_arguments() {
                if arg.is_hide_set()
                    || arg.get_id() == "help"
                    || arg.get_id() == "version"
                    || (arg.is_global_set() && path != "vlie")
                {
                    continue;
                }
                let Some(long) = arg.get_long() else {
                    continue;
                };
                let possible_values = arg
                    .get_possible_values()
                    .into_iter()
                    .filter(|v| !v.is_hide_set())
                    .map(|v| v.get_name().to_owned())
                    .collect();
                let shape = Shape {
                    takes_values: arg.get_action().takes_values(),
                    possible_values,
                };
                seen.entry(long.to_owned())
                    .or_default()
                    .push((path.to_owned(), shape));
            }
            for sub in command.get_subcommands() {
                if sub.is_hide_set() || sub.get_name() == "help" {
                    continue;
                }
                let next = format!("{path} {}", sub.get_name());
                collect(sub, &next, seen);
            }
        }

        on_parser_stack(|| {
            let root = Cli::command();
            let mut seen = BTreeMap::new();
            collect(&root, "vlie", &mut seen);

            let mut differing = Vec::new();
            for (option, entries) in &seen {
                let first = &entries[0].1;
                if entries.iter().any(|(_, shape)| shape != first) {
                    differing.push(option.as_str());
                    assert!(
                        DOCUMENTED_EXCEPTIONS.contains(&option.as_str()),
                        "long option `--{option}` has inconsistent shapes across commands: {entries:?}"
                    );
                }
            }
            for expected in DOCUMENTED_EXCEPTIONS {
                assert!(
                    differing.contains(expected),
                    "stale exception `{expected}` in DOCUMENTED_EXCEPTIONS; shapes now match"
                );
            }
        })
        .unwrap();
    }

    #[test]
    fn help_and_usage_do_not_depend_on_terminal_width() {
        on_parser_stack(|| {
            let mut root = Cli::command();
            let top_help = root.render_help().to_string();
            assert!(
                top_help.len() <= 1200,
                "vlie --help must stay <= 1200 chars (got {})",
                top_help.len()
            );
            for line in top_help.lines() {
                assert!(
                    line.chars().count() <= 80,
                    "top-level help line exceeds 80 columns: {line:?}"
                );
            }

            // `clap` is built without `wrap_help` (SPC-0750), so help text is
            // deterministic and leaves wrapping to the terminal emulator.
            for sub in ["check", "sync", "init"] {
                let narrow = Cli::command()
                    .term_width(40)
                    .find_subcommand_mut(sub)
                    .expect("subcommand")
                    .render_help()
                    .to_string();
                let wide = Cli::command()
                    .term_width(120)
                    .find_subcommand_mut(sub)
                    .expect("subcommand")
                    .render_help()
                    .to_string();
                assert_eq!(narrow, wide, "help for `{sub}` must not hard-wrap by width");
            }
            let init_help = Cli::command()
                .find_subcommand_mut("init")
                .expect("init subcommand")
                .render_help()
                .to_string();
            assert!(init_help.contains("bazel"), "{init_help}");

            let long_message = "x".repeat(120);
            let args = vec!["vlie".to_owned(), "check".to_owned()];
            let rendered = UsageError::new(&Cli::command(), &args, long_message.clone());
            assert_eq!(rendered.message, long_message);
            assert!(!rendered.usage.contains('\n'), "{}", rendered.usage);
        })
        .unwrap();
    }

    proptest! {
        #[test]
        fn value_parsers_never_panic_and_enforce_syntax_invariants(input in ".*") {
            let bs = parse_build_system(&input);
            prop_assert_eq!(
                bs.is_ok(),
                matches!(input.as_str(), "gradle" | "maven" | "bazel")
            );

            let ov = parse_overlay(&input);
            if let Ok((path, file)) = &ov {
                prop_assert!(!path.as_os_str().is_empty());
                prop_assert!(!file.as_os_str().is_empty());
                prop_assert!(matches!(
                    path.extension().and_then(OsStr::to_str),
                    Some("java" | "kt")
                ));
            }

            let _ = parse_maven_profile(&input);
            let _ = parse_sync_property(&input);
            let _ = parse_gradle_init_script(&input);
            let _ = parse_bazel_target(&input);

            let sa = parse_script_arg(&input);
            let ro = parse_refactor_option(&input);
            let expected_kv = input
                .split_once('=')
                .filter(|(k, _)| !k.is_empty())
                .map(|(k, v)| (k.to_owned(), v.to_owned()));
            prop_assert_eq!(sa.as_ref().ok(), expected_kv.as_ref());
            prop_assert_eq!(ro.as_ref().ok(), expected_kv.as_ref());
        }
    }
}
