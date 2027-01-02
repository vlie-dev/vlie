---
artifact: requirements
topic: daemon
revised: 2026-12-25
---

# Daemon requirements

## REQ-0664

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests:
  [tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs]

After a `.star` file, an extension manifest, or the extension lock file
changes in a workspace, the next request the `vlied` daemon answers for
that workspace MUST use the updated scripts and extensions.

A cold CLI process reads scripts and extensions afresh on every
invocation, so retaining stale definitions in the daemon would cause
daemon-backed calls to diverge from standalone runs.

## REQ-0676

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/recovery.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlied-tests/tests/it/daemon_control_contract.rs]

The user MUST be able to stop the running `vlied` daemon, or unload a
single workspace hosted by it, with one command.

Because `vlied` starts automatically in the background on demand, users
must have a direct command to release a workspace's resources or shut
down the daemon cleanly without manually locating and killing processes.

## REQ-0760

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlied-tests/tests/it/daemon_host_contract.rs,
  tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_longest_execution.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlied-tests/tests/it/daemon_mcp_stream_contract.rs]

Vlie MUST offer a multiplexed daemon (`vlied`) that keeps workspace
analysis warm in memory across CLI, MCP, and script calls.

A fresh process incurs hundreds of milliseconds to several seconds of
startup and indexing overhead before analyzing anything, and a cold
process lacks in-memory usage indexes, forcing workspace-wide queries to
resolve every candidate file from scratch.

## REQ-0761

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/recovery.rs,
  tests/crates/vlie-tests/tests/it/daemon_log_paths.rs,
  tests/crates/vlie-tests/tests/it/daemon_public.rs,
  src/client/relay/lsp.rs,
  tests/crates/vlie-tests/tests/it/editor_replay.rs,
  tests/crates/vlie-ipc-tests/tests/it/local.rs,
  tests/crates/vlied-tests/tests/it/daemon_lifecycle_contract.rs,
  tests/crates/vlied-tests/tests/it/logging_contract.rs,
  tests/crates/vlied-tests/tests/it/transport_listening.rs,
  tests/crates/vlied-tests/tests/it/transport_listen.rs,
  tests/crates/vlied-tests/tests/it/daemon_invocation_contract.rs,
  tests/crates/vlied-tests/tests/it/main.rs,
  tests/crates/vlie-tests/tests/it/daemon/upgrade.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/daemon/management.rs]

When no daemon serves a workspace, the first call that can use one MUST
start it with no action from the user. An established LSP bridge MUST
reconnect to a matching daemon after loss of its daemon connection,
restore its initialization, workspace folders, configuration, and open
documents, answer requests lost with the daemon using `ContentModified`,
and request refreshes for supported diagnostic, semantic token, and
inlay hint capabilities. It MUST exit with an error after three failed
reconnects within a minute, counting a replacement connection that is
lost within one minute of completing replay as a failed reconnect.

The owner wants an agent never to think about the daemon's lifecycle
(the owner's instruction of 2026-12-06).

## REQ-0762

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/client_forwarding.rs,
  tests/crates/vlie-tests/tests/it/environment_public.rs,
  tests/crates/vlie-config-tests/tests/it/configuration.rs,
  tests/crates/vlie-testsuite/tests/it/crate_graph.rs,
  tests/crates/vlie-tests/tests/it/engine.rs,
  tests/crates/vlied-tests/tests/it/main.rs]

A caller MUST be able to run any command without connecting to a daemon
and without spawning one.

CI jobs, containers, and benchmarks require self-contained invocations
that leave no background daemon process running after the command exits.

## REQ-0763

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-config-tests/tests/it/configuration.rs,
  tests/crates/vlie-tests/tests/it/daemon/upgrade.rs]

A daemon (`vlied`) that has served no call for its configured idle
timeout MUST exit, with ten minutes as the default idle timeout unless
the user configures another value.

Exiting automatically after an idle period reclaims memory promptly once
interactive or agent activity stops, especially when multiple workspaces
have been loaded.

## REQ-0764

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- imposed: the owner's instruction of 2026-12-06
- tests: [tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-tests/tests/it/daemon/log.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/recovery.rs,
  tests/crates/vlie-tests/tests/it/daemon_log_paths.rs,
  tests/crates/vlie-tests/tests/it/daemon_public.rs,
  tests/crates/vlied-tests/tests/it/daemon_control_contract.rs,
  tests/crates/vlied-tests/tests/it/rotating_log.rs,
  tests/crates/vlied-tests/tests/it/logging_runtime.rs]

The user MUST be able to list the workspaces currently served by the
daemon (`vlied`), such as through `vlie daemon status`. Status MUST
include the count of admitted editor reconnect calls since daemon
startup.

Because the daemon can start automatically in the background without
manual invocation, users need a direct way to inspect which workspaces
are loaded and consuming resources.

