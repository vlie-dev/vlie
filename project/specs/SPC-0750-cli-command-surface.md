---
id: SPC-0750
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1985,
    REQ-3200,
    REQ-6951,
    REQ-3201,
    REQ-3203,
    REQ-3204,
    REQ-3205,
    REQ-3206,
    REQ-3207,
    REQ-3208,
    REQ-3209,
    REQ-3210,
    REQ-3211,
    REQ-3220,
    REQ-3221,
    REQ-3222,
    REQ-3223,
    REQ-3224,
    REQ-3225,
    REQ-3226,
    REQ-3227,
    REQ-9501,
    REQ-8408,
    REQ-8620,
    REQ-8621,
    REQ-8622,
    REQ-8851,
    REQ-8852,
    REQ-8854,
    REQ-8861,
    REQ-8862,
    REQ-8863,
    REQ-8881,
    REQ-8882,
    REQ-8883,
    REQ-9952,
    REQ-9954,
    REQ-9967,
    REQ-9960,
    REQ-0965,
    REQ-9961,
    REQ-9962,
    REQ-3681,
    REQ-9963,
    REQ-9964,
    REQ-0964,
    REQ-9506,
    REQ-6221,
    REQ-0658,
    REQ-0659,
    REQ-0660,
    REQ-0661,
    REQ-0662,
    REQ-0671,
    REQ-0730,
    REQ-0742,
    REQ-0743,
    REQ-0744,
    REQ-0745,
    REQ-0746,
    REQ-0748,
    REQ-0749,
    REQ-0750,
    REQ-0751,
    REQ-0752,
    REQ-0753,
    REQ-6225,
    REQ-6226,
    REQ-6232,
    REQ-0668,
    REQ-0669,
    REQ-0675,
    REQ-0678,
    REQ-0720,
    REQ-0721,
    REQ-0723,
    REQ-0727,
    REQ-0729,
    REQ-0731,
    REQ-0732,
    REQ-0733,
    REQ-0734,
    REQ-0735,
    REQ-0736,
    REQ-0756,
    REQ-0757,
    REQ-0758,
    REQ-0676,
    REQ-0764,
    REQ-0762,
    REQ-0768,
    REQ-0663,
    REQ-0778,
    REQ-0779,
    REQ-0789,
    REQ-0790,
    REQ-0791,
    REQ-0792,
    REQ-8265,
    REQ-0797,
  ]
---

# The `vlie` command-line surface

## Status

| Field          | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State          | **Implemented** — the thin `vlie` client, the `vlied` engine it runs, the core subcommands (`check`, `def`, `type-def`, `impls`, `refs`, `hierarchy`, `symbols`, `outline`, `hover`, `type-at`, `run`, `eval`, `fmt`, `fix`, `refactor`, `rename`, `sync`, `init`, `trust`, `doctor`, `daemon`, `agent`, `lsp`, `version`, hidden `mcp`, `bench` and `panic-probe`) and the eight-platform release pipeline.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| Owning modules | Root `vlie` package (`src/main.rs`, `src/engine.rs`, `src/lib.rs`, `src/cli.rs`, `src/usage.rs`, `src/logging.rs`, `src/terminal.rs`, `src/handoff.rs`, `src/handoff/console.rs`, `src/client.rs`, `src/client/`, `src/daemon.rs`, `build.rs`), `vlie-agent-setup` (`src/lib.rs`, `src/atomic_output.rs`, `src/cli.rs`, `src/agents.rs`, `src/command.rs`, `src/patch.rs`, `src/skills.rs`, `build.rs`), `vlied` (`src/{main,command,lib,fix_cli,query_cli,script_cli,rename_cli,invocation,process,timings,allocator,bench,mcp}.rs`, `src/daemon/`), `vlied-check` (`src/{check,diagnostics,load,waves,worker_client,cst_dump,scope,session}.rs`), `vlied-engine` (`src/{check,check_fix_session,navigation,overlay,workspace_session}.rs`), `vlied-edit-commands` (`src/{check_fix,fix,refactor,transaction,editor_session}.rs`), `vlied-script-commands` (`src/{script,overlay}.rs`), `vlied-watch` (`src/watch.rs`), `vlied-navigation` (`src/navigation.rs`, `src/navigation/inspection.rs`), `vlied-format` (`src/{lib,options,organize}.rs`), `vlied-output` (`src/{output,project_cli,init,doctor,agent,streams}.rs`, `src/init_template.toml`), `vlied-transport` (`src/streams.rs`), `vlied-logging` (`src/logging.rs`), `vlie-mcp`, `vlie-script`, `vlie-formatter`, `vlie-runtime` (`depth.rs`, `isolation.rs`), `vlie-analysis` (`driver.rs`), `vlie-workspace` (`bootstrap.rs`, `bootstrap/`), `vlie-workspace-writes` (`write.rs`), `vlie-lsp-session` (`server.rs`), `vlie-lsp-protocol` (`lifecycle.rs`), `.github/workflows/release-prepare.yml`, `.github/workflows/release-package.yml`, and `.github/workflows/release.yml`. |

## Scope

This specification defines the `vlie` command-line surface and the two
binaries that serve it: its subcommands, flags, environment variables,
file discovery, exit codes, and release archives. Diagnostic output
schemas live in `SPC-0760`, scripts and their API in `SPC-0330`,
`.vlie.toml` configuration in `SPC-0770`, build-system sync internals in
`SPC-0160`, and LSP protocol and editor settings behavior in `SPC-0260`
and `SPC-0266`. Which subcommands, flags, and exit codes may change
between releases is set by `SPC-0785`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

Vlie is two binaries (`REQ-6222`). `vlie`, the root package, is a thin
client that links no engine crate: its workspace dependencies are
`vlie-ipc`, its channel to the daemon, and `vlie-config`, its shared
user configuration. On Windows it declares the `kernel32` functions it
calls itself (`src/handoff/console.rs`). `vlied`, in `crates/app/vlied`,
is the engine and links every analysis crate; it depends on the root
package's library for the command line the two share (`src/cli.rs`), so
both parse one surface, report usage errors in one form and take one
color decision. The shared parser emits help, version text, and usage
failures through `ParseOutput`. `StdParseOutput` uses the process
streams. No `vlie-cli` crate exists. An installation is the pair, side
by side in one directory, built from one build. Engine startup and
process exit live in `crates/app/vlied/src/main.rs`; parsed command
dispatch lives in `crates/app/vlied/src/command.rs` and serves
standalone runs and compatible in-process daemon calls.

### The client

`vlie` parses the command line. It answers `--help`, `--version`, bare
`vlie` and `vlie version` itself, and reports usage errors itself, so
none of these needs an engine. It sends `check`, `def`, `type-def`,
`impls`, `refs`, `hierarchy`, `symbols`, `outline`, `hover`, `type-at`,
`run`, `eval`, `fmt`, `fix`, `sync`, `trust`, `lsp`, and the hidden
`mcp` and `bench query` to the user's background daemon, which it starts
when none runs, as [SPC-0755](SPC-0755-daemon.md) defines. It handles
explicit `daemon` lifecycle commands and `agent` itself. With
`--daemon-addr` or an address in the effective daemon configuration
(`SPC-0770`), it sends the forwarded commands to the daemon at that
address and starts none (`SPC-0755`). A client with a path map requires
a reachable daemon. Explicit `--path-map` flags require a forwarded
command and conflict with `--no-daemon` and effective configuration that
disables daemon forwarding. A policy refusal ends the command with an
error. Every other command, and any of those the daemon serves with
`--no-daemon` or the effective daemon configuration disabling local
forwarding, it runs as `vlied --oneshot`, the handoff, and its own
arguments unchanged, in the same working directory, with the same
environment and standard streams, and it exits with the engine's exit
code. Such a command connects to no daemon and starts none, so it is one
self-contained run (`REQ-0762`). With no divergent editor text, output
and exit code agree with the standalone command (`REQ-0722`). An
attached editor may change the result through its unsaved text, which
the report identifies (`REQ-0767`). The rest of this section describes
the run without a daemon.

- **Finding the engine.** The engine is the file `vlied` (`vlied.exe` on
  Windows) beside the client's own executable, `std::env::current_exe()`
  with the file name replaced; on Unix a symlink to `vlie` is resolved
  first. `PATH` is not searched.
- **Matching builds (`REQ-0768`).** Each binary embeds its own
  `build_id`, `<version>+<commit>.<profile>.store<format>`: the package
  version, the source commit, the Cargo profile's directory name and the
  store format version (`SPC-0175`). The root package’s `build.rs`
  computes the identity, and each executable embeds the constant from
  the `vlie` library it links. The library also embeds the source commit
  separately so identity tests use the revision of the compiled
  artifacts even after the checkout moves. The compile-time fixture flag
  `VLIE_TEST_UPGRADE_BUILD` selects the reserved store format
  `4294967295` and enables the two-installation upgrade test. The commit
  is `VLIE_BUILD_COMMIT` when the build sets it, else `HEAD` of the Git
  checkout; with neither, the build fails. The script reruns when
  `HEAD`, the branch it names or the packed refs change.
  `vlied --foreground` serves the daemon attached to the terminal, with
  logs on stderr. It accepts the optional client build identity handoff,
  `--verbose` to raise its default log level, `--log-format json` for
  structured stderr records, `--listen`, `--token-file`, `--allow-root`,
  `--token-root` and `--allow-library-root` (`SPC-0755`), exits `0`
  after a clean stop (including an interrupt), `1` on serving failure,
  or `2` for invalid arguments or a mismatched build. `vlied --build-id`
  prints the engine's. Before each command it runs here or sends to the
  local daemon, and so not one for an address, `vlie` runs
  `vlied --build-id` with standard input closed, and goes on only when
  the probe succeeds and its answer equals its own. A failed probe is an
  unrunnable installation. A running daemon also proves its own build in
  the handshake. The client then states its own identity to the engine
  it starts (`--client-build-id=<id>`), and that engine refuses another
  one before it runs anything, so a file replaced between the two starts
  doesn't run the command.
- **Broken installation.** A missing engine, one that can't run or
  reports no build, and one of another build each print
  `vlie: broken installation: <reason>` on stderr, naming the engine's
  path (and, for a mismatch, both builds), and exit `2` without running
  the command.
- **Unix.** The client `exec`s the engine, which keeps the process ID,
  standard streams, signals and exit status.
- **Windows.** The client spawns the engine, waits, and exits with its
  exit code. The console delivers Ctrl+C and Ctrl+Break to both
  processes, but either can arrive while the engine is still starting.
  The client therefore also sets an event the engine inherits
  (`--interrupt-event`), which stays set until the engine reads it:
  `vlie check --watch` then ends cleanly with exit `0`, and any other
  command ends with `STATUS_CONTROL_C_EXIT`, as an uncaught interrupt
  ends it (`REQ-8265`). For this exit status, the engine and client use
  process termination that cancels pending synchronous I/O, including a
  read from an open input pipe. The engine also inherits a handle of the
  client's process (`--client-process`) and ends itself when that
  process ends, so killing the client ends the run; this takes effect
  once the engine has parsed its command line. Processes the engine
  starts, such as a build tool's daemon, are not ended.

### The engine

`vlied --oneshot [handoff] <command> …` runs one command in-process and
exits. A finite check uses a throwaway `WorkspaceSession`; the daemon
retains that state across compatible calls (`SPC-0755`). The handoff is
what `vlie` states about itself; a run without it, as `bench` and
profilers start, skips the checks it drives. The daemon starts its
workers the same way. `vlied --background` starts the daemon
(`SPC-0755`), whose process it starts as `vlied --serve`. It also starts
`vlied --log-relay <path>`, which adds its standard input, the daemon's
standard error, to the log. `vlied --build-id` prints the build identity
and exits `0`. `vlied --editor-protocol` prints the build identity and
editor protocol version and feature lists as a JSON object and exits
`0`. Any other invocation, including these inspection flags with further
arguments or daemon starts with invalid handoff arguments and
`--oneshot` without a command (including an invocation containing only
global flags), prints
`usage: vlied --oneshot <command> ... | vlied --background [--listen <addr> [--token-file <path>]] [--allow-root <dir>] [--token-root <dir>] [--allow-library-root <dir>] | vlied --foreground [--verbose] [--log-format json] [--listen <addr> [--token-file <path>]] [--allow-root <dir>] [--token-root <dir>] [--allow-library-root <dir>] | vlied --build-id | vlied --editor-protocol`
on stderr and exits `2`.

The engine installs `mimalloc` wrapped in a lightweight atomic
allocation counter (`CountingAlloc`) as its global allocator, resets
`SIGPIPE` to `SIG_DFL` on Unix so piping output into tools such as
`head` terminates cleanly, parses and validates the command line,
installs its process-wide logging subscriber, and emits any
`vlie_diagnostics::depth::stack_size_warning` as a warning event
regardless of the log filter. It runs work on a dedicated worker thread
sized by `vlie_runtime::depth::stack_size` (`REQ-9954`) whose
`run_command` return value supplies the process exit code to `fn main`.
A result that can't be written to stdout is reported on stderr and exits
`2`; a status line that can't be written to stderr is dropped
(`crates/app/vlied-output/src/streams.rs`). Configuration loading, file
discovery, and output formatting run in pure Rust without starting a JVM
(`REQ-3201`).

The one subscriber in each executing process admits events by the shared
filter in `vlie::logging` (`REQ-8874`). Local version and
daemon-management commands install their subscriber in the thin client.
When a foreground daemon starts, the engine receives `--verbose` and
`--log-format` and installs the subscriber, reporting any invalid filter
once. Engine commands use `vlied_logging::logging::init_command` before
starting the analysis worker. Logs use non-ANSI stderr and leave stdout
to command results. The engine renders close events for enabled tracing
stage spans with busy and idle durations, including the startup stages
described in SPC-0150 and SPC-0140. The finite command layer always
admits analysis driver errors in the selected log format and, with
`VLIE_PHASES` set, plain phase records, even when the filter is off.
Sync progress and explicit check status and diagnostic reports retain
their own output paths. The daemon owns a process subscriber and runs
verbose calls and calls requesting JSON logs in workers with their
requested log settings (SPC-0755). A background daemon writes what
belongs to no session to its rotated log file, and it and its workers
record session panics there (SPC-0755).

### Subcommands

`clap` parses subcommands through the `Commands` enum in `src/cli.rs`,
keeping `vlie --help` at or under 1,200 characters (`REQ-0721`). Both
binaries build and parse the command on a dedicated thread with a 4 MiB
stack, independently of the caller's stack and the configured analysis
stack. Usage rendering, including errors from checks after parsing, uses
the same stack reservation. This supports argument parsing and
usage-error reporting from a 1 MiB caller stack in debug and release
builds (`REQ-0731`). A parser thread that cannot start reports the
failure on stderr and exits `2`. Invoking `vlie` with no subcommand
prints the same version line as `vlie version` (`REQ-9962`).

