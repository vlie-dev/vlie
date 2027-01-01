---
id: SPC-0264
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-8796,
    REQ-9821,
    REQ-9822,
    REQ-9942,
    REQ-9823,
    REQ-9824,
    REQ-9825,
    REQ-9826,
    REQ-9828,
    REQ-9829,
    REQ-9955,
    REQ-9956,
    REQ-0756,
    REQ-0757,
    REQ-9953,
  ]
---

# LSP window messages, trace, and telemetry

## Status

| Field          | Value                                                                                                                                                                                                                                                                                                        |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation | Implemented                                                                                                                                                                                                                                                                                                  |
| Owning modules | `crates/app/vlie-lsp-delivery/src/window.rs`, `crates/app/vlie-lsp-delivery/src/lib.rs` (`log_internal_errors`), `crates/app/vlie-lsp-session/src/window.rs`, `logging.rs`, `logging/scope.rs`, `sync.rs`, `crates/base/vlie-runtime/src/context.rs`, and `crates/app/vlied-logging/src/logging.rs` (`init`) |

All LSP window channels (`window/logMessage`, `window/showMessage`,
`window/showMessageRequest`, `window/showDocument`, work-done progress,
`$/logTrace`, `$/setTrace`, `telemetry/event`) and the
stderr/`ClientLog` tracing pipeline are implemented.

## Scope