## REQ-0765

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon/memory.rs,
  tests/crates/vlied-tests/tests/it/daemon_pressure_linux_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_pressure_macos_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_pressure_other_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_lifecycle_contract.rs,
  tests/crates/vlied-tests/tests/it/logging_contract.rs]

On Linux and macOS, an idle daemon (`vlied`) MUST exit when the
operating system reports memory pressure; a daemon actively serving a
call MUST finish that call before exiting.

A warm daemon retains workspace analysis state in memory that can exceed
100 MB even for a small project, so exiting when idle under OS memory
pressure avoids starving foreground workloads without aborting in-flight
requests.

## REQ-0766

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlied-tests/tests/it/workspace_recovery_contract.rs,
  tests/crates/vlie-salsa-tests/tests/it/call_cancellation.rs,
  tests/crates/vlied-tests/tests/it/workspace_session_engine.rs,
  tests/crates/vlied-tests/tests/it/editor_transaction_revision_contract/sharing.rs,
  tests/crates/vlied-tests/tests/it/editor_script/sharing.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/daemon/management.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_command_refresh.rs]

A daemon's answer about a file no editor holds unsaved MUST reflect
every change to it written to disk before the call was sent, including
when the operating system dropped file-watcher events.

Callers such as agents edit files directly on disk between calls, so
answering from stale text before an edit reports defects that were
already fixed. Files held with unsaved changes in an editor are excluded
because the editor's language server ignores disk events while an
unsaved overlay is open.

## REQ-0767

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/backpressure.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/recovery.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/overlays.rs,
  tests/crates/vlie-tests/tests/it/editor_bridge.rs,
  tests/crates/vlie-tests/tests/it/editor_replay.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/command_turns.rs,
  tests/crates/vlied-tests/tests/it/daemon_control_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_editors_contract.rs,
  tests/crates/vlied-tests/tests/it/daemon_mcp_host_contract.rs,
  tests/crates/vlied-tests/tests/it/output_formats.rs,
  tests/crates/vlied-tests/tests/it/worker_request_contract.rs,
  tests/crates/vlied-tests/tests/it/worker_client_engine.rs,
  tests/crates/vlied-tests/tests/it/mcp_provenance_contract.rs,
  tests/crates/vlie-tests/tests/it/daemon_e2e.rs,
  tests/crates/vlie-mcp-tests/tests/it/conformance.rs,
  tests/crates/vlie-mcp-tests/tests/it/bounded_results.rs,
  tests/crates/vlie-mcp-tests/tests/it/wire_metadata.rs,
  tests/crates/vlie-mcp-tests/tests/it/result_encoding.rs,
  tests/crates/vlie-tests/tests/it/navigation_cli.rs,
  tests/crates/vlie-tests/tests/it/unsaved_buffers/transactions.rs]

An answer about a file an editor holds with unsaved changes MUST state
whether it reflects the editor's unsaved text or the text on disk. An
LSP bridge MUST retain and restore the latest open document texts and
versions across daemon reconnection.

An editor's language server ignores disk events for a file it holds open
with unsaved edits, so the editor buffer and the on-disk file can
diverge; callers that read or modify files on disk need to know which
text version produced the answer.

## REQ-0768

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs,
  tests/crates/vlie-runtime-tests/tests/it/publication.rs,
  tests/crates/vlie-tests/tests/it/daemon/parity.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlied-tests/tests/it/daemon_host_contract.rs,
  tests/crates/vlie-tests/tests/it/engine.rs,
  tests/crates/vlie-tests/tests/it/build_id.rs,
  tests/crates/vlied-tests/tests/it/main.rs,
  tests/crates/vlie-ipc-tests/tests/it/remote.rs,
  tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs,
  tests/crates/vlie-runtime-tests/tests/confined/publication_handle_contract.rs,
  tests/crates/vlie-tests/tests/it/daemon/address.rs,
  tests/crates/vlie-tests/tests/it/daemon/upgrade.rs]

A client whose binary version, store format, or launch options differ
from a running daemon's MUST get its answer from a process that matches
it, never from that daemon. A daemon the user names by an address is the
exception: the two MUST agree on an IPC protocol version instead of a
build, and the call runs with the daemon's own engine and launch
options. On Unix, new `vlie check --output` files MUST use the call's
applicable umask. Atomic replacement of an existing regular report MUST
retain its access permission bits.

An editor's bundled binary and the `vlie` executable on `PATH` are
installed separately and can differ in version, build, or launch flags,
so answering from a mismatched daemon would apply the wrong rules or
schema. Changes to workspace configuration files such as `.vlie.toml`
are not a mismatch, because the daemon reloads those files live. The
linked tests cover the build ID check between `vlie`, `vlied` and a
running daemon, the check of the engine beside a client whose daemon
already runs, and calls whose environment, working directory, umask or
engine file differ from the daemon's.

## REQ-0769

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-ipc-tests/tests/it/local.rs,
  tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs,
  tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs,
  tests/crates/vlie-ipc-tests/tests/it/wire_public_frames.rs,
  tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs]