| Subcommand         | Summary                                                                                                                                                                                                         |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie check`       | Analyze a project's source files and report diagnostics                                                                                                                                                         |
| `vlie run`         | Run a packaged Starlark script or a `.star` file over the workspace (`SPC-0330`)                                                                                                                                |
| `vlie eval`        | Evaluate Starlark text over the workspace (`SPC-0330`)                                                                                                                                                          |
| `vlie def`         | Locate a declaration                                                                                                                                                                                            |
| `vlie type-def`    | Locate the type of a declaration                                                                                                                                                                                |
| `vlie impls`       | Locate implementations                                                                                                                                                                                          |
| `vlie refs`        | Locate references                                                                                                                                                                                               |
| `vlie hierarchy`   | Locate callers, callees, subtypes or supertypes                                                                                                                                                                 |
| `vlie symbols`     | Search symbols by name                                                                                                                                                                                          |
| `vlie outline`     | List the declarations of a file as a tree                                                                                                                                                                       |
| `vlie hover`       | Print the hover text of a declaration or position                                                                                                                                                               |
| `vlie type-at`     | Print the type at a position or of a declaration                                                                                                                                                                |
| `vlie fmt`         | Format Java and Kotlin source files (files, directories, globs, stdin) with `[format]` settings from `--config`, the nearest `.vlie.toml`, or user configuration, and `.editorconfig` of each file (`SPC-0770`) |
| `vlie fix`         | Preview or atomically apply one fix by stable identifier (`REQ-0732`), or recover an interrupted write run (`--restore` / `--discard`)                                                                          |
| `vlie sync`        | Extract Gradle, Maven, or Bazel project model into `.vlie/project.json`                                                                                                                                         |
| `vlie init`        | Write a commented default `.vlie.toml` in the current directory (`REQ-8862`)                                                                                                                                    |
| `vlie trust`       | List, grant or revoke trusted workspaces in the per-user trust list                                                                                                                                             |
| `vlie daemon`      | Start, inspect, trace, evict workspaces, compact caches, read the log, and stop the daemon                                                                                                                      |
| `vlie doctor`      | Report workspace setup and model health                                                                                                                                                                         |
| `vlie lsp`         | Serve LSP over stdio, or emit editor settings JSON Schema                                                                                                                                                       |
| `vlie mcp`         | Hidden Model Context Protocol server over stdio                                                                                                                                                                 |
| `vlie agent`       | Detect coding agents and add, refresh, check or remove Vlie's MCP entry and Agent Skills                                                                                                                        |
| `vlie version`     | Print `vlie <version>` (or JSON with `--json` / `--format json`)                                                                                                                                                |
| `vlie bench`       | Hidden in-process workspace memory and latency benchmark                                                                                                                                                        |
| `vlie panic-probe` | Hidden test hook: panics on a spawned thread, or with `--caught` inside an isolation boundary, to exercise the panic hook                                                                                       |
| `vlie help`        | Auto-generated by `clap`                                                                                                                                                                                        |

### Navigation

The navigation commands run the corresponding service query (SPC-0220,
SPC-0280, SPC-0290) against saved workspace text (REQ-0720, REQ-0722).
Each takes a declaration target in the grammar of SPC-0220. The optional
`--root <DIR>` defaults to the current directory. The same model
freshness rule as `check` applies, including `--no-sync`. An attached
editor supplies a disk snapshot, and divergent editor buffers are
identified with `text_source=disk` on stderr. Confined attachments
translate absolute target paths and validate their workspace scope.

- `vlie def <target>` locates the selected declaration.
- `vlie type-def <target>` locates its declared type.
- `vlie impls <target>` lists implementations.
- `vlie refs <target>` lists references, excluding the declaration.
- `vlie hierarchy <target> --call|--type [--in|--out]` lists immediate
  callers or subtypes with `--in`, callees or supertypes with `--out`
  (the default).

Text output writes one `path:line:column target` line per result. JSON
writes one object per line with `path`, `line`, `column` and `target`
fields. Source paths are workspace-relative logical paths, library paths
name the read-only library document, and line and Unicode scalar column
numbers start at one. LF, CRLF, and CR each advance the line once.
Targets are canonical declaration targets accepted by `vlie def`.
Results are sorted by path, line, column and target. The `compact`
format uses text and `agent` uses JSON.

The default limit is 50 results (`--limit <N>` overrides it, and
`--limit 0` lifts it). The code-scanning format selections lift the
default limit and use text locations. An omitted-result count and the
number of affected files go to stderr (REQ-0727, REQ-0730). A valid
target with no matching declarations exits 3. An ambiguous target prints
all independently named candidates, irrespective of the limit, and exits
2 (REQ-0723). A resolved target exits 0 even if the query has no
results.

### Symbol and type queries

`symbols`, `outline`, `hover` and `type-at` read the workspace as the
navigation commands do: the same `--root` and `--no-sync`, disk text
with `text_source=disk` notices, daemon parity and confined-path checks,
which also cover the `outline` path and the `--source-root` directory
(REQ-0720, REQ-0722). The `compact` format and the code-scanning formats
use text, and `agent` uses JSON.

- `vlie symbols <query> [--scope workspace|deps|source-root] [--source-root <DIR>] [--kind <kind>]`
  searches as `workspace_symbols` matches (SPC-0270). `deps` adds the
  classpath's types and public and protected members. `source-root`
  keeps the files under `--source-root`, which is relative to the
  workspace and is accepted with that scope alone. `--kind` takes
  `class`, `interface`, `enum`, `record`, `annotation`, `object`,
  `method`, `field`, `property`, `enum-constant`, `function`,
  `type-alias` or `module`, and applies before the limit. Results are
  listed best match first, ties by name: workspace declarations by path
  and position, then library declarations by qualified owner, the
  declarations of one name in one owner by position. The classpath index
  holds one entry for the overloads of a library member, and each public
  or protected overload is a result. It records a top-level Kotlin
  function of a library as a `method`. A file several compilations read
  is listed once.
- `vlie outline <path>` lists the declarations of one workspace source
  file, relative to the workspace or absolute, in source order with
  parents first. A path that is no source file of the workspace exits 3.
- `vlie hover <target>` prints the hover content (SPC-0310) of the name
  at a `path:line:column` target, a local included, or of the
  declaration any other target selects.
- `vlie type-at <target>` prints the type of the expression or declared
  name at a `path:line:column` target, or of the declaration any other
  target selects. A type the source writes keeps its spelling, and an
  inferred one names its classes in full.

`symbols` and `outline` write `path:line:column kind target` in text,
and `outline` indents each line by two spaces per level. A declaration
that no target can name shows `-`. JSON objects have `path`, `line`,
`column`, `kind`, `name` and `target` fields, without `target` when
there is none, and `outline` adds `depth`. Both take `--limit` with the
default, the omitted-result notice and the exit codes of the navigation
commands. The omitted count is of the results `--limit 0` would add,
each library overload included. A search with no match exits 0.

`hover` writes the content without Markdown syntax in text and
`{"markdown": ...}` in JSON. `type-at` writes the type in text and
`{"type": ...}` in JSON. An ambiguous target lists its candidates and
exits 2 as for navigation. A target or position that names nothing
exits 3. A resolved target with no hover content or no type prints
nothing and exits 0. Both answer a position on the `companion` or
`object` keyword of an unnamed companion object for that object. In
every path these commands and the navigation commands take, `..` names
what the file system finds there.

### `vlie daemon <COMMAND>`

- `start [--foreground] [--listen <ADDR>]` starts a daemon if absent.
  Foreground mode stays attached and logs to stderr with timestamps and
  targets. It honors the global `--verbose` and `--log-format` flags.
  `--listen` also serves an address, with the token of `--token-file` or
  `VLIE_DAEMON_TOKEN` (SPC-0755). Repeat `--allow-root <DIR>` to
  restrict workspace admission, `--token-root <DIR>` to scope the TCP
  bearer token, and `--allow-library-root <DIR>` to admit mapped library
  directories outside the attached workspace.
- `status` reports process and workspace metrics, and `list` lists
  retained workspace sessions. Status includes the number of admitted
  editor reconnects since daemon startup. When installed Vlie skills or
  MCP entries are outdated, text output appends one drift notice line
  (`Notice: outdated Vlie … — run vlie agent update`) and JSON output
  includes an `agent_drift` string field; unreadable agent files are
  skipped.
- `evict <PATH>` releases the session for the canonical workspace root,
  resolving relative paths from the client's directory.
- `stop` requests shutdown after finite calls finish and open-ended LSP,
  MCP, and watch calls end. Established editor bridges reconnect and
  restore their buffers as specified in SPC-0755.
- `gc` sweeps retained database memos, clears the decoded stub memo,
  flushes pending stub writes, reclaims obsolete versions and entries in
  open stores for LMDB page reuse, and purges free allocator memory.
- `logs [-f | --follow] [--lines N]` prints the daemon's log, or follows
  it (SPC-0755). `--format` does not change its lines.
- `trace --output <FILE> [--seconds <N>]` records a Chrome trace JSON
  file from the running daemon without restarting it, stopping after
  `<N>` seconds or on Ctrl+C (`SPC-0755`).

Only `start` starts a daemon. `trace` exits `2` when no daemon runs; the
remaining operations succeed when no daemon runs, and inspection reports
its absence. The inspection commands support text and JSON output
(SPC-0760). Explicit administration uses the local per-user, per-build
daemon address (SPC-0755), independent of the automatic forwarding
opt-out. It exits `2` when `--daemon-addr` is given or the effective
daemon address is set, including an empty value.

### Global flags and environment variables

Global options on `Cli` are accepted before or after any subcommand
(`vlie --help` prints at most 1,200 characters per `REQ-0721`):

| Option                  | Short | Default | Current behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ----------------------- | ----- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--log-format <FORMAT>` | —     | `human` | Select stderr log records: `human` or line-delimited `json` with level, target, fields, and span context. Command payloads and client trace retain their formats.                                                                                                                                                                                                                                                                                                |
| `--format <FORMAT>`     | `-f`  | `text`  | Select output format: `text`, `compact`, `json`, `sarif`, `agent`, `github`, or `gitlab` (`OutputFormat` in `src/cli.rs`, rendered by `crates/app/vlied-output/src/output.rs`); also enables JSON output for `vlie version`.                                                                                                                                                                                                                                     |
| `--config <PATH>`       |       | auto    | Explicit configuration path for `vlie check`, `vlie fmt`, `vlie fix`, and `vlie refactor`; when omitted, `check` searches upward from `--project <DIR>` and `fmt` from each target directory, then both fall back to the user configuration.                                                                                                                                                                                                                     |
| `--color <COLOR>`       |       | `auto`  | Color decision for every command: `auto` colors when stdout is a terminal, `always` forces color, `never` forbids it. A non-empty `NO_COLOR` acts as `never` under `auto`. Decided in `src/cli.rs` from `vlie::terminal::TerminalState`, once in each of the two processes and alike (the daemon tells its worker whether the client's stdout is a terminal), before clap renders anything, so help and command output share one decision, which is passed down. |
| `--quiet`               | `-q`  | off     | Suppress non-error progress, timing, worker-count, and summary lines on stderr in `check` and `sync` while keeping errors on stderr, and the `Created .vlie.toml` line of `init` on stdout. Also suppresses release notices. Conflicts with `-v`. The line that counts what `--limit` left out stays.                                                                                                                                                            |
| `--no-daemon`           |       | off     | Run the command without the background daemon, and start none (`REQ-0762`, `SPC-0755`).                                                                                                                                                                                                                                                                                                                                                                          |
| `--daemon-addr`         |       | unset   | Send the forwarded commands to the daemon at `unix://`, `npipe://` or `tcp://` address `<ADDR>`, and start none. Overrides the address variables; conflicts with `--no-daemon` (`SPC-0755`).                                                                                                                                                                                                                                                                     |
| `--path-map`            |       | unset   | Repeatable `CLIENT_ROOT:DAEMON_ROOT` path mapping for a daemon attachment or `vlie agent setup`/`update` passthrough. Replaces `VLIE_PATH_MAP`; on other commands requires forwarding and conflicts with `--no-daemon` or effective configuration that disables forwarding (`SPC-0755`).                                                                                                                                                                         |
| `--token-file`          |       | unset   | File with the bearer token of a TCP daemon, in place of `VLIE_DAEMON_TOKEN_FILE` and `VLIE_DAEMON_TOKEN` (`SPC-0755`), or written as `VLIE_DAEMON_TOKEN_FILE` by `vlie agent setup`/`update`.                                                                                                                                                                                                                                                                    |
| `--verbose`             | `-v`  | off     | Raise the default log level to at least `info` and show build-system output in `vlie sync`. Conflicts with `-q`.                                                                                                                                                                                                                                                                                                                                                 |
| `--help`                | `-h`  | —       | Print help and exit `0`.                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `--version`             | `-V`  | —       | Print `vlie <version>` and exit `0` (`REQ-9962`).                                                                                                                                                                                                                                                                                                                                                                                                                |

Compiler analysis flag configuration lives in the `[compiler.java]` and
`[compiler.kotlin]` tables of `.vlie.toml` (`SPC-0770`).
`--config <PATH>` selects an alternate configuration file. The CLI
exposes no individual compiler analysis flags.

ANSI color in `vlie check` and `vlie check --watch` follows `--color`:
under `auto` it is on only when stdout is a terminal, `NO_COLOR` is
empty or unset, and `--output` is not set; `--color always` forces it,
including into the `--output` file. Help follows the same decision,
whatever `CLICOLOR_FORCE` says, and usage errors are always plain text.
`sync`, `fmt`, and `trust` write no color, progress bars, or box
drawing: `sync` runs Gradle with `--console=plain` and strips escape
sequences from the build-tool text it relays, so piped output of every
command carries no escape sequence unless `--color always` is given
(`REQ-0736`).

No command prompts. A question a command could ask, trusting a build, is
a refusal with exit `2` that names the option that answers it
(`vlie sync --trust`), so no command waits on stdin.
`vlie check --stdin`, `vlie check --overlay PATH=-`, `vlie fmt --stdin`,
`vlie lsp`, and `vlie mcp` read stdin as their input or protocol channel
(`REQ-0735`).

The top-level help fits the 1,200-character bound (`REQ-0721`) with
lines at or under 80 columns. Each verb's own `--help` carries the full
description of every option it accepts, global ones included. `clap` is
built without `wrap_help`, so help text does not depend on terminal
width and leaves line wrapping to the terminal emulator; usage errors
likewise emit two unwrapped lines (`vlie: <what was wrong>` and
`usage: ...`) so paths and flags are never split across lines on narrow
terminals.

| Environment variable            | Scope                                                                                  | Current behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ------------------------------- | -------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `NO_COLOR`                      | all                                                                                    | A non-empty value turns `--color auto` off; `--color always` still forces color. Help follows it too.                                                                                                                                                                                                                                                                                                                                                                      |
| `XDG_CONFIG_HOME`               | all                                                                                    | Base directory for Vlie's release-check state (SPC-0884), per-user daemon configuration and project defaults (SPC-0770), and trust list (`$XDG_CONFIG_HOME/vlie/trust.toml`; defaults to `$HOME/.config/vlie/trust.toml`, or `%USERPROFILE%\.config\vlie\trust.toml` on Windows; empty and relative configuration roots count as unset; the trust list is ignored if it resolves inside the workspace; no workspace is trusted when unset and no home directory is known). |
| `VLIE_NO_RELEASE_CHECK`         | CLI, LSP                                                                               | Presence disables release checks and notices.                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `VLIE_BUNDLED_SERVER`           | LSP                                                                                    | Presence disables release checks and notices for editor-managed servers.                                                                                                                                                                                                                                                                                                                                                                                                   |
| `CI`                            | CLI, LSP                                                                               | Presence disables release checks and notices.                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `VLIE_NO_DAEMON`                | `check`, `run`, `eval`, `fmt`, `fix`, `sync`, `trust`, `lsp`, `mcp`                    | Any value but the empty string or `0` acts as `--no-daemon`.                                                                                                                                                                                                                                                                                                                                                                                                               |
| `VLIE_DAEMON_ADDRESS`           | `check`, `run`, `eval`, `fmt`, `fix`, `sync`, `trust`, `lsp`, `mcp`, `daemon`, `agent` | The daemon's address, as `--daemon-addr`. Once set to any Unicode value, even an empty one, no local daemon is used or started, and the command doesn't run without the one named. Explicit `daemon` administration exits `2`. `vlie agent setup` and `update` write it as `VLIE_DAEMON_ADDR` into MCP entries.                                                                                                                                                            |
| `VLIE_DAEMON_ADDR`              | as `VLIE_DAEMON_ADDRESS`                                                               | An alias of `VLIE_DAEMON_ADDRESS`, read when that one isn't set.                                                                                                                                                                                                                                                                                                                                                                                                           |
| `VLIE_PATH_MAP`                 | daemon-forwarded commands, `vlie agent`                                                | Semicolon-separated `CLIENT_ROOT:DAEMON_ROOT` mappings; explicit `--path-map` flags take precedence (`SPC-0755`). Passed into MCP entries by `vlie agent setup` and `update`.                                                                                                                                                                                                                                                                                              |
| `VLIE_DAEMON_TOKEN`             | a TCP client and listener                                                              | The bearer token of a `tcp://` address, unless `--token-file` or `VLIE_DAEMON_TOKEN_FILE` is given (`SPC-0755`). Never written to agent configuration files.                                                                                                                                                                                                                                                                                                               |
| `VLIE_DAEMON_TOKEN_FILE`        | a TCP client, listener, and `vlie agent`                                               | Path to a file containing the bearer token of a `tcp://` address, read when `--token-file` is unset (`SPC-0755`). Passed into agent MCP entries by `vlie agent setup` and `update`.                                                                                                                                                                                                                                                                                        |
| `VLIE_DAEMON_DIR`               | `check`, `run`, `eval`, `fmt`, `fix`, `sync`, `trust`, `lsp`, `mcp`                    | The absolute path of an existing directory. Its callers share a daemon of their own, which keeps its files in `vlie` there (`SPC-0755`).                                                                                                                                                                                                                                                                                                                                   |
| `VLIE_DAEMON_IDLE_SECS`         | the daemon                                                                             | Seconds the daemon stays without a client, read when it starts. Overrides `[daemon] idle_timeout_secs` when VLIE_DAEMON_IDLE_TIMEOUT_SECS is absent; the default is 600 (`SPC-0755`).                                                                                                                                                                                                                                                                                      |
| `VLIE_DAEMON_ENABLED`           | daemon clients                                                                         | Overrides enabled; true/false or 1/0.                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `VLIE_DAEMON_IDLE_TIMEOUT_SECS` | the daemon                                                                             | Overrides the idle timeout; the full spelling takes precedence over VLIE_DAEMON_IDLE_SECS.                                                                                                                                                                                                                                                                                                                                                                                 |
| `VLIE_DAEMON_MAX_MEMORY_MB`     | daemon configuration                                                                   | Overrides the configured memory budget in MiB; `0` disables it, and the default is half of physical memory (`SPC-0755`).                                                                                                                                                                                                                                                                                                                                                   |
| `VLIE_DAEMON_PRESSURE_FILE`     | the daemon on Linux                                                                    | The file whose stall total tells of memory pressure, `/proc/pressure/memory` by default (`SPC-0755`).                                                                                                                                                                                                                                                                                                                                                                      |
| `VLIE_DAEMON_LOG_LEVEL`         | the daemon                                                                             | Overrides log_level; trace, debug, info, warn, error or off.                                                                                                                                                                                                                                                                                                                                                                                                               |
| `VLIE_JOBS`                     | `check`, `lsp`                                                                         | Sets the worker count for multi-file diagnostics: a standalone `check` uses the count as given, while daemon checks and LSP use it as a maximum under the shared lane budgets (`SPC-0260`). `0` selects automatic detection. Non-numeric values are ignored. The environment value overrides `[analysis].jobs`, and `vlie check --jobs` takes precedence over both.                                                                                                        |
| `VLIE_STACK_SIZE`               | every command the engine runs                                                          | Analysis thread stack size in MiB, read once at startup: default `256`, valid range `64`–`4096`. Out-of-range or non-integer values warn on stderr and fall back to `256` (`REQ-9954`). Remains a startup environment variable rather than an LSP setting or `initializationOptions` key because analysis threads are spawned before `initialize`, so no LSP option can size them without restarting threads mid-session.                                                  |
| `VLIE_LOG` / `RUST_LOG`         | Every subcommand                                                                       | `tracing` filter directive for stderr and LSP client trace. `VLIE_LOG` takes precedence; defaults to `warn` if unset or unparseable, with one notice on invalid input. `--verbose` raises the default level to at least `info` and preserves explicit target directives. The daemon uses these when its effective `log_level` is unset (`SPC-0770`).                                                                                                                       |
| `VLIE_STORE`                    | `check`                                                                                | `VLIE_STORE=0` disables loading and persisting the workspace LMDB store (`$XDG_CACHE_HOME/vlie/repos/<repo-group-id>/<salt>`).                                                                                                                                                                                                                                                                                                                                             |
| `VLIE_STORE`                    | `bench workspace`                                                                      | The benchmark requires the workspace store and exits `2` when `VLIE_STORE=0`.                                                                                                                                                                                                                                                                                                                                                                                              |
| `VLIE_PHASES`                   | `check`, `lsp`                                                                         | When set, enables phase-span timing (`vlie_core::phase_spans`) and prints phase times, check execution counts, and the forcing pass's `estimate` and `force` records on stderr in `check`.                                                                                                                                                                                                                                                                                 |
| `VLIE_TIMINGS`                  | `check`                                                                                | `VLIE_TIMINGS=1` prints per-file timing concentration and slowest files on stderr; any other non-empty path writes NDJSON per-file timings there. File creation, write and flush failures are reported on stderr.                                                                                                                                                                                                                                                          |
| `VLIE_MEMORY`                   | `check`                                                                                | `VLIE_MEMORY=1` walks Salsa memo tables after analysis and reports inline memo counts and bytes on stderr.                                                                                                                                                                                                                                                                                                                                                                 |
| `VLIE_ALLOC_STATS`              | `check`                                                                                | `VLIE_ALLOC_STATS=1` prints global allocation totals on stderr when compiled with `--features alloc-stats`.                                                                                                                                                                                                                                                                                                                                                                |

### `vlie check [OPTIONS] [PATHS...]`

`vlie check` accepts optional positional `[PATHS...]` (files or
directories to check) and `--project <DIR>` (default `.`; a project path
that is missing or is not a directory exits `2` with `Error:` on stderr
before any sync or analysis, except under `--dump-cst`, which reads only
`--file`), plus the global `--format`, `--config`, `--color`, `--quiet`,
and `--verbose` options.

With no path argument and no scope option (`--all`, `--changed-since`,
`--staged`, `--file`, `--stdin`, `--overlay`, or `--base`) and no
`--list-groups`, `vlie check` checks the working-tree change set
relative to `HEAD` and every dependent workspace file whose diagnostics
those changes can alter (`REQ-0734`). Diagnostics are reported for every
changed or dependent file that still exists in the workspace, and one
summary line is printed on stderr (unless `--quiet`):
`vlie: checked <M> changed file(s) and <N> dependent(s); pass --all for the whole workspace`.
When the Git reader or dependent search reports a whole-workspace
reason—including a directory outside Git, an untrusted workspace, an
unborn `HEAD`, a changed build or configuration input, an implicit-use
declaration such as a Kotlin `operator` function, or a build-model sync
that ran for the call—`vlie check` checks the whole working set and
prints `vlie: checking whole workspace: <reason>` on stderr (unless
`--quiet`).

`[PATHS...]`, `--all`, `--changed-since`, `--staged`, `--file`, and
`--stdin` each pick the check scope; `clap` refuses any two together
with exit `2`.

| Option                      | Short | Default    | Current behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| --------------------------- | ----- | ---------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `--project <DIR>`           |       | `.`        | Project root directory; relative `[PATHS...]` and `--file` resolve against the caller's working directory.                                                                                                                                                                                                                                                                                                                                                       |
| `[PATHS...]`                |       | none       | Check every workspace file under the given files or directories (`vlie check .` at the project root checks the whole working set). A path that does not exist or lies outside `--project` exits `2` with `Error:` on stderr. Conflicts with `--all`, `--changed-since`, `--staged`, `--file`, and `--stdin` (exit `2`).                                                                                                                                          |
| `--all`                     |       | off        | Check the whole workspace (`REQ-0675`). Conflicts with `[PATHS...]`, `--changed-since`, `--staged`, `--file`, and `--stdin` (exit `2`).                                                                                                                                                                                                                                                                                                                          |
| `--changed-since <REF>`     |       | none       | Check only source files changed between `git merge-base HEAD <REF>` and `HEAD`, with no dependents (`REQ-3222`, `REQ-8854`). Falls back to the whole working set with a reason on stderr on a Git fallback. Conflicts with `[PATHS...]`, `--all`, `--staged`, `--file`, `--stdin`, `--base`, and `--watch` (exit `2`). Unavailable in a confined attachment.                                                                                                     |
| `--staged`                  |       | off        | Check staged (index) source changes relative to `HEAD` and their workspace dependents. Falls back to the whole working set with a reason on stderr on a Git or dependent-search fallback. Conflicts with `[PATHS...]`, `--all`, `--changed-since`, `--file`, `--stdin`, `--base`, and `--watch` (exit `2`). Unavailable in a confined attachment.                                                                                                                |
| `--watch`                   | `-w`  | off        | Run an initial check, watch discovered source roots with `NativeWatcher`, and re-check affected files until Ctrl+C. With no scope option, recomputes the working-tree change set and its dependents on each change. Honors `--all`, `[PATHS...]`, `--file`, `--jobs`, `--baseline`, `--min-severity`, `--strict`, and `--limit`; conflicts with `--fail-on`, `--changed-since`, `--staged`, `--stdin`, `--disk`, `--base`, and `--dump-cst` (exit `2`).          |
| `--output <FILE>`           | `-o`  | stdout     | Atomically replace `<FILE>` with formatted diagnostic output, without ANSI color unless `--color always` is given, and leave stdout empty; exit `2` with `Error:` on stderr if writing fails.                                                                                                                                                                                                                                                                    |
| `--no-sync`                 |       | off        | Skip automatic sync and the missing-model hint. Use the synced model if available (`REQ-0678`).                                                                                                                                                                                                                                                                                                                                                                  |
| `--jobs <N>`                | `-j`  | auto       | Maximum analysis jobs (`0` auto-detects; `1` runs serial path). In the daemon this caps the session's share of its batch lane. Overrides `VLIE_JOBS` and `[analysis].jobs` (`REQ-3205`–`REQ-3208`).                                                                                                                                                                                                                                                              |
| `--file <PATH>`             |       | none       | Index the full workspace so dependencies resolve, then analyze only the matching file (`REQ-3210`). Conflicts with `[PATHS...]`, `--all`, `--changed-since`, `--staged`, and `--stdin` (exit `2`).                                                                                                                                                                                                                                                               |
| `--overlay <PATH>=<FILE>`   |       | none       | Check proposed source text in a private workspace snapshot (`REQ-0668`). Repeat for multiple paths.                                                                                                                                                                                                                                                                                                                                                              |
| `--stdin`                   |       | off        | Check the source text on standard input as one in-memory file named `<stdin>` (`REQ-8851`). Needs `--language`; conflicts with `[PATHS...]`, `--all`, `--changed-since`, `--staged`, `--watch`, `--file`, `--output`, and `--dump-cst` (exit `2`).                                                                                                                                                                                                               |
| `--language <LANG>`         |       | none       | Language of the `--stdin` text, `java` or `kotlin`. Without `--stdin` it exits `2`.                                                                                                                                                                                                                                                                                                                                                                              |
| `--base <REF>`              |       | none       | Analyze a trusted repository's Git `<REF>` through a read-only overlay without a worktree (`SPC-0140`, `REQ-6223`). Checks the whole working set at `<REF>` unless narrowed by `[PATHS...]` or `--file`. Refuses refs whose build or configuration files differ from the working tree (naming the differing files) and exits `2` on Git, trust, or refusal errors. Conflicts with `--watch`, `--disk`, `--dump-cst`, `--changed-since`, `--staged`, and `--fix`. |
| `--baseline <FILE>`         |       | none       | Suppress one occurrence per recorded `(file, code, message)` in a JSON-lines report, using project-relative paths and file/position order (`REQ-3221`, `SPC-0760`). Overrides `[lint].baseline` in `.vlie.toml` (`SPC-0770`). Read the report relative to the invocation directory. Unreadable or malformed reports exit `2`. Conflicts with `--dump-cst`.                                                                                                       |
| `--min-severity <SEVERITY>` |       | none       | Drop diagnostics below `error`, `warning`, `information`, or `hint` before formatting; stages also skip checks below this floor (`REQ-3211`).                                                                                                                                                                                                                                                                                                                    |
| `--count-severities`        |       | off        | Print on stderr how many diagnostics each severity has, before `--min-severity` and `--limit` apply (`REQ-7033`). The checks below the floor run too. Conflicts with `--watch`, `--fix`, `--dump-cst`, and `--list-groups`.                                                                                                                                                                                                                                      |
| `--limit <N>`               |       | per format | Print at most `N` diagnostics, the most severe first to be kept; `0` prints all. Without it, `text`, `compact`, `json`, and `agent` stop at 50 and `sarif`, `github`, and `gitlab` are whole (`SPC-0760`, `REQ-0727`).                                                                                                                                                                                                                                           |
| `--fail-on <SEVERITY>`      |       | `error`    | Exit `1` when any reported diagnostic is at or above `error`, `warning`, `information`, or `hint` (`REQ-3224`). Rejected with `--watch`, which never exits on a threshold.                                                                                                                                                                                                                                                                                       |
| `--strict`                  |       | off        | Verify CST and HIR structural invariants, reporting violations on stderr with exit `2`.                                                                                                                                                                                                                                                                                                                                                                          |
| `--dump-cst`                |       | off        | Requires `--file`. Print the file's CST as JSON and exit `0`, running no analysis (`REQ-3220`). Conflicts with `--watch`, `--output`, `--min-severity`, `--baseline`, `--limit`, and `--fail-on`.                                                                                                                                                                                                                                                                |
| `--list-groups`             |       | off        | List every diagnostic group and theme with its codes, their state under `.vlie.toml` and the deciding setting, checking no source (`SPC-0250`). Takes `--project`, `--config` and `--format text`, `compact` or `json`; scope, report and `--fix` options are refused (exit `2`). Runs without a daemon.                                                                                                                                                         |
| `--fix`                     |       | off        | Apply each enabled, non-suppressed diagnostic's sole safe `quickfix` code action to a fixpoint over in-memory overlays and write changed files atomically through `vlie-workspace` (`REQ-8881`, `REQ-8882`, `REQ-8883`). Conflicts with `--watch`, `--stdin`, `--dump-cst`, `--base`, and `--overlay`.                                                                                                                                                           |
| `--dry-run`                 |       | off        | Requires `--fix`. Print proposed edits as a unified diff on stdout (or `--output`) without writing files, and exit `1` when any fix would apply or any remaining diagnostic reaches `--fail-on`.                                                                                                                                                                                                                                                                 |
| `--include <GLOB>`          |       | all        | Requires `--fix`. Repeatable workspace-relative glob (`/`-normalized, literal separators) restricting which files `--fix` modifies.                                                                                                                                                                                                                                                                                                                              |
| `--exclude <GLOB>`          |       | none       | Requires `--fix`. Repeatable workspace-relative glob (`/`-normalized, literal separators) excluding matching files from `--fix`.                                                                                                                                                                                                                                                                                                                                 |
| `--allow-dirty`             |       | off        | Requires `--fix`. Forwarded to `vlie_workspace_writes::write::WriteOptions::allow_dirty` so files with uncommitted changes or workspaces outside version control can be written (`REQ-0656`).                                                                                                                                                                                                                                                                    |

`--strict` adds CST and HIR structural validation for every checked
file, including Java and Kotlin nested functions, initializers,
annotation bodies, and Kotlin script statements. Each violation is
reported on stderr with the file and, for HIR, the body identity. The
check exits `2` regardless of diagnostic severity, baseline, or limit.
Watch mode performs structural validation on every batch and stops with
exit `2` on violations. With `--fix`, both the input and the proposed
fixpoint result pass structural validation before any file is written.
The flag conflicts with `--dump-cst` and the internal hook mode.

A compatible finite daemon check on an editor workspace reads the editor
buffer when one exists. `--disk` selects saved text for the analysis
turn. The flag conflicts with `--watch`, `--dump-cst`, and `--base`;
when no editor is attached, checks read the disk. Output records the
selected text source for unsaved buffers (`SPC-0760`). `--base <REF>`
analyzes the ref on a second, read-only view without triggering a build
sync or modifying the working tree, editor overlays, or persistent store
entries, and is unavailable in a confined attachment.

`--overlay` reads proposed UTF-8 text from `FILE` (relative to the
caller's directory), or from `-` for standard input once. A terminal on
stdin, an invalid target, an unreadable input, invalid UTF-8, or a size
violation exits `2`. Each text is limited to 8 MiB and the aggregate to
32 MiB. `PATH` is relative to the workspace root or absolute, and must
resolve within that root after symlinks and parent components are
resolved. Both the named and resolved paths must have a `.java` or `.kt`
extension. New source paths are admitted to the private snapshot. The
last proposal for a repeated target supplies its text.

The snapshot starts from saved workspace sources and applies every
proposal before analysis. Changed declarations are compared with their
saved text (or absence), and the default scope checks the proposed files
and their dependents within the ordinary check working set, including
its unbuilt-file severity filter. When the dependent search requires the
whole workspace, the scope includes the entire ordinary working set and
every proposed file. Explicit proposals are included even outside that
set. `--file` selects only the named file in that snapshot. Proposals do
not modify disk sources, shared VFS state, editor buffers, or persisted
source indexes. Each proposed path has overlay provenance. Every other
file under the root with a divergent editor buffer has disk provenance,
including a file with no reported diagnostic (`SPC-0760`). `--overlay`
conflicts with `--stdin`, `--watch`, `--dump-cst`, and `--base`.

`--stdin` invariants:

- **Input:** The text is read once, as UTF-8 without a leading
  byte-order mark; text that isn't UTF-8 exits `2`. When standard input
  is a terminal the command is a usage error, exit `2`, and waits for
  nothing (`REQ-0735`).
- **Workspace:** With `--project` left at `.`, the workspace is the one
  the current directory lies in (`enclosing_workspace` in
  `vlie-sync-dispatch`): the nearest directory holding
  `.vlie/project.json`; else the nearest holding a Gradle settings file;
  else the nearest holding a Bazel workspace marker file
  (`MODULE.bazel`, `WORKSPACE.bazel`, or `WORKSPACE`); else the
  outermost of the unbroken run of directories with a build descriptor
  that starts at the nearest one; else the nearest holding `.vlie.toml`.
  A named `--project <DIR>` is the workspace itself. Inside a workspace
  the text is checked against its sources and classpath, after the
  automatic sync a file check runs (`--no-sync` skips it). Outside one
  it is checked alone, with the detected JDK and Kotlin standard
  library, and no file of the current directory is read.
- **Placement:** The text is a member of the workspace at the path
  `<stdin>` in the current directory, or in the workspace root when the
  current directory lies outside it. That path has no source extension,
  so no source file has it and no rule about file names applies. It
  compiles as the nearest source file above it in the default build does
  (module, compilation, language level), or else as the first source
  file of its language in the default build, and its errors count.
  Nothing about it is written to the workspace index.
- **Report:** Every diagnostic, related location in the text, and
  `quickfix` code action edit names the file `<stdin>` (`REQ-3225`).
  `--format`, `--min-severity`, `--fail-on`, and the exit codes are
  those of a file check (`REQ-3226`). Only the text's diagnostics are
  reported, with the compilation diagnostics of its module, those that
  name no module, and a missing platform library or incomplete classpath
  anywhere in the workspace.

`--dump-cst` invariants:

- **Early exit:** `vlie check --dump-cst --file <PATH>` reads `<PATH>`
  as UTF-8 (a leading byte-order mark is dropped, and a binary file is
  undecodable), parses it with the full parse of its language (Java,
  Kotlin, or Kotlin script by extension), streams one JSON object on
  stdout without building an in-memory tree, so a deeply nested tree
  needs no stack proportional to its depth, and returns before the
  build-file freshness check, workspace bootstrap, and analysis. A file
  that cannot be read or decoded, or whose extension names another
  language, exits `2` with `Error:` on stderr.
- **Tree shape:** Every node is `{"kind", "start", "end", "children"}`,
  where `kind` is the `SyntaxKind` name, `start` and `end` are UTF-8
  byte offsets into the decoded text, and a token is a leaf with empty
  `children`. The root's range covers the file.
- **Syntax errors:** A file with syntax errors still exits `0`, and the
  parser's error nodes appear in the tree.

`--fix` invariants:

- **Fixpoint loop (`REQ-8881`, `REQ-8882`, `SPC-0370`):** Delegates to
  `vlie_ide_code_actions::code_actions::run_fixpoint`, which collects
  each enabled, non-suppressed diagnostic's sole safe `quickfix` code
  action in source order, reads the warm CLI workspace diagnostics for
  the first pass, coalesces imports and defers overlapping site edits,
  then sets the changed files as in-memory overlays in a private
  `AnalysisDraft`. It re-analyzes and repeats in that draft until a pass
  changes nothing (capped at 8 passes). A check without a proposed
  change uses the warm workspace for reporting and creates no draft.
  Compilation views are grouped by their native file paths, so literal
  backslashes in Unix filenames remain distinct from directory
  separators. A pass that would introduce a new error-level diagnostic
  or parse error drops that file's pass edits and halts further passes
  on that file (`REQ-9802`).
- **Skipped files:** Generated-source roots
  (`vlie_salsa::is_generated`), files with error-level syntax
  diagnostics, files with partial or capped analysis, files not matching
  `--include` (when given), and files matching `--exclude` are left
  untouched.
- **Atomic write and dry-run (`REQ-0656`, `REQ-8883`):** After the loop
  converges, normal `--fix` writes all changed files in one atomic batch
  through `vlie_workspace_writes::write::write_batch` (passing
  `--allow-dirty` when set), renders remaining diagnostics to stdout (or
  `--output`, leaving output empty when no remaining diagnostics,
  skipped-extension notices, or text-source records exist), prints
  `Fixed <F> diagnostic(s), <R> remaining.` on stderr (unless
  `--quiet`), and exits `0` when no remaining diagnostic reaches
  `--fail-on` or `1` when one does. `--dry-run` writes nothing, prints
  the unified diff to stdout (or `--output`, empty when no edits apply),
  prints `Would fix <F> diagnostic(s), <R> remaining.` on stderr (unless
  `--quiet`), and exits `1` when any fix would apply or any remaining
  diagnostic reaches `--fail-on`.
- **Daemon and editor interaction:** `vlie check --fix` always analyzes
  and modifies saved disk files; when an editor session holds unsaved
  buffers in the workspace, those paths are reported with
  `text_source=disk` provenance (`SPC-0755`, `SPC-0760`). A retained
  `WorkspaceSession` keeps trial overlays and content hashes in a draft
  that is discarded on `--dry-run`, error, cancellation, or unwind.

`--min-severity` invariants and rationale:

- **Default scoping:** `vlie check` applies no default severity floor
  (`min_severity = None`), and `vlie lsp` applies no CLI severity floor.
- **Stage-level and output-level gating:** `--min-severity` avoids
  constructing, cloning, serializing, piping, and parsing high-volume
  discarded diagnostics (warnings can exceed errors by 1–2 orders of
  magnitude on real projects), staying result-neutral relative to
  downstream filtering by gating both at stage execution
  (`DiagnosticsConfig::runs` / `vlie_salsa::check_enabled`) and before
  formatting (`vlie_ide_diagnostic_reports::reported_severity`).
- **Counting below the floor:** a check that doesn't run has nothing to
  count, so `--count-severities` analyzes without the floor, which then
  drops diagnostics after the count (`vlied_output::output::severity`).
  A baseline suppresses its occurrences first. The report and the exit
  code are those of a run without the option. So `J33002`, `-Werror`'s
  error, is counted but not listed when the floor leaves out the
  warnings it stands for. One line goes to stderr, `--quiet` included:
  `Found 3 error(s), 40 warning(s), 0 information and 2 hint(s) before --min-severity and --limit.`

#### Batch check execution (`run_check_scoped` in `crates/app/vlied-check/src/check.rs`)

Library events go to the common stderr log, including warnings during
workspace bootstrap. Driver errors and requested phase records retain
their plain output independently of the environment filter.

0. **Pre-answer build-file freshness check
   (`vlie_sync_dispatch::ensure_model_current`):** Unless `--no-sync` is
   passed, compares xxHash3 digests of current build files against
   `build_files` in `.vlie/project.json` and checks `model_features`.
   Missing hashes or a lower feature level make the model stale
   (`SPC-0160`). Under `--no-sync` the same comparison runs and starts
   nothing. A run that answers from a stale model (`--no-sync`, no
   available build tool, a failed or a cached-failed sync) reports
   `J33063` once, on a changed build file or the model itself
   (`REQ-1132`). For a Maven, Gradle, or Bazel build descriptor with no
   model, a trusted workspace runs its first sync through the same
   locked path. An untrusted workspace continues with an incomplete
   classpath (`SPC-0150`) and emits one hint on stderr, including under
   `--quiet`:
   `vlie: <tool> project has no synced model; run 'vlie sync --trust' to resolve its dependencies`.
   With `--format agent`, the hint is a JSON record on stderr
   (`SPC-0760`). When the model is stale or first-synced in a trusted
   workspace, runs a `.vlie/sync.lock`-serialized sync and reports its
   progress on stderr: when stderr is a terminal (and `--quiet` is off
   and `--format` is not `agent`), prints the start line
   (`vlie: project model is stale; syncing <tool> model…`, or
   `vlie: syncing <tool> model…` for a first sync), relays the same
   ANSI-stripped progress lines as `vlie sync`, and prints the end line
   (`Project model was stale; synced <N> module(s) to .vlie/project.json.`
   or `Synced <N> module(s) to .vlie/project.json.`); when stderr is not
   a terminal, prints only the start and end lines without relaying
   build-tool progress. `--quiet` suppresses both the progress lines and
   the start/end lines on success; `--format agent` emits structured
   `sync_started` and `sync_finished` JSON records on stderr
   (`SPC-0760`). When a sibling worktree's template is reused without
   launching a build tool, only the end line (or `sync_finished` record)
   is emitted. On a failed or cached-failed sync, warns and uses the
   last synced model or analyzes with an incomplete classpath, exiting
   by `vlie check`'s own outcome (a cached failure emits a plain-text
   warning on stderr without starting a build tool). The warning carries
   the sync's own reason, and when the failure couldn't be recorded for
   the next check, the reason it couldn't. When it is stale in an
   untrusted workspace with a build tool and `--no-sync` is not passed,
   prints the refusal on stderr and exits `2` (`REQ-0669`, `REQ-0678`,
   `REQ-0757`); a failure to take `.vlie/sync.lock` routes to the
   general failure exit (`project_cli::report_sync_failure`, exit `2`,
   `REQ-3227`).
1. **Workspace and store bootstrap:** Calls
   `vlie_workspace::bootstrap_workspace` to discover and intern source
   files, opens the workspace LMDB store (unless `VLIE_STORE=0`) and
   attaches cached item trees and per-file type names, and calls
   `vlie_workspace::bootstrap_classpath` (reporting each
   `ClasspathWarning` it returns, an unreadable toolchain JDK or a
   dependency archive left off the classpath such as
   `JAR not found: <path>`, delivering it immediately to the caller's
   warning sink so `crates/app/vlied/src/command.rs` prints
   `warning: <message>` on stderr even if `.vlie.toml` subsequently
   fails to load, and retaining it in `CheckOutcome::warnings`, apart
   from the diagnostics on stdout). A finite check with an incomplete
   source discovery reports the unread source or directory on stderr and
   exits `2` before reporting diagnostics, including when `--quiet` is
   set. Initial watch discovery and subsequent membership
   reconciliations also fail when they encounter unread sources or
   directories. A path that disappears during discovery or whose parent
   is replaced by a file counts as absent.
2. **Configuration and concurrency:** Loads the selected configuration,
   applies language versions, extensions (delivering refused-extension
   warnings immediately to the caller's warning sink, and recording them
   in `CheckOutcome::warnings`), and `DiagnosticsConfig` (with
   `min_severity`) to Salsa, resolves worker threads via
   `vlie_analysis::resolve_jobs`, scales Salsa LRU memo capacities with
   worker count via
   `vlie_analysis::set_memo_capacity(&mut db, jobs.threads, memo_scale)`
   (so concurrent workers do not evict each other's hot entries and turn
   memo hits into re-parses), applies optional `[analysis].diet_trees`,
   starts prefetching classpath archive indexes on a dedicated I/O pool,
   warms workspace-wide queries (`module_graph`, `workspace_type_index`,
   `classpath_module_names`), and runs `db.gc_sweep`.
3. **Target selection (`crates/app/vlied-check/src/scope.rs`):**

- With `--all` (or `--base <REF>` with no narrower scope): selects files
  whose module belongs to `.vlie/project.json`'s `working_set` (all
  indexed files when `working_set` is empty). When
  `--min-severity error` is active and no non-error rule is promoted to
  `error`, unbuilt catch-all files are skipped.
