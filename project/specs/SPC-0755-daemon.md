---
id: SPC-0755
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-0722,
    REQ-0676,
    REQ-0764,
    REQ-0765,
    REQ-0664,
    REQ-0760,
    REQ-0761,
    REQ-0762,
    REQ-0763,
    REQ-0766,
    REQ-0767,
    REQ-0768,
    REQ-0769,
    REQ-0770,
    REQ-0771,
    REQ-0773,
    REQ-0775,
    REQ-0792,
    REQ-0650,
    REQ-6221,
    REQ-6222,
    REQ-6223,
    REQ-8265,
  ]
---

# Vlie daemon

## Status

| Field         | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| State         | Implemented for `check`, `def`, `type-def`, `impls`, `refs`, `hierarchy`, `symbols`, `outline`, `hover`, `type-at`, `run`, `eval`, `fmt`, `sync`, `trust`, `mcp`, and `lsp`, with explicit lifecycle and inspection commands                                                                                                                                                                                                                                 |
| Owning crates | `vlie-ipc` (transport), the root `vlie` package (`src/client.rs`, `src/client/`, `src/daemon.rs`, `src/handoff.rs`), `vlied`, `vlied-engine`, `vlied-check`, `vlied-navigation`, `vlied-watch`, `vlied-edit-commands`, `vlied-script-commands`, `vlied-format`, `vlied-logging`, `vlied-transport`, `vlied-output`, `vlie-lsp` (`serve_scoped`, `logging.rs`), `vlie-config` (the user configuration), and `vlie-project-model` (`path_map.rs`, `config.rs`) |

## Scope

The daemon is one `vlied` process per user and build. It runs the calls
of every `vlie` client of that user and build, and, when it listens at
an address, those of clients of other builds and containers. This
specification covers explicit and automatic startup, explicit and idle
shutdown, the lock that orders the two, the memory budget and exit under
memory pressure, how commands and language server sessions pass through
it, the addresses it listens on, and the channel beneath. The commands
themselves and the client's other duties are in
[SPC-0750](SPC-0750-cli-command-surface.md). The language server is in
[SPC-0260](SPC-0260-lsp-server.md).

For unconfined calls, the daemon indexes workspace slots by canonical
workspace root. Each slot holds a retained command session, the shared
workspace actor for attached editors, and their connection endpoints. A
command-only root retains its Salsa database, VFS, project model,
configuration, trust state, and workspace store handle. The attached
actor supplies the analysis revision for compatible finite calls on that
root. The process shares immutable JDK and archive caches and a
daemon-wide content-addressed interner
(`vlie_workspace::ContentInterner`) partitioned by
`(TenantId, RepoGroupId)` for sibling worktrees (`REQ-6223`). Repository
groups are resolved on daemon-side canonical paths (`CanonicalRoot`),
and local per-user daemons use `TenantId::LOCAL`.

## Which commands use the daemon

`vlie check`, `def`, `type-def`, `impls`, `refs`, `hierarchy`,
`symbols`, `outline`, `hover`, `type-at`, `run`, `eval`, `fmt`, `fix`,
`sync`, `trust`, `lsp`, and the hidden `bench query` and `mcp` go
through the daemon. Help, `version`, `lsp --settings-schema`, `init`,
`doctor`, `bench workspace`, and usage errors neither use nor start one.
Rename runs in the one-shot engine; with `--apply` it queries an
existing daemon for unsaved editor buffers (`SPC-0350`). An unconfined
`vlie_eval` call of `mcp` reads the workspace the daemon holds for its
root, an attached editor's unsaved buffers included (`SPC-0750`).
Navigation commands read saved files through the root session, taking a
disk snapshot of an attached editor workspace and identifying divergent
editor buffers on stderr.

A caller opts out of automatic forwarding in any of these ways, and the
command then runs as `vlied --oneshot` and starts no daemon
(`REQ-0762`):

- `--no-daemon`, before or after the subcommand.
- Effective `[daemon] enabled = false` (including the environment
  override and the `VLIE_NO_DAEMON` alias).

`vlie check --list-groups` reads only the configuration (`SPC-0250`), so
it is not forwarded and runs as `vlied --oneshot`.

An address, from `--daemon-addr`, `VLIE_DAEMON_ADDRESS`,
`VLIE_DAEMON_ADDR` or the user configuration, sends these commands to
the daemon that listens there instead, as "Addresses" below says.

Without an address, when the local daemon can't be reached or started,
or can't start the call, `vlie` prints
`vlie: running without the daemon, which is unavailable: <reason>` on
stderr and runs the command as `vlied --oneshot`. `--quiet` drops the
line. It does this only while nothing of the call has run and none of
its input has been read. A mapped call requires a reachable daemon, and
a root policy refusal ends the call with an error. A client carrying a
non-editor call whose daemon ends reports that, names the daemon's log,
and exits `2`. It does not repeat the call, because the command may have
done part of its work. An established editor session recovers as
described under Language server sessions.

## Upgrade coexistence

Different builds listen on different endpoints and hold different
startup locks, so an attached editor keeps its daemon while a newer
client starts its own. Each process owns its workspace session and uses
its store format directory (SPC-0175). The usage collection permit is
keyed by the canonical workspace root in the shared user cache,
independently of build identity and store format. Sync requests
coordinate through the workspace's `.vlie/sync.lock`, also independently
of the daemon build. A daemon with no remaining client retires under its
own startup lock and removes its listening endpoint. Garbage collection
operates on the receiving build's retained state and leaves other live
builds reachable. The platform workflow runs the coexistence test with
two distinct store formats on Linux, macOS, and Windows. Required CI
compiles the same upgrade test configuration on Linux.

## Starting

Before forwarding a command to the local daemon or starting one, `vlie`
checks the `build_id` of the `vlied` beside it, as for any command
(`REQ-0768`). The daemon may run that file for the call, so a daemon
that already runs doesn't stand in for the check. A broken installation
is reported as without the daemon. A command sent to an address has no
such check.

`vlie` connects to the endpoint of its build. An endpoint is unserved
when it is absent, when its socket is stale, or when the daemon closes
the connection before the handshake ends, as one that is exiting does.
For an unserved endpoint the client:

1. Takes the startup lock, an advisory lock on `vlied-<digest>.lock` in
   the run directory. The operating system releases it when its holder
   ends, however that happens. The file stays, because removing it would
   let two processes hold locks on two files of one name. A client waits
   30 seconds for the lock.
2. Connects again, because another client may have started the daemon in
   the meantime.
3. Runs `vlied --background` with no standard streams.
4. Connects, then releases the lock.

Clients that start together therefore start one daemon (`REQ-0761`).

`vlied --background` exits `0` once a daemon takes connections, and at
once when one already does. Otherwise it removes a stale socket and
starts the daemon process: this executable with no standard input or
output, its standard error in the log, and the run directory as its
working directory. It waits up to 20 seconds for the process to listen,
and exits `1` with the reason on stderr when it ends or doesn't. A
client says that it holds the lock by the build identity it passes.
Without one, as when a user or a service manager runs the command,
`vlied --background` takes the lock itself. An identity of another build
exits `2`, and so does any other argument, with the usage line.

The background daemon process leaves the client's session and terminal:
on Unix it calls `setsid` and restores the default action of `SIGINT`
first (so its spawned workers start with default signal dispositions),
then installs its own `SIGTERM` and `SIGINT` handlers on the runtime so
signals drain clients and record the stop reason; on Windows it starts
with `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP`. Its environment is
that of the client that started it.