The channel between a client and its daemon MUST work on macOS, Linux,
and Windows for a workspace at any path depth.

Unix domain socket paths are limited to 104 bytes on macOS and 108 bytes
on Linux, so placing a socket directly inside a deep workspace directory
fails to bind, and Windows supports Unix domain sockets only in a
reduced form, requiring short runtime-directory socket paths on Unix and
named pipes on Windows.

## REQ-0770

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-ipc-tests/tests/it/address_and_token.rs,
  tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs,
  tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs,
  tests/crates/vlie-ipc-tests/tests/it/windows_endpoint_permissions.rs,
  tests/crates/vlie-ipc-tests/tests/it/windows_transport_contract.rs,
  tests/crates/vlie-ipc-tests/tests/it/wire_admission_contract.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs,
  tests/crates/vlie-ipc-tests/tests/it/remote.rs,
  tests/crates/vlie-tests/tests/it/daemon/address.rs]

A daemon MUST accept calls only from processes running as the user who
started it. At a `tcp://` address it listens on by request, where the
peer's user can't be checked, it MUST instead accept only callers that
hold its token.

A daemon reads the user's source code and can write files and execute
scripts, so its IPC channel must enforce per-user ownership and peer
credential checks, including mode `0700` user-owned directories with
peer-UID verification on Unix and an explicit user-only security
descriptor with peer-SID verification on Windows named pipes.

## REQ-0771

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/recovery.rs,
  src/client/relay/lsp.rs,
  tests/crates/vlie-ipc-tests/tests/it/error_contract.rs,
  tests/crates/vlie-ipc-tests/tests/it/public_endpoint_handshake.rs,
  tests/crates/vlie-ipc-tests/tests/it/unix_endpoint_permissions.rs,
  tests/crates/vlie-ipc-tests/tests/it/unix_transport_contract.rs,
  tests/crates/vlie-ipc-tests/tests/it/local.rs,
  tests/crates/vlie-ipc-tests/tests/it/remote.rs]

A client MUST NOT treat a channel left behind by a terminated daemon as
a live daemon, including when reconnecting an established editor
session.

A Unix domain socket file can outlive the process that created it after
a crash or forced kill, so a client that trusts the file's presence
alone would hang or fail instead of detecting the stale endpoint,
cleaning it up, and starting a live daemon.

## REQ-0772

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-store-tests/tests/it/leases.rs,
  tests/crates/vlie-store-tests/tests/it/old_locations.rs,
  tests/crates/vlie-store-tests/tests/it/versions.rs,
  tests/crates/vlie-tests/tests/it/daemon/upgrade.rs]

Two Vlie binaries whose store formats differ MUST NOT clear or misread
each other's stored data in the same workspace.

An editor's bundled binary and the `vlie` executable on `PATH` can run
concurrently against one workspace with different store schema versions;
clearing shared tables on format mismatch would repeatedly evict each
binary's cache and corrupt concurrent writes from a running process.

## REQ-0773

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_usage_contracts.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/daemon/upgrade.rs,
  tests/crates/vlie-tests/tests/it/daemon_e2e.rs]

One workspace MUST NOT run two background usage collections at the same
time, whether an editor's language server, the daemon, or both serve it.

Running two concurrent usage collections doubles memory consumption and
write contention against the workspace store and can cause two processes
to return inconsistent query results for the same workspace state.

## REQ-0774

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

On each of the five daemon benchmark projects (`disruptor`, `hikaricp`,
`vavr`, `jackson-databind`, and `pmd`), a call answered by a warm daemon
MUST take less wall time than the same call from a fresh process that
has no prebuilt usage lists, measured across a one-file check,
references to a widely used public member, a rename preview of that
member, and a broad symbol search, each reported as the minimum of five
runs together with its spread.

Measuring all four operations across the five daemon benchmark projects
verifies that keeping the analysis session and usage indexes warm in the
daemon yields a real wall-time advantage over cold startup before fixed
millisecond budgets are established.

## REQ-0775

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/daemon/trace.rs,
  tests/crates/vlied-tests/tests/it/trace_recording.rs,
  tests/crates/vlie-tests/tests/it/daemon_log_paths.rs,
  tests/crates/vlie-tests/tests/it/daemon_public.rs]

Each request handled by the `vlied` daemon MUST carry one correlation
identifier recorded by the client, the daemon, and any worker process
that runs it, and `vlied` MUST trace each request's handshake, slot
wait, work (including nested analysis stage spans), and reply write to a
Chrome trace JSON file on demand via `vlie daemon trace` without
restarting the daemon, without closing open sessions, without recording
source text, environment values, or classpaths, and with zero hot-path
cost when recording is off.

A multiplexed daemon serves editors, CLI commands, and agents at once;
correlating logs and recording live wait/work spans on demand lets users
diagnose contention and latency without restarting the daemon and losing
the live state.