- With `--overlay` and no `--file`: selects every proposed file and the
  ordinary check working set intersected with the dependent search. An
  unbounded dependent search selects the whole ordinary working set.
- With `[PATHS...]`: canonicalizes each path and selects exact matching
  files from `files_indexed` and directory subtrees from the working
  set, so `vlie check .` at the project root matches `vlie check --all`.
- With `--file <PATH>`: canonicalizes `<PATH>` and filters
  `files_indexed` regardless of `working_set`. A path matching no
  indexed file analyzes nothing and exits `0`.
- With no scope option (working-tree changes) or `--staged` (index
  changes): reads the change set via `vlie_workspace_git::GitScope` and
  computes dependents via `vlie_ide_invalidation::dependent_files`,
  intersecting the changed files still in the workspace and their
  dependents with the working set. Falls back to the working set and
  prints the reason on stderr when a sync ran or when the Git reader or
  dependent search returns a whole-workspace reason.
- With `--changed-since <REF>`: reads the merge-base change set via
  `vlie_workspace_git::GitScope::changed_since` and selects only those
  changed files, with no dependents (falling back to the working set
  with the reason on stderr on a Git fallback).

With the targets known, the check joins the classpath prefetch before
analysis only when it has no `--file`, the classpath has bytes on disk,
and the targets' source bytes times 8 reach the on-disk bytes of every
classpath archive. Otherwise the prefetch runs beside analysis
(`REQ-8884`, `SPC-0740`).