The log is described under [The daemon log](#the-daemon-log).
`vlie daemon start --foreground --verbose` raises the daemon process
filter default to at least `info` and reports an invalid filter once.
Commands requesting `--log-format json` run in workers with their own
formatter. The foreground daemon accepts the same option for its process
log, while shared client sessions retain their human format. Verbose
commands run in workers so their default log level does not change the
process filter of other sessions.

## The daemon log

A background daemon writes to `vlie/vlied-<build_id>.log` in the user's
state directory (`vlie::daemon::log_path`): `$XDG_STATE_HOME`, or
`~/.local/state`, on Linux, `~/Library/Logs` on macOS, and
`%LOCALAPPDATA%` on Windows. A character of the build ID other than an
ASCII letter, a digit, `.`, `+`, `-`, or `_` is written as `_`. With
`VLIE_DAEMON_DIR` the log is in `vlie` in that directory, beside the
rest of that daemon's files. Relative and empty variables are ignored,
and a user with none of them has the log in the run directory. The
directory and file are created for the user alone on Unix.

No file grows past 10 MiB. A record that would take the current file
past it first rotates it: the file becomes `.log.1`, `.log.1` becomes
`.log.2`, and the earlier `.log.2` is dropped, so three files are kept.
A record longer than 10 MiB is cut to it and ends in `~`. The writer
borrows the retained prefix and writes the marker under the same lock,
without allocating another record-sized buffer. When a file can't be
renamed, the current one is emptied instead.

Every writer adds a record under an exclusive lock on `<log>.writers`,
opens the file that has the log's name then, and rotates it there. The
writers are the daemon, its workers, and a relay, `vlied --log-relay`,
which `vlied --background` starts and whose input is the daemon's
standard error. What is written there outside the logging subscriber,
such as the runtime's message for a stack overflow, therefore rotates
too, and the relay outlives a daemon that aborts to write it. The daemon
and the relay hold the two ends of one pipe, so the relay doesn't depend
on the process that started them. No process a daemon starts inherits
the daemon's own standard streams, so the relay ends with the daemon
even when a build tool outlives it. If the relay can't start, standard
error is appended to the file that was current when the daemon started,
outside the limit, and the log says so. A foreground daemon writes no
file and logs to its standard error.

Records have the engine subscriber's timestamped, target-labeled human
format by default. A foreground daemon requesting JSON formats its own
records as JSON; workers retain the background daemon's log format. The
log holds the daemon's start and stop, refused clients, calls that
didn't start, at `debug` each call and whether a worker or the daemon's
own process runs it, and events that belong to no session. The effective
daemon `log_level` (`SPC-0770`) sets its filter. When unset, `VLIE_LOG`
or `RUST_LOG` in the daemon's environment sets its filter, which is
`warn` and `vlied::daemon=info` by default. A session's own events go to
its client, not to the log.

The filter does not apply to records of the target
`vlied::daemon::record`:

- A panic in a session, of the daemon's own process or of a worker,
  whether or not an isolation boundary recovers from it. A worker that
  can't open the log reports that and writes its records to its own
  standard error. The record holds the workspace roots, the request
  (`check`, `bench query`, `lsp`, the command's name, or the language
  server method or job that failed), and the source location. The
  workspace of a command is the one its arguments name (`--project-dir`,
  `--root`, the directory of `trust`, the first path of `fmt`), and of a
  language server its current workspace folders. A panic that a language
  server handler answers is recorded once where it starts and once with
  its method. A foreground daemon's workers record nothing.
- The daemon's stop, with its reason (`no client is connected`,
  `shutdown was requested`, `the system reports memory pressure`,
  `received SIGTERM`, `received SIGINT`, `received Ctrl+C`, or a serve
  error), the workspaces it holds, and the request `none`, because a
  daemon stops only once no call is in flight. Both foreground and
  background daemons catch `SIGTERM` and `SIGINT` on Unix (and
  foreground daemons catch Ctrl+C on Windows) so they drain connected
  clients, flush the stub cache, remove their socket, and record the
  stop reason.

A record never holds a panic's message, and the log holds no source
text. The message of a panic goes to the client of the session alone.

## Addresses

`vlied --background` and `vlied --foreground` take `--listen <addr>`,
with `--token-file <path>` for its token. They also take repeatable
`--allow-root <dir>`, `--token-root <dir>` and `--allow-library-root
<dir>` options. `vlie daemon start` passes these options to the engine,
whose reason for a failed start goes to the command's standard error. A
background daemon holds none of the command's streams, so a reader of
its output sees it end when the command does. That holds for each
command that starts one, `vlie agent hook` through its check included. A
foreground daemon keeps them, and the command stays attached until it
ends. The daemon serves that address and its local endpoint, so the
host's own commands and remote ones share one daemon. Compatible
unconfined calls also share retained workspace sessions. The idle time
counts clients of both. The daemon binds the requested address before its
local endpoint. If the local bind fails, it closes the partial addressed
listener, removing its socket when it still owns the path.

An address is UTF-8 text and has one of three forms:

- `unix:///path/vlied.sock`, a Unix domain socket, on Linux and macOS.
  The daemon creates it with mode `0600` and replaces a socket of its
  user that no process listens on, never another file. The listener
  resolves the parent directory and requires trusted ancestors by the
  same ownership and sticky-bit rules as the local transport. It holds
  an exclusive lock on a user-owned regular file at the socket path with
  `.vlied.lock` appended, from before probing for a stale socket until
  closing the listener. The lock file cannot be a symbolic link or
  accessible by group or others. The lock file persists across restarts
  so different builds cannot race to replace the same named socket. It
  works through a socket bind-mounted into a container.
- `npipe://\\.\pipe\name`, a local named pipe, on Windows. The pipe
  prefix is case insensitive, and the name is a single nonempty
  component.
- `tcp://host:port`, with an IPv6 address in brackets (an optional
  nonempty zone identifier follows `%`). NUL bytes, directory-form Unix
  paths, malformed brackets, and whitespace or delimiters in a TCP host
  are invalid address syntax. Parsing, listening and connecting enforce
  the same address rules.

Explicit listeners cannot claim generated local endpoint names. On Unix
the `vlied-` prefix followed by the 32 hexadecimal build-digest digits,
with any file extension, is reserved for the local endpoint and its
sidecar files. On Windows the pipe name containing the SID and build
digest, including the optional runtime-directory digest, is reserved.
Both reservations are case insensitive. This keeps explicit listeners
outside the local startup lock and build-matching handshake namespace.

A client retries a full Unix listen queue for either socket address form
within its connection and handshake deadline.

A daemon of the build that already runs without the address doesn't take
it on: the start fails and says to run `vlie daemon stop` first. When
that daemon itself listens at the address with the same token and root
policy, the start succeeds. The engine asks it over its local endpoint,
because another daemon may answer the address.

A client with an address set, by `--daemon-addr`, else by
`VLIE_DAEMON_ADDRESS`, else by its alias `VLIE_DAEMON_ADDR`, else by
`[daemon] address` of the user configuration (SPC-0770), never starts a
daemon. It runs the command itself only when `--no-daemon` or
`[daemon] enabled = false` (or `VLIE_NO_DAEMON`) opts out;
`--daemon-addr` conflicts with `--no-daemon`. A value that is no
address, the empty string included, and a daemon that can't be reached
or doesn't start the call, are errors that name the address, with exit
code `2`, or `1` for `lsp`. The client needs no engine beside it.

Over `unix://` and `npipe://` each side checks that its peer is the same
user. A TCP listener needs a bearer token, from `--token-file`, else
`VLIE_DAEMON_TOKEN_FILE`, or else `VLIE_DAEMON_TOKEN`, without
surrounding white space; `vlied` binds no TCP address without one. Token
files must be regular files and are limited to 4 KiB before UTF-8
decoding. The trimmed token is limited to 3 KiB to leave room in the
handshake for build identity and version information. The client sends
the token from the same sources. A connection whose first frame doesn't
carry it is closed without an answer. TCP is not encrypted.

A call that arrives at an address may come from another file system, so
it runs with the daemon's own engine, environment, and umask. The client
sends no environment. An LSP call carries a separate release-check
opt-out flag, which suppresses checks without changing the environment
used to match in-process sessions. The client reports its standard
output as no terminal when it sets `NO_COLOR`. An unconfined call's
working directory must exist in the daemon's filesystem. A confined call
resolves its selected workspace and relative arguments from the client's
working directory through the path map. Administration requests are
refused there.

### Path mapping and root grants

