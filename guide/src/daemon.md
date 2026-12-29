# Daemon and worktrees

`vlie` runs most commands (`check`, `def`, `type-def`, `impls`, `refs`,
`hierarchy`, `symbols`, `outline`, `hover`, `type-at`, `run`, `eval`,
`fmt`, `fix`, `sync`, `trust`, `mcp`, and `lsp`) inside a background
`vlied` process. `vlie` starts one daemon per user and build on first
use. See the
[daemon specification](https://github.com/vlie-dev/vlie/blob/main/project/specs/SPC-0755-daemon.md)
for full details.

## How the daemon works

- **Warm workspace sharing:** compatible checks, navigation queries,
  `vlie mcp`, and `vlie lsp` reuse one warm analysis per workspace and
  verify source files and extensions against disk before answering.
  Separate workspaces keep isolated analysis state.
- **Editor buffer awareness:** when an editor is attached, compatible
  checks read its unsaved buffers by default and label each file's text
  source (`overlay` or `disk`). Pass `vlie check --disk` to analyze
  saved files instead. Batch checks, watch checks, and editor
  diagnostics share severity resolution and compilation-view merging.
- **Interactive priority:** the daemon shares a bounded analysis pool
  across workspaces and reserves workers for interactive editor queries
  while batch checks and background indexing run. A check's `--jobs`
  setting caps its share of that pool.
- **Upgrade isolation:** during an upgrade, each build serves its own
  clients and keeps its own store format while sharing the workspace
  collection permit.
- **Automatic LSP reconnect:** an open `vlie lsp` bridge reconnects
  after a daemon crash or stop, restores unsaved buffers, and refreshes
  editor diagnostics. It exits with an error after three failed
  reconnects within a minute.
- **Cancellation:** Ctrl+C ends a command in both daemon and
  `--no-daemon` modes, including while waiting for standard input.

## Manage the daemon

Inspection commands never start a daemon.

```sh
vlie daemon start [--foreground] [-v]
vlie daemon status [--format json]
vlie daemon list
vlie daemon logs [-f] [--lines 100]
vlie daemon trace --output trace.json [--seconds 10]
vlie daemon evict /path/to/workspace
vlie daemon gc
vlie daemon stop
```

- `status` prints resource metrics, log path, admitted editor reconnect
  counts, and a one-line notice if installed coding-agent skills or MCP
  entries are outdated.
- `list` shows retained and open editor workspaces, repository groups,
  shared interned entry counts, and per-worktree delta sizes.
- `trace` records live Chrome trace JSON (openable in Perfetto) without
  restarting the daemon.
- `stop` waits for finite calls to finish and editor, MCP, and watch
  sessions to end before shutting down.

Daemon logs are written to `vlie/vlied-<build_id>.log` under:

- `~/.local/state` on Linux
- `~/Library/Logs` on macOS
- `%LOCALAPPDATA%` on Windows

Vlie keeps up to three log files of at most 10 MiB each.

## Configure the daemon

The daemon exits after ten minutes (`600` seconds) without a client.
Configure it in `[daemon]` of your user `config.toml`
(`$XDG_CONFIG_HOME/vlie/config.toml` or `~/.config/vlie/config.toml`):

```toml
[daemon]
enabled = true
idle_timeout_secs = 60
# max_memory_mb = 2048
# address = "unix:///path/to/vlied.sock"
# log_level = "info"
```

Environment variables override file settings independently:

| Setting             | Environment variable            | Alias                   |
| ------------------- | ------------------------------- | ----------------------- |
| `enabled`           | `VLIE_DAEMON_ENABLED`           | `VLIE_NO_DAEMON=1`      |
| `idle_timeout_secs` | `VLIE_DAEMON_IDLE_TIMEOUT_SECS` | `VLIE_DAEMON_IDLE_SECS` |
| `max_memory_mb`     | `VLIE_DAEMON_MAX_MEMORY_MB`     | —                       |
| `address`           | `VLIE_DAEMON_ADDRESS`           | `VLIE_DAEMON_ADDR`      |
| `log_level`         | `VLIE_DAEMON_LOG_LEVEL`         | —                       |

Pass `--no-daemon`, set `enabled = false`, or set `VLIE_NO_DAEMON=1` to
run a command in its own process and leave no background daemon behind.
A configured `address` prevents local daemon startup. Workspace
`.vlie.toml` `[daemon]` tables are ignored with a warning. Run
`vlie doctor` to view effective settings.

### Memory budget

The daemon keeps its memory within `max_memory_mb` (half of physical
memory by default) by hibernating least-recently-used workspaces. A
hibernated workspace reloads on its next call. On Linux and macOS, the
daemon also exits once no call is running when the OS reports memory
pressure.

## Persistent stores and Git worktrees

Workspace indexes live in `$XDG_CACHE_HOME/vlie/repos` (or
`~/.cache/vlie/repos` on Unix).

- **Shared repository indexes:** Git worktrees of one repository share
  cached indexes, so a new worktree starts warm while keeping edits
  isolated. Each worktree retains recent toolchain-specific indexes for
  fast switching between JDK or Kotlin versions. Entries unused by any
  worktree for a week are evicted. `vlie doctor` reports the discovered
  store location and size (marking the path unconfirmed when macOS
  system JDK discovery is unconfirmed).
- **In-memory deduplication:** inside `vlied`, sibling worktrees share
  unchanged source texts, item trees, and word filters through a
  content-addressed interner keyed by repository group. Attaching a
  worktree beside a warm sibling computes the worktree delta and parses
  only changed files while keeping each worktree's database, watcher,
  editor overlays, and generated-source directories isolated. Removing a
  worktree (`git worktree remove`) tears down its session and reclaims
  its unique entries.
- **Synced model reuse:** when a worktree has no current model and its
  build files, `.vlie.toml`, Vlie version, JDK, and Kotlin version match
  an earlier sibling sync, automatic sync during `vlie check`,
  `vlie eval`, and `vlie mcp` writes `.vlie/project.json` from that
  sibling without running Maven or Gradle. Builds that embed checkout
  paths Vlie cannot rewrite, or write outputs outside the checkout, sync
  per worktree. Explicit `vlie sync` always runs the build.