1. **Wave-batched analysis:** Runs `vlie_analysis::diagnostics_for` with
   `Schedule::LongestFirst` in waves of 512 files
   (`collect_with_timings_sweeping`), collecting completed class files
   before sweeping memos and purging free memory after each wave. When
   retained Salsa tables exceed the limits in SPC-0120 and files remain,
   the check rebuilds the database with the same inputs and reuses the
   extracted declarations. The check obtains input handles from the
   current database for each wave and resolves the effective baseline
   from that database when constructing the final outcome, including
   after the fixpoint in `--fix`. Multi-compilation views of a file are
   merged (`[only in ...]`), compilation-level diagnostics (compiler
   options, class-file findings, `-Werror` / `J33002`, and the classpath
   configuration advisories `J33061`–`J33062`) are appended, and item
   trees are persisted back to the store (for large daemon sibling
   attaches, persistence runs on a background thread joined on the next
   check or session teardown so the first answer does not wait on LMDB
   writes, `SPC-0755`). When `.vlie/project.json` defines a non-empty
   `working_set` (`REQ-9907`), each batch or watch pass uses one shared
   working-set selection for both source target selection and
   compilation-level reporting, filtering module-owned compilation-level
   diagnostics (compiler options, class-file findings, and `-Werror`) to
   working-set modules before descriptor grouping, rendering, and
   exit-code counting across batch, `--watch`, script, and staged
   overlay checks, while workspace-level configuration advisories
   (`J33061`–`J33062`) remain active; `--file` does not widen the
   compilation-diagnostic module set.
2. **Reporting:** Writes progress, timing breakdown, and worker-count
   origin (`REQ-3209`) to stderr, and writes the formatted diagnostic
   payload to stdout, including a skipped-extension notice in JSON
   output when applicable.

Untrusted workspace extensions are skipped, with one stderr warning
naming the directories and the grant command, including under quiet
mode. The warning states that diagnostics about generated members may be
wrong. JSON check output includes a line with a `skipped_extensions`
array and a `message` field. Exit status follows diagnostics.

#### Concurrency rules

- **Precedence and auto-detection:** Job-count precedence is `--jobs` >
  `VLIE_JOBS` > `[analysis].jobs` > `std::thread::available_parallelism`
  (`REQ-3205`, `REQ-3208`). A retained daemon workspace applies job
  count and the diagnostics severity floor per check, resizing memo
  capacities and updating its diagnostics input when these options
  change (`SPC-0755`). The daemon never creates a new pool for this
  count. `Jobs::auto` uses `std::thread::available_parallelism` so
  auto-detection honors container cgroup CPU quotas and thread affinity,
  falling back to `Jobs::Serial` if the platform call fails.
- **Zero and one semantics:** Setting `0` on any surface requests
  auto-detection (`REQ-3206`) so a higher-precedence surface can
  override a fixed lower-precedence setting. Setting `1` uses a
  dedicated serial path (`Jobs::Serial`) rather than a one-thread pool
  (`REQ-3207`), keeping stack traces and flamegraphs free of
  work-stealing frames and giving jobs-invariance testing a distinct
  determinism baseline.
- **Worker-count stderr reporting (`REQ-3209`):** `JobsSource::describe`
  prints one of four stderr lines so a slow CI run explains its chosen
  worker count from its own log:
- `analysis: <N> job(s) (--jobs)`
- `analysis: <N> job(s) (VLIE_JOBS)`
- `analysis: <N> job(s) ([analysis] jobs)`
- `analysis: <N> job(s) (auto-detected)`
- **No memory-derived worker cap:** `vlie check` intentionally provides
  no `--max-memory` flag or `[analysis]` memory-derived cap on worker
  threads. Salsa memo tables are shared across worker database handles
  (`Db + Clone + Send`), so only transient per-query allocations scale
  with worker count (~2.3–5.3 MB per worker against a 334 MB–1.1 GB base
  footprint; dropping from 16 workers to 1 saves ~80 MB on `pmd`).
  Reducing worker count therefore cannot make a project whose base
  footprint exceeds machine RAM fit; single-process memory is managed
  via `[analysis].diet_trees`, `memo_scale`, wave sweeps and database
  rebuilds, while memory-bounded concurrency applies to multi-project
  runs in `check-corpus` (`REQ-7046`). Revisit adding a memory-derived
  worker cap only if measurements show per-worker transient allocation
  growing to a significant share of peak RSS (tens or hundreds of MB per
  worker on large projects) or if Salsa memo tables stop being shared
  across worker handles.

Batch and watch checks use `vlie_ide_diagnostic_reports` to resolve
reported severity, merge compilation views, and report compilation
findings. LSP uses the same reporting functions for editor diagnostics
(`SPC-0240`).

#### Watch mode (`run_check_watch` in `crates/app/vlied-watch/src/watch.rs`)

`vlie check --watch` loads the workspace, classpath, and diagnostics
configuration as `vlie check` does, then runs an initial check for the
selected scope. A native watcher and a periodic scanner submit disk
events to the same debounced pipeline. With no scope option, each change
batch recomputes the working-tree change set and its dependents via
`vlie_workspace_git::GitScope` and
`vlie_ide_invalidation::dependent_files` (falling back to the working
set with the reason on stderr when a whole-workspace reason applies).
With `--all`, `[PATHS...]`, or `--file`, changes to declarations or
workspace membership recheck the selected scope. Each report honors
`--format`, `--output`, `--quiet`, and `--limit`, which cuts each report
by itself (`SPC-0760`). Stdout is flushed after each batch. SARIF and
GitLab write one compact JSON document followed by a newline per batch,
including batches with no diagnostics. With `--output`, each batch
atomically replaces the report file with the complete rendered payload,
with SARIF and GitLab pretty-printed. A single-pass check uses the same
atomic replacement. Failure to publish the report exits `2` with
`Error:` on stderr. `--min-severity` sets the diagnostics floor,
`--jobs` sets the worker count (over `VLIE_JOBS` and `[analysis].jobs`),
and `--file` or `[PATHS...]` limits the initial check and every batch
while the workspace stays fully indexed. Exact file paths match even
outside the working set, while directory targets match their working-set
descendants. A working-set transition publishes a batch even when its
scope becomes empty. Ctrl+C stops the watcher and scanner and exits the
check. Each watch owns its process interrupt handler until it ends, and
a second watch in the same process is refused.

### `vlie run [OPTIONS] <NAME|PATH>` and `vlie eval [OPTIONS] <CODE>`

`vlie run` runs a packaged script or transform by its name, or the
`.star` file at a path; an argument that ends in `.star` is a path.
`vlie eval` evaluates Starlark text. `SPC-0330` specifies scripts, their
API, their budgets, and the trust a workspace's own scripts need
(`REQ-0778`, `REQ-0791`).

| Option                   | Command       | Current behavior                                                                                                            |
| ------------------------ | ------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `--arg <NAME=VALUE>`     | `run`         | Give the argument the script declares as `NAME` a value; repeat it for a list. Checked before the script runs (`REQ-0789`). |
| `--apply`                | `run`         | Apply the admitted, semantically checked transaction atomically. Conflicts with `--base` and `--diff`.                      |
| `--diff <FILE>`          | `run`         | Publish the complete unified diff of a transform to a file instead of stdout. Conflicts with `--apply`.                     |
| `--root <DIR>`           | `run`, `eval` | The workspace; the current directory by default. One that isn't a directory exits `2`.                                      |
| `--no-sync`              | `run`, `eval` | Answer from the last synced model (`REQ-0678`).                                                                             |
| `--base <REF>`           | `run`, `eval` | Analyze a trusted repository's Git `<REF>` through a read-only overlay without a worktree (`SPC-0140`, `REQ-6223`).         |
| `--mode <MODE>`          | `run`, `eval` | `read-only` (default), `dry-run`, or `commit`.                                                                              |
| `--verify <VERIFY>`      | `run`, `eval` | `parse_ok` (default), `none`, or `no_new_errors`.                                                                           |
| `--allow-dirty`          | `run`, `eval` | Permit dirty files or workspaces without Git for `--apply` or `--mode commit`.                                              |
| `--format <FORMAT>`      | `run`, `eval` | `plain` (also `text`, the default) or `json`.                                                                               |
| `--max-output-bytes <N>` | `run`, `eval` | Bound the evaluation output; 256–262,144, default 262,144.                                                                  |
| `--apply`                | `run`         | Apply the admitted, semantically checked transaction atomically. Conflicts with `--base`, `--diff`, and staging modes.      |
| `--diff <FILE>`          | `run`         | Publish the complete transform preview to a file instead of stdout. Conflicts with staging modes.                           |

Both load the workspace as `vlie check` does, including configuration
and automatic sync, except for read-only API exploration that needs no
workspace. A read-only script's plain result is one JSON value on
stdout. A staging script's plain result includes the value, transaction
status, and unified diff. JSON format returns the evaluation object
specified below. What the script prints, warnings and errors go to
stderr (`REQ-0790`). A commit requires workspace trust and, unless
explicitly allowed, clean source files. A daemon-hosted commit reads
attached editor buffers and applies their text edits through versioned
`workspace/applyEdit` before writing other files (SPC-0350, REQ-0650). A
client without versioned edit support retains the disk writer's refusal
of unsaved buffers; saved buffers use the ordinary disk path.
Independent unsaved buffers also refuse the commit even with
`--allow-dirty`. Commits report each divergent editor file under the
root on stderr as `<path>: text_source=overlay`, including an
independently loaded workspace using editor text (SPC-0760, REQ-0767).
Dry runs read saved files. A Git ref overlay accepts read-only mode.

For a returned transform edit set in its default `read-only` mode, `run`
previews a unified diff per file relative to the workspace root where
possible (`REQ-0644`, `REQ-0667`). The transform runner admits
`ctx.edits` calls; `tx` calls require an explicit staging mode. It
writes no source files by default. A diff exceeding 60,000 characters is
refused with guidance to use `--diff <FILE>`, which publishes the
complete diff atomically. The specified output path must not be an
existing workspace source file or a source path the transaction creates
or moves to. The host compares canonical native filesystem paths. Before
preview or apply, the semantic gate refuses a returned transform edit
set with any newly introduced error-level diagnostics in touched,
created, and dependent files (SPC-0350). The gate also checks returned
edit sets from `eval`. With `--apply`, the host admits only written
source and converts the validated physical transaction to the shared
atomic writer's input. A successful apply leaves stdout empty. The
writer refuses stale disk content and unsaved editor buffers, and
refuses dirty files unless the dirty-file guard is explicitly waived. It
applies the whole transaction or restores the original files. Confined
daemon attachments check the diff destination and all written paths
against the workspace root. Transform flags requiring an edit set fail
if the script returns an ordinary result, and they cannot be combined
with a staging `--mode`. `run` refuses a request for another pass.
`eval` returns JSON `null` for an edit set without writing it.

### `vlie rename [OPTIONS] <TARGET> <NEW-NAME>`

Rename resolves the shared declaration target grammar (`SPC-0220`) and
runs semantic rename at the declaration (`SPC-0360`). It loads saved
workspace sources using `--root <DIR>` (default current directory),
global `--config`, and `--no-sync` as for `vlie check`. The command runs
in the one-shot engine. Relative path targets resolve against the
workspace root. Path-form ambiguity candidates within the root are
printed relative to it. A synthesized member without a written name is
refused. A missing platform library emits a warning about potentially
missed library overrides.

By default it prints the unified diff to stdout. With `--apply`, it
validates the transaction, checks source origin with `admit`, and writes
all changes atomically through the shared writer (`SPC-0350`).
`--allow-dirty` requires `--apply` and permits dirty files or a
workspace without Git, bypassing the Git dirty check. Content hash and
unsaved editor buffer checks still apply. Each invocation computes its
own rename from the saved source snapshot. A dirty target changed after
preview is refused unless dirty writes are permitted; a change after
transaction computation is refused even with that option.

Exit `0` indicates success, `3` a missing or ambiguous target, and `2` a
refusal, including a conflict, invalid name, library declaration or
writer failure. Errors name the reason on stderr.

### `vlie fmt [OPTIONS] [PATHS]...`

- **Targets**: Files, directories, or quoted globs (default `.`) are
  formatted in place. `--check` exits `1` when a file would change,
  `--diff` prints unified diffs, `--no-cache` changes nothing because
  `vlie fmt` keeps no formatted-file cache, and `--changed-since <REF>`
  keeps the files changed between `git merge-base HEAD <REF>` and HEAD
  using the trusted workspace Git scope (`SPC-0150`). Uncommitted build
  or project configuration changes do not affect this selection. A Git
  scope failure exits with status `2` (`REQ-3203`, `REQ-8202`,
  `REQ-8216`, `REQ-8854`).
- **`--config <PATH>`**: Uses the named configuration file for every
  target, including standard input. Otherwise each target searches its
  directory and ancestors, then the user configuration (`SPC-0770`,
  `REQ-8853`). Whole-document formatting uses the resolved
  `trim_trailing_whitespace`, `insert_final_newline`, and
  `trim_final_newlines` properties for both files and standard input
  (`SPC-0340`).
- **`--organize-imports`**: Runs the `OrganizeImports` edit (`SPC-0370`)
  on every selected Java and Kotlin file, with the file's resolved
  import layout, and formats the organized text, so `--check` and
  `--diff` report the import change and the formatting change together
  and a second run changes nothing. It removes duplicate imports and the
  imports J50001 and K50001 report unused, and orders the rest. In a
  Java file it also adds each unambiguous missing import and applies the
  on-demand thresholds (`SPC-0370`). It loads the classpath and runs the
  analysis with every severity reported and the `[lint]` table ignored,
  so the project's lint configuration doesn't decide what organizing
  removes. Every selected file is analyzed: one the workspace scan
  leaves out, such as a copy of another file's text or a file under a
  pruned resources directory, is analyzed as its twin when one holds the
  same text and otherwise alone. The first omitted-file lookup builds an
  index by language and content hash over the live files, verifies equal
  text on a hit, and indexes a newly interned file. A file whose lexing
  or whole parse reports a finding, or whose analysis is partial or
  capped, is left as it is, including its imports. A file with an
  unresolved name, whether or not `vlie check` would report it there,
  keeps every unused import and has its imports ordered. A block with a
  comment between two imports takes only added imports. A panic while
  analyzing a file leaves that file as it is. `--organize-imports`
  cannot be combined with `--stdin`, which exits `2` (`REQ-6221`,
  `REQ-9931`).
- **`--stdin`**: Reads one source from standard input and writes the
  formatted text (or, with `--diff`, the diff) to standard output. With
  `--check` and no `--diff` it writes nothing and exits `1` when the
  input would change. It cannot be combined with paths or
  `--changed-since`. The language comes from
  `--language <java|kotlin|kts>` or, without it, from the extension of
  `--stdin-filepath`; with neither, or with an extension that names no
  Java or Kotlin language, the command exits `2` (`REQ-8851`).
- **`--stdin-filepath <PATH>`**: The logical path of the standard input.
  A relative path resolves against the working directory, and the path
  need not exist. Settings resolve against it exactly as for a file on
  disk, so the selected configuration and the `.editorconfig` sections
  whose globs match the path apply (`REQ-8872`, `SPC-0770`). The logical
  file name also selects the Java module descriptor parser for
  `module-info.java`, just as for files on disk. `--language` overrides
  the extension for the language but not the path for the settings.
  Without `--stdin-filepath`, standard input resolves as a file named
  `stdin.<ext>` of the language in the working directory. `--language`
  and `--stdin-filepath` without `--stdin` exit `2`.

### `vlie fix <TARGET> --fix <ID> [OPTIONS]`

`vlie fix` previews or applies one fix identified by its stable
identifier (`REQ-0732`, `SPC-0370`). It never triggers automatic build
sync, so preview and missing-fix invocations are strictly read-only.
Without `--apply`, it prints a unified diff to stdout and modifies
nothing on disk. With `--apply`, it writes the validated transaction
atomically through `vlie_workspace_writes::write::write_batch`
(`SPC-0350`), preserving each affected file's source encoding and BOM. A
fix that would edit a generated, library or decompiled file is refused
by `vlie_ide_edit::transaction::admit` with exit `2`; its preview is
still printed.

- **Targets**: `<path>:<line>:<column>` (1-indexed line and UTF-16
  column, matching `vlie check` text output) selects a `quickfix` code
  action at that location (never a diagnostic-free range refactoring);
  `<path>` selects a file-level action (`organize-imports` or
  `fix-all`). All compilation views of the target file are analyzed; any
  partial or capped view rejects fixing with exit `2`, and divergent
  views follow the same highest-severity selection as `vlie check`.
- **Missing target or fix**: When `<path>` matches no indexed source
  file or no diagnostic at the target position (or file) offers `<ID>`,
  `vlie fix` leaves the filesystem untouched, lists any fixes offered on
  that line (or for that file) on stderr, and exits `3`.
- **Flags**:
  - `--fix <ID>`: Stable identifier of the action to preview or apply.
  - `--apply`: Write changes to disk through the shared atomic writer.
  - `--allow-dirty`: Forwarded to the shared writer so files with
    uncommitted changes or workspaces without version control may be
    written.
  - `--restore <RUN>` / `--discard <RUN>`: Run the shared writer's
    recovery against `.vlie/transactions/<RUN>/` (`SPC-0350`); these
    conflict with `<TARGET>`, `--fix`, `--apply`, `--allow-dirty`,
    `--no-sync`, and each other. An unfinished run under
    `.vlie/transactions/` causes every write to refuse with exit `2`.
  - `--project-dir <DIR>`: Project root (default `.`).
  - `--no-sync`: Accepted for compatibility; `vlie fix` never
    auto-syncs.

### `vlie refactor [OPTIONS] [<KIND>] <RANGE>`

`vlie refactor` previews or applies any registered range refactoring
from `vlie_ide_code_actions::code_actions::code_actions` (`SPC-0370`,
`REQ-6221`). The `<RANGE>` operand has the form
`<path>:<line>:<col>[-<line>:<col>]`, using 1-based lines and 1-based
Unicode scalar columns. LF, CRLF, and CR each advance the line once. The
position after the last character of a line, including an empty final
line, may be used as a range boundary; omitting the end position selects
an empty cursor range.

- **Selection:** Matches `<KIND>` against offered refactoring provider
  identifiers (such as `extract-local-variable` or
  `extract-local-variable:all`) first, then against action kind names
  (`refactor.extract`, `refactor.inline`, `refactor.rewrite`,
  `refactor.move`). When no refactoring matches or multiple refactorings
  match `<KIND>`, the command lists the offered refactorings as complete
  commands on stderr and exits `3` (`REQ-0729`).
- **Preview and apply:** Without `--apply`, the command validates the
  computed transaction, prints a unified diff (including file moves) to
  stdout, and leaves files on disk unchanged. With `--apply`, it refuses
  a symbolic-link operand, runs `RefactoringTransaction::validate` and
  `vlie_ide_edit::transaction::admit`, and writes through
  `vlied_edit_commands::transaction::write_batch`, the writer of
  `vlie rename --apply` (`SPC-0350`). The writer keeps each file's
  source encoding and BOM, refuses stale content, symbolic links,
  occupied targets and unsaved editor buffers, and applies every edit,
  create, delete and move or none.
- **`--allow-dirty`:** Requires `--apply`. Without it, the write is
  refused when a touched file has uncommitted changes, when the
  workspace is not trusted, or when it is outside version control
  (`REQ-0656`). It does not permit writing over unsaved editor changes.
- **`--list <RANGE>`:** Lists every refactoring offered for `<RANGE>` on
  stdout, each as a complete shell-quoted command preserving `--config`,
  `--root`, and `--no-sync`. Cannot be combined with `--apply`,
  `--allow-dirty`, `--option`, or a `<KIND>` operand. Exit `3` guidance
  uses the same command formatter and preserves supplied options whose
  keys the candidate's provider accepts, so an option-dependent offer
  can be retried.
- **`--option <KEY=VALUE>`:** Repeatable option passed to the owning
  refactoring provider for validation and execution. For
  `extract-local-variable`, the options are `name` and
  `replace_all_occurrences` (boolean) for Java and Kotlin, and
  `declare_final` and `use_var` (booleans) for Java. For
  `change-signature`, options are `name`, `return_type`, `access`
  (`public`, `protected`, `package`, `private`), `parameters`
  (comma-separated `#<index>`, `#<index> :<name>`,
  `#<index> <type> <name>`, `<type> <name>`, or
  `<type> <name> = <default>` entries), `throws`,
  `keep_delegating_overload` (`true` or `false`), and
  `keep_side_effects` (`true`, `false`/`drop`, or `refuse`), each
  defaulting to the current declaration value (`SPC-0370`). Duplicate,
  unknown, or malformed options exit `2` with a message naming the
  offending option or value.
- **`--root <DIR>` and `--no-sync`:** Override the enclosing workspace
  root or skip automatic build-model sync before loading.

### `vlie sync [OPTIONS]`

`vlie sync` invokes Gradle, Maven, or Bazel via
`vlie_sync_dispatch::sync` (attaching a stderr writer via
`SyncOptions::with_progress` so Maven run timings, build-phase lines,
and sync warnings stream to stderr) to write `.vlie/project.json`
(`REQ-3204`, `SPC-0160`). It also honors the global `--verbose` / `-v`
(stream build-system output, and log what the sync did at `info` level
on stderr) and `--quiet` / `-q` (suppress progress/success lines on
stderr) options. Library log events follow the common `VLIE_LOG` /
`RUST_LOG` and `--verbose` filter; progress reports continue to use the
sync callback. Bazel sync uses the incremental extraction mechanism in
`SPC-0160` when a compatible complete model exists and BUILD or Starlark
macro files change.