A client declares its filesystem mapping when it attaches, from the
repeatable `--path-map <client_root>:<daemon_root>` flags or, when no
flag is given, the semicolon-separated `VLIE_PATH_MAP` variable. The two
roots are absolute directories. The daemon canonicalizes its root and
rejects malformed or duplicate declarations. Client roots may use POSIX
absolute syntax on a Windows daemon. The colon after the drive letter of
a Windows client root belongs to that root, also behind the verbatim
prefix `\\?\`. A client path with that prefix names the same path as one
without it, and output spells it without. The daemon lexically
normalizes client paths before selecting the longest matching
path-component prefix, then resolves daemon-side symlinks. The longest
matching prefix also wins in the reverse direction. With a nonempty map,
an absolute client path outside it is reported as unmapped.

Repeatable `--allow-root` options grant workspace admission under the
canonical daemon-side directories they name. `--token-root` scopes the
configured TCP bearer token to its own canonical roots. If both lists
are nonempty, an addressed attachment must satisfy both. The daemon
admits external mapped library directories only under the
administrator's `--allow-library-root` grants when workspace admission
is restricted. Libraries grant reads. Each confined call has one
canonical workspace root and accepts request paths under that root or
its authorized mapped library directories. Writes and LSP workspace
folder attachments stay under the workspace root. Path translation
resolves symlinks and refuses a name outside those roots, a name with an
unresolved symlink, or a path with `..` after a missing directory. The
worker authorizes each file as it opens it, independently of path
translation.

The attached root is the command's workspace argument, or the client's
working directory for LSP and formatting. The daemon uses its existing
worker boundary for an attachment with an explicit map or workspace root
policy. It passes the validated scope to the worker, which pins the
canonical grants as directory handles. A read or write of a
request-derived path walks from a grant one component at a time and
refuses parent traversal, symlinks and reparse points, so a component
replaced after its name was resolved is refused. The type of the opened
object is checked on its handle, and a FIFO or other special file is
refused without blocking. VFS reads (SPC-0140), the workspace writer,
bootstrap archive readers, extension source and configuration readers
(SPC-0150, SPC-0350) and the model and configuration readers use this
boundary, and so do the commands' own files: the formatter rewrites a
source through one write handle and truncates it only after the type
check, an `--overlay` input is read through one read handle, and a
`check --output` report or `run --diff` file is published by creating,
writing and renaming its temporary file relative to one opened parent
directory. The names of overlay and script transaction targets are
resolved under the workspace root; the VFS and the writer authorize what
they then open. The worker operates on daemon-side paths and uses native
filesystem watching. Its workspace state cannot be reused by an
attachment with different grants. Confined calls accept analysis
(`check`, `run`, `eval`, `mcp`, `lsp`), formatter (`fmt`), fix (`fix`),
and query requests. They read the project model produced in the client's
container, skip automatic build sync, and treat the workspace as
untrusted for build and extension execution. For `fix`, the daemon
translates `--project-dir` and the path portion of `<target>` under the
attached workspace root, runs without automatic sync, permits preview,
`--apply`, `--restore`, and `--discard` within that root, and refuses
paths outside the root as well as internal stop-injection flags.
Explicit `sync`, `trust`, internal session probes, `check --base`,
`check --changed-since`, `check --staged`, and `fmt --changed-since`
(which invoke Git) are refused. Formatter project and configuration
discovery stop at the attached workspace root. Unconfined addressed
calls retain the existing host environment and launch rules.

Navigation path-qualified targets are resolved relative to the attached
root, with client absolute paths mapped and checked against the
workspace boundary. The CLI keeps workspace-relative paths relative to
the attached root, and translates absolute daemon paths in diagnostic,
navigation, edit and log output, including colored messages and paths
adjacent to sentence punctuation. A path of a Windows daemon is
translated in each spelling (`vlie_core::RootSpelling`): with either
separator between any two parts, with or without its verbatim prefix, in
any letter case, and with backslashes doubled as in a JSON string. A
mapped directory may be a whole drive or share. The client's root and
the rest of the path are joined by one separator. A POSIX client gets
`/` throughout the path, because a backslash is part of a name there. A
Windows client keeps the separators of the output. Structured JSON
records, SARIF documents, and GitLab Code Quality arrays retain source
text and edit replacement text verbatim, including the compact JSON
lines of SARIF and GitLab watches. The CLI stream keeps an incremental
record boundary across chunks, including nested JSON values and quoted
strings. It translates and forwards complete newline-terminated records
as they arrive. An unfinished final record is translated at EOF. Records
are limited to 64 MiB including their line terminator. Output files
written by `check` carry the client's paths too. A confined worker
translates the `--baseline` path and reads the report through the handle
boundary. Baseline matching uses the same client-side path and message
spelling as JSON output. An output report is published atomically
relative to its authorized parent directory. For LSP the daemon
assembles complete messages with the framing, the limits and the
envelope check of every language server session
([SPC-0260](SPC-0260-lsp-server.md)), even when an IPC chunk ends inside
a header or body. The framing cursor scans each header delimiter
candidate once, retains the decoded length until its body is complete,
and compacts the unread suffix once per input chunk. An invalid message
of the client isn't passed on. The client gets the answer a direct
session gives, between two messages of the server, and if the message is
a response, the server gets an error for its request. An error report
with ID `null` that can't be decoded is dropped. An invalid message of
the server is reported in the daemon log, and if it is a response, the
client gets `InternalError` for its request. Broken framing on either
side ends the session with an error. The translator maps file URIs,
including case variants of the file scheme, in both message values and
URI-keyed maps such as workspace edit changes and diagnostic related
documents, and recomputes the frame length. Known URI fields and
URI-keyed maps reject malformed file URIs. Elsewhere, absolute
URI-shaped strings can name paths, including in extension payloads,
while text fields, opaque identifiers and annotation keys retain their
content. A structured inlay label still translates the URI of its
location. Legacy initialization `rootPath` is mapped. The scoped
transport uses the connection to monitor the client and clears
`initialize.processId`, because a container's process ID belongs to its
own process namespace. A malformed or unauthorized path terminates the
confined LSP session with an error. Virtual `vlie-lib:` URIs retain
their library document identity. A confined client without
`workspace.textDocumentContent` receives no library cache location.

## Idle exit

The daemon exits once no client has been connected for the idle time
(`REQ-0763`). The time runs from the end of the last connection that
completed the handshake, or from the daemon's start. A connection that
ends before the handshake, such as an endpoint probe, doesn't extend it.
An open connection holds the exit off for as long as it lasts.

The idle time is resolved through the shared user configuration
(`SPC-0770`), with environment overrides and a default of 600 seconds.
Zero ends the daemon with its last client. The daemon reads the
effective timeout and log level when it starts.

To exit, the daemon tries the startup lock without waiting. When another
process holds it, a client may be about to connect, and the daemon tries
again after a second. Under the lock it looks for a connection that has
already been made, writes the parsed stubs that wait for the stub cache,
and looks again. A connection found either time is served and ends the
attempt. Otherwise the daemon stops listening, removes its socket unless
another daemon's is in its place, and exits `0`. A client that connects
after the last look finds the endpoint unserved, waits for the lock, and
starts a daemon.

## Memory

The daemon keeps its resident memory within a budget by degrading idle
command sessions. The budget, in MiB, is the first of:

1. `VLIE_DAEMON_MAX_MEMORY_MB` in the daemon's environment.
2. `max_memory_mb` in the `[daemon]` table of the user configuration.
3. Half of the machine's physical memory.

`0` turns the budget off. The daemon reads both values once, when it
starts. A variable that isn't a whole number is logged and ignored, and
an empty one says nothing. For each session the daemon keeps an estimate
of its memory, Salsa's lower bound of the retained memo bytes, taken
between calls.

Every five seconds the daemon requests memory reclamation on the
background lane. It orders the sessions by when each was last used and
takes the least recently used first. It skips a root whose admission or
session lock is held, and a session that a call used after the daemon
ordered them. Reclamation purges the worker's heap as it frees memory
and requests a purge on all fixed workers after freeing session or stub
memo state. A command session goes through these states:

- **Swept**, five minutes after its last call, or over the budget. Every
  bounded query drops to one memo, the database is swept, the capacities
  return, and the free pages are purged, as in a language server's soft
  flush ([SPC-0260](SPC-0260-lsp-server.md)).
- **Hibernated**, ten minutes after its last call, or over the budget
  once the sweeps weren't enough. The session drops its database and its
  source watcher. It keeps its root and what it recorded of the project
  model and configuration. Its next call is a cold load from disk, the
  workspace store and the stub cache, and answers as any first call. A
  cold reload releases the previous database, watcher, archive stamps,
  and interner retention before attempting to bootstrap the replacement,
  including when loading fails.

The decoded stubs of a library archive that nothing has read for fifteen
minutes leave the stub memo. Over the budget the daemon sweeps the
sessions one at a time until resident memory is within it, then
hibernates them one at a time. If memory is still past the budget, no
session holds a database, no batch work is admitted and no language
server session is connected, every archive leaves the memo
([SPC-0170](SPC-0170-stub-disk-cache-and-reparse.md)).

A language server workspace with attached clients is never hibernated.
When the sweeps aren't enough, the daemon asks each workspace actor to
flush its memos, once until resident memory is within the budget again.
The actor admits the flush on its serialized writer using a background
permit. While it has yet to join, work of its own would be cancelled, or
the background lane is full, the request stays pending. The daemon
repeats pending requests after releasing its reclamation permit while
the budget is exceeded.

### Memory pressure

On Linux and macOS, a warning of memory pressure from the operating
system ends the daemon (`REQ-0765`). With no client connected, it exits
as when idle. Otherwise it serves what is connected to its end, and
exits at the first moment no client is connected. Until then it
hibernates every session no call holds. A call that arrives meanwhile is
served.

- **Linux.** The daemon reads the `some` stall total of
  `/proc/pressure/memory` every two seconds. A tenth of the time since
  the last reading spent stalled is a warning. A kernel without pressure
  stall information gives none. `VLIE_DAEMON_PRESSURE_FILE` in the
  daemon's environment names another file of that format. Each sample is
  read from a regular file and limited to 4 KiB. Unreadable, malformed
  and oversized samples are ignored, and opening an override does not
  wait for a FIFO writer.
- **macOS.** A `DISPATCH_SOURCE_TYPE_MEMORYPRESSURE` source reports the
  warning and critical levels.
- **Windows.** The budget applies, and no warning is watched.

## Calls

One connection carries one call. The client sends a request whose method
is `command`, `lsp`, or `lsp-reconnect` and whose payload
(`vlie::daemon::Call`) holds a unique correlation identifier
(`RequestId`), the client's process ID, the path of the engine beside
the client, the arguments after the program name, the declared path
mappings, the working directory, the environment without
`VLIE_DAEMON_TOKEN`, the umask on Unix, whether standard output is a
terminal, whether standard error is a terminal, and whether standard
output and standard error are the same file. Arguments, paths, and
variables needn't be Unicode. A string that is Unicode travels as text,
which either kind of platform reads; one that isn't keeps its platform's
bytes or code units.

- **Output.** The daemon sends standard output and standard error as
  stream chunks of at most 64 KiB and the client writes each as it
  arrives. Four of them wait for the connection, and sixteen for the
  client's own output. The LSP bridge buffers complete stdout messages
  before writing them to its editor. When the client's two streams are
  one file, as after `2>&1`, the call writes both into one stream, so
  its lines keep their order. A confined LSP session retains separate
  streams for message framing. A client that stops reading stops the
  call, as a full pipe does. Shared command workers install a
  thread-local stdout writer for the duration of a call; dropping its
  scope restores the previous writer on that thread. If reading a call's
  output fails, the daemon reports the stream error and the call fails
  with exit `2` (`1` for `lsp`).
- **Input.** The client reads its standard input only for
  `check --stdin`, `fmt --stdin`, `mcp`, and `lsp`, so input that
  belongs to a surrounding script stays there. For any other command it
  sends the end of the stream at once. The client reads nothing until
  the call has started. The daemon says so with a progress message that
  grants the client eight input chunks, and grants one more for each
  chunk the call took. A call that never started therefore leaves the
  client's input whole for the run without the daemon, and the daemon
  always reads the connection, so an interrupt or a lost client reaches
  it while the call reads nothing. Input goes on while the client is
  behind with its output: the grants it is owed wait and are sent as one
  when there is room. Both the finite relay and editor bridge reject
  zero credits or a grant that would exceed eight outstanding chunks,
  including arithmetic overflow. An invalid initial grant starts no
  editor input.
- **End.** The response (`vlie::daemon::Outcome`) is the call's exit
  code, the signal that ended it, the reason it never started, a root
  policy refusal, or a request to reconnect an editor during a daemon
  drain. A policy refusal is final and never triggers standalone
  fallback or reconnect. Every step of a start that can fail comes
  before the call's process or thread exists, so an unstarted outcome
  means that nothing ran. The client exits with that code, or ends
  itself by that signal. The daemon sends the response once the call's
  output has ended, or has been silent for a second after the call
  ended, because a process the call left behind can hold the stream
  open.
- **Interrupts.** Ctrl+C in the client sends a cancellation, which
  interrupts the call. Its end then reaches the client as any other:
  `check --watch` exits `0`, and other commands end by `SIGINT` on Unix
  and with `STATUS_CONTROL_C_EXIT` on Windows. On Windows the client and
  worker terminate even while a synchronous standard input read is
  pending. A second Ctrl+C ends the client at once, and so do five
  seconds without an end, except for a watch.
- **A lost client.** When the connection ends, the daemon signals the
  in-process call to stop or sends the worker `SIGTERM`, or an interrupt
  on Windows, and kills the worker after five seconds.
- **A closed output stream.** On Unix the client ends by `SIGPIPE` when
  standard output or standard error is closed, as a process that leaves
  the signal alone does. MCP instead reports a closed standard output as
  a transport failure and exits `2`. Any other failed write to standard
  output is reported, and the client exits `2`, or `1` for `lsp`. Any
  other failed write to standard error is dropped, except by a watch,
  which it ends as well.

### Commands

`DaemonHost` owns the session map, the content-addressed interner, and
the root-removal watcher (`RootWatcher`). A finite `check`,
`bench query`, `def`, `type-def`, `impls`, `refs`, `hierarchy`,
`symbols`, `outline`, `hover` or `type-at` whose launch matches the
daemon takes a session for its canonical root. When a trusted workspace
has a build descriptor and no model, or a stale model and a selectable
build tool, `vlied` first tries in-process build-fingerprint template
reuse (`vlie_sync_dispatch::sync::try_reuse_template`); a template hit
materializes `.vlie/project.json` without running Maven or Gradle and
proceeds in-process, while a miss delegates to a worker sync process for
that worktree alone (`REQ-6223`). `needs_automatic_sync` uses the
project crate's build-tool selection rule. A stale model without a
selectable build tool retains the in-process session and its stale
diagnostic.

When a worktree loads into a `(TenantId, RepoGroupId)` partition that
already has a warm sibling, it attaches via
`vlie_workspace::attach_sibling_workspace`: it computes the delta with
`worktree_delta_detailed`, populates its VFS and `SourceFile` inputs
from the interner for unchanged files (`Arc<str>`, `Arc<ItemTree>`,
`Arc<WordFilter>`), reads and parses only files in the delta, and skips
redundant store probes and wave sweeps for already-interned files. Each
worktree keeps its own `VlieDatabase`, source watcher, open-buffer
overlays, and generated-source directories; an edit in one worktree
never revises a sibling. Each loaded session publishes a disk-only
`SiblingBase` snapshot (excluding overlays) on its slot and refreshes it
after disk updates.

`RootWatcher` watches each active root's parent directory
non-recursively via `NativeWatcher::watch_children`. The registry groups
roots by parent, registering each parent once and unwatching it when its
last root leaves. The receiver checks the event path if it is a root and
any roots directly below that path. An unrelated parent requires no root
scan. Backend errors report the affected parent directories while a
dropped channel event triggers a scan of all retained roots. Receiver-
thread filtering keeps the notify callback independent of registration
locks. Periodic reclaim and inspection also check root existence. Those
checks use a snapshot of the retained slots and release the registry
lock before filesystem access. Watcher event snapshots carry the
observed slot's registration identity. Teardown checks that the observed
slot still owns its registry entry, and unregistration removes only that
identity. Registration checks the current slot while holding the watcher
backend lock, so delayed work about an earlier slot preserves its
replacement and the replacement's watch. When a worktree's root
directory disappears (for example after `git worktree remove`), the
daemon acquires the session via `try_lock` (deferring teardown to a
later pass while a call still holds the session lock), removes its slot
when no editor is attached, releases the session and sibling snapshot,
prunes zero-reference entries from the interner partition, purges free
allocator pages, and unwatches the removed root. Slot removal precedes
session reclamation so inspection cannot list a reclaimed worktree as
busy.

Attaching editor folders resolves each missing root's repository group
once outside the registry lock, including roots retired during group
resolution. The registry stays locked from slot selection through
publication of editor associations.

The call takes the root's asynchronous admission lock before taking a
batch permit and handing work to the daemon's shared analysis scheduler.
Calls for distinct roots have separate Salsa revisions and may run
concurrently when batch permits are available. They queue for batch
admission when the lane is full. When the root has attached editors,
their workspace actor owns a single writable database. The command
submits admission and refresh turns through a live endpoint. It verifies
filesystem and bootstrap inputs off the writer. Checks and queries also
read the command's configuration there. The writer applies the verified
refresh only if its revision still matches, compares the caller's
configuration with the editor's refreshed configuration and trust, then
admits a snapshot. A source read or discovery failure reports the
affected path and fails the call. If indexing failed, the endpoint
closed, or the configuration or trust decision differs, the command uses
a disk session and reports disk provenance for divergent editor buffers.
Both sides read the per-user trust list from the same directory. An
editor that sets its own trust policy can decide differently from it.
The configurations are the same when their settings are equal and come
from the same folder, whatever path names it: an editor may open the
root through a symbolic link, and on Windows it names the root without
the verbatim prefix of the canonical path. The same holds between
`--config` and the configuration of the root (`REQ-6222`). Where the
configuration lies above two links to one root and its path globs tell
them apart, an editor on one link doesn't serve a command on the other.
A command searches for the configuration upward from the root as its
caller names it, on a disk session too. `vlie check --fix` always
analyzes and modifies saved disk files on a disk session, reports
`text_source=disk` provenance for unsaved editor buffers under the
workspace root, and runs its fixpoint on an independent `AnalysisDraft`.
The retained database and content hashes remain at the saved revision
until committed disk edits are observed. Dry-run, error, cancellation,
and unwind discard the draft. Navigation fallback loads are temporary
and do not retain a duplicate workspace while the editor is attached. A
stale bootstrap is reloaded before a shared revision becomes available.
The analysis worker releases the writer between turns and checks
snapshots in waves. The writer sweeps between waves after outstanding
snapshots finish. That sweep changes no input and keeps the revision, so
a background usage collection that holds no snapshot meanwhile goes on
(`SPC-0260`). A changed revision causes the command to retry. A semantic
gate or staged read validates the revision and analyzes a private
`AnalysisDraft` (`SPC-0350`). Commands that read the same workspace keep
their snapshots and run once unless the actual workspace revision
changes. Disk or severity overrides also use independent Salsa storage,
leaving the editor's inputs, memos, and revision unchanged (`SPC-0110`).
The agent hook uses a finite disk check in the retained session or a
daemon-launched worker and a private earlier-buffer check for dependent
diagnostic comparison. It requires a trusted workspace with a saved
model and skips automatic sync (`SPC-0750`). A check that needs a build
invocation, a watch, a CST dump, a process-wide instrumentation run, and
commands requiring a separate process use worker processes. Matching
`run` and `eval` calls first explore the script on the interactive lane.
A script that needs a semantic workspace acquires a batch permit. A
`commit` uses a compatible attached editor workspace when available,
otherwise it loads its own workspace with the attached buffers. Other
modes load their own workspace. The host validates a returned transform
against a draft of that workspace revision, then publishes the diff or
applies the physical transaction with the shared atomic writer as
`vlie run` requests (`SPC-0750`, `SPC-0350`). A relative diff
destination belongs to the caller's directory. Scripts that need
automatic external build synchronization use the worker process path. A
launch mismatch also uses a worker with the client's engine,
environment, directory and umask (`REQ-0768`). Resource limits and
scheduling priority are the daemon's. A sync passes its build tools the
allowed part of the environment of the process that runs it
(`SPC-0160`): the client's on the local transport, and the daemon's for
a call that arrives at an address.

A command-only session reuses valid Salsa inputs and memos until it is
hibernated or evicted, an editor attaches, or the daemon ends. Editor
attachment releases any idle retained command database. An admitted
command finishes under its existing lock. A disk fallback while attached
releases its temporary command database and watcher at the end of the
call. After the last editor detaches, the next finite call bootstraps
the command session. Before a warm call it verifies every known file
using the VFS scanner's stamp and decoded-content comparison and applies
validated disk changes. The scanner walks source names using the roots
and filters discovery recorded, checking omitted copies against their
recorded content identities. The session runs full discovery when
membership or content changes, reusing validated VFS hashes during copy
detection (`SPC-0140`, `REQ-0766`). A source or directory that cannot be
read for a reason other than confirmed absence marks the layout
incomplete. A finite check reports the path and exits `2`, and a later
call rediscovers the incomplete layout to pick up restored access.
Changes to the project model, source-root location, captured compilation
record, configuration path or applied workspace settings, trust,
classpath content fingerprints, or extension lock invalidate the
bootstrap. Calls that name the root or its configuration by different
paths share the warm session when the settings apply to the same files
(`SPC-0150`). Ignored workspace daemon table edits leave the bootstrap
warm, and each check reports the current warning. Classpath fingerprints
include directories of classes, archives (even replacements with equal
size and modification time), processor paths, captured generated
classes, and missing entries that may arrive later. The session keeps
the fingerprints the bootstrap used before reading class metadata.
Processor, patch, generated-class, and refused archive fingerprints are
rechecked through the authorized reader. `--jobs` sets each call's
batch-lane share ceiling and memo capacities, and `--min-severity`
updates the diagnostics configuration input. Neither discards the
session. The extension loader checks trust before each warm call,
rereads permitted manifests, entry scripts and their configuration
files, and updates only changed inputs (`REQ-0664`, `REQ-0792`,
`SPC-0330`). The native watcher can drop events or fail to start without
invalidating the synchronous freshness check.

The command-only call boundary catches unwinds under the session lock,
discards the affected workspace's state and reports exit `2` for an
internal failure. An interrupted call waiting for the root's lock stops
waiting without altering the running session. An active check has its
own stop flag and Salsa cancellation tokens for its bootstrap database,
cloned worker handles, and any database rebuilt between analysis waves.
Bootstrap and analysis check for interruption between units of work. The
boundary discards the interrupted session before releasing its lock and
reports the interrupt to the client. The next call to a discarded root
bootstraps it afresh. Other sessions continue using their own inputs and
revision counters. A finite call attached to the editor cancels its own
snapshot handles. Temporary disk and severity inputs belong to
independent storage, which the call releases on success, failure,
cancellation, or unwind.

The daemon passes a worker the client's umask (`--client-umask`),
whether its standard output is a terminal (`--client-terminal`), whether
its standard error is a terminal (`--client-stderr-terminal`), its own
process ID (`--daemon-process`), and the call's correlation identifier
(`--request-id`). A worker on Unix leads a process group of its own, so
an interrupt also reaches the build tools it runs. It looks for its
daemon twice a second and ends that group once the daemon is gone. On
Windows a worker has a console of its own without a window, which the
build tools it runs share. It hears of an interrupt through an event it
inherits and repeats it as Ctrl+C on that console, so it reaches those
tools too. A process that is still starting misses a Ctrl+C, so the
worker presses it again for each process that joins the console, until
the others have ended or three seconds have passed. It ends with the
daemon's process, after the same Ctrl+C.

### Language server sessions

`vlie lsp` relays complete LSP messages through the call's streams. The
bridge reads only the JSON-RPC envelope of messages it does not mirror
and preserves their payload bytes even when nested deeply. It rewrites
connection-local server request IDs and their responses. It splits and
checks both streams as a direct session does its own
([SPC-0260](SPC-0260-lsp-server.md)), with the same limits, scanning
each delimiter candidate once, retaining the decoded body length across
chunks and compacting consumed bytes after taking the available frames.
It answers an invalid message of the editor with what a direct session
answers, and fails the server's request that an invalid response names.
It logs an invalid message of the server and fails the editor's request
that it names with `InternalError`. When the editor breaks the framing,
the bridge names the reason on standard error, ends the server's input
and exits `1`. When the server does, the connection counts as lost,
unless the server has ended as the editor asked it to.

An editor that sends but doesn't read is held back at every step. The
bridge passes messages both ways, a cancellation among them, until 16
MiB of output wait for the editor, or more by one message. It then takes
nothing more from the daemon, whose server holds its output within its
own limits, and the editor's input stops with the last chunk granted.
The bridge's own answers to invalid messages count apart from that
output, and the input also stops while 64 KiB of them wait. During a
replay the bridge reads ahead up to 16 MiB of input. Every request gets
one answer: when the connection is lost, the editor gets what waited for
it, and then `ContentModified` for each request without an answer.

The bridge indexes active server requests by both the original and the
external JSON-RPC ID. A response or refusal retires both identities.
Reconnection retires the previous call's entire request index.

The bridge owns the editor connection and mirrors the initialize
parameters, initialized notification, latest trace level, workspace
folder changes in editor order (indexed by URI for additions, removals
and replay, with one membership lookup per initial folder URI), latest
configuration notification and configuration response, and open Java and
Kotlin documents with their latest text, language and version.
Incremental changes use the negotiated position encoding, applying each
change to the result of the preceding one. The bridge and server ignore
changes whose document version does not increase, so replay preserves
the last accepted text. Closing a document removes its mirror; a
subsequent open records the new version. A message that can't be decoded
changes nothing in the mirror, because the server refuses it.
Initialization parameters must be a JSON object. Malformed parameters
cannot replace the replay state. After a refused `initialize`, the
bridge mirrors the next one.

When the daemon connection ends after initialization, the bridge answers
outstanding editor requests with `ContentModified` and discards late
responses from the old daemon. It cancels outstanding server requests,
retires dynamic registrations and ends work-done progress from the lost
connection. Active editor request IDs and progress tokens are indexed by
their JSON values and retired in activation order, including each
occurrence of a repeated in-flight request ID. It finds or starts a
matching daemon under the normal startup lock, waiting for a draining
daemon to finish its admitted finite calls. It replays `initialize` and
consumes its response, then replays `initialized`, workspace folder
changes, configuration, and one `didOpen` per open document.
Configuration requests for the same items can use the mirrored
configuration response until the configuration or folders change. The
bridge holds editor traffic during replay and sends diagnostic, semantic
token and inlay hint refresh requests for the capabilities the editor
declares after the replacement processes the replay. A normal editor
shutdown or exit ends the bridge. Lost editor input or the exit of the
process named by `initialize.processId` ends the bridge with code `1`
within five seconds, including while connecting, draining or replaying.
The bridge logs once when waiting for a drain and logs actual reconnect
attempts to stderr. It exits `1` after three failed reconnects within a
rolling minute. A reconnect fails if replay fails, also for an invalid
response of the replacement, or the replacement connection is lost
within one minute of completing replay. A replacement that stays live
for a full minute ends the recovery. This recovery is the local daemon's
alone: a session with a daemon at an address ends when that connection
does, because the client starts no daemon. Exhaustion reports the
daemon's log path. The replacement daemon counts admitted reconnect
calls in its status and logs them.

The daemon serves a compatible unconfined session itself with
`vlie_lsp::serve_scoped`: a connection-local protocol state on the
daemon's shared transport runtime. Attached connections on a canonical
root submit handler turns to one workspace actor on an analysis-sized
stack (`vlie_runtime::depth::stack_size`). Each turn carries the
caller's scheduler, background admission, logging context, and session
task lifetime. A folder has one writer. A connection whose folders, with
those it already has, are served by two writers is refused them, because
two workspaces can't be merged while they serve: `initialize` fails with
`RequestFailed` and names the folders, and a
`workspace/didChangeWorkspaceFolders` that adds them shows a warning and
leaves the connection with the folders it had. Standalone LSP uses the
same actor with a private workspace and analysis pool. Unconfined
sessions in the daemon share its fixed analysis workers, their library
archive memos keyed by content, and the content-addressed interner
across sibling worktrees in the same `(TenantId, RepoGroupId)` partition
via `WorkspaceActor::hosted_with_sharing`. An editor workspace indexes
on its disk job through `prepare_sibling_attach_with_progress`
(reporting `Indexing: N/M files` progress), installs through
`apply_prepared_attach`, publishes a disk-only `SiblingBase` (and its
indexed file count and attach delta) in editor-owned slot fields that
remain intact across finite checks and additional attached editors,
refreshes that base after post-bootstrap disk updates without exposing
open-buffer overlays, and releases its interner references on reload or
shutdown. The memory `vlie/metrics` reports is that of the process that
serves the language server. The actor owns the database, indexing,
watcher state, and usage collector. Each connection owns its document
versions and buffers. When several editors hold a file, the latest
changed divergent buffer is selected, preferring divergent text over
text matching disk. Closing one connection releases its buffers and
retains the remaining editors' buffers. When its watching connection
departs, the actor advances watch coverage and rehomes watching and
indexing on a surviving connection (`SPC-0266`). The first connection
joining a retained workspace with no attached editors also reindexes and
establishes watch coverage. Both rehome paths bind the memory relief
link and start the idle reclamation ticker on the new transport. The
actor publishes the open buffer versions, texts, protocol coordinates,
and owning connection's client alongside a finite command snapshot.
Those owned records let a commit send requests outside the workspace
turn, so the editor can publish `didChange` while the command awaits an
answer. Daemon-hosted `run`, `eval`, and `vlie_eval` commits send one
versioned `workspace/applyEdit` to each affected version-capable
attached connection after preflighting the disk part. The atomic disk
writer writes remaining files after the editor requests succeed. A
rejection or bounded timeout names the session and prevents disk writes.
A later writer failure reverses accepted editor edits using the versions
published after application. The complete split-commit and refusal
contract is in SPC-0350.

A writer on disk asks which of its files hold unsaved editor changes
with the `UnsavedOverlays` control request (`REQ-0650`, `SPC-0350`). The
request names absolute paths and no workspace, and any local client of
the daemon may send it. The reply lists each of those paths that a
connection's buffer holds with text that differs from disk, with a
description of the session: the editor's `clientInfo` name, its process
ID, and its folders. The daemon asks every session it serves, with or
without folders. Endpoints attached to the same in-process workspace
writer share one overlay lookup in registration order. The requested
paths are indexed by canonical identity once for all in-process writers,
and replies retain the first requested spelling of each path and each
holding session. An inspection holds an owned reference to the published
buffer snapshot and releases its lock before reading disk. It reads a
physical file's saved text once, comparing every connection's buffer to
that same decoded hash. Unreadable or undecodable disk text cannot
establish that a buffer is saved. A connection's buffers go when it
closes, so a lost language server leaves nothing behind.

A language server that runs in a worker holds its own buffers. Before it
reads the editor's first message, it opens a connection to its daemon
and sends `EditorSession`. The daemon acknowledges with an empty
progress message, then asks over that connection, one progress message
for each query and one for each answer, numbered. The registration ends
with the connection. A worker query has ten seconds in total to send the
request and receive its answer. A query or answer that can't be sent or
read fails with an error. A probe of a broken connection also has a
bounded send deadline. A missed probe tick delays the next probe and
avoids a burst. A timed-out query or probe retains the session
registration because the worker may still hold unsaved buffers. After a
protocol error on the connection, every query fails until the worker is
gone. Only a disconnect counts as a session that left. A stopping daemon
takes no new registration and drops the ones it has ten seconds later,
after it has ended its workers. A worker that can't register logs a
warning and serves its editor unregistered.

A finite check uses selected overlays by default. With `--disk`, the
editor's workspace owner prepares an independent revision containing
saved text for diverging buffers, including all compilation views. Its
own inputs remain unchanged. The answer records text provenance even
when the check finds no diagnostics in a diverging file (`SPC-0760`,
`REQ-0767`). Worker-run checks and watch batches query the parent daemon
for divergent paths and report disk provenance. A worker that cannot
obtain this provenance reports an error.

A finite check with `--overlay` loads a private disk-based workspace
snapshot and applies the proposed text to that snapshot. Calls using
standard input go through a worker. Proposed text never enters the
retained command or editor workspace. Provenance identifies each
proposed path as `overlay` and each other divergent editor path under
the root as `disk`. A retained command reads those paths from its
attached editor, and a worker obtains them from its parent daemon
(`SPC-0750`, `SPC-0760`).

The daemon serves a session itself only when its own process is what
`vlied --oneshot` would be for that client (`REQ-0768`): the same engine
file, unchanged since the daemon started, the same umask, and the same
environment. Every variable counts, because an extension's configuration
can name any. The daemon isn't in the client's working directory, so a
session whose environment leads there also runs elsewhere: one with a
relative or empty entry in `PATH`, or a relative path in
`GRADLE_USER_HOME`, `HOME`, `JAVA_HOME`, `KOTLIN_HOME`, `KOTLIN_STDLIB`,
`TEMP`, `TMP`, `TMPDIR`, `USERPROFILE`, or `XDG_CONFIG_HOME`. A language
server session with a mismatched launch runs in a worker, using the same
launch rules as finite commands.

A session's log lines go to its own client's standard error, and its
events reach no other session
([SPC-0264](SPC-0264-lsp-window-trace-and-telemetry.md)). A mistake in
the environment, such as a log filter that doesn't parse, is reported to
every client that has it, whether its session starts the daemon or finds
it running. An interrupt or a lost client drops the session where it
stands. Its end cancels its progress and the queries it left running,
hands its parsed stubs to the stub cache, and returns free memory to the
operating system. Other sessions go on.

### MCP sessions

The daemon serves an `mcp` session in its own process under the same
launch rules (`crates/app/vlied/src/daemon/mcp.rs`). A session whose
launch doesn't match the daemon's, one that asks for verbose or JSON
logs, and one whose root isn't a directory run in a worker. The worker
asks the daemon for the unsaved editor buffers below the root and loads
the workspace for each call. A confined attachment also runs in a
private worker. The root is translated and authorized at attachment. The
session serves discovery, API resources, built-in scripts and inline
`vlie_eval` in `read_only` and `dry_run` modes. Calls use the saved
files and existing project model with no build sync or editor buffers.
The host resolves source paths, path-qualified declaration targets,
staged edits and proposed overlay paths in client coordinates, checking
that they stay within its workspace. Declaration targets in
`tx.rename_symbol`, `tx.change_signature`, and `tx.add_parameter` use
the same path policy as `workspace.find` and `arg.target`. Workspace
globs use relative paths. Results, diagnostic messages and script print
output carry the client's paths. `base` and `commit` receive individual
tool errors; untrusted workspace extensions are unavailable. The session
remains open after a refused call.

Each in-process session has a thread that reads its input and one
configured with the analysis stack size
(`vlie_runtime::depth::stack_size`) that evaluates its calls, so a
script occupies none of the shared analysis workers. Requested modern
script print output passes to the calling client's stderr through an
interruptible stream separate from protocol stdout and daemon
operational logging. During server shutdown both streams can drain until
a shared one-second deadline, while an interrupted session stops
immediately. A call resolves its root's slot anew and reads one of these
states:

- **An attached editor's workspace.** The call takes a snapshot through
  the endpoint as a finite check does, without the root's admission
  lock, and retries while the editor changes the revision. An edit
  during the run cancels it, including during a private overlay check
  started by `workspace.diagnostics(overlays = [...])`. A read-only
  (`read_only`) script then starts again on an independent copy of the
  new revision, which later edits don't cancel. A staging run (`dry_run`
  or `commit`) ends with status `conflict`. A query of the run that
  waited for another thread's query, which the edit cancelled, counts as
  cancelled by the edit too. Each staged read and semantic gate
  validates the workspace revision and reads a private draft of the
  proposed source state, or reads a draft built from the copy the script
  read (`SPC-0350`). A change of the workspace before validation
  restarts a read-only run or returned transform on a copy. A staging
  run ends with `conflict`. Draft analysis by another script leaves this
  script's read handles and revision valid.
- **The retained command session**, when no editor serves the root. The
  call takes the root's admission lock, brings the session up to date
  with the disk as a check does, and holds it until the script ends, so
  sessions and commands on one root take turns and share one warm
  database (`REQ-0760`). The script reads the state the call began with,
  and the next call sees what changed on disk meanwhile (`REQ-0766`).
  Staged reads and the semantic gate reuse isolated drafts of matching
  proposed inputs, leaving the session's warm database and texts intact.
- **A state loaded apart**, when the editor's workspace can't serve the
  call: it is still indexing, its indexing failed, its configuration or
  trust decision differs, or it has other folders, whose files the
  script would see too. An editor with other folders is refused before
  its workspace is refreshed or copied, so its requests go on. The call
  loads the root under the admission lock, applies the editor's unsaved
  buffers unless `disk` is set, and keeps nothing of it.

A call that needs the build tool runs the sync in a worker of its own,
`sync --if-stale`, with the client's launch. Cancelling the call or
losing the client interrupts that worker's process group, so the build
tool and what it started end too. The call reads the worker's standard
error while it runs. After the worker ends, the read stops at one second
of silence and after five seconds at most, because a build tool's own
daemon can hold the stream open.

A cancelled wait for the admission lock leaves the queue. A cancelled
load discards the root's session, and a cancelled script or gate leaves
it warm (`REQ-0788`). A script cancelled while its gate waits for the
editor's revision admission leaves the queue without waiting for the
turn. A panic discards the session it happened in, and the call answers
with an error; the MCP session goes on. An interrupt or a stopping
daemon ends the session's streams, which cancels its calls. The daemon
logs at `debug` which state a script reads when it starts, on a copy
after an edit too, and whether a retained session was warm.

### Shared analysis scheduler

`DaemonHost` owns one `vlie_runtime::scheduler::Scheduler` for the
process. At startup it reads the machine's available parallelism `J` and
creates `max(4, 2 * J)` Rayon analysis workers with the analysis stack
size. The worker count is independent of every session's configuration
and of the number of sessions. The daemon's Tokio runtime carries
streams, timers, asynchronous permit waits and every session's detached
tasks. The scheduler carries the caller's context onto shared workers.

- Interactive work (completion, hover, definition and short script
  exploration) submits directly to the shared pool without a permit.
- A `vlie_eval` call belongs to the interactive lane and waits for no
  permit. Its coordinator is its session's own thread, because a script
  can run until its deadline. A diagnostics sweep it asks for takes the
  additional batch permits that are free, as a check's driver pass does,
  and otherwise runs on that thread. Its semantic gate does the same,
  with the workspace owner's thread as the coordinator when admitting a
  draft of an editor's workspace.
- Batch work (finite checks and scripts of `run` and `eval`) acquires
  one of `J` batch permits before dispatch. A check's coordinator counts
  toward the call's jobs limit. Parallel driver passes take available
  additional permits without waiting, up to that limit less the
  coordinator. The coordinator participates in the pass, which runs
  serially when no additional permit is available.
- Background requests, indexing, classpath prefetch, diagnostic batches,
  eviction and compaction share `max(1, min(J - 1, 8))` background
  permits. The LSP snapshot rules and diagnostic-worker reserve are in
  `SPC-0260`. Optional prefetch skips additional workers when no permit
  is available. A synchronous prefetch join on a scheduler worker can
  claim that prefetch's admitted workers before they start and drain its
  queue even when the rest of the pool is occupied. No other session's
  work runs inline during the join.

The sum of batch and background permits is smaller than the worker
count, reserving capacity for interactive work across all workspaces.
Permits wait asynchronously before worker dispatch and remain held until
work exits, including cancellation or unwind. An unwind goes to the
caller as the work's result. One from dropping a result or a panic
payload that no caller waits for ends in the worker. Checks acquire the
root lock before the batch permit. Eviction and GC acquire each root
lock asynchronously before its background permit, with GC admitting one
root at a time. Calls waiting for admission hold neither a worker nor a
cloned database snapshot. Session tasks are canceled when their session
ends, and queued or active work releases its resources on exit. Batch
and background workers deliver their results and then return free
allocator pages when their work finishes; interactive workers skip
per-call allocator purges so latency-sensitive requests do not wait on
allocator sweeps, and deferred idle-tick purges after periodic edit
sweeps, idle sweeps and flushes, and daemon reclamation purge worker
heaps instead.

## Administration

The authenticated local channel accepts a `daemon` request with a typed
control payload and a single response. The host reports process ID,
uptime, RSS, decoded stub memo entry count, connected client count,
admitted editor reconnect count since startup (`reconnects` in JSON),
workspace sessions, and the path of its log. To a worker it started it
also reports the unsaved editor buffers below an absolute root, each a
path and the text of the buffer the shared workspace selects, or an
error when they are over 7 MiB in all. A root without an attached editor
has none. Workers obtain buffer contents and provenance through
`crates/app/vlied-check/src/worker_client.rs`. Each retained command
session reports its canonical root, kind, whether the session lock is
held or the session is hibernated, its last measured file count, its
lower bound of retained memo bytes, its canonical repository group
identifier (`repo_group`), the count of interned entries shared across
sibling sessions in that group (`shared_entries`), and its per-worktree
attach delta size (`delta_files`, present when attached to a warm
sibling). A hibernated session has no file count or memo bytes. A failed
cold reload retires its previous watcher and settings and is not
reported as hibernated. An attached editor root reports kind LSP, an
active state, its indexed file count when known, its workspace actor's
last measured memo bytes, its `repo_group`, `shared_entries`, and
`delta_files`. Editors sharing an actor share its memory link and
receive one relief request per budget-pressure episode. Each canonical
root appears once, including when a finite command uses its editor
endpoint. Unmeasured metrics are unavailable. Inspection prunes sessions
whose roots have disappeared using `try_lock` and does not wait for an
active session lock.

Eviction and GC take each root's admission lock before acquiring a
background permit. Eviction clears the retained command state under its
session lock and removes the map entry when no editor is attached and no
other callers hold it. Queued command-only calls use the same slot and
bootstrap fresh state. GC first prunes sessions whose roots have
disappeared, sweeps the retained command databases under their session
locks, flushes pending stub cache writes, clears the process-wide
decoded stub memo, compacts open stores according to SPC-0175 and purges
free allocator pages. GC and eviction also request a heap purge on every
fixed analysis worker. A stop request ends open-ended LSP, MCP, and
watch calls and lets admitted finite calls finish. An established LSP
bridge receives a reconnect outcome from the drain and recovers its
editor session. During the drain the listener continues accepting,
answering administration requests and refusing new analysis calls with
an unstarted outcome. It asks a reconnecting editor to wait for the
drain using a reconnect outcome. If a connection closes before the first
progress message, the client treats the call as unstarted and uses the
standalone path. After calls drain, the daemon flushes the stub cache
while continuing to accept clients and closes the listener under the
startup lock when no calls remain. Foreground start binds under the
startup lock and keeps the engine attached with diagnostic logs on
stderr. Terminal interrupts request the same graceful shutdown. GC
attempts every open store, purges free memory, and reports any
maintenance failures.

`vlie daemon logs` reads the log itself and starts no daemon. It takes
the path from a running daemon, as the operating system spells it, and
otherwise the one a daemon started from its environment would write. It
prints the two rotated files and the current one, oldest first, and
`--lines N` keeps their last N lines. A nonzero tail visits generations
from newest to oldest and stops when the requested complete lines are
known. It reads them under a shared lock on `<log>.writers`, so no
rotation happens in between. `--follow` (`-f`) prints the last 10 lines,
or N, then looks every 100 ms for what was added. For `--lines 0` it
seeks to the newest file's end under the same lock and reads no history.
It knows the file it read last by its identity, and reads the rest of it
and every newer file, so records are lost only when more rotations
happen between two looks than files are kept. Without a log it says so
on standard error and exits `0`.

## Request tracing

Every forwarded call carries a validated ASCII `RequestId` generated by
the client (`REQ-0775`). The client logs the identifier at `debug` under
target `vlie::client`, the daemon logs it at `debug` under
`vlied::daemon` when starting and finishing the call (and at `warn` when
a call fails to start), and any worker process logs it at `debug` under
`vlied::worker` after receiving `--request-id` in its handoff.

Each accepted daemon connection registers a live request handle bound to
its own synthetic Chrome trace track (`tid`) so concurrent requests
never partially overlap on shared transport threads. Its outer
`daemon_request` span carries `request_id`, `method`, `session_kind`
(`check`, `script`, `lsp`, `mcp`, `worker`, or `control`), `workspace`
(the canonical root for in-process checks, scripts, and MCP sessions,
the resolved command path for workers, or the initialized roots for
in-process LSP sessions), `client` (the client process ID), `status`
(`ok`, `cancelled`, `failed`, `unstarted`, `closed`, or `in_progress`),
and optional `worker_pid`, `exit_code`, or `signal`. A `check` command
that completes with exit code `0` or `1` maps to `ok` (retaining
`exit_code`); exit `2` or higher maps to `failed`; interruption or
cancellation maps to `cancelled`. Child spans on the request's track
cover `handshake` (buffered until `request_id` is known so it carries
the identifier), `slot_wait`, `work`, and `write_reply`. In-process
workspace checks wait for the per-root slot and batch admission.
In-process scripts record a pair of wait and work spans for interactive
exploration and, when workspace analysis is needed, another pair for
batch admission and semantic evaluation. A cancelled wait ends with
`cancelled`. Workers, LSP sessions, and MCP sessions emit `work`
directly. Per-file analysis stage spans (`vlie_analysis::stage`) run on
their worker OS threads and carry `request_id` via
`vlie_lsp::logging::Scope` for in-process checks, scripts, MCP sessions
and LSP sessions, including sessions opened before recording began.

`vlie daemon trace --output <file> [--seconds N]` starts live Chrome
trace JSON (`{"traceEvents":[...]}`) recording on the running daemon
over `Control::Trace` without restarting the daemon or closing its
sessions. The daemon sends a `Progress` frame once recording is active
and keeps recording until `--seconds N` elapses, the user interrupts
with Ctrl+C (sending `Cancel`), the client disconnects, or the daemon
stops. Requests already in flight when recording starts have their start
timestamps clamped to the recording origin so `ts + dur` equals the real
end offset, and requests still open when recording stops are emitted cut
at the stop timestamp with `status = "in_progress"`. Stopping recording
locks the live request registry, each request state, and the active
recorder in that order before establishing the cutoff. A request that
finishes concurrently either emits its completed spans before that cut
or is captured in the snapshot at the cutoff. A background writer thread
fed by a bounded queue emits `ph: "X"` complete span events, `ph: "M"`
thread-name metadata events, and a `vlie_trace_dropped` metadata event
if any events were dropped under backpressure. Once recording stops, the
writer drains the event queue and appends the loss count directly to the
file. The writer flushes the closing array before replying
`ControlReply::Done`. The daemon rejects concurrent trace sessions.

Analysis-stage capture uses a per-layer `TraceFilter` whose
`max_level_hint()` returns `LevelFilter::OFF` and whose
`callsite_enabled()` returns `Interest::never()` while inactive.
Starting or stopping a trace toggles the active flag and rebuilds
`tracing`'s callsite interest cache, so a daemon that is not recording
pays nothing on the hot path. Daemon-target spans are excluded from the
finite-command stderr layer so finite commands keep their plain stderr
format at any log level. The trace writer admits only daemon lifecycle
spans and `vlie_analysis::stage` spans with an explicit allowlist of
field names (`request_id`, `method`, `session_kind`, `workspace`,
`client`, `status`, `worker_pid`, `exit_code`, `signal`, `stage`,
`query`, `file`, `function`), so no source text, environment values, CLI
arguments, or classpaths enter a trace file.

## Local transport

A local endpoint identifies one user and build. Its names hold
`<digest>`, the 128-bit XXH3 hash of the build ID in lowercase
hexadecimal, so the length and characters of an ID never reach a path,
and names stay distinct on case-insensitive systems. The handshake
compares the build ID itself. Neither the workspace path nor the
environment plays a part in endpoint selection, so a terminal, a remote
shell, and a service of one user reach the same daemon. The exception is
`VLIE_DAEMON_DIR`: a caller that sets it to the absolute path of an
existing directory gets a daemon of its own, whose run directory is
`vlie` in that directory.

- On Linux and macOS, the run directory holds the daemon's socket,
  `vlied-<digest>.sock`, and its lock. It is `/run/user/<uid>/vlie` on
  Linux when the system keeps `/run/user/<uid>` for the user, and
  `/tmp/vlie-<uid>` otherwise. The socket path must fit the platform's
  address field with room for its terminating NUL, and a longer one is
  an error. The run directory must be owned by the effective user with
  mode `0700` and cannot be a symbolic link. Its ancestors must be owned
  by root or the effective user. An ancestor writable by group or others
  must have the sticky bit set.
- On Windows, the address is `\\.\pipe\vlied-<sid>-<digest>`. The
  protected discretionary access control list grants access only to the
  user's SID. The first instance claims the pipe name exclusively. The
  pipe accepts local connections only. The run directory is `vlie\run`
  in the local application data directory of the user's profile, which
  `SHGetKnownFolderPath` names. It is created with a protected access
  control list that admits only the user. Before each use it must be a
  directory rather than a link, belong to the user, and grant access to
  nobody but the user, the system, and the administrators. With
  `VLIE_DAEMON_DIR`, the pipe's name also ends in a hash of that
  directory.
- Each side verifies the peer before exchanging frames. Unix uses kernel
  peer credentials to compare UIDs. Windows queries the peer process ID
  from the pipe and compares the SID in its process token. A credential
  failure closes the connection without a protocol reply.

An endpoint probe opens the transport without sending an application
frame. A missing endpoint is absent. A reachable endpoint is live. A
full Unix listen queue or a busy Windows pipe also counts as live. The
client retries a busy endpoint within its connection and handshake
deadline. An owned Unix socket that refuses connections is stale. Other
errors, including an unexpected endpoint file or permission failure,
surface to the caller. Binding leaves existing endpoints in place.
Removing a stale socket is a separate step, which its caller takes under
the startup lock. Closing a listener removes its socket only while the
path still leads to it.

## Wire protocol

Each frame is a four-byte unsigned big-endian payload length followed by
one postcard value. Payloads are limited to 8 MiB, and to 4 KiB in both
directions until the handshake succeeds. The decoder rejects trailing
payload bytes.

The first client frame is
`Hello { build_id, versions: { min, max }, token }`, with an empty token
except over TCP. The server answers `Accept(version)` with the highest
version both ranges hold, or `Refuse(Build)` or
`Refuse(Protocol { min, max })` with its own range, and closes. A
refusal for the protocol is reported with both ranges. A client drops a
connection accepted at a version outside its own range. The layouts of
these two frames are the same at every version. The local endpoint
requires an equal build ID; an address doesn't compare it. This build
speaks version 9 only. `ipc_protocol_version` versions the channel
between `vlie` and `vlied`. It is independent of the editor protocol in
the LSP `initialize` response (SPC-0260).

Every change of a wire message type takes a new version.
`tests/crates/vlie-tests/tests/it/ipc_protocol.rs` reads the types that
travel out of the sources and fails when their wire declarations differ
from those recorded for the current version. Source moves, documentation
and Rust visibility do not affect that fingerprint.

The caller owns launch-option compatibility. The client has five seconds
to connect and finish the handshake, and the server gives each accepted
connection five seconds to finish its handshake. A peer that closes the
connection before the handshake ends is reported apart from an invalid
frame. The listener returns a connection before the handshake so the
caller can process concurrent clients. The daemon admits at most 64
pending handshakes per listener. The local and addressed listeners have
independent limits, and excess peers wait in the kernel listen queue
within the client's existing deadline. A handshake releases its slot as
soon as it finishes or the accepted connection is dropped. The listener
reports credential rejection separately from listener failure.
Application messages are available once the handshake succeeds.

Requests carry a caller-assigned `u64` ID, a method name, and
method-specific bytes. Responses, cancellation, and progress correlate
with that ID. A request can carry raw stdin, stdout, or stderr chunks. A
stream-end message closes that stream for the request independently of
the connection. Send and receive halves can be driven concurrently.

### Release notices

For a completed forwarded CLI command (exit 0 or 1), the client launches
the release-notice worker after receiving the command's result, using
its own user configuration and terminal (`SPC-0750`). Daemon command
execution does not wait for a release lookup. Language server sessions
use the initialized notification to start their checks (`SPC-0260`).