LSP 3.18 wire definitions:
[window features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#windowFeatures),
[work-done progress](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workDoneProgress),
[set trace](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#setTrace),
[log trace](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#logTrace),
[telemetry/event](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#telemetry_event),
[window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessage),
[window/showMessageRequest](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessageRequest),
[window/logMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_logMessage),
[window/showDocument](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showDocument),
[window/workDoneProgress/create](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_workDoneProgress_create),
[window/workDoneProgress/cancel](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_workDoneProgress_cancel).

This specification defines how `vlie lsp` communicates out-of-band
status, failures, prompts, progress, logs, traces, and opt-in telemetry
to the editor and user. General LSP transport, middleware, and debug
requests live in `SPC-0260`; workspace settings and build-file watching
live in `SPC-0266`; and commands live in `SPC-0268`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Notification policy and channels

| Channel                                    | Helper(s) in `window.rs`                                     | Policy                                                                                                                                                                                                                                                                                                                               |
| ------------------------------------------ | ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `window/logMessage`                        | `log_error`, `log_warning`, `log_debug`                      | Logs recovered failures (`Error`, `REQ-9822`, including internal-error diagnostics `J90001` and `K90001` emitted by `delivery::log_internal_errors`), non-fatal warnings (`Warning`), and trace-gated debug lines (`Debug`, only when trace != `Off`)                                                                                |
| `window/showMessage`                       | `show_once`, `show_warning`, `show_error`, `clear_condition` | Shows session-degrading and incomplete-sync warnings once per condition (`REQ-9823`). Reports rejected active sync failure requests and notification or event handler panics at `Error` (`REQ-9823`, `REQ-9942`). Limits snapshot-guard warnings when the guard cancels analysis three or more times within 60 seconds (`REQ-8796`). |
| `window/showMessageRequest`                | `build_sync::changed`, `ask_to_first_sync`                   | Prompts **Sync** / **Not now** on build-file changes in ask mode, deduplicated by physical build-input observation (`REQ-9824`), for never-synced folders (REQ-9953), and **Show Log** / **Retry** on failed syncs (`REQ-9822`, `REQ-9823`).                                                                                         |
| `window/showDocument`                      | `show_document`                                              | Requests the editor to open and focus a URI returned by a command such as `vlie.openBuildFile` (`REQ-9825`)                                                                                                                                                                                                                          |
| `window/workDoneProgress/*` & `$/progress` | `start_progress`, `Progress`                                 | Creates cancellable `vlie/<n>` progress tokens when the client declares `window.workDoneProgress` and handles `window/workDoneProgress/cancel` (`REQ-9826`)                                                                                                                                                                          |
| `$/logTrace` & `$/setTrace`                | `trace`, `SharedTrace`, `ClientLog`                          | Follows `initialize.trace` and `$/setTrace` (`Off`, `Messages`, `Verbose`), silent at `Off` (`REQ-9821`)                                                                                                                                                                                                                             |
| `telemetry/event`                          | `telemetry`, `TelemetryEvent`                                | Off by default; sent only when enabled via `initializationOptions.telemetry` or `vlie.telemetry` (`REQ-9828`, `REQ-9829`)                                                                                                                                                                                                            |

The server logs each snapshot guard breach at `Warning` and limits
editor warnings for repeated breaches to one every 60 seconds
(`SPC-0260`). Recovered failures go to `window/logMessage`. Lost-feature
notices use `window/showMessage` once per condition so editor users see
why a feature is disabled. Classpath configuration advisories without a
build descriptor are shown as warnings once per active fault in both
diagnostic delivery modes (SPC-0262).

With client tracing enabled, `$/logTrace` carries the
`idle memory flushed` message after the closed-document idle flush and
any memory-triggered rebuild finish (`SPC-0260`).

### Logging and client trace pipeline

The LSP bridge logs reconnects to its own stderr and ends work-done
progress from a lost daemon connection before replaying the editor state
(SPC-0755).

- **Sessions of one process (`logging/scope.rs::Scope`)**: The daemon
  serves several sessions in one process (`SPC-0755`). Each session has
  a `Scope`, which carries the session's stderr and is the context
  (`vlie_runtime::context`) of the threads that work for it. Work that a
  session hands to another thread takes the context along: each poll of
  a session task on the shared runtime, executor jobs, the analysis
  pool's workers, the classpath prefetch, the workspace scanner, and the
  disk batcher. An event raised in a scope reaches the session of that
  scope alone. An event raised outside every scope belongs to no
  session's work, as one of the stub cache writer the sessions share, so
  it goes to the process's stderr, which is the daemon's log, and to no
  scoped session. A fault found once for all sessions, an archive that
  can't be read, is reported once to each session whose classpath names
  it. A process that serves one session uses no scope, so every event is
  that session's. The daemon's own events (target `vlied::daemon`) and
  its records (`vlied::daemon::record`, SPC-0755) go to its log and to
  no session, and the log leaves out the event of a panic outside every
  scope. A finite check or script uses `Scope::for_command`, which
  routes filtered events and mandatory plain driver error records to its
  stderr and preserves the explicit CLI warning and status reports. A
  finite workspace turn on the editor main loop enters the command's
  context for its duration.
- **Stderr log (`crates/app/vlied-logging/src/logging.rs::init`,
  `REQ-9955`)**: The engine installs one subscriber before dispatch. For
  LSP and daemon modes it attaches `ClientLog`; the subscriber writes
  plain, non-ANSI text with timestamps and targets to stderr by default.
  `--log-format json` selects structured stderr records with span
  context; client notifications keep their existing format. Stdout
  remains reserved for JSON-RPC. Finite commands default to the plain
  log format. The stderr layer uses a dynamic filter that omits an event
  for which `logging::sent_typed` holds: while the session the event
  belongs to is attached, any `warn` or `error` event except a panic's
  or the transport's, and any event of target
  `window::CLIENT_LOG_TARGET`, which the window functions (`log_error`,
  `log_warning`, `show_warning`, `show_error`) emit. Without that
  session such an event stays on stderr, and `window::send_log` writes
  it to stderr itself in the selected log format when the client can't
  take it. The effective daemon `log_level` (`SPC-0770`) takes
  precedence for daemon mode. Otherwise `EnvFilter` reads `VLIE_LOG`,
  then `RUST_LOG`, falling back to `warn` (or `warn,vlied::daemon=info`
  in daemon mode) when neither is set or when parsing fails (printing
  one stderr notice on an unparseable directive, which in the daemon
  goes to each session it serves). `--verbose` raises the default to at
  least `info` while preserving target directives. The workspace scan
  and extension loader return user-facing warnings to their callers; the
  server emits them once through `tracing`, while finite commands use
  their existing reporting sinks.
- The server's stderr formatter emits close records for enabled tracing
  stage spans with busy and idle durations. Startup stage records
  identify roots and file counts (SPC-0150, SPC-0140).
- **Typed delivery (`logging.rs::ClientLog`, `REQ-0932`)**: `ClientLog`
  sends each `warn` and `error` event admitted by the filter to the
  session it belongs to as `window/logMessage` of type `Warning` or
  `Error`, whatever the trace level, with the event's fields after its
  message. A panic's event (target `vlie_lsp::panic`), the transport's,
  and the daemon's are not sent this way, and `window::show_warning`
  also sends a `Warning` log message beside its `window/showMessage`. A
  typed event is not forwarded as `$/logTrace`. If the send fails,
  `ClientLog` writes the event to that session's stderr in its selected
  log format. A JSON fallback record contains the level, target, and
  message in `fields`; it writes directly to the stderr sink so it can
  also run during subscriber delivery.
- **Trace forwarding (`logging.rs::ClientLog`, `REQ-9956`)**: Every
  other tracing event admitted by the filter — except targets starting
  with `async_lsp` or `vlie_lsp::wire`, which carry each message and
  would infinitely re-log `$/logTrace` itself, and the daemon's — is
  forwarded to the session it belongs to when that session's
  `SharedTrace` is `Messages` or `Verbose`. Logs forward to `$/logTrace`
  rather than `window/logMessage` because debug logs would bury
  `REQ-9822` recovered-failure messages and could not be silenced by the
  client's trace level. A thread-local `SENDING` guard prevents
  recursive logging.
- `ClientLog` skips event formatting entirely when the event's session
  traces at `Off`, and detaches closed sessions via `Attached` drop
  because `Off` sessions never attempt or fail a send. Logging takes
  owned handles to matching sessions before it formats or delivers an
  event. It releases the session registry before any client send or
  fallback stderr write.
- `message` formats as `<LEVEL> <message>`.
- At `Verbose`, `verbose` carries `<target>` followed by `name=value`
  event fields; at `Messages`, `verbose` is omitted.
- **Panic logging (`logging.rs::log_panics`, `REQ-8311`)**: A
  process-wide panic hook logs each real panic once with thread name,
  location, and message while ignoring `salsa::Cancelled`. Each panic is
  logged once because the panic hook runs at the originating panic site
  while Salsa's subsequent propagations unwind via `resume_unwind`,
  bypassing the hook. When no `tracing` subscriber is installed (for
  example, in tests), `log_panics` delegates to the prior panic hook.

### Sync prompts, work-done progress, and telemetry privacy

- **Sync failures and incomplete models (`sync.rs`, `REQ-9822`,
  `REQ-9823`)**: The server logs each failed sync at `Error` and sends a
  `window/showMessageRequest` with that severity, the `SyncError` text,
  and **Show Log** and **Retry** actions. The editor owns **Show Log**.
  If the client rejects the request while its notice is active, the
  server sends the error text through `window/showMessage`. **Retry**
  starts the same folder's sync while that notice is active and the
  folder remains present, trusted, and idle. A retry in a folder whose
  trust is revoked logs the trust refusal at `Error`. An incomplete
  published model logs a warning naming the failed builds. A client
  declaring `window.showMessage` also receives that warning through
  `window/showMessage`. Both notices use the same once-per-condition
  tracking, with separate failure and incomplete keys per folder. A
  complete model clears both conditions for the folder. An incomplete
  result clears a failure condition, and a failure clears an incomplete
  condition. Cancellation preserves the condition. Removing a folder
  clears its notices and discards its pending outcome. Superseded
  completions produce no notice. Build compiler capture messages go to
  the log.
- **Sync status (`sync.rs`)**: The latest completion for a folder sends
  `vlie/syncStatus`, including on cancellation and for clients without
  work-done progress support. The payload and editor handling are
  defined in `SPC-0880`.
- **Build-file sync (`workspace.rs`, `window/build_sync.rs`, `sync.rs`,
  `REQ-9824`, `REQ-0756`, `REQ-0757`)**: Watcher reports schedule an
  owned disk-only check through `executor::on_disk` (SPC-0260). The
  worker resolves physical paths, verifies admission through build
  discovery and its directory rules, probes folder trust and streams
  raw-byte hashes of the reported regular files using
  `vlie_sync_dispatch::hash_build_input` (SPC-0160). An untrusted folder
  (either `initializationOptions.trusted: false` or omitted and absent
  from `trust.toml`) logs the refusal via `window/logMessage` (`Error`),
  with its remedy, and neither prompts nor spawns a build process.
  Delivery validates the connection, workspace and watch generation,
  folder membership and trust policy. For a trusted folder the current
  `vlie.sync` setting decides the effect: `"ask"` (default) sends
  **Sync** / **Not now**, and `"automatic"` emits `SyncAccepted(root)`.
  The shared workspace owns the most recent observation per folder and
  physical build-input path. Duplicate observations of the same regular
  bytes or of an absent file produce one effect. A missing input prompts
  once when its earlier membership or observation establishes a
  deletion. Recreation, even with identical bytes, starts a new digest
  history. An unreadable input logs a warning and preserves the last
  known content; a non-regular input logs a warning and ends that digest
  history. Ordinary directory reports in build plugin trees are ignored,
  including on directory creation. A known file replaced by a directory
  is a non-regular input. Neither read failure is treated as empty
  content. Accepted discovery of the live build inputs retires
  observations for paths that leave membership, and folder removal
  releases its entries. An older check of a retired path cannot recreate
  an entry, even if that path joins again. A deletion already in flight
  can be announced once without retaining the retired path. A newer
  report from the same connection invalidates older checks, which cannot
  overwrite the observation. The disconnect of one connection releases
  its checks and removes departing folders from the scopes of surviving
  checks. When indexing advances the watch generation, live reports
  enter new disk admission through their original connections and
  surviving root scopes, keeping the report's order and retirement
  fences. Results from different connections are ordered by the shared
  physical-path observation. A refusal on one connection does not
  supersede another connection's authorized check (SPC-0266). Accepting
  `"Sync"` emits `SyncAccepted(root)`; declining or ignoring leaves the
  observation recorded. On receipt of `SyncAccepted`, the server checks
  that the folder still belongs to the workspace and is trusted; a
  progress reply for a superseded or removed sync ends with "Cancelled"
  without running its build. Whatever the user answers, and in an
  untrusted folder, the model's stale diagnostic remains until a sync
  (SPC-0262, REQ-1132). `sync.rs` forwards `ServerState::client_trust`
  into `SyncOptions::with_trust_policy` so `vlie_sync_dispatch::sync`
  enforces the same trust gate before running Gradle, Maven, or Bazel.
  All sync requests read the workspace `[sync]` settings (SPC-0770),
  including offline mode and the build timeout. Bazel re-sync uses the
  shared incremental extraction mechanism in SPC-0160 when the published
  model and changed build files permit it.
- **First sync (`sync.rs::offer_first_syncs`, `REQ-9953`)**: The folders
  of the session at `initialized`, and each folder
  `workspace/didChangeWorkspaceFolders` adds, are checked as they join,
  and candidates wait for the answer to the latest
  `workspace/configuration` request, so `vlie.sync` is known. Each
  request is numbered; a folder or settings change makes a new one, and
  an answer to an earlier request is ignored whenever it arrives, with
  its settings. If the latest request fails, or the client has no
  `workspace/configuration`, the settings in force decide. A folder is a
  candidate when `vlie_sync_dispatch::needs_first_sync` holds (a
  `pom.xml`, `build.gradle(.kts)`, `settings.gradle(.kts)`,
  `MODULE.bazel`, `WORKSPACE.bazel`, or `WORKSPACE` file at its root and
  no `.vlie/project.json`), and it is offered unless a sync of it
  already runs. With `vlie.sync` `"automatic"` a trusted folder starts
  its sync at once, with the usual progress. Any other folder, an
  untrusted one included, gets one `window/showMessageRequest` with
  message
  `<folder path> has not been synced; its dependencies are unknown.` and
  the actions `Sync` and `Not now`. `Sync` runs `sync::request`, the
  path of `vlie.sync`, which refuses an untrusted folder through
  `window/logMessage`. It is dropped, with a trace, if the folder has
  left the workspace, a sync of it runs, or its model has been published
  meanwhile. Each folder is offered once a session, so `Not now`, a
  dismissal or a failed sync is not asked again when the folder is added
  again. The server asks, so every editor gets the offer.
- **Cancellable progress (`window.rs`, `REQ-9826`)**: `start_progress`
  sends `window/workDoneProgress/create`, emits `WorkDoneProgressBegin`
  (`cancellable: true`), and hands `Progress` to the work handler via
  `ProgressReady`. Receiving `window/workDoneProgress/cancel` flips the
  token's `AtomicBool`, which long-running loops (such as workspace
  indexing in `server/indexing.rs`) poll between phases. If the client
  lacks work-done progress support or refuses token creation, the work
  runs with a silent `Progress`. The active cancellation registry also
  covers silent work. A completed progress removes its cancellation
  entry immediately. Reporting and ending a progress serialize on its
  registration, so a stale worker cannot enqueue a report after its end.
  Dropping the final owner of unfinished progress releases the entry.
  Session teardown cancels all remaining entries.
- **Telemetry privacy by type (`window.rs::TelemetryEvent`, `REQ-9828`,
  `REQ-9829`)**: `TelemetryEvent` contains only four fields —
  `event: &'static str`, `version: &'static str`,
  `counts: BTreeMap<&'static str, u64>`, and
  `durations_ms: BTreeMap<&'static str, u64>` — making it impossible for
  source text, file paths, symbol names, or project names to enter
  telemetry payloads. `telemetry/event` covers opt-in client
  notifications only; the server sends no telemetry to any remote
  endpoint.

## Failure paths

| Source                                                               | Current behavior                                                                                                        |
| -------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Client refuses `window/workDoneProgress/create`                      | Work runs immediately with a silent `Progress` (`token: None`)                                                          |
| Client lacks `window.workDoneProgress`                               | Work runs immediately without progress notifications                                                                    |
| Build-file sync prompt unanswered or declined                        | The workspace retains the last observation of a live physical build input and asks again on a distinct observed change. |
| Failure prompt unanswered or dismissed                               | The folder stays in the failed condition until a later sync publishes a model.                                          |
| `window/showDocument` fails, is rejected or returns `success: false` | Reported through `window/logMessage` at Warning; command already returned `null`                                        |
| Invalid `VLIE_LOG` / `RUST_LOG` filter                               | Warning printed once to stderr; falls back to `warn`                                                                    |