In an untrusted workspace without `--trust`, `vlie sync` refuses
immediately on stderr without prompting and exits `2` (`REQ-0669`,
`REQ-0756`, `REQ-0757`). The refusal names `vlie sync --trust` alone;
that of a command with `--no-sync` names both. A sync that fails and
leaves no model, such as a wrapper that exits with an error before
writing one, prints `Error: <reason>` with the build tool's own reason
and also exits `2`, because exit `1` is reserved for a check that
reported diagnostics (`REQ-0729`).

| Option                           | Short | Default | Current behavior                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| -------------------------------- | ----- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `--project-dir <DIR>`            |       | `.`     | Project root to sync.                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `--build-system <TOOL>`          |       | auto    | Select `gradle`, `maven`, or `bazel`; without it, the tool the workspace was last synced with, else the one its files name. Other values exit `2` before `--trust` can grant trust (`REQ-0729`).                                                                                                                                                                                                                                                                   |
| `--offline`                      |       | config  | Skip network dependency downloads (`--offline` for Gradle, `-o` for Maven, `--nofetch` for Bazel).                                                                                                                                                                                                                                                                                                                                                                 |
| `--online`                       |       | config  | Allow network dependency downloads. Conflicts with `--offline`.                                                                                                                                                                                                                                                                                                                                                                                                    |
| `--timeout-secs <N>`             |       | config  | Override the per-invocation timeout in seconds.                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `--maven-profile <NAME>`         |       | config  | Replace configured Maven profiles; repeatable.                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `--maven-property <NAME=VALUE>`  |       | config  | Override a Maven user property; repeatable.                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `--gradle-property <NAME=VALUE>` |       | config  | Override a Gradle project property; repeatable.                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `--gradle-init-script <PATH>`    |       | config  | Replace configured workspace-relative Gradle init scripts; repeatable.                                                                                                                                                                                                                                                                                                                                                                                             |
| `--bazel-target <PATTERN>`       |       | config  | Limit Bazel import to targets matching a Bazel target pattern (for example `//services/...` or `-//services/legacy/...`); repeatable, replaces configured `[sync.bazel].targets`. Invalid patterns exit `2` naming the pattern before Bazel runs or `--trust` grants trust (`REQ-9521`, `REQ-0729`).                                                                                                                                                               |
| `--build`                        |       | off     | Run the captured Maven `test-compile` phase on the whole project regardless of prior build state (`REQ-9506`).                                                                                                                                                                                                                                                                                                                                                     |
| `--resync`                       |       | off     | Sync from scratch, reusing nothing an earlier sync left: remove `.vlie/project.json` before the build runs, keeping only its working set, so a failed resync leaves no model; discard an interrupted Gradle run's model and run the build tool again; run Maven's source generation and annotation-processor compiles even when the project is built; and bypass Bazel's `.vlie/bazel-targets.json` incremental cache (`REQ-8698`).                                |
| `--capture <on\|off>`            |       | `on`    | Whether the sync captures the diagnostics the build's own javac reports into `.vlie/captured.json`; `off` builds no capture plugin, imports the same model, and replaces an earlier capture with a record that says capture is off, stating `Build compiler diagnostics are not captured (capture is off)` on stderr (`REQ-6951`). Any other value exits `2`. The sync `vlie check` starts when a build file changed keeps the mode of the last sync (`REQ-6951`). |

The `[sync]` workspace settings supply the defaults for sync
(`SPC-0770`). `sync.maven.daemon = true` selects Maven Daemon when
available on `PATH`. `--offline` and `--online` override offline mode,
`--timeout-secs` limits each build-tool invocation, `--maven-profile`,
`--gradle-init-script`, and `--bazel-target` replace the configured
lists, and `--maven-property NAME=VALUE` and
`--gradle-property NAME=VALUE` override individual properties. The list
and property flags are repeatable. Invalid sync flag values are usage
errors before trust can be granted (`REQ-0729`, `REQ-0731`).

A sync whose model records a failed build (`failed_builds`) writes the
model and exits `0`, but prints
`Synced N module(s) to .vlie/project.json with failures:`, each failed
build's path and error lines (a Gradle build that succeeded with
unresolved dependencies is headed `left dependencies unresolved` instead
of `failed`, with one line per module naming each unresolved or skipped
dependency and the source sets it affects), and a closing line saying
the model may be incomplete and to re-run `vlie sync --resync` once the
failures are fixed, in place of `Success!` (`REQ-8698`); `--quiet` drops
`Success!` and keeps this report, because the failed builds are errors.
`vlie check`, `vlie bench workspace` and `vlie fmt` warn with the same
entries under `the synced model is incomplete:` when a model they load
is incomplete, `check` even under `--quiet` (`REQ-8661`). The sync's
warning lines go to stderr through that progress writer, and its
structured events through `tracing` at `warn` level.

The hidden `--if-stale` is for the daemon (`SPC-0755`) and conflicts
with every other option of the command but `--project-dir`. It does what
`vlie check` does before it answers (`REQ-0678`): it syncs a missing
model or one stale from changed build files, missing hashes, or an older
feature level, using the capture choice of the last sync. It prints only
warnings and errors, and exits `0` when the caller can go on.

### `vlie init [OPTIONS]`

`vlie init` writes `.vlie.toml` in the current directory (`REQ-8862`,
`SPC-0770`) and prints `Created .vlie.toml` on stdout, nothing under
`--quiet`. The file is the checked-in template
`crates/app/vlied-output/src/init_template.toml`: every workspace table
`SPC-0770` documents, and every key of it with a default, appears
commented out at that default (a line beginning `# `; notes begin
`## `), including the empty `[lint.groups]`, `[lint.categories]`, and
`[lint.rules]` tables. `[lint].severity` and `[[lint.overrides]]` have
no default, so they appear only in a note. Removing the `# ` from every
such line sets each default explicitly. A unit test parses that
uncommented template with `vlie_sync_dispatch::config::parse` and
compares each table, including `[format]`, `[format.java]` and
`[format.kotlin]` separately, with `FormatSettings::default()` and the
`vlie_core::config_defaults` constants the resolvers apply, so a changed
default or an added key fails it. The test also checks that the template
omits the user-only `[daemon]` table.

| Option                                | Effect                                                                                                                               |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `--build-system gradle\|maven\|bazel` | Adds a note naming the build system and its `vlie sync --build-system` option; sets no key. Any other value is a `clap` usage error. |
| `--java-version <N>`                  | Sets `[project].java_version = N` (`0`–`255`).                                                                                       |
| `--kotlin`                            | Sets `[project].kotlin_version` to the latest supported release.                                                                     |

`vlie init` creates the file only when none exists: an existing
`.vlie.toml` in the current directory is left untouched and the command
exits `2`, as it does when the file cannot be written.

### `vlie trust [OPTIONS]`

`vlie trust` manages the per-user workspace trust list (`trust.toml`)
and exists only on the CLI (`REQ-0758`, `SPC-0160`). Errors from
`vlie trust` and `vlie sync --trust` print the full
`std::error::Error::source` chain on stderr (`format_error_chain`) so
underlying filesystem and TOML parse causes are shown.

| Invocation                  | Behavior                                                                                                   |
| --------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `vlie trust`                | Print each trusted workspace root and its ISO-8601 UTC grant timestamp (`<root>\t<trusted_at>`) on stdout. |
| `vlie trust --grant [DIR]`  | Record trust for the canonical root of `DIR` (default: current directory) without starting a build.        |
| `vlie trust --revoke [DIR]` | Remove the canonical root of `DIR` (default: current directory) from the per-user trust list.              |

Listing and trust mutations differ in what they need. Listing names no
workspace and decides no trust, so it prints the list at the configured
path wherever that path lies: with no known configuration directory, or
no `trust.toml` there yet, it prints nothing and exits `0`, and it fails
only on a `trust.toml` it can't read or parse. Granting or revoking
changes the list for one workspace, so each exits `2` when no
configuration directory is known and when the list's path resolves
inside that workspace, and leaves the file as it was.

### `vlie lsp [OPTIONS]`

- **`vlie lsp`** (no options): Uses the engine subscriber with client
  forwarding enabled, enables phase spans if `VLIE_PHASES` is set, and
  calls `vlie_lsp::serve_stdio` to speak JSON-RPC LSP on stdin/stdout
  while keeping stdout to protocol messages and writing the log to
  stderr, except events the server sends the client typed through
  `window/logMessage` while it is attached (`REQ-8863`, `REQ-9955`).
  `vlie lsp` takes no transport or client-name options because every
  in-scope editor client launches stdio child processes and identifies
  itself via `initialize.clientInfo`. `initialize` returns
  `serverInfo: {"name": "vlie", "version": "<version>"}` matching
  `[workspace.package].version` (`REQ-9963`).
- **`vlie lsp --settings-schema`**: Prints
  `vlie_lsp::workspace::settings_schema` as pretty JSON Schema on stdout
  and exits `0` without starting the protocol loop (`REQ-9952`,
  `SPC-0266`).

### `vlie doctor [--project <DIR>]`

Doctor inspects the named workspace directory, defaulting to the current
directory. It prints a complete report to stdout and exits `0` even when
individual checks have warnings or errors. Invalid arguments, an invalid
workspace directory, and output errors exit `2` (`REQ-1985`).

The text report includes the following sections. Each has an `ok`,
`warning`, or `error` status and findings with a fix hint when action is
needed.

- **Analysis JDK** gives the runtime image found on disk, its discovery
  source, and whether Vlie can read it. On macOS, discovery outside
  `JAVA_HOME` leaves the system-selected default unconfirmed because
  doctor does not invoke `java_home`. The workspace store path is marked
  `platform_default_unconfirmed` as well when the system-selected
  analysis JDK is unconfirmed.
- **Sync JDK** describes the initial Maven or Gradle launcher JVM. A
  configured `JAVA_HOME` must provide a launchable Java executable.
  Without it, doctor looks for `java` on `PATH` and reports a shim when
  its JVM home cannot be resolved on disk. A successful check
  establishes filesystem readiness. Launcher scripts, Gradle JVM
  retries, and build toolchains can affect the JVM that runs the build.
- **Kotlin stdlib** gives the discovered fallback JAR and paths of
  Kotlin stdlib dependencies recorded in the model. It distinguishes
  missing files from unusable archives by checking for a readable
  `kotlin.Unit` class.
- **Build tool** gives the selected root build system and wrapper or
  system launcher. Maven reports `mvnd` when the workspace opts in and
  the daemon launcher is on `PATH`. On Unix, wrapper readiness checks
  the invoking process's effective execute access. Execution is
  unverified.
- **Workspace trust** reports whether the workspace is trusted and the
  user trust list consulted. An invalid or disallowed trust list is an
  error.
- **Model** reports the published model's path, writer version when
  recorded, freshness, failed builds, and any failure from the last sync
  run record. A model without writer metadata shows `unknown` in text
  and `null` in JSON. It distinguishes current, stale, missing, and
  invalid. A model without recorded hashes is stale.
- **Workspace store** and **Shared library store** give the store
  directories and byte counts summed over regular files. An absent store
  has size zero.
- **Configuration** gives the selected configuration path and validation
  result. It honors `--config`; otherwise the nearest file above the
  workspace is used, then the user configuration, or built-in defaults.
  A workspace daemon table produces a warning.
- **Downloads** gives the settings file that applies to the build tool,
  the proxy the tool is configured with and the file or variable that
  sets it, chosen by the precedence in `SPC-0160`, and the proxy the
  environment's variables name, each without credentials. It warns when
  a variable names a proxy and Maven or Gradle has none configured.
- **Daemon configuration** gives the effective per-user daemon settings
  and any warnings from loading them (`SPC-0770`).

`--format json` prints one JSON object with `workspace` and the section
objects `analysis_jdk`, `sync_jdk`, `kotlin_stdlib`, `build_tool`,
`network`, `trust`, `model`, `workspace_store`, `library_store`,
`configuration`, and `daemon`. Each section contains `status`,
`summary`, a nullable `hint`, and structured findings. `--format text`
selects plain text. Doctor performs no builds or filesystem writes. It
reads store metadata without opening the stores, and inspects model
hashes without taking the sync lock.

### `vlie agent <COMMAND>`

`vlie agent` connects coding agents to Vlie (`REQ-6225`). The client
runs configuration commands locally over the agent adapters,
configuration patcher and skills installer described below. The hook
command delegates analysis to the daemon. The command group accepts
`--format text` only.

| Command     | Flags                                                                                       |
| ----------- | ------------------------------------------------------------------------------------------- |
| `hook`      | `--timeout-ms`, `--agent`                                                                   |
| `detect`    | none                                                                                        |
| `setup`     | `--agent`, `--scope`, `--skills-only` or `--mcp-only`, `--hooks`, `--dry-run`, `--yes`/`-y` |
| `update`    | `--agent`, `--scope`, `--force`, `--dry-run`, `--yes`/`-y`                                  |
| `status`    | `--agent`, `--scope`                                                                        |
| `uninstall` | `--agent`, `--scope`, `--dry-run`, `--yes`/`-y`                                             |

`--agent` takes one adapter identifier or `all`, ignoring ASCII case.
`--scope` is `user` or `project`, the current directory. `setup`,
`update` and `uninstall` default to `user`; `status` reads both.

- **Targets.** `setup` without `--agent` acts on the detected agents,
  and adds the MCP entry and the skills. `--hooks` additionally installs
  the post-edit hook for adapters that support it. An agent without
  project-scope MCP configuration gets its skills and, with `--hooks`,
  its supported hook, with a note on stderr about MCP. `update`,
  `status` and `uninstall` act on what is installed, detected or not:
  `update` refreshes existing `vlie` entries, recorded unchanged hooks
  and skills directories that have a manifest, and adds neither.
- **The MCP entry** runs `vlie mcp`. A refresh keeps a command that runs
  an executable named `vlie`, arguments that start with `mcp`,
  `enabled`, `tools`, unrelated environment variables and every key the
  agent's entry shape doesn't set. A command that doesn't resolve to
  such an executable becomes `vlie`.
- **Daemon passthrough.** `setup` and `update` write daemon settings
  into each entry's native environment block (`env`, `environment` for
  OpenCode, `envs` for Goose) when present in the environment or global
  flags: `VLIE_DAEMON_ADDR` (from `--daemon-addr`, else
  `VLIE_DAEMON_ADDRESS`, else `VLIE_DAEMON_ADDR`, preserving explicit
  empty values), `VLIE_PATH_MAP` (from repeatable `--path-map` joined
  with `;`, else `VLIE_PATH_MAP`), and `VLIE_DAEMON_TOKEN_FILE` (from
  `--token-file`, resolved against the current directory when relative,
  else `VLIE_DAEMON_TOKEN_FILE`). `VLIE_DAEMON_TOKEN` is never written
  to any configuration file, backup, or setup record; if an existing
  entry contains `VLIE_DAEMON_TOKEN`, migration removes it and skips
  creating a `.bak` copy with a note on stderr. When `VLIE_DAEMON_TOKEN`
  is set in the environment and an effective entry has an address
  without a token file, a warning on stderr directs the caller to
  `--token-file` or `VLIE_DAEMON_TOKEN_FILE` (including on `--dry-run`
  and no-op runs). Existing unrelated environment values (including
  non-strings) and existing daemon keys not overridden by the current
  invocation are preserved, and the environment block is omitted when
  empty.
- **Preview and confirmation.** Each mutating command first prints every
  file it will create, change or delete, one line naming the verb and
  the path, followed by its unified diff: configuration files, skill
  files, skills manifests and its own record. A `.bak` backup and a
  skills directory's lock file are named without a diff. A summary
  counts the files to create, change and delete. `--dry-run` stops there
  and writes nothing. Without `--yes`, a command whose stdin isn't a
  terminal stops there too and exits `2`, even with nothing to change.
  At a terminal it asks before applying, and any answer but `y` or `yes`
  exits `2`. With nothing to change it prints `Nothing to change.` and
  writes nothing, so a second `setup` is a no-op.
- **Apply.** A configuration file is written only while it holds the
  text the preview was made from. A skills directory is written only if,
  under its lock, the same preview comes out again, and its files must
  then hold what was previewed. Anything that changed since the preview
  is reported and left as it is, and the command exits `2`. Each file is
  replaced atomically while a lock on the old one is held, on Windows
  too. Backup creation uses the same no-clobber publication boundary.
  Updating a skill removes empty parents of obsolete tracked files,
  including files that are already absent.
- **Failures.** A file or directory that can't be read, parsed or
  written is reported on stderr and left alone. The other changes are
  still previewed and applied, and the command exits `2`. An unreadable
  record stops `detect`, `status` and mutating commands before any
  change, prints the error on stderr and exits `2`.
- **The record** is `vlie/agent-setup.json` in the user's configuration
  directory (`$XDG_CONFIG_HOME` or `~/.config`, `%APPDATA%` on Windows).
  For each configuration file whose `vlie` entry Vlie added, it keeps
  SHA-256 digests of the file before (none for a file Vlie created), of
  the file as Vlie last wrote it, and of a `.bak` Vlie created. Ordinary
  Unicode paths use textual keys. Non-Unicode native paths and paths
  containing the replacement character use NUL-prefixed platform-tagged
  hexadecimal native-unit keys. An ambiguous lossy key cannot confer
  ownership of a replacement-character path. A write to a file that
  changed in between drops its record. A file that already had a `vlie`
  entry is never recorded, even when the entry equals what Vlie writes.
  The record is deleted when it is empty.
- **Uninstall** removes the `vlie` entry, installed post-edit hook and
  the manifest-tracked `vlie-*` skill files. While a file is as the
  record says Vlie last wrote it, a file Vlie created is deleted,
  another gets the bytes it had before (from the edit itself or from
  `.bak`), and a `.bak` Vlie created is deleted. Any other file is kept
  and loses only the entry, with the first-change `.bak`. Directories
  stay, except those inside a skills directory.
- **Shared skills.** A skills manifest lists the agents `setup`
  installed it for, with or without their MCP entries.
  `uninstall --agent NAME` takes that agent off the list and removes the
  skills only when none is left. `uninstall` without `--agent`, or with
  `all`, removes them.
- **Detect** prints each detected agent and, per scope, its MCP entry
  (`current`, `outdated`, `missing`, `can't start`, `not supported`,
  `unreadable`) and skills (`current`, `outdated`, `newer`, `modified`,
  `missing`, `unreadable`) and whether the post-edit hook is installed,
  missing, unsupported or unreadable.
- **Status** reports each installed entry, post-edit hook and skills
  directory. For each configured MCP entry it also checks the `vlied`
  connection through the IPC handshake using that entry's own daemon
  settings (`--daemon-addr`, `--token-file`, `--no-daemon`, and its
  native environment map, ignoring the caller's `VLIE_DAEMON_DIR`):
  addressed entries report `daemon: reachable (<addr>)` or
  `daemon: unreachable (<addr>): <reason>`, local entries report
  `daemon: reachable (local)`, `daemon: not running (starts on demand)`
  without starting a daemon, or `daemon: unreachable (local): <reason>`
  on transport or handshake errors, and entries with `--no-daemon`,
  non-empty/non-`0` `VLIE_NO_DAEMON`, or `VLIE_DAEMON_ENABLED` set to
  `false`/`0` report `daemon: disabled` without probing. It exits `1`
  when an entry's command isn't an executable `vlie` or its shape is
  outdated, when an addressed daemon is unreachable or a local handshake
  fails, when skills are outdated
  (`installed vX.Y.Z < binary vA.B.C — run vlie agent update`), or when
  a Vlie skill file was modified or removed. `update` keeps modified
  files unless given `--force`.

### Post-edit diagnostics hook

`vlie agent hook` consumes one JSON event from standard input, with a 1
MiB input bound. It accepts source paths in `file_path`, `filePath`,
`path`, `paths`, agent tool arguments, and file operations in an
`apply_patch` event. Tool names are matched case-insensitively. Only
canonical Java and Kotlin source paths inside the workspace are checked.
Multiple spellings of one physical path produce one entry. The event's
`cwd` or the current directory locates the workspace, using the nearest
ancestor with a saved model.

The hook uses the daemon's finite disk check, including daemon-launched
workers, with automatic sync skipped. A missing or invalid saved model,
missing trust, unavailable analysis, invalid input, or expired deadline
yields no output and exit `0`. The deadline is 2,000 ms by default and
includes input reading and the daemon call. The client buffers the
result and discards it if the deadline expires. A hook never runs a
build or sync.

The scope includes edited files and the changed-file dependency cone. A
hook reports effective error-level diagnostics in the edited files and
errors in dependents that are absent from the earlier-buffer check. For
a replacement event with an unambiguous old and new string, that check
restores the old text in a private overlay. Reversal reads at most 8 MiB
of valid UTF-8 and processes replacements in reverse order. An empty
edit list supplies no earlier buffer. Otherwise it restores the prior
retained disk buffers that differ from disk or available HEAD contents
for the edited paths while keeping other files at their working-tree
contents. Physical path identity is canonicalized before matching, so a
supplied earlier buffer takes precedence over a retained or HEAD buffer
even when the edited path has another spelling. When an earlier-buffer
check is unavailable, dependent errors are omitted. A whole-workspace
fallback checks the working set and compares all reported dependent
errors with the earlier-buffer check. The report uses the standard
50-diagnostic limit. A clean report is empty. The direct hook prints
compact diagnostics; `--agent` wraps the report for the named agent's
context protocol when needed.

### Hidden `vlie mcp [--root <DIR>]`

`vlie mcp` serves newline-delimited UTF-8 JSON-RPC 2.0 over stdin and
stdout. It takes the workspace from `--root` or the current directory
and resolves it to an existing directory before opening the session. MCP
client roots have no role in workspace selection. The client relays the
session to the matching daemon, which serves it on the workspace it
holds for the root (`SPC-0755`), unless the caller opts out of
forwarding. A mapped or root-limited attachment serves MCP in a private
worker with read-only evaluation and dry-run previews, mapped and
validated source paths, and the saved project model without sync. The
engine reserves stdout for protocol frames. Clean input EOF cancels
outstanding evaluations and exits `0` after the evaluator stops. Launch
and transport errors go to stderr and exit `2`. On Unix the engine
ignores `SIGPIPE` while serving so a closed stdout pipe follows the
transport-error path. The forwarding client reports the same transport
failure and exits `2`.

`vlie-mcp::serve` accepts a byte reader, writer, and `EvalHost`. The
shutdown-aware entry point also accepts the embedding host's monotonic
clock for admission and progress rate decisions. The
[MCP base protocol](https://modelcontextprotocol.io/specification/2026-07-28/basic),
[versioning](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning),
[stdio](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio),
and
[tool rules](https://modelcontextprotocol.io/specification/2026-07-28/server/tools)
define the wire contract. It accepts `2026-07-28` requests with
per-request protocol version and client capabilities in `params._meta`,
with optional `server/discover`. Client information is optional and, if
supplied, has a string name and version. Known nested client capability
fields and implementation fields follow the
[2026-07-28 schema](https://modelcontextprotocol.io/specification/2026-07-28/schema#clientcapabilities),
including the extension identifier grammar and icon field types. Vlie
also recognizes the legacy optional `roots.listChanged` capability in
modern requests and validates it as a boolean when present. Other
unknown capabilities and fields are accepted. Client identity is
self-reported and its icons are never fetched. Malformed capabilities,
client information, or an unrecognized per-request log level produces
`-32602` before dispatch on any method. A request carrying modern
metadata without the modern protocol version receives the same refusal,
including an explicit legacy revision and an earlier legacy handshake.
The server advertises tools and resources with list changes. The legacy
initialization result also advertises logging. Unimplemented methods
(including modern requests for legacy-only RPCs) return `-32601`. For
`2025-11-25` clients it answers `initialize`, accepts
`notifications/initialized`, and serves legacy `ping`. Discovery, list,
and resource-read results carry `ttlMs: 0` and `cacheScope: "private"`.
Modern ordinary results carry `resultType: "complete"` and the server
implementation identity in `_meta.io.modelcontextprotocol/serverInfo`.
For a tool result, identity is advisory and omitted if the configured
`max_output_bytes` would otherwise displace fitting evaluation output or
transaction metadata. Vlie never requests additional client input. On
modern `resources/read` and `tools/call`, `inputResponses` must be an
object and `requestState` must be a string if supplied. Their contents
are ignored, as no continuation state is issued or used by the server.

`tools/list` yields just `vlie_eval`, with `destructiveHint: true` and
`readOnlyHint: false`. Its JSON Schema uses the 2020-12 default dialect:
`oneOf` requires exactly one of `script` and `name`, and the presence of
`base` constrains `mode` to `read_only` and `disk` to `false`. The
server validates these and the remaining argument values itself. Its
description names `skills(search = "English prompt")` for workflows and
`api()` for API discovery. It evaluates inline text and packaged scripts
(`REQ-0779`):

| Input              | Type    | Behavior                                                                                                                                                 |
| ------------------ | ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `script`           | string  | Starlark text. A call gives either `script` or `name`.                                                                                                   |
| `name`             | string  | A packaged script or transform.                                                                                                                          |
| `args`             | object  | The script's arguments by name, checked against its declaration before it runs (`REQ-0789`).                                                             |
| `no_sync`          | boolean | Answer from the last synced model; `false` by default (`REQ-0678`).                                                                                      |
| `disk`             | boolean | Analyze saved files where an editor has an unsaved buffer; `false` by default (`REQ-0767`).                                                              |
| `base`             | string  | Analyze a trusted repository's Git ref through a read-only overlay without a worktree (`SPC-0140`, `REQ-6223`); conflicts with `disk` and staging modes. |
| `mode`             | string  | `read_only` (default), `dry_run`, or `commit`. A commit requires workspace trust.                                                                        |
| `verify`           | string  | `parse_ok` (default), `none`, or `no_new_errors`, applied to staged edits.                                                                               |
| `allow_dirty`      | boolean | Permit a commit to modify uncommitted files; defaults to `false`.                                                                                        |
| `max_output_bytes` | integer | 256–262,144, defaults to 262,144; bounds the serialized result including its diff.                                                                       |
| `max_steps`        | integer | The run's tick budget, in place of `[starlark].script_ticks` and up to that key's maximum.                                                               |

A call invokes a transform by `name`, with no write argument of its own:
`mode` applies to the edits it returns as to staged `tx` edits
(`SPC-0330`). `read_only` refuses the transform whatever it would
return. The other modes refuse one that doesn't return `ctx.edits`, as
`vlie run --apply` does. `dry_run` passes its edits through origin
admission and the semantic gate (`SPC-0350`) and returns the diff
`vlie run` previews, bounded by `max_output_bytes`. `commit` passes the
same checks and writes the bytes `vlie run --apply` writes, through the
transaction writer of staged `tx` edits (`SPC-0330`, `REQ-0667`,
`REQ-0747`). A refusal by admission or the gate has status `refused`,
and a target that changed since the script's snapshot, or a create or
rename destination that appeared since, has status `conflict`. Neither
writes.

Calls use the selected workspace and their own arguments, with fresh
evaluation state. In an unconfined daemon session (`SPC-0755`) a call
reads the unsaved editor buffers below the root in place of the saved
files, a file never saved included. A server started without the daemon
(`REQ-0762`) has no editor and reads the saved files, loading the
workspace for each call. The same call gives the same result in both on
the same files (`REQ-0722`). With `disk`, the call reads the saved
files. Either way the result names the text of each diverging file
(`SPC-0760`, `REQ-0767`), and `max_output_bytes` never cuts that record.
A worker whose daemon can't give it the buffers makes the call a tool
error. The first text block of a read-only result is the bytes
`vlie run` writes to stdout for the same script, arguments, and
workspace (`REQ-0782`). Each diagnostic the result holds follows as a
block of its own, the line the `text` format prints for it.

Within `vlie_eval`, `workspace.diagnostics` accepts an `overlays` list
where each item has string `path` and `text` fields (`dict` or
`struct`). It routes through the same target validation, 8 MiB per-file
and 32 MiB total byte limits, and private per-call disk-based snapshot
check as `vlie check --overlay` (`REQ-0668`), leaving files unchanged on
disk and starting from saved files even when an attached editor holds
unsaved buffers. When `paths` is omitted or empty, it checks the
proposed files and their dependents in the working set; when `paths` is
given, it checks the workspace files matching those globs while keeping
compilation-level diagnostics. Overlay diagnostics and provenance
records label each proposed path `overlay` and every other divergent
editor path under the root `disk` (`REQ-0767`, `SPC-0760`), matching
`vlie check --overlay`. Staged overlay diagnostics resolve `quickfix`
code actions with the script call's format configuration and suppress
fixes for a physical file if any analyzed compilation view is partial or
capped. The MCP host indexes these records by relative path, taking the
explicit overlay record before the default editor provenance. Each path
occurs once in the sorted records and supplies the provenance of its
diagnostics. Overlays cannot be combined with `base` or used in a
packaged transform with `applies_to` preconditions. An invalid overlay —
malformed item, path outside the workspace root, unsupported extension,
text over the byte limit, or combination with `base` — is answered as a
JSON-RPC `-32602` error (`REQ-0671`) after delivering any requested
script print output (`REQ-0790`). Both the private workspace load and
analysis honor request cancellation and the script deadline
(`REQ-0788`).

When both representations fit the byte limit, a staging result also
carries the CLI JSON evaluation object as its first MCP text block.
Modern results also provide the final `structuredContent` as a
serialized JSON text block if that complete copy fits in the remaining
byte budget after the mandatory output and advisory server identity. An
existing identical block suffices. The compatibility copy follows the
CLI value and diagnostic text, and precedes the final text-source
provenance block when present. The CLI JSON result and the MCP
`structuredContent` share the fields `ok`, `result`, `tx`, `truncated`,
and `stats`. `result` is the Starlark value. `tx` contains `status`,
`files_changed` (the number of files in the proposed edit, counting a
rename once), and `diff` (a unified diff relative to the workspace
root). Under `verify = "no_new_errors"`, `tx` also carries
`diagnostics_delta: {fixed, introduced}`, where `fixed` counts baseline
error-level diagnostics resolved by the transaction and `introduced`
lists each newly introduced error-level diagnostic in the CLI's JSON
shape; any introduced error rolls the transaction back
(`status: "rolled_back"`, `ok: false`) with zero writes.
`stats.diff_bytes` counts the complete UTF-8 diff. The status is
`read_only`, `dry_run`, `committed`, `conflict`, `rolled_back`,
`refused`, or `restore_incomplete`. A failed transaction has `ok: false`
and an error in the transaction object when space allows. An incomplete
disk restoration preserves the writer's recovery copies. An incomplete
editor restoration names the session. A cleanup failure after committing
retains status `committed` and reports the recovery information. The
byte limit shortens the diff on a UTF-8 boundary, trims trailing entries
of `tx.diagnostics_delta.introduced` when needed, and sets `truncated`.
The introduced list retains its order, subtracting the encoded length of
each discarded trailing entry and its separator from the total. A value
that fits with the mandatory transaction fields survives trimming the
diagnostic list. An oversized value is omitted and reported as an error,
with its size in `stats.result_bytes` and the byte limit in
`stats.max_output_bytes` when space permits. At the smallest MCP limits,
the protocol envelope can leave too little room even for an empty diff
and diagnostic lists. Vlie omits empty diagnostic arrays and the
optional result-size statistic as needed. If metadata alone still
exceeds the limit, an error report with `truncated: true` retains the
transaction status, file count and complete diff byte count, and
includes the fixed-diagnostic count when it fits. If the mandatory write
outcome and complete text-source provenance fit together, the compact
error retains that provenance before adding the optional
fixed-diagnostic count. The compact error omits the result value and
diff fields. The CLI's JSON evaluation also preserves the mandatory
status and counts under its byte bound, omitting optional empty lists
and statistics if necessary. Invalid embedding-host evaluation metadata
produces a bounded error in both encoders. When present, `tx.error` is a
string and `stats.max_output_bytes` is an unsigned integer. A default
read-only call refuses every staging primitive. Dry runs and
unsuccessful validation perform no source writes. A commit applies the
validated, admitted edits to version-capable attached editors through
`workspace/applyEdit`; those files stay unsaved in their buffers. The
atomic writer writes the remaining batch (SPC-0350, REQ-6221, REQ-0747,
REQ-0754). After any staging call, subsequent `workspace`/`ws` reads and
`tx.check(paths)` in the same evaluation run against an isolated
per-call overlay snapshot of the staged texts without mutating the
shared VFS or disk (`SPC-0330`, `REQ-0668`).

The `tools/list`, `resources/list`, and `resources/templates/list`
responses fit in one page and omit `nextCursor`. A supplied cursor was
never issued by the server, so the request receives `-32602`
([MCP pagination](https://modelcontextprotocol.io/specification/2026-07-28/server/utilities/pagination)).

`resources/list` yields `vlie://api`, plain text that holds what `api()`
returns and how to explore further from a script (`REQ-6231`), and
`vlie://scripts/<name>` for each packaged script the workspace may run.
A script's resource is its argument declaration as a JSON Schema
(`application/schema+json`). While a client listens, the server looks at
the workspace's scripts once a second and sends
`notifications/resources/list_changed` when they change, which granting
or revoking trust does too (`REQ-0663`). A `2026-07-28` client asks for
it with `subscriptions/listen` and `resourcesListChanged`, and cancels
that request to end it. The server acknowledges the supported subset of
notification types and retains the request ID even when that subset is
empty. Known list-change filters must be booleans and resource
subscriptions must be a list of strings, including for unsupported
notification types. Malformed filters receive `-32602` before
acknowledgement. At most 32 modern subscriptions may be active on one
transport; more return `-32603` until a subscription is cancelled.
Polling stops and the script snapshot is released when the last
resource-list listener leaves. Client cancellation releases the
subscription without a reply. On shutdown the daemon signals each
still-active modern subscription with `notifications/cancelled` and a
successful completion result, both carrying the subscription ID in
metadata. The daemon allows the session output streams up to one second
from shutdown to drain terminal frames through the relay. The deadline
is shared and never renewed by partial writes. A lost or interrupted
client closes the session without these terminal messages. A
`2025-11-25` client gets notifications after
`notifications/initialized`. These follow the
[MCP subscription pattern](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions)
and
[cancellation](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/cancellation).

A `2026-07-28` request opts into script print output with
`io.modelcontextprotocol/logLevel` in its `_meta`. The output has level
`info`; when enabled it is written to the calling client's stderr before
emitting the protocol result (`REQ-0790`). Script print bytes may
contain arbitrary user data, so modern protocol logging is not offered
and these bytes are kept out of the daemon operational log. A
`2025-11-25` client receives one `notifications/message` at level `info`
unless it raised the level with `logging/setLevel`.

Malformed JSON uses `-32700`, malformed requests `-32600`, unknown
methods `-32601`, and invalid protocol parameters (including unknown
tools, unknown resources, and invalid `workspace.diagnostics` overlays)
`-32602`. The server refuses an already active request ID with an
uncorrelated `-32600` before validating the remaining fields, so a
malformed duplicate cannot be mistaken for the active request's reply.
Unsupported modern revisions use MCP-defined `-32022` with the supported
revisions. Vlie uses `-32000` for input frames over 1 MiB, including the
newline, and `-32001` for a full evaluation queue or an exhausted
evaluation admission window. A resource provider failure is reported as
`-32603`; a failed script-list refresh retains the last successful list
and the watch continues. A call that needs workspace trust, for a
workspace's script, a sync, or a commit, uses `-32010` and names
`vlie sync --trust` or `vlie trust --grant` (`REQ-0792`). Correctable
tool argument and script errors return tool results with
`isError: true`. Calls that need a stopped evaluator return `-32603`.

The session evaluates one call at a time and queues at most eight more.
A transport admits at most 64 valid evaluation attempts in a one-second
window, counting completed calls and queue refusals. Discovery,
subscriptions and cancellation do not consume this budget. The window
resets when a call arrives after its interval. It reads cancellation
while the evaluator is running. A cancelled queued call is skipped, and
a running one stops wherever it is: in the model sync, in the load of
the workspace, or in the script and the analysis it started (`SPC-0330`,
`REQ-0788`). The session suppresses the cancelled call's response and
further progress. A malformed cancellation, including an invalid
optional reason or subscription metadata field, is ignored. Accepted
client cancellations record their category, whether a reason was
supplied, and whether the cancelled request was a subscription at debug
level. Shutdown records its own cancellation category. Arbitrary peer
IDs and reason text are excluded from these debug records. Input EOF and
write failures cancel all outstanding calls. An unwinding evaluator
stops its worker, removes all active and queued reservations, and sends
a correlated `-32603` for each non-cancelled evaluation. Subsequent
evaluations receive the same error. The stream session reports the
worker panic as an I/O error when the input loop ends. Progress requires
a request's `_meta.progressToken`, increases strictly, and precedes its
result. Each call sends at most 16 notifications in a one-second window,
renewed by the next increasing progress update after the interval.
Suppressed updates do not advance the last sent value. Modern progress
tokens are strings or integers as defined by
[MCP progress](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/progress);
a fractional number is rejected with `-32602`. A token already held by
an active call or subscription is also rejected with `-32602`. The token
becomes available again on completion or cancellation.

Tool output uses text blocks. A script's result is never cut: one that
doesn't fit `max_output_bytes` is an error that names the option. Each
diagnostic of a script's result also appears in
`structuredContent.diagnostics` as the object `vlie check --format json`
prints, with its `codeActions` (`SPC-0760`, `REQ-0746`). The byte limit
counts the complete UTF-8 JSON serialization of the tool result,
including text, structured content, and truncation metadata.
Whole-result and provenance sizing counts the string's escaped UTF-8
bytes without constructing a text block. The item prefix is sized by
reference, including on a transaction rebudgeting pass, and only the
retained blocks and diagnostic objects are materialized. Minimum
transaction sizing constructs the required metadata without copying the
diff, introduced diagnostics, or script value. Vlie keeps items in order
and preserves each diagnostic's text and structured representations
together. Host evaluation metadata cannot replace the diagnostic objects
produced by the MCP item encoder. If the omission summary would displace
a whole script value, the result is an error. When a value is too large,
the error still carries the provenance block if it fits. A fitting
provenance-only result needs no summary reservation. If the required
provenance cannot share the bound with an omission summary, the tool
reports an error and retains the whole provenance whenever it fits.
Rebudgeting cannot leave the shared evaluation report successful after
an output refusal. If the first item that cannot fit is ordinary text,
Vlie includes the longest prefix that fits after JSON escaping, ending
at a UTF-8 character boundary. When it omits any content, it sets
`truncated: true` and reports `omittedResults` and `omittedFiles` in
`summary`. The former counts items with any omitted content, and the
latter counts distinct files among omitted diagnostics. If a partial
text block is present, `partialResults: 1` identifies the item included
in the omission count.

### `vlie version [OPTIONS]`

`vlie version`, `vlie --version`, `vlie -V`, and bare `vlie` each print
one line to stdout — `vlie <version>` (for example `vlie 0.0.1`, the
package version, with no `v` prefix) — and exit `0` (`REQ-9962`).
Passing `--json` (`vlie version --json`) or the global `--format json`
(`vlie --format json version` / `vlie version --format json`) prints a
JSON object on stdout and exits `0` (REQ-3681). Its fields are `name`
(`"vlie"`), `version`, `build_id`, `editor_protocol` (integer or null),
`editor_features` (the sibling's `experimental.vlie` object or null),
and `daemon_state` (`"none"`, `"local"`, `"remote"`, or `"unknown"`).
The client queries the sibling's build identity, protocol and features
with `vlied --editor-protocol`, which returns before starting the
analysis runtime. A missing or mismatched sibling, or a failed probe,
yields null for both editor fields. The probe must report the same build
identity as the client, matching positive 32-bit unsigned integer
protocol versions, and all seven feature lists as arrays of nonempty
strings. `local` indicates a successful local build-ID and IPC
handshake, `none` indicates no listening daemon, `remote` indicates that
`--daemon-addr` or the
[effective daemon configuration](SPC-0770-vlie-toml-configuration.md)
names a daemon, and `unknown` indicates the local daemon state cannot be
determined. The inspection starts no daemon and does not contact a
remote daemon. The client answers the text version without an engine.

### Hidden `vlie bench workspace`

`vlie bench query <PROJECT_DIR> <references|rename|symbols> [--file <PATH>] [--offset <BYTE>] [--disk]`
is a hidden read-only benchmark entry point. References and rename
preview take a source path and a byte offset; symbols searches the
workspace broadly. The command returns the number of references, edits,
or symbols and reports whether the workspace was cold or warm. The
daemon and the standalone path share the service queries. When an editor
is attached, the query reads its overlays by default, or saved text with
`--disk`, and reports the text source of diverging files on stderr.

`vlie bench workspace <PROJECT_DIR> [--runs <N>] [--sample <N>]` is a
hidden subcommand (`crates/app/vlied/src/bench.rs`, private module of
`crates/app/vlied/src/main.rs`) that re-executes `vlied --oneshot` in
fresh child processes (`--child timings|retained`) to measure cold and
warm time to `FullyParsed`, peak and closed-file RSS, single-body edit
re-analysis latency, and per-query retained memory (when built with
`--features alloc-stats`), reporting any `ClasspathWarning`s from
`bootstrap_classpath` on stderr (`REQ-8661`). A failed initial or
post-edit analysis fails the timing child and the benchmark.

The parent clears the isolated XDG cache base containing both benchmark
stores before running the timing children. The normal user workspace and
library stores remain available. It reports the indexed file count and
compares cold and warm startup with the 50,000-file targets. SPC-0830
defines the cache setup, timing, and verdicts.

### File discovery

Workspace file discovery is implemented in
`vlie-workspace/src/bootstrap/discovery.rs` (`discover_workspace`) and
`vlie-vfs`:

1. **Module union:** `resolve_modules` unions three sources in priority
   order — synced modules from `.vlie/project.json` (honoring per-root
   Ant-style `excludes` and each compilation's `source_filter`),
   convention-detected modules (`src/main/java`, `src/main/kotlin`,
   `src/test/java`, `src/test/kotlin`), and an unconditional catch-all
   walk over `PROJECT_DIR`. The first module claiming a canonical path
   wins its metadata; additional compilations sharing a physical root
   create views. Byte-identical files across roots are deduplicated by
   content hash.
2. **Walk and filtering:** `walk_source_files` walks each root with
   `walkdir::WalkDir` (without following symlinks, sorted by filename),
   prunes non-`java`/`kotlin` subdirectories directly under `src/main/`
   and `src/test/`, and excludes build scripts (`*.gradle`,
   `*.gradle.kts`, `pom.xml`, `gradle.properties`).
3. **VFS exclusions:** `DiskReader::admits` skips exclusions for paths
   under trusted synced source roots and otherwise applies
   `ExclusionSet`, which excludes built-in build/tool directories
   (`build/`, `target/`, `.gradle/`, `node_modules/`, `.idea/`, `.git/`,
   `out/`, `bin/`, `.vlie/`, `*.class`, `*.jar`, `*.war`) while
   explicitly admitting generated-source subtrees
   (`target/generated-sources/`, `target/generated-test-sources/`,
   `build/generated/`, `build/generated-src/`). Workspace discovery uses
   the built-in exclusions and generated-source exceptions above.

### Exit codes

Every command except `vlie lsp` exits by outcome (`REQ-0729`):

| Code | Meaning                                                                                                                             |
| ---- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `0`  | The command did what it was asked, and no diagnostic reached the `--fail-on` threshold.                                             |
| `1`  | A check found diagnostics at or above `--fail-on` (`REQ-3224`), or `fmt --check` found unformatted files.                           |
| `2`  | The run failed: usage, configuration, trust, internal error, structural violation under `--strict`, or ambiguous navigation target. |
| `3`  | A target matched no declaration, or a script target matched several.                                                                |

`vlie lsp` keeps the protocol's codes in the table below.

**Panics.** Once `vlied` has its command, its `main` first install a
panic hook that chains the default hook, which prints the panic message,
and then exits `2` on a panic in any thread of every command but
`vlie lsp`, unless the panicking thread is inside an isolation boundary
(`vlie_core::isolation::catch`). The stage and unit boundaries of the
analysis driver, which surface recovered panics in partial diagnostic
reports (`REQ-9888`), and the per-provider boundary of fix offers
(`REQ-1460`) are such boundaries, so the panics they catch keep the run
going. `vlie lsp` installs no exit; its request boundary recovers from
handler panics.

**Usage errors.** A usage error from `clap`, from the cross-subcommand
`--quiet`/`--verbose` check, or from `vlie fmt`'s own flag checks
(`FmtError::Usage`) prints `vlie: <what was wrong>` and the one-line
`usage: vlie <command> …` of the invoked command (`src/usage.rs`) on
stderr, and exits `2`. The message is built from the
`clap::error::ErrorKind` and its structured context, never from `clap`'s
formatted text; it carries no diagnostic code and no `error:` prefix
(`REQ-0731`). `--help` and `--version` print and exit `0`.

| Command                 | Exit `0`                                                                                                                                                                                                                                             | Exit `1`                                                                                                                                                                                 | Exit `2`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie check`            | No reported diagnostic at or above `--fail-on` (default `error`), including after `--fix` resolves all such diagnostics (`REQ-8883`); clean `--file` miss; a completed `--dump-cst`, even for a file with syntax errors; a completed `--list-groups` | At least one reported (or post-`--fix` remaining) diagnostic has effective severity at or above `--fail-on` (`REQ-3224`, `REQ-8883`), or `--fix --dry-run` has at least one fix to apply | Invalid CLI arguments (`clap`), invalid `--include`/`--exclude` glob, malformed or unreadable `--baseline` or configured `[lint].baseline` report, untrusted stale-model refusal (`REQ-0669`), pre-answer sync lock or model-write I/O failure, missing explicit configuration or malformed selected configuration, `--fix` atomic write refusal or I/O failure (including dirty-tree refusal without `--allow-dirty`), watch/check I/O failure (including unreadable workspace sources or directories), analysis thread startup failure, analysis canceled before every file was checked (no diagnostics are reported; the message goes to stderr), a `--project` path that is not a directory, a `[PATHS...]` argument that does not exist or lies outside `--project`, an unreadable, binary, undecodable, or non-Java/Kotlin `--dump-cst` file, or worker panic (`REQ-3227`) |
| `vlie run`, `vlie eval` | Ordinary result, staging result or default transform preview on stdout. `run --diff FILE` writes the full preview to the named file. `run --apply` applies the admitted transaction atomically. Both flags leave stdout empty.                       | —                                                                                                                                                                                        | Invalid arguments, unknown or untrusted script, script error, exceeded budget or deadline, oversized result or preview, newly introduced error-level diagnostic, library or generated target, stale, dirty or unsaved files, untrusted commit, `--base` with a staging mode, failed transaction (`conflict`, `rolled_back`, `refused`, including dirty or unsaved files, `restore_incomplete`), writer or diff publication failure, request for another pass, `--apply` or `--diff` without a returned edit set, or pre-answer failures of `vlie check`. A failed staging transaction's result is still printed on stdout in JSON or plain format. A `target` selecting no declaration or several exits `3`.                                                                                                                                                                     |
| `vlie rename`           | Preview printed or rename applied                                                                                                                                                                                                                    | —                                                                                                                                                                                        | Invalid target, refused rename or write failure. A missing or ambiguous declaration target exits `3`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `vlie fmt`              | Formatting succeeded, or `--check` found all files formatted (`REQ-3203`)                                                                                                                                                                            | `--check` found one or more unformatted files (`REQ-3203`)                                                                                                                               | Invalid CLI arguments, a malformed selected configuration, missing explicit `--config` file, or invalid `[format]` value (`REQ-3314`), missing/unsupported paths, `--stdin` with neither `--language` nor a `--stdin-filepath` whose extension names a language, `--stdin` with `--organize-imports`, I/O error, or `git` error (`REQ-3203`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `vlie fix`              | Preview diff printed, fix applied, or recovery (`--restore` / `--discard`) completed                                                                                                                                                                 | —                                                                                                                                                                                        | Invalid CLI arguments, zero-indexed target coordinates, malformed `.vlie.toml`, partial or capped analysis, a fix that edits a generated, library or decompiled file, unfinished transaction run, dirty/untracked/untrusted refusal without `--allow-dirty`, hash mismatch, missing recovery run, write/recovery I/O error, or worker panic. Missing target file or unoffered fix identifier exits `3` and lists offered fixes.                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `vlie refactor`         | Diff preview printed, `--apply` wrote edits, or `--list` listed offered refactorings (`REQ-6221`)                                                                                                                                                    | —                                                                                                                                                                                        | Invalid CLI arguments or range syntax, missing or unsupported source file, malformed `.vlie.toml`, unknown or invalid `--option`, stale/invalid/refused transaction, I/O error, or worker panic. No matching refactoring (or multiple matches for a kind) lists offered commands on stderr and exits `3` (`REQ-0729`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `vlie sync`             | `.vlie/project.json` written                                                                                                                                                                                                                         | —                                                                                                                                                                                        | Sync failure that leaves no model (`REQ-0729`, `REQ-3204`), untrusted workspace refusal (`REQ-0669`), trust-list error, invalid `clap` arguments, or worker panic                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `vlie init`             | `.vlie.toml` written                                                                                                                                                                                                                                 | —                                                                                                                                                                                        | `.vlie.toml` already exists, the file or current directory is not writable, invalid `clap` arguments (including a `--build-system` other than `gradle`, `maven`, or `bazel`), or worker panic                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `vlie trust`            | Trust list printed, including an empty one when no config dir or `trust.toml` exists; root granted, revoked or already absent                                                                                                                        | —                                                                                                                                                                                        | Listing: unreadable or malformed `trust.toml`. Granting or revoking: missing config dir, in-workspace trust path, unresolvable `DIR`, unreadable or malformed `trust.toml`, trust-list write failure. Either: invalid `clap` arguments (including combining `--grant` with `--revoke`) or worker panic                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `vlie doctor`           | Workspace report written, regardless of section statuses                                                                                                                                                                                             | —                                                                                                                                                                                        | Invalid arguments or workspace directory, output failure, or worker panic                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `vlie lsp`              | Clean `shutdown` followed by `exit`, or `--settings-schema`                                                                                                                                                                                          | `exit` without `shutdown`, stdin EOF, client process death, or transport failure                                                                                                         | Invalid `clap` arguments or worker panic                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `vlie mcp`              | Clean input EOF after cancelling outstanding calls                                                                                                                                                                                                   | —                                                                                                                                                                                        | Invalid CLI arguments, invalid workspace directory, transport failure (including a closed stdout pipe on Unix), or worker panic                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `vlie agent`            | Report printed, preview printed by `--dry-run`, changes applied or nothing to change; `status` found nothing to fix                                                                                                                                  | `status` found a broken or outdated entry, or outdated or modified skills                                                                                                                | Invalid arguments, refused confirmation, no terminal without `--yes`, or a configuration file or skills directory that can't be read or written                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `vlie version`          | Always                                                                                                                                                                                                                                               | —                                                                                                                                                                                        | Invalid `clap` arguments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `vlie bench`            | Benchmark completed                                                                                                                                                                                                                                  | —                                                                                                                                                                                        | Benchmark/child error or invalid arguments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |

### Agent Skills

The repository checks Agent Skill documents at `skills/<name>/SKILL.md`
and the Markdown files directly under each skill's `references/`
directory (REQ-6226). Each `SKILL.md` begins with a YAML mapping between
`---` delimiters. The `name` matches the enclosing directory, the
`description` is a nonempty string with fewer than 60
whitespace-separated words, `keywords` is a nonempty list of strings,
and `vlie-skill-version` appears once as an unquoted top-level line
`vlie-skill-version: <version>` matching the workspace package version
in `Cargo.toml`. The body after the closing delimiter contains at most
120 lines, including blank lines. Reference files have their own
Markdown bodies and can hold longer examples.

In both locations, the checker rejects signature, type and flag
inventories (REQ-6232). It examines Markdown headings, list items, table
cells, standalone signatures and literal code-block entries. Ordinary
workflow mentions and runnable shell examples, including comments, are
allowed.

In both locations, the client crate's test suite scans fenced `sh` and
`console` blocks. Each line starting with `vlie` after indentation, or
after a `$` prompt in a console block, supplies one complete invocation.
The checker splits the line into shell words and passes the arguments to
the binary's clap command. Examples can use quoted placeholder values
such as `"<project dir>"` where the argument accepts a string. Invalid
quoting or a clap usage error fails the test with the file and line.
Help and version requests are valid invocations.

The client integration checker executes each fenced `starlark` block
through `vlie eval --mode dry-run --verify no_new_errors --no-sync`
against a fresh copy of the Java and Kotlin sources in
`tests/fixtures/skills/workspace/`. The fixtures provide declarations,
callers and diagnostics, including an offered import fix. The checker
fails on a nonzero exit status, reporting the file and opening-fence
line, and verifies that the fixture source text remains unchanged.

The repository ships two skills. `vlie-cli` (`skills/vlie-cli/SKILL.md`)
tells a terminal agent when to run `sync`, `init`, `trust`, `doctor`,
`check`, `fix`, `fmt`, `def`, `type-def`, `impls`, `refs`, `hierarchy`,
`symbols`, `outline`, `hover`, `type-at`, `rename` and `refactor`. It
explains bounded diagnostic output, batch and individual fix previews,
import organization, shared declaration targets and transactional
semantic edits, including cross-language renames. It directs agents to
use Vlie for semantic reference searches and renames, to preview edits
before applying, to ask the user before trusting a workspace, and to
interpret command exit codes. Its daemon and worktree section teaches
inspection with `vlie daemon status` and automatic attachment through
`vlie check --project <worktree>` from a stable shell directory and
environment. The `references/worktrees.md` page explains launch
matching, repository groups and attach deltas through
`vlie daemon list`, per-root trust grants without a build, automatic
build-model reuse for trusted sibling roots, explicit `vlie sync` to run
the build tool, `--resync` after incomplete models, and daemon lifetime,
fallback and recovery (`SPC-0755`, `SPC-0160`). Longer workflows live in
`references/`. It sends the agent to `vlie <command> --help` for flags,
and its body is at most 120 lines. `vlie agent setup` installs it, or
users copy the `skills/vlie-cli` directory into their agent's skills
directory.

`vlie-mcp` (`skills/vlie-mcp/SKILL.md`) teaches an MCP agent to explore
with `api()` level by level, name declarations with targets
(`SPC-0220`), and batch workspace lookup, filtering, transaction staging
and return in one `vlie_eval` script. It describes `read_only` for
exploration, `dry_run` with `no_new_errors` for reviewing the diff and
diagnostics delta, and `commit` with the same verification for atomic
writes in a trusted workspace. The reference recipes show Java and
Kotlin renames, an offered `quickfix` code action, and `tx.check` and
workspace reads on the staged text. They also explain Java signature
changes and Kotlin parameter additions. The skill describes recovery
from conflicts, rollbacks, truncated results and script errors. Its body
is at most 120 lines. `vlie agent setup` installs it, or users copy the
`skills/vlie-mcp` directory into their agent's skills directory.

The running binary embeds its own skill documents. The global script
function `skills()` lists names, descriptions and read calls.
`skills("vlie-cli")` returns the body and section navigation, including
reference file paths and headings. A path with a heading reads that
section, an empty fragment reads a preface, and a reference path reads
the whole reference. `skills(search = "find usages")` ranks at most five
sections, returning the skill, heading, extract, score, read call and
referenced API calls. The ranker uses BM25 over English words, weighting
names, descriptions, keywords and headings above body text. It splits
identifiers at underscores and case changes, drops common words, returns
no matches for a query with no matching terms, and breaks ties by path.
Scores express lexical relevance. The ranker normalizes shared skill
metadata separately from section text and multiplies the BM25 score by
the cube of the fraction of distinct query terms present in the section
or its metadata. Extracts omit headings, tables and code fences and
contain at most 160 characters. Search in English even when the user
writes in another language. Workspace skill files cannot enter the
catalog.

A skill teaches when to use Vlie and how to find details. It repeats no
signature, type definition or flag list that the binary can report
(`REQ-6232`): flags come from `vlie <command> --help`, and the script
API from `api()`, which `vlie-cli` has the agent run as
`vlie eval "api()"` and follow level by level.

`skills/README.md`, which the user guide links from
`guide/src/coding-agents.md`, says how to connect an agent with
`vlie agent setup` or by hand. It gives the generic MCP entry (command
`vlie`, argument `mcp`, standard input and output, started in the
project directory), that entry for Cursor (`.cursor/mcp.json`, which
names the project with `--root`), Zed (`.zed/settings.json`) and
OpenCode (`opencode.json`), each agent's skills directory, a first
question with its expected answer, and `vlie doctor` and `vlie check`
for troubleshooting. A test starts the server from every `json` block on
the page with `initialize` and `tools/list`, calls `api()` through
`vlie_eval`, and checks that every area in its answer appears on the
page. The skill checker validates the page's `vlie` invocations.

### Agent configuration patcher

The root `vlie` library provides a format-preserving configuration
patcher in `vlie_agent_setup::patch` (`REQ-6225`). It edits JSON (strict
RFC 8259), JSONC (comments and trailing commas), TOML, and YAML 1.2
documents through one interface (`Format`, `PatchResult`,
`FilePatchResult`, `read`, `upsert`, `remove`, `read_segments`,
`upsert_segments`, `remove_segments`, `read_yaml_named_seq`,
`upsert_yaml_named_seq`, `remove_yaml_named_seq`, `unified_diff`, and
`apply_file`) backed by `jsonc-parser`, `toml_edit`, `oneyaml`, and
`similar`. `commit` changes a file from exactly one text to another, or
creates or deletes it, and returns `PatchError::Conflict` when the file
holds something else. `backup_target` names the `.bak` of a path. The
`*_segments` entry points and
`PatchOp::{UpsertSegments, RemoveSegments}` match each path segment
verbatim so keys containing literal dots (such as Amp's
`amp.mcpServers`) patch without splitting on `.`. The `*_yaml_named_seq`
entry points and `PatchOp::{UpsertYamlNamedSeq, RemoveYamlNamedSeq}`
patch a named mapping item inside a YAML sequence while preserving
comments and unrelated elements.

- `read` resolves a dotted key path (`a.b.c`) into a
  `serde_json::Value`, returning `Ok(None)` when the document is empty
  (or contains only whitespace and `#` comments in YAML) or when any
  segment is absent. Non-object roots (including an explicit YAML `null`
  or `~` root), duplicate JSON/JSONC keys along the target path, and
  TOML values without a lossless JSON representation (non-finite floats
  and datetimes) return typed `PatchError` variants.
- `upsert` validates value representability first, creates missing
  parent objects or tables (using implicit intermediate tables in TOML),
  writes the target entry while keeping comments, compact or multiline
  layout, and unrelated entries byte for byte outside the edited entry,
  and returns the input unchanged with an empty diff when the existing
  value already equals the entry.
- `remove` deletes only the leaf entry at the key path and leaves empty
  parent objects or tables intact. An `upsert` followed by `remove`
  restores the original bytes verbatim whenever the parent container
  already existed (and in TOML when an implicit parent table was
  created); in JSON, JSONC, and YAML, a parent object or mapping created
  by `upsert` remains empty after `remove`.
- `unified_diff` formats a unified diff with three lines of context and
  returns an empty string for identical inputs.
- `apply_file` resolves symlinks to their target without replacing the
  symlink itself, surfaces metadata and permission errors instead of
  treating inaccessible paths as missing, supports dry-run diff previews
  (`ApplyMode::DryRun`), and performs locked atomic updates
  (`ApplyMode::Write`). For an existing file, it holds an exclusive
  advisory file lock (`fd-lock`), binds the first-change `<path>.bak`
  copy to the exact bytes read using no-clobber creation so an existing
  `.bak` is never overwritten, verifies the file snapshot before
  renaming (returning `PatchError::Conflict` on concurrent replacement),
  preserves existing file permissions, syncs the temporary file in the
  same directory, and atomically renames it over the target so an
  interrupted write leaves the original file intact.

### Agent configuration adapters

The root `vlie` library provides a table-driven coding-agent registry in
`vlie_agent_setup::agents` (`REQ-6225`). `AGENTS` defines 15 static
`AgentAdapter` rows in
`crates/app/vlie-agent-setup/src/agents/registry.rs` (`all()`,
`find(id)` with ASCII case-insensitive lookup, and `detect_all(&env)`)
sharing one generic implementation in
`crates/app/vlie-agent-setup/src/agents.rs`:

- **Environment and OS path resolution:** `Scope::{User, Project}`,
  `TargetOs::{Linux, MacOs, Windows}`, and `HostEnv` resolve user-level
  paths through `UserPathKind::{Home, XdgOrAppData, PlatformSpecific}`
  and `UserMcpPath::{Fixed, FirstExistingOrDefault}` (honoring
  `XDG_CONFIG_HOME` on Unix, `APPDATA` on Windows, and matching the
  installed variant when an agent supports a legacy and a current user
  location), and project-local paths relative to a workspace root. Three
  adapters are user-scope MCP only (`mcp_target(Scope::Project)` returns
  `None` and file operations return `AdapterError::UnsupportedScope`).
- **Daemon settings:** `DaemonEnv` takes the host's environment reader
  and explicit flag values. The native process adapter reads OS strings.
  A present primary address retains precedence over the alias, even when
  empty or non-Unicode. Non-Unicode values cannot be written into a
  textual agent entry. Explicit token paths resolve against the project,
  and raw token values determine whether to warn.
- **Detection:** `detect(&env)` checks each adapter's configured
  user-level config paths and executable names on `env.path_dirs`,
  requiring execute permissions on Unix and checking
  `.exe`/`.cmd`/`.bat` suffixes on Windows (`HostEnv::find_executable`).
  Detection and existing-path selection take an `AgentPathProbe`, with
  `FilesystemProbe` providing the native filesystem checks.
  `EntryShape::launch` reads the command and arguments of an entry.
- **Entry shapes and patching:** `McpServerSpec` renders through
  `EntryShape::{Standard, TypedLocal, TypedStdio, CommandArrayLocal, GooseExtension, ContinueServer}`
  so each agent receives its expected schema (`command`, `args`, and
  optional `env`; typed `local`/`stdio`; combined command array with
  `environment`; `cmd`, `args`, `enabled`, and `envs`; or named Continue
  YAML sequence entry). `patch_mcp`, `unpatch_mcp`, `read_mcp_doc`,
  `patch_mcp_doc`, and `unpatch_mcp_doc` delegate to
  `vlie_agent_setup::patch` through
  `PatchStrategy::{KeySegments, YamlNamedSequence}` (supporting
  literal-dot keys such as `amp.mcpServers`, YAML named sequences, and
  required metadata defaults when creating a new standalone Continue
  project file).
- **Skills directory resolution:**
  `skills_dir(scope, env, project_root)` resolves each agent's user and
  project skills directories; the 12 agents that use the shared
  project-scope `.agents/skills` convention resolve to the same
  directory so skills are installed once.

#### Post-edit hook adapters

The adapter registry also records the optional hook path, format and
event. Hooks are opt-in. The command is `vlie agent hook --agent NAME`.
JSON hook edits append or remove the matching array element and preserve
neighboring entries. The configuration change record and backup restore
the original bytes on uninstall when the file is unchanged since
installation. An identical entry already present at setup stays outside
the change record and is left alone. Recorded scripts and JSON command
identities identify installed hooks across template changes. Status
identifies outdated or modified entries and unavailable executables.
Update refreshes recorded unchanged hooks and preserves customized
hooks. Uninstall reports retained hooks whose ownership cannot be
verified. A script-based hook or extension occupies its own file
(executable for shell hooks); an existing unrelated script is left in
place. Agent-specific approval or activation settings continue to apply
to the installed hook.

| Adapter                 | User / project configuration                                                   | Format and event                                          |
| :---------------------- | :----------------------------------------------------------------------------- | :-------------------------------------------------------- |
| `claude-code`           | `~/.claude/settings.json` / `.claude/settings.json`                            | JSON, `PostToolUse`                                       |
| `codex`                 | `~/.codex/hooks.json` / `.codex/hooks.json`                                    | JSON, `PostToolUse`                                       |
| `cursor`                | `~/.cursor/hooks.json` / `.cursor/hooks.json`                                  | JSON, `postToolUse`                                       |
| `copilot`               | `~/.copilot/hooks/vlie.json` / `.github/hooks/vlie.json`                       | JSON, `postToolUse`                                       |
| `antigravity`           | `~/.gemini/config/hooks.json` / `.agents/hooks.json`                           | JSON, `PostToolUse`                                       |
| `windsurf`              | `~/.config/devin/config.json` / `.devin/config.json`                           | JSON, `PostToolUse`                                       |
| `cline`                 | `~/.cline/hooks/PostToolUse` / `.clinerules/hooks/PostToolUse`                 | Shell script, `PostToolUse`                               |
| `kiro`                  | `~/.kiro/hooks/vlie.json` / `.kiro/hooks/vlie.json`                            | JSON, `PostToolUse`                                       |
| `opencode`              | `~/.config/opencode/plugins/vlie-check.js` / `.opencode/plugins/vlie-check.js` | JavaScript plugin, `execute.after` / `tool.execute.after` |
| `pi`                    | `~/.pi/agent/extensions/vlie-check.js` / `.pi/extensions/vlie-check.js`        | JavaScript extension, `tool_result`                       |
| `amp`                   | `~/.config/amp/plugins/vlie-check.ts` / `.amp/plugins/vlie-check.ts`           | TypeScript plugin, `tool.result`                          |
| `continue`              | `~/.continue/settings.json` / `.continue/settings.json`                        | JSON, `PostToolUse`                                       |
| `zed`, `aider`, `goose` | —                                                                              | —                                                         |

Zed's task hooks do not run after tool edits, Aider's lint commands use
its separate linter workflow, and Goose's observational post-edit hooks
discard command output. These adapters have no post-edit diagnostics
hook entry.

### Embedded Agent Skills installer

The root `vlie` library embeds the canonical Agent Skill documents from
`skills/vlie-*/` (`SKILL.md` and `references/*.md`, normalized to `\n`
line endings) at build time and manages per-directory installation,
updates, uninstallation, and status inspection through
`vlie_agent_setup::skills` (`REQ-6225`, `REQ-6226`):

- **Bundle stamping, confinement, and manifest:** Each `SKILL.md` file
  is stamped with `vlie-skill-version: <version>` matching the binary
  version (`BINARY_VERSION`). Alongside the installed `vlie-*`
  directories, `.vlie-skills.manifest.json` (`schema_version: 1`)
  records the installed bundle `version` and, for every Vlie-managed
  relative POSIX path, its lowercase hexadecimal SHA-256 digest and
  skill version. Relative path validation rejects empty paths, reserved
  metadata names, absolute paths, traversal segments, backslashes, NUL
  bytes, drive/colon syntax, trailing dots or spaces, and Windows
  reserved device names. All operations verify that intermediate
  directories and target files strictly inside the skills directory are
  real directories and regular files, rejecting symlinks
  (`SkillsError::SymlinkNotAllowed`) and non-regular files
  (`SkillsError::NotRegularFile`).
- **Serialization, incremental bookkeeping, and conflict-aware atomic
  writes:** The `SkillInstallation` operations use `SkillStore` for
  manifest and skill-file storage. `DirectoryStore` implements the real
  filesystem and lock operations. Patching and skill writes publish and
  remove through `AtomicFileOps` and its `NativeFileOps` adapter.
  Mutating operations serialize per directory via an exclusive advisory
  lock on `.vlie-skills.lock`. The lock file remains across uninstalls
  so that waiters and new callers acquire the same lock. New files are
  created via `persist_noclobber`; tracked replacements hold an
  exclusive lock on the target, verify its digest and metadata snapshot
  before atomic rename, and return `SkillsError::Conflict` on concurrent
  creation or modification. After each file mutation,
  `.vlie-skills.manifest.json` is atomically checkpointed so a
  mid-operation failure leaves already-written files accurately tracked
  and recoverable.
- **Unmanaged ownership and installation (`install` /
  `install_bundle`):** Existing files not listed in
  `.vlie-skills.manifest.json` are treated as unmanaged user content:
  they are never adopted into the manifest (even when their bytes match)
  and never overwritten (even with `force`), emitting a `SkillWarning`
  instead. Re-running `install` on an up-to-date directory makes zero
  disk changes.
- **Previews and approved writes:** `preview_update` and
  `preview_uninstall` run the same decisions as `update` and `uninstall`
  without creating, locking or writing anything, and report every file's
  text before and after. `apply_update` and `apply_uninstall` take such
  a report and, under the directory lock, write only if the same report
  comes out again, else they return `SkillsError::Conflict`. The
  manifest's optional `agents` list names the agents the skills were set
  up for; releasing some of them keeps the files while one remains.
- **Safe updates (`update` / `update_bundle`):** Rewrites untouched
  tracked Vlie files atomically in place, preserves locally modified
  tracked files with a warning unless `force` is `true`, preserves
  untracked files unconditionally, and deletes untouched Vlie files that
  the current bundle no longer ships (pruning now-empty real parent
  directories strictly inside the skills directory) while leaving
  non-Vlie sibling skills and unrelated files intact.
- **Scoped uninstall (`uninstall`):** Removes only untouched files
  listed in `.vlie-skills.manifest.json`, preserves locally modified
  tracked files with a warning, prunes now-empty real directories
  strictly inside the skills directory, and deletes the manifest. The
  persistent lock and all non-Vlie and user-modified files remain. A
  tracked path observed missing is never force-deleted if a new file
  appears there during uninstall.
- **Status inspection (`status` / `status_bundle`):** Reports
  `SkillsStatus::NotInstalled` when no manifest exists,
  `SkillsStatus::Modified` when any manifest-tracked file is missing or
  differs from its recorded SHA-256 digest, `SkillsStatus::Outdated`
  (`installed vX.Y.Z < binary vA.B.C`, or same-version content drift
  `installed vX.Y.Z differs from binary vX.Y.Z`) when all tracked files
  are untouched and older than or different from the running binary,
  `SkillsStatus::Newer` (`installed vX.Y.Z > binary vA.B.C`) when all
  tracked files are untouched and installed by a newer SemVer version
  than the running binary, and `SkillsStatus::Current` when the
  installed files match both the manifest and the current binary.
  Version precedence uses SemVer, ignoring build metadata and falling
  back to lexical comparison when either version is malformed.

### Release archives

A release runs in two stages with the signed tag between them
(`SPC-0884`). First, a manual run of
`.github/workflows/release-prepare.yml` on a commit of `main` checks the
shared manifest versions, changelog section, closed milestone, and full
CI verdict, builds debug binaries for all eight targets, calls the
shared `.github/workflows/release-package.yml` workflow, and runs the
local installers, Linux package lifecycle checks, and acceptance tests
without publishing. After preparation passes, pushing a signed tag
`v<version>` runs `.github/workflows/release.yml`, which requires that
passing preparation run on the exact tagged `main` commit before any
build starts, then calls `release-build.yml`, `release-package.yml`,
`release-verify.yml`, and `release-publish.yml` in turn and publishes
signed, attested archives and checksums as a GitHub release. A
`workflow_dispatch` trigger of `release.yml` exercises the optimized
build, signing, packaging, attestation, and verification steps without
creating a GitHub release. Its inputs `pgo` and `bolt` each turn on one
optimization pass of the engine. With one of them, `measure` also builds
the plain `dist` engine for `linux-x64-glibc` and reports the wall-time
ratio of the two on the training projects in the job summary.

All eight targets build both executables on runners of their own
operating system. Each target builds `vlie` and `vlied` with the locked
`dist` profile (`REQ-7032`). A release from a tag has neither a PGO
profile nor a BOLT layout. In a manual run, `pgo` adds a profile to
`vlied` on every target, and `bolt` a layout on the Linux targets except
x64 musl (`REQ-7427`, `REQ-8973`, `SPC-0830`). After signing where
configured, `cargo xtask release verify-pair` requires `vlie version`
and `vlie --version` to print `vlie <version>` and the nonempty build ID
from `vlie version --json` to equal the one from `vlied --build-id`
(`REQ-9962`, `REQ-6222`). The Linux `package` job builds each archive
from the checked pair (`SPC-0884`, `REQ-9967`). Linux archive names
identify the architecture and C library. The VS Code packager maps them
to editor targets.

The release workflow runs a Java and Kotlin CLI and LSP smoke test on
all eight native pairs before packaging and again on both macOS and
Windows architectures after extraction from the assembled archives. The
CLI probe requires exactly the expected Java and Kotlin errors. The LSP
probe retries a server-cancelled diagnostic pull at most five attempts
with fresh request IDs under one deadline and requires a clean shutdown
and exit. It checks the daemon's log for one CLI call and one LSP call
and a balanced number of starts and stops. Publication requires the
passing preparation run (including the Linux acceptance scenario, which
installs the assembled debug pair into an empty home, checks trusted
Maven and Gradle projects, exercises the packaged editor clients, and
queries cross-language callers through MCP) as well as the release
verification checks: attestations, native archive checks, the
`first-use` timing benchmark for Maven, Gradle, and mixed Android
projects with cold and cached build-tool dependencies (`REQ-2043`), and
the source-install check (`verify-cargo-install`) on Linux, macOS, and
Windows (`SPC-0884`, `REQ-9960`, `REQ-0966`).

| Platform            | Rust target                  | Runner             | Archive format | Runtime requirements                        |
| ------------------- | ---------------------------- | ------------------ | -------------- | ------------------------------------------- |
| `linux-x64-glibc`   | `x86_64-unknown-linux-gnu`   | `ubuntu-22.04`     | `.tar.gz`      | glibc 2.35 or later                         |
| `linux-arm64-glibc` | `aarch64-unknown-linux-gnu`  | `ubuntu-22.04-arm` | `.tar.gz`      | glibc 2.35 or later                         |
| `linux-x64-musl`    | `x86_64-unknown-linux-musl`  | `ubuntu-24.04`     | `.tar.gz`      | Static musl binary (`musl-tools`)           |
| `linux-arm64-musl`  | `aarch64-unknown-linux-musl` | `ubuntu-24.04-arm` | `.tar.gz`      | Static musl binary (`musl-tools`)           |
| `darwin-x64`        | `x86_64-apple-darwin`        | `macos-15-intel`   | `.tar.gz`      | macOS 11+ (`MACOSX_DEPLOYMENT_TARGET=11.0`) |
| `darwin-arm64`      | `aarch64-apple-darwin`       | `macos-15`         | `.tar.gz`      | macOS 11+ (`MACOSX_DEPLOYMENT_TARGET=11.0`) |
| `win32-x64`         | `x86_64-pc-windows-msvc`     | `windows-2025`     | `.zip`         | Static CRT (`+crt-static`), no VC++ redist  |
| `win32-arm64`       | `aarch64-pc-windows-msvc`    | `windows-11-arm`   | `.zip`         | Static CRT (`+crt-static`), no VC++ redist  |

Each asset is named `vlie-<version>-<platform>.tar.gz` (or `.zip` on
Windows), accompanied by `<archive>.sha256` and one combined
`SHA256SUMS` file (`REQ-9960`). Each archive includes `vlie`, `vlied`,
`LICENSE`, and `THIRD-PARTY-NOTICES.txt` at its root. Windows uses
`vlie.exe` and `vlied.exe`. Extraction requires each root file exactly
once, rejects links and unexpected entries before writing them, and
refuses to overwrite existing files. The tar executables must have all
three executable permission bits set. The notice file contains the
dependency licenses and bundled grammar notices and ships beside both
binaries in the platform VSIX (`REQ-0965`). The archive checksums and
VSIX checksums share one `SHA256SUMS`. Versions with a stage suffix
publish as GitHub pre-releases. A retry can complete a draft before it
is published, removing assets belonging to an earlier run. Publication
checks every remote asset name and SHA-256 digest against the current
run and verifies a fresh download. `build-info.json` records the
version, commit SHA, and build identifier derived from the UTC commit
date. The release also publishes `vlie-<version>-linux-<x64|arm64>.deb`
and `.rpm`, which install `vlie` and `vlied` from the glibc archive in
`/usr/bin` and share `SHA256SUMS` (`REQ-0967`; see `SPC-0884`). Each
archive has a CycloneDX SBOM `vlie-<version>-<platform>.cdx.json`, each
VSIX has `<vsix>.cdx.json`, and signed build-provenance and SBOM
attestations bind every archive and VSIX to the workflow run. A `.deb`
or `.rpm` has no inventory of its own: it shares the SBOM of its
architecture's glibc archive, and its build-provenance and SBOM
attestations bind it to the same run. A manual run attests and verifies
without publishing, and the `draft` job verifies the draft with
`tools/verify-release.sh` (`REQ-0964`; see `SPC-0884`).

#### Installer scripts

The release includes `install.sh` (POSIX sh) and `install.ps1`
(PowerShell 7 or later). They select x64 or arm64, Linux glibc or musl,
macOS, or Windows (PowerShell), download the matching archive and
`SHA256SUMS`, and refuse a missing or mismatched checksum. With
authenticated `gh` 2.68 or later, they require a valid build attestation
from the release workflow and the selected tag. When `gh` is absent,
outdated, or unauthenticated, they report checksum-only verification. A
failed attestation rejects the installation. For a local candidate,
`install.sh --assets <directory> --version <version>` reads the archive
and checksum from that directory, requires checksum verification, and
reports that provenance is verified separately. Both place the client
and engine in one directory, defaulting to `~/.local/bin` or
`%LOCALAPPDATA%\Programs\vlie` on Windows. The `--dir` option overrides
the destination. The default is the most recently published release,
including pre-releases. The `--version` option selects an exact version
and permits a downgrade. An unpinned install refuses to replace a newer
version. Both binaries are staged on the destination filesystem before
either is replaced. A failed engine replacement restores the old client
or removes a newly installed one. Windows doesn't let a running
executable be overwritten, so there an upgrade fails this way while a
daemon runs from the installed engine (`SPC-0755`). Each native
installer smoke test downloads the script from the draft, checks the
installed version, repeats installation, and rejects a corrupted archive
before publication (REQ-9960, REQ-0964).

#### Release signing and security

- **macOS (`darwin-*`)** uploads the unsigned pairs from the native
  build legs. The `sign-macos` job compiles nothing. It uses the
  Developer ID Application identity from `APPLE_CERTIFICATE_P12`
  (`APPLE_CERTIFICATE_PASSWORD`, `APPLE_TEAM_ID`) to sign both
  executables with `--options runtime --timestamp` in an ephemeral
  keychain. It verifies both signatures and submits the two executables
  together in one zip to `xcrun notarytool submit --wait` (`APPLE_ID`,
  `APPLE_APP_PASSWORD`, `REQ-9961`). The previous signing record is
  removed before signing starts. The imported certificate is removed
  after import, the original keychain search list is restored, and the
  temporary keychain is deleted before notarization. Failed cleanup
  prevents the signing record from being written. Gatekeeper checks
  notarization online because bare executables cannot hold stapled
  tickets.
- **macOS download verification** runs
  `tools/verify-macos-release.sh <dir> <version> <platform> [signing-status]`.
  It checks `SHA256SUMS`, exact root contents, and the architecture of
  both executables. For `signed and notarized` it quarantines each
  executable and checks the signature, hardened runtime, Developer ID
  Application authority, secure timestamp, and Apple notarization. For
  `unsigned` it records the platform as unverified. It checks version
  lines, build identity and the CLI and LSP smoke test in both cases.
  Unknown statuses fail. Release notes include the results for both
  architectures (`REQ-9961`, `REQ-9964`).
- **Windows (`win32-*`)** uploads the unsigned pairs from the native
  build legs. The `sign-windows` job compiles nothing and runs in the
  protected `release-signing` environment with `id-token: write`. It
  authenticates to Azure through the federated credential and signs all
  four executables with Azure Artifact Signing using SHA-256 and RFC
  3161 timestamping. It checks signature validity, timestamp
  countersignatures, and the expected signer subject. The
  `check-windows` legs check the version lines and the paired build
  identity on each native architecture before packaging.
- **Windows download verification** checks `SHA256SUMS` and the exact
  root entries, then checks the version lines, build identity, and smoke
  test on the extracted pair for both architectures. For a signed
  archive, recipients and the `verify-windows` job run
  `tools/verify-windows-release.ps1 -Archive <zip> -Subject <signer>`.
  It checks the archive's adjacent `.sha256` and both executables'
  Authenticode signatures, trusted timestamps, and expected signer
  subjects. The release job requires both verification legs and records
  the result and signer in the release notes (`REQ-9961`).
- **Missing signing configuration** produces an unsigned pair and a
  warning when every signing setting for that platform is absent. A
  partial configuration fails (`REQ-9964`).
- **Workflow hardening:** All GitHub Actions are pinned to commit SHAs,
  checkouts set `persist-credentials: false`, and the `draft`,
  `verify-installers`, and `release` jobs request `contents: write` to
  access the private draft. Only the `sign-windows` job, for federated
  signing, the attestation jobs, and the `npm-coc-vlie` job, for npm
  trusted publishing after `release` (`SPC-0886`), request
  `id-token: write`, and only the attestation jobs request
  `attestations: write`. Releases are published via `gh release`
  directly rather than a third-party release action so no third-party
  code holds `contents: write`.

#### Verifying a downloaded macOS pair

Download `vlie-<version>-<platform>.tar.gz` and `SHA256SUMS` from the
release. On a Mac of the matching architecture with a Rust toolchain (or
a prebuilt `xtask` binary in `VLIE_XTASK`) available, run
`tools/verify-macos-release.sh <dir> <version> <platform>` from a
repository checkout. Use `unsigned` as the fourth argument when the
release notes record that signing status.

### Release notices

A completed human CLI command (exit 0 or 1) with terminal stderr starts
a separate engine release-notice worker after its work completes
(`REQ-0797`). The worker has no command stdin or stdout and the caller
does not wait for it (`src/release_notice.rs`). The standalone engine
starts the worker when it replaces the client on Unix; forwarded
commands start it on the client. The shared user-scoped state and
release selection are defined in `SPC-0884`. Text output, including the
command exit status, is unaffected by a failed lookup. JSON and other
structured output, MCP, agent hooks, CI, `doctor`, quiet mode, and
opted-out users skip release checks. The worker resolves offline mode
with the workspace configuration loader, honoring its boundaries.

## Failure paths

A missing or mismatched engine exits `2` as above. Invalid CLI
arguments, unreadable configuration files, missing toolchains, or
unavailable external tools return structured non-zero exit statuses and
actionable error messages rather than panicking. When analysis panics in
a diagnostic stage, `vlie check` preserves the successful stages and
labels the affected file’s report partial in every output format
(`SPC-0760`).
