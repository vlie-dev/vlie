---
id: SPC-0260
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1296,
    REQ-3900,
    REQ-1297,
    REQ-1299,
    REQ-1300,
    REQ-1301,
    REQ-1302,
    REQ-1303,
    REQ-1304,
    REQ-1305,
    REQ-1355,
    REQ-1476,
    REQ-8260,
    REQ-8261,
    REQ-8262,
    REQ-8264,
    REQ-8794,
    REQ-8796,
    REQ-8797,
    REQ-8798,
    REQ-8799,
    REQ-8800,
    REQ-8801,
    REQ-8802,
    REQ-8803,
    REQ-8804,
    REQ-8805,
    REQ-8807,
    REQ-8808,
    REQ-9810,
    REQ-9811,
    REQ-9812,
    REQ-9813,
    REQ-9814,
    REQ-9815,
    REQ-9816,
    REQ-9817,
    REQ-9818,
    REQ-9819,
    REQ-9820,
    REQ-9827,
    REQ-9835,
    REQ-9880,
    REQ-9881,
    REQ-9882,
    REQ-9887,
    REQ-9893,
    REQ-9894,
    REQ-9911,
    REQ-9921,
    REQ-9922,
    REQ-6049,
    REQ-6050,
    REQ-6060,
    REQ-9926,
    REQ-9927,
    REQ-9930,
    REQ-9957,
    REQ-3681,
    REQ-9958,
    REQ-9959,
    REQ-3988,
    REQ-8309,
    REQ-8311,
    REQ-4014,
    REQ-4016,
    REQ-9942,
    REQ-0756,
    REQ-0757,
    REQ-9907,
    REQ-9953,
    REQ-0797,
  ]
---

# LSP server (vlie-lsp)

## Status

| Field              | Value                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation     | Implemented                                                                                                                                                                                                                                                                                                                                                           |
| Owning crate       | `crates/app/vlie-lsp`, `vlie-lsp-session`, `vlie-lsp-protocol`, `vlie-lsp-scheduling`, `vlie-lsp-execution`, `vlie-lsp-editor-state`, `vlie-lsp-build-state`, `vlie-lsp-watch`, `vlie-lsp-disk-changes`, `vlie-lsp-usage-collection`, `vlie-lsp-delivery`, `vlie-lsp-memory`, `vlie-lsp-workspace-indexing`, served by `vlie lsp` (`crates/app/vlied/src/command.rs`) |
| Related boundaries | `crates/ide/` (IDE owner crates), `crates/analysis/vlie-analysis` (diagnostics), `vlie-store`                                                                                                                                                                                                                                                                         |

`crates/app/vlie-lsp` implements the LSP 3.18.0 stdio server, its
eight-layer Tower middleware stack, typed router, capability filter,
position codec, document synchronization, request executor, background
job runner, refresh dispatcher, debug requests, and handlers for every
incoming LSP 3.18.0 message
(`tests/crates/vlie-lsp-tests/tests/it/conformance.rs`).

## Scope

LSP 3.18 wire definitions:
[base protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#baseProtocol),
[server lifecycle](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#lifeCycleMessages),
[position](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#position),
[partial results](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#partialResults),
[text document synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_synchronization),
[cancellation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#cancelRequest),
[progress](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#progress),
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities),
[client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_registerCapability),
[client/unregisterCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_unregisterCapability),
[textDocument/documentSymbol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentSymbol),
[textDocument/foldingRange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_foldingRange),
[workspace/foldingRange/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_foldingRange_refresh),
[textDocument/documentHighlight](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentHighlight),
[notebook synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#notebookDocument_synchronization).

This specification covers the `vlie-lsp` protocol shell: JSON-RPC
transport, middleware layers, initialization and capability
registration, outgoing capability filtering, position encoding, request
execution and cancellation, protocol caches, debug requests, and latency
budgets.

Feature-specific protocol rules live in their own specifications:
diagnostic delivery (`SPC-0262`), window messages, trace, and telemetry
(`SPC-0264`), workspace folders, configuration, and file operations
(`SPC-0266`), code lenses and commands (`SPC-0268`), symbol indexing
(`SPC-0270`), navigation and structure (`SPC-0280`–`SPC-0290`),
completion (`SPC-0300`), hover and signature help (`SPC-0310`), semantic
tokens (`SPC-0320`), formatting (`SPC-0340`), refactoring transactions
and rename (`SPC-0350`–`SPC-0360`), code actions (`SPC-0370`), and the
underlying protocol-agnostic service API (`SPC-0220`).

## Boundary

For a confined daemon attachment the session transport translates file
URIs in both directions before the typed LSP handlers see requests or
clients see responses (`SPC-0755`). It also translates URI keys in
workspace edits and legacy `initialize.rootPath`, and validates
workspace folder roots against the attachment's canonical root. The
worker treats the workspace as untrusted for build-tool and extension
execution even when the client supplies a trusted initialization option.
Its native watching and analysis use daemon-side paths. An unauthorized
path or a model-loading failure terminates the confined LSP session with
exit code 1.

- **LSP 3.18.0 over stdio (`REQ-9810`, `REQ-9811`, `REQ-9812`)**:
  `vlie lsp` runs `vlie_lsp::serve_stdio` over stdin/stdout JSON-RPC. In
  the background daemon, `vlie_lsp::serve_scoped` serves each compatible
  unconfined session over the streams of its client and exposes the
  initialized workspace roots for daemon attachment and inspection while
  the session lives (`SPC-0755`). The editor endpoint receives finite
  workspace turns through the `SnapshotWanted` event after indexing and
  membership discovery. Attached editors submit their turns to one
  workspace actor for their canonical root. Standalone and confined
  worker LSP use private actors. A hosted actor publishes its workspace
  roots and last measured memo bytes through one `HostLink`, and takes
  the daemon's requests for memory on its writer when work can safely be
  flushed (`SPC-0755`). The command verifies disk freshness off the
  writer and takes a snapshot of the selected text. Disk selections
  temporarily replace divergent inputs on the main loop, including all
  compilation views, and restore them before another message can run.
  `vlie-lsp` pairs `gen-lsp-types` (LSP 3.18.0 metaModel) with
  `async-lsp`'s main loop and untyped Tower layers through a Vlie-owned
  typed `Router<ServerState>`
  (`crates/app/vlie-lsp-protocol/src/router.rs`), the typed
  `bridge::Client` (`crates/app/vlie-lsp-protocol/src/bridge.rs`) and a
  Vlie-owned transport (see Transport). This keeps the `lsp-types` of
  `async-lsp` out of the server without maintaining a fork of it or
  giving up per-request Tower futures (`tower-lsp-server`) or the Tower
  middleware stack (`lsp-server`). Vlie owns `LifecycleLayer` and
  `ConcurrencyLayer` to avoid upstream lifecycle and main-loop
  `poll_ready` deadlock defects. The conformance suite
  (`tests/crates/vlie-lsp-tests/tests/it/conformance.rs`) verifies
  against `tests/data/lsp-3.18-messages.json` that every incoming 3.18.0
  message has a registered handler and every advertised capability has
  handlers for the messages it gates (`REQ-9813`). The router looks up
  the method first and returns `MethodNotFound` for unknown or `$/`
  requests. It validates and decodes the registered method's parameter
  shape before checking document refusal on the URI field that the
  method reads. A number past 2147483647 in a field that LSP types as
  `uinteger` makes the parameters invalid, and a position up to there
  that lies outside the document is clamped as the position codec
  describes. Unknown notification methods are ignored, and malformed
  known notification parameters are logged and dropped. LSP batches are
  prohibited by the protocol. Standing LSP version-tracking policy
  (`REQ-9811`): when the LSP specification publishes a newer release
  beyond 3.18.0, record an adoption or deferral decision within the next
  Vlie minor release.
- **Daemon recovery:** The daemon bridge mirrors the editor session and
  restores it on daemon loss, including unsaved document text and
  negotiated position encoding (SPC-0755).
- **Java and Kotlin parity policy (`REQ-9930`)**: Every LSP feature and
  code action ships with Java and Kotlin behavior and session tests
  unless a language lacks the construct; a missing Kotlin core mechanism
  is tracked as a defect or issue against the specification rather than
  leaving ignored tests.
- **Capability negotiation and outgoing filter (`REQ-9819`, `REQ-9820`,
  `REQ-9926`)**: Client capabilities are negotiated once at `initialize`
  into typed fields on `vlie_lsp::capabilities::Negotiated` (LSP does
  not allow client capabilities to change afterward). The typed fields
  and the capability JSON used for filtering are published together, and
  no handler looks up raw client capability JSON paths directly. A
  handler whose answer has another form without a capability builds that
  form itself, as signature help does for `activeParameterSupport`
  (`SPC-0310`). Dynamic registration checks only the exact capability
  paths of the feature registry. `CapabilityFilter::apply` in `Router`
  (and through `bridge::Client` for server-to-client messages) is the
  single wire-downgrade boundary. Hover, signature help, completion
  documentation and inlay-hint tooltips honor the first supported markup
  format in the client's preference list. Markdown converts to plain
  text when that is the preferred or default format. Values of
  `SymbolKind` and `CompletionItemKind` outside the client's `valueSet`
  (or LSP 3.0 baseline `1..=18`) map to nearest baseline kinds, or to
  the first valid kind in a restricted set if the nearest fallback is
  absent. Known numeric capability sets are deduplicated at
  initialization, retaining client preference order. Markup preferences
  and resource operation membership are also negotiated once.
  `deprecated: true` upgrades to `tags: [1]` when supported,
  `InsertReplaceEdit` degrades to plain `TextEdit`, `documentChanges`
  degrades to `changes`, and `CodeAction` degrades to `Command`.
  Completion items omit unadvertised edit modes, preselect and commit
  characters. Flat and hierarchical document symbols use the same
  document-symbol capability, independently of workspace symbols.
  Offered and resolved code actions use the same diagnostic, preference
  and data gates. Push diagnostics carry a version only when the client
  declares `versionSupport`. Diagnostic markup is used only for pull
  clients declaring `markupMessageSupport` (SPC-0262).

## Behavior

### Transport

`vlie_lsp::transport::Session`
(`crates/app/vlie-lsp-protocol/src/transport.rs`) serves a client's two
byte streams, for a direct session and for one in the daemon alike. It
owns the read loop: it frames, validates and admits what the client
sends, and it queues and writes what the server sends. `async-lsp`'s
`MainLoop` stays as the dispatcher. It polls the request futures, calls
the Tower stack, and delivers the server's own events. Its reader gets
only messages the transport has admitted, and its writer appends to the
transport's queue, so it touches no client stream.

`MainLoop` can't own the client's streams. It allocates what a header
declares, ends the session at the first body it can't decode, takes
server messages from an unbounded channel, and reads no cancellation
while it writes. Its reader and writer are its only extension points for
these, and Tower layers see a message after it is decoded.

**Framing** (`vlie_ipc::jsonrpc`). `FrameDecoder` splits the stream and
`Envelope` reads the top-level members of a message without decoding its
payloads. The client bridge and the path translator of the daemon use
the same two (`SPC-0755`).

- A header holds up to 8 KiB without its delimiter, and a body up to 64
  MiB. Both limits hold before the body is stored: the decoder grows
  with the bytes that arrive, never with the declared length. The
  blocking development-tool LSP subprocess reader and writer in
  `vlie-xtask-core::rpc` use the same framing limits.
- Header names are case-insensitive. A frame has exactly one
  `Content-Length`, in decimal digits. `Content-Type` may name the
  charset `utf-8`, or `utf8` for older clients.
- An envelope is one JSON object with `"jsonrpc": "2.0"` and no repeated
  member. A request ID is a string or a signed 32-bit integer.

**Recovery (`REQ-9810`).** A message that is framed well but can't be
taken is logged and answered, and the session goes on:

| Message                                                                  | Answer                                     |
| ------------------------------------------------------------------------ | ------------------------------------------ |
| No JSON, no UTF-8, or another charset declared                           | `-32700 ParseError`, ID `null`             |
| No object, a batch, a wrong version, a repeated member, or an invalid ID | `-32600 InvalidRequest`                    |
| A payload nested too deeply to decode                                    | `-32600 InvalidRequest`                    |
| A request whose ID is in flight                                          | `-32600 InvalidRequest`                    |
| An unknown request method                                                | `-32601 MethodNotFound`                    |
| A response without exactly one of a result and a valid error             | `-32600 InvalidRequest`, ID `null`         |
| A response to no open request, or an error response with ID `null`       | None, because it could be answered in turn |

The answer carries the ID of the request when that can be read. An
invalid response also fails the server's request that it names, which
gets no other answer. Broken framing leaves no place to go on from: a
malformed or too large header, a missing or invalid length, a length
past the limit, or a stream that ends inside a message. The session
answers what came before, ends with `ServerError::Framing`, which names
the reason on standard error, and exits with code 1.

**Admission.** Messages wait in the order they came. The transport stops
reading at 256 waiting messages or 16 MiB of them, so the client's pipe
fills and holds the client back. After at most 256 steps of reading, the
handlers and the writer get their turn, also when the client sends
without a pause messages that take no room. At most 1024 requests are in
flight, and the next one waits. `$/cancelRequest` is the exception to
the order: the transport handles it as it reads it, so it reaches a
request that runs and one that waits, and the latter gets its
`RequestCancelled` at once (`REQ-1299`). `initialize` and `shutdown`
can't be cancelled. An answer of the client that has been read is always
reached, because a request in flight may wait for it. If the server
waits for an answer that hasn't been read while both limits hold, the
first waiting request is answered with `-32803 RequestFailed` to make
room. Notifications and answers are never refused, and
`textDocument/didChange` keeps its place among the messages of its
document.

**Output.** Responses, notifications and server requests leave in the
order they were queued, so a response follows the partial results of its
request. At 1024 queued messages or 16 MiB of them the transport hands
the handlers no further message until the client reads. Requests in
flight still finish and queue their responses, and none is dropped. A
server request whose caller has stopped waiting is forgotten, whether or
not the client answers it. What the server sends by itself gives way at
the limit: a newer `textDocument/publishDiagnostics` replaces the queued
one of its document, a newer work-done report replaces the queued one of
its token, and log messages, traces and telemetry are dropped, with one
warning that counts them once the client reads again. A session that
ends gives its client two seconds to take the rest.

### Middleware pipeline

Requests pass eight Tower middleware layers before reaching
`Router<ServerState>` (`crates/app/vlie-lsp/src/lib.rs`):

```mermaid
flowchart LR
 IN["JSON-RPC stdio"] --> TR["TracingLayer (async-lsp)"]
 TR --> LC["LifecycleLayer (vlie-lsp)"]
 LC --> MON["ClientProcessMonitorLayer (async-lsp)"]
 MON --> PA["PartialResultsLayer (vlie-lsp)"]
 PA --> CU["CatchUnwindLayer (async-lsp)"]
 CU --> CON["ConcurrencyLayer (vlie-lsp)"]
 CON --> SC["SalsaCancellationLayer (vlie-lsp)"]
 SC --> PR["PriorityLayer (vlie-lsp)"]
 PR --> RT["Router (vlie-lsp)"]
```

1. **Tracing (`TracingLayer`)**: structured request/notification spans.
2. **Lifecycle (`LifecycleLayer`, `lifecycle.rs`, `REQ-1296`)**: rejects
   requests until a successful `initialize` response with
   `-32002 ServerNotInitialized`, drops pre-initialization
   notifications, and rejects duplicate `initialize` or post-`shutdown`
   requests with `-32600 InvalidRequest`. Malformed initialize or
   shutdown parameters are rejected with `-32602 InvalidParams` before
   changing lifecycle state, by the decoder of the router, which also
   checks the range of each `uinteger`; a non-null process ID must be
   positive. Omitted nullable `processId` and `rootUri` are accepted as
   null. After the successful initialize response the server waits for
   one valid object-shaped `initialized` notification. Malformed or
   repeated `initialized` notifications are dropped. Other requests
   while waiting receive `InvalidRequest`, except shutdown for cleanup.
   A shutdown before startup skips store flushing for a never-started
   workspace; an already-started shared writer still flushes normally. A
   failed well-formed initialization returns `InitializeError` with
   `retry: false` and admits no further work. A valid `exit` records
   `ExitStatus` (`0` after a valid `shutdown`, `1` otherwise); an exit
   carrying parameters is dropped.
3. **Client-process monitor (`ClientProcessMonitorLayer`, `REQ-8794`,
   `REQ-9959`)**: terminates the server if the parent `processId` exits
   or stdio closes. On exit, `serve_stdio` calls
   `runtime.shutdown_background` because Tokio runtime drop otherwise
   waits for blocking tasks, violating the 5-second exit bound of
   `REQ-9959` when the client dies mid-indexing, so in-flight background
   work is intentionally abandoned. In the daemon the process goes on,
   so a session that ends also cancels its work-done progress and, off
   the main loop, the queries still running on its database
   (`SPC-0755`).
4. **Partial results (`PartialResultsLayer`, `partial.rs`,
   `REQ-9827`)**: validates and reserves string or integer tokens on
   standard partial-result methods while the request lives. Reusing an
   in-flight token receives `InvalidParams`. Each worker holds the
   request's own sender, which filters and enqueues progress while the
   stream is open. The layer closes it for every response, including
   cancellation or a caught panic. The output queue keeps its order, so
   the client gets all progress before the response. A stale worker
   cannot report after the response or send on a token used by a later
   request. A chunk-send failure reaches the request. Unknown fields on
   methods without partial results are ignored.
5. **Catch-unwind (`CatchUnwindLayer`, `REQ-1297`)**: turns unexpected
   panics into `-32603 InternalError` so the server stays alive.
6. **Concurrency (`ConcurrencyLayer`, `concurrency.rs`, `REQ-1299`,
   `REQ-1300`)**: tracks in-flight request futures by id. The transport
   reads `$/cancelRequest` and aborts them through this registration
   (`-32800 RequestCancelled`). Malformed cancel parameters are logged
   and dropped, and the request ID's string or integer type is
   preserved. `poll_ready` always forwards to the inner service without
   returning `Poll::Pending`, because `async-lsp`'s `MainLoop::run` does
   not poll in-flight request futures, loopback events or job results
   while awaiting `poll_ready`, so a layer that held requests there
   would stop the requests it waits on. The transport caps the request
   count instead. Each future removes its own registration when it
   finishes or drops. A duplicate in-flight ID receives
   `-32600 InvalidRequest` before dispatch, and its original request
   remains cancellable. A geometrically spaced shrink of the
   registration map releases the capacity of a burst as its requests
   finish, with amortized O(1) work per request. The limits on analysis
   work are narrower, and each has its own scope:
   - The background budget (`PriorityLayer`) caps the database handles
     background work holds at `max(1, min(jobs - 1, 8))` permits, where
     8 is half the snapshot guard's limit of 16: each running background
     request or snapshot job holds one permit for its snapshot, and each
     worker its diagnostics batch runs holds one for the handle it
     clones.
   - Interactive requests (`completion`, `hover`, `definition`, and
     every other method outside the background list) have no count
     limit. Each one clones a snapshot and queues its work on the shared
     bounded analysis pool; a burst past its worker count queues for a
     worker.
   - Same-document superseding keeps at most one
     `textDocument/completion` in flight per document.
   - A diagnostics batch (push, a closed-file push or a workspace pull)
     runs only the workers the background budget has permits free for
     when it starts, beyond two it leaves free for other background
     requests and jobs, and never waits for one; the handles a batch
     holds never outnumber its permits.
   - `SnapshotGuard` limits no count. When a main-loop write finds more
     than 16 live snapshots, it drops every unclaimed snapshot. Ending
     the workspace releases all unclaimed snapshots before cancelling
     its revision.
7. **Salsa cancellation (`SalsaCancellationLayer`, `cancellation.rs`)**:
   translates uncaught Salsa cancellations into `-32802 ServerCancelled`
   or `-32801 ContentModified` and logs handler panics before letting
   `CatchUnwindLayer` convert them. It also isolates notifications and
   loopback events (below).
8. **Priority (`PriorityLayer`, `priority.rs`, `priority/budget.rs`,
   `REQ-1300`)**. A semaphore with
   `max(1, min(jobs - 1, BACKGROUND_SNAPSHOTS))` permits, where `jobs`
   is the machine's parallelism in the daemon, or `VLIE_JOBS` capped at
   the machine's parallelism for a standalone server, and
   `BACKGROUND_SNAPSHOTS` is half of `MAX_OUTSTANDING_SNAPSHOTS` (8),
   limits diagnostic pulls, workspace symbol requests, references,
   hierarchy traversals, code lenses, `willRenameFiles`, and
   `executeCommand`. The cap keeps background work at half the live
   snapshots the snapshot guard tolerates, so interactive requests have
   the other half before an update finds the guard's limit passed.
   Snapshot jobs such as diagnostic pushes, warm-up, usage collection,
   and library refresh share that budget through
   `ServerState::background` (a `priority::Budget`). A diagnostics batch
   (`vlie-lsp-delivery/src/batch.rs::Batch::diagnostics`) runs on the
   permit of the request or job that calls it and asks `Budget::workers`
   for up to `min(jobs, units) - 1` additional workers, where `jobs` is
   the client's `jobs` initialization option, `VLIE_JOBS`,
   `[analysis] jobs` or the machine's parallelism. `Budget::workers`
   takes each permit with `try_acquire_owned` and never waits, because a
   batch waiting for permits while holding one could wait on another
   batch doing the same. It never takes the last `REQUEST_RESERVE` (2)
   free permits: after taking one it checks what is left, and a permit
   that leaves fewer than two free goes straight back, so two batches
   admitting at once never both take the reserve. A document pull and a
   code lens request (`REQ-9882`), or an open's warm-up (`REQ-8797`),
   can start beside a running batch while its reserved permits are free.
   A request or job already waiting for a permit has the semaphore's
   queue, which the permits a batch returns go to first. The coordinator
   participates in analysis. With no additional workers the batch runs
   serially; a budget of four permits can admit one additional worker
   beside the coordinator. The batch holds its worker permits until it
   returns or unwinds, so the coordinator's snapshot and every worker
   clone each hold one permit. A state without a budget runs every batch
   serially. Completion, hover, and definition bypass it. Disk jobs such
   as indexing scans hold a background permit without a snapshot.
   External build sync waits run outside the analysis lanes. Prefetch
   and maintenance also use that budget. The executor acquires a permit
   before cloning a snapshot or dispatching work to `vlie-analysis`. For
   background methods that skip the executor, the layer acquires the
   permit before polling the response future. All daemon sessions share
   the scheduler and its background budget (`SPC-0755`). A standalone
   server creates a private scheduler with the same lanes.

### Notification and event isolation (`REQ-9942`)

`CatchUnwindLayer` guards requests alone, so a panic in a notification
or loopback event handler (a document change, a file event, a job's
completion) would unwind the main loop. `SalsaCancellation::notify` and
`emit` catch it. A Salsa cancellation is dropped, because the next
request computes the answer again. Any other panic is logged once by
`log_panics`, reported with the notification's method or the event's
type name through `window/logMessage` (`Error`, `REQ-9822`) and
`window/showMessage`, and the loop continues. The state may hold part of
the handler's work.

A document change that doesn't finish leaves the document's text
unknown. `ServerState::change_document` (`poison.rs`) therefore poisons
the document before `didOpen`, `didChange` or `didClose` runs and clears
it only when a `didOpen` returns, or when a `didChange` or `didClose` of
a document that wasn't poisoned returns successfully. A panic, Salsa
cancellation or rejected malformed edit leaves it poisoned. A `didOpen`
whose parameters don't decode cannot clear a poisoned document. The
document is identified by the path the VFS keys its file by
(`Vfs::canonical_path`), so every URI that reads the file, through a
symbolic link included, finds it poisoned. When a change unwinds, the
refresh dispatcher sends `workspace/diagnostic/refresh` to a client that
pulls diagnostics and declares the refresh.

While a document is poisoned:

- the router answers `-32801 ContentModified`, without running the
  handler, to a well-formed request whose method reads its URI from
  `textDocument`, `item`, `data` or a command's first argument, so
  `vlie.applyCodeAction` sends no `workspace/applyEdit`;
- its `didChange` notifications are dropped, because a ranged change
  means nothing against an unknown text;
- its `didClose` runs as usual (`REQ-8799`) and leaves it poisoned;
- requests that name no document, such as `workspace/diagnostic`, and
  push diagnostics use the text the server holds (`SPC-0262`).

### Server state and protocol caches

`ServerState` (`crates/app/vlie-lsp-session/src/server.rs`, with core
lifecycle, document, and loopback event handlers registered in
`server/handlers.rs`) holds connection-local protocol state and borrows
the writer's mutable `WorkspaceData` for each serialized turn.
`WorkspaceData` contains `db: VlieDatabase`, `vfs: Vfs`, workspace
`roots` and `source_roots`, `watch: watch::Watch`,
`project_configs: Vec<(PathBuf, vlie_sync_dispatch::Config)>`,
`baseline_paths: Vec<Option<PathBuf>>`, `usages: usages::Collector`,
`diagnostics: Arc<Mutex<vlie_ide_diagnostic_reports::DiagnosticCache>>`,
`internal_changes: u64`, `db_mutations: u64`, `jobs: executor::Jobs`,
`snapshots: guard::SnapshotGuard`, `rebuilds: executor::Rebuilds`,
`indexing: Option<Progress>`, and `idle: idle::Idle`. The shared watch
holds the watch generation, `ClientCoverage` (connection owner, desired
and confirmed revisions and pending request), native watcher, scanner,
and covered configuration and build inputs (`SPC-0266`).

Each `ServerState` owns `client: Client`, `connection_roots`, the view
of workspace `roots`, `settings: EditorSettings`,
`recency: recency::Recency` (the symbols accepted from completion lists,
kept for the connection and across document closes; see `SPC-0300`),
`client_trust: vlie_sync_dispatch::TrustPolicy`,
`trust_config_dir: Option<PathBuf>`, `encoding: Encoding`,
`open: FxHashMap<PathBuf, OpenDocument>`, `delivery: Delivery`,
`registrations: Registrations`, `window: Window`,
`semantic: SemanticCache`, `completions: Superseding`,
`library: Served`, `library_root: PathBuf`,
`background: Option<priority::Budget>`, `syncs: sync::Syncs`, and
`refresh: refresh::Refresh`.

Protocol caches hold only wire identifiers, versions, hashes, and delta
encodings — never semantic facts (`REQ-1304`). Retained per-file
diagnostic reports for workspace pulls live in the shared
`vlie_ide_diagnostic_reports::DiagnosticCache` store held on
`WorkspaceData` and owned below the LSP layer:

| Cache                                          | Owning module                                                                        | Lifetime                                                                                                                                                         | Purpose                                                                                                                                                                           |
| ---------------------------------------------- | ------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `semantic: SemanticCache`                      | `semantic.rs`                                                                        | Last result per URI, at most 128 documents and 4,000,000 encoded integers. Oldest evicted; cleared on `didClose`                                                 | Last `full` encoded token array and `result_id` for `full/delta`                                                                                                                  |
| `completions: Superseding`                     | `vlie-lsp-scheduling/src/superseding.rs`                                             | Request lifetime / `didClose`                                                                                                                                    | Per-document cancellation handle for superseding in-flight completions (`REQ-1355`)                                                                                               |
| `delivery.published` / `published_descriptors` | `vlie-lsp-delivery/src/lib.rs`                                                       | Updated on publish and close                                                                                                                                     | Deduplicate unchanged diagnostic pushes (`REQ-8805`)                                                                                                                              |
| `open` (`OpenDocument::version`)               | `server.rs`                                                                          | Open to `didClose`                                                                                                                                               | Drop diagnostic pushes for superseded document versions (`REQ-1302`)                                                                                                              |
| `library: Served`                              | `vlie-lsp-editor-state/src/library_documents.rs`                                     | Fetched to `didClose`                                                                                                                                            | Track served `vlie-lib` read-only documents                                                                                                                                       |
| `refresh.declarations`                         | `vlie-lsp-delivery/src/refresh.rs`                                                   | Open to `didClose` / renumbering                                                                                                                                 | Track per-file `DeclarationHash` for connections with declaration-related refresh support                                                                                         |
| `refresh.pending_declarations`                 | `vlie-lsp-delivery/src/refresh.rs`                                                   | Refresh window                                                                                                                                                   | Track edited file IDs for deferred declaration comparisons                                                                                                                        |
| `workspace.diagnostics` (`DiagnosticCache`)    | `vlie-lsp-session` (`guard.rs`, `idle.rs`), `vlie-lsp-delivery` (`document_edit.rs`) | `didChange` bumps generation and scopes invalidation; all other non-sweep/usage writes, availability changes, unfinished edits, idle flush, and rebuild clear it | Shared retained complete (`!report.partial`) per-file reports for `workspace/diagnostic` pulls, reusing untouched files across body-only edits past Salsa LRU limits (`SPC-0262`) |

Lazy resolution of completion items, code actions, hierarchy items, code
lenses, and inlay hints is stateless via `ResolveData` (`resolve.rs`)
rather than an in-memory resolve LRU cache.

### Initialization, indexing, and capability registration

At `initialize`, an explicitly supplied workspace-folder list (including
empty or null) determines the roots. Without it, the server uses the
legacy root URI or an absolute legacy root path.

At `initialize`, the server negotiates position encoding
(`PositionCodec`), configures pull vs. push diagnostic delivery
(`delivery::Mode`), and advertises base capabilities directly in
`ServerCapabilities`: `positionEncoding`, incremental `textDocumentSync`
(`openClose`, `willSave`, `willSaveWaitUntil`, `save`), `workspace`
(folders and file operations), `executeCommandProvider`,
`textDocumentContent` (`vlie-lib`, when supported), `experimental.vlie`
(SPC-0880, REQ-3681).

The `experimental.vlie` object declares `protocol: 14`, `requests`,
`serverRequests` (`vlie/inputRequest`, which the server sends to a
client that declares `experimental.vlieInputRequest`) and
`notifications` by method name, `commands` from the execute-command
registry, `settings` as fully qualified dotted keys from the settings
registry, `initializationOptions` as `jobs`, `telemetry`, and `trusted`,
and `uriSchemes` as `vlie-lib`. The daemon and oneshot server use the
same initialization handler. The editor protocol is independent of the
IPC handshake (SPC-0755).

The initialization option registry in `protocol/initialization.rs`
provides both the advertised keys and the parser used by `initialize`.
Unknown keys and malformed values are ignored individually. `jobs`
accepts a nonnegative integer representable as `usize` and takes
precedence over the other analysis worker settings and caps the
session's analysis jobs on its scheduler. `telemetry` is a boolean,
defaulting to `false`. `trusted` accepts a boolean. `true` grants editor
trust to workspace folders, `false` refuses build sync and workspace
extension evaluation, and omission uses the per-user list in SPC-0160
(REQ-0756, REQ-0792).

After `initialized`, the server requests the client's `vlie`
configuration (`workspace/configuration`) and starts cancellable
`Indexing` progress (`REQ-8264`, `REQ-9894`). The answer to the latest
configuration request also offers each never-synced Maven, Gradle, or
Bazel folder of the session its first sync (`REQ-9953`, `SPC-0264`). The
client's configuration is requested again on
`workspace/didChangeConfiguration` from a client that supports
`workspace/configuration`, and on `workspace/didChangeWorkspaceFolders`.
Every reload (a workspace-folder change, `vlie.restart`, or a finished
build sync that changed the project model) starts a new `Indexing`
progress, whose installation reapplies the project's `.vlie.toml`
settings to the new database; a reload by itself requests no client
configuration. Indexing runs once for each workspace actor, with or
without a workspace root, because it is what raises the availability
level, and it always ends at `FullSemantic` (`REQ-9910`). Two disk jobs
share one progress token.

1. The source scan discovers all roots and reports `Indexing: N/M files`
   as the integer percentage changes, clamped to 0–100 even for large
   file counts (`REQ-8808`). Shared sibling attachment discovers one
   folder at a time. Its message includes the current folder's file
   counts and ordinal, while the overall percentage includes the
   completed folders and the fraction of the current folder. It
   therefore never decreases when another folder starts. The first
   installed open buffer enables `OpenFilesParsed` and announces the
   level. If no file is open, the main loop advances through this level
   when it receives the scan.
2. The main loop applies each workspace scan, loads the folder's LMDB
   indexes, reapplies project settings and editor overlays, sets and
   announces `FullyParsed` and schedules open-file diagnostics. The
   second job reads the classpath of the installed roots while requests
   can use workspace declarations.
3. The main loop installs the classpath, starts warming its archive
   indexes on the bounded prefetch pool (`SPC-0740`), sweeps transient
   memos, ends progress, announces `FullSemantic`, requests
   `Cause::Indexed` refreshes, registers watchers, schedules diagnostics
   and starts usage collection.
4. A reload supersedes the active progress and cancels the classpath
   warming. The server discards the superseded results of either job.
   The `shutdown` request cancels the warming without waiting on it, and
   a classpath installed after it is not warmed.

A scan of no root installs no source, and its classpath is the platform
alone: the detected JDK and the Kotlin standard library. The server
installs project configurations using the client's workspace folder
list, independently of the roots that the scan installs (`SPC-0266`).
Two sessions get the platform classpath alone:

- **No workspace root**: a client that sends no `workspaceFolders` and
  no `rootUri`, as an editor does for a single file, has nothing to scan
  and applies default project settings. The open documents reach
  `FullSemantic` against the platform classpath.
- **Canceled source scan (`REQ-9826`)**: once the client cancels
  `Indexing`, the scan job reads no further root. The main loop installs
  none of the roots, including one the job had already read, ends the
  progress with `Cancelled`, and continues unreported with the scan of
  no root. The workspace's files stay unindexed until a reload. A cancel
  that arrives after the sources are installed changes nothing, because
  those sources resolve against their classpath, which therefore always
  loads.

`ServerState::level_reached` announces every rise of the level, and it
is the only caller of `registration::level_reached`. It registers the
features the level unlocks and requests `Cause::LevelReached` refreshes,
so a client holding answers from a lower level asks again (`REQ-1383`).

Capability registration follows
`crates/app/vlie-lsp-protocol/src/registration.rs` and the feature table
in `vlie-lsp-protocol/src/registration_features.rs`. The negotiated
client capability data is constructed in `capabilities/negotiated.rs`.
Each `Feature` states its options once (`options: fn -> Value`),
deriving both `advertised` (for `initialize`) and `register_options`
(for `client/registerCapability`) from the negotiated option shape.
Rename and code action providers use boolean static advertisements when
prepare-rename or code action literals, respectively, are unsupported.
Code action documentation is included only with documentation support.
Clients declaring dynamic registration for a feature receive `Lexical`
capabilities at `initialize` and higher-level capabilities via
`client/registerCapability` when `registration::level_reached` runs
(`REQ-1303`); static clients receive all implemented capabilities in
`initialize` (`REQ-8807`). A client explicitly listing semantic token
formats without `relative` receives no semantic-token provider or
registration, and its semantic-token requests are refused. A client
omitting the semantic-token capability receives the legacy relative
provider.

| Level             | Capabilities declared in `registration::features`                                                                                                                                                     |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Lexical`         | `foldingRange`, `selectionRange`, `documentLink`, `onTypeFormatting` (triggers `\n`, `}`), `linkedEditingRange`, `formatting`, `rangeFormatting`                                                      |
| `OpenFilesParsed` | `hover`, `signatureHelp`, `semanticTokens` (`full.delta`, `range`)                                                                                                                                    |
| `FullyParsed`     | `documentSymbol`, `workspace/symbol`, `definition`, `declaration`, `implementation`, `typeHierarchy`, `moniker`                                                                                       |
| `FullSemantic`    | `documentHighlight`, `references`, `inlayHint`, `codeLens`, `documentColor`, `inlineValue`, `inlineCompletion`, `completion`, `rename`, `typeDefinition`, `callHierarchy`, `codeAction`, `diagnostic` |

The synchronous executor checks `registration::minimum_execution_level`
before cloning a snapshot or dispatching work. Early read requests
return the handler's empty success value. The registration table also
gives execution levels with the following exceptions and additions.

- References wait for a usable workspace index before running. A failed
  or canceled index returns an explicit error, and a request without
  full semantic availability reports that indexing is in progress.
- Syntax tree, metrics and content requests run at `Lexical`. The item
  tree requires `FullyParsed`.
- Completion, inline completion and document or workspace diagnostic
  pulls can return partial results from `OpenFilesParsed`. Hover,
  signature help and semantic tokens gain content at each subsequent
  level.
- Type hierarchy requests use `FullyParsed`. Call hierarchy, semantic
  resolve requests, action execution and `workspace/willRenameFiles`
  require `FullSemantic`.

Notebook sync (`notebookDocumentSync`) is not advertised; `notebooks.rs`
accepts notebook sync notifications as no-ops. Formatting
(`textDocument/formatting`, `textDocument/rangeFormatting`,
`textDocument/rangesFormatting`, `textDocument/onTypeFormatting`, and
`textDocument/willSaveWaitUntil` gated by `vlie.formatOnSave`) delegates
to the IDE owner crates and `vlie-formatter` (`SPC-0340`).

### Position encoding and document synchronization

- **Position encoding (`position.rs`, `REQ-1301`, `REQ-9814`,
  `REQ-9815`, `REQ-9911`)**: Internal offsets are UTF-8 bytes.
  `Encoding::negotiate` picks the first supported encoding in order
  UTF-8, UTF-32, UTF-16, defaulting to UTF-16 when none is listed;
  UTF-8-first negotiation avoids counting preceding code units for
  clients such as Neovim and Helix; UTF-8 columns clamp directly to the
  line and back up at most three bytes to a character boundary.
  `PositionCodec` performs all boundary conversions and clamps
  out-of-range lines and columns to end while mapping positions inside a
  multi-unit character or UTF-16 surrogate pair to the character's
  start. Byte offsets within a UTF-8 character also map to its start,
  and offsets within a CRLF break map to the end of its preceding line.
- **Empty-file, EOF, and empty-result safety (`REQ-8801`)**: Every LSP
  request handler answers cleanly for an empty file, a cursor at EOF,
  and no results, enforced by `PositionCodec::offset` clamping
  out-of-bounds and EOF positions
  (`crates/app/vlie-lsp-protocol/src/position.rs`) and `on_document`
  empty fallbacks
  (`crates/app/vlie-lsp-session/src/executor/requests.rs`).
- **Document lifecycle (`document.rs`, `REQ-8797`–`REQ-8802`)**:
- `didOpen` interns the file, sets its VFS overlay, writes it to Salsa
  at `Durability::LOW`, records its version, and calls
  `delivery::document_opened` with whether the open changed the database
  (which computes diagnostics immediately without waiting for the 200 ms
  edit debounce: in push mode publishing every open document when the
  open changed the database, because that write cancels in-flight
  publish jobs without a rerun, and only the opened file otherwise; or
  warming the memo in pull mode; requesting `Cause::FilesChanged` when
  the open mutated the database so pull clients and cross-file features
  refresh dependent open documents (`REQ-9927`); and tracking
  declaration hashes through `refresh::document_opened` for clients that
  can receive declaration-related refreshes). When `didOpen` adds an
  open document or mutates the database, it starts `usages::collect` so
  the opened file becomes eligible for usage counts. Extracted library
  copies under `library_root` are ignored so they never shadow classpath
  types.
- `didChange` applies the changes of one notification in order, reading
  each range in the text the earlier changes left (`REQ-8798`). Ranged
  changes are coalesced into one edit of the original text in
  `vlie-lsp-protocol`'s `document_edits.rs` (`REQ-8019`), from the first
  changed byte to the last: characters that the replaced range and its
  replacement share at either end are left out. The server passes that
  edit to `vlie_parse_queries::queries::edit_open_document` once per
  notification, and that call writes the file's `reparse_base`, content
  hash and content, each a separate Salsa input write. The parser
  reparses one body when the edit passes its boundary checks and guards,
  and parses the whole file otherwise, such as for an edit that spans
  two bodies. A batch that holds a whole-document change, leaves the
  text unchanged or is empty replaces the text instead, and an unchanged
  text writes no input. Each accepted notification records its document
  version. A notification with a non-increasing version is ignored and
  reported through `window/logMessage` at Error, directing the editor to
  close and reopen the document.
- `didClose` drops cached semantic tokens and served library state,
  removes the VFS overlay (`Vfs::remove_overlay`, which reloads current
  on-disk content through `Vfs::load_file`), and then acts on its
  `OverlayRemoval` outcome (`REQ-8799`):
  - `Deleted` (confirmed absence): removes the file and all of its views
    from Salsa and `Workspace::files` via `PendingChanges` as an
    internal change and calls `delivery::files_changed`.
  - `Reloaded`: writes the disk text and undecodable record to every
    view at `Durability::MEDIUM` (`REQ-1033`), rewriting every field
    when a view rises from `LOW`, even if the disk text matches the
    overlay; the write counts as an internal change whenever the text,
    the undecodable record or a view's recorded durability changes, so a
    publish job it cancels, such as one a `didOpen` started, runs again
    (`REQ-8797`), and `delivery::files_changed` runs when the text or
    record changed.
  - `TooLarge` (the file now exceeds the VFS size limit): writes empty
    text to every view at `Durability::MEDIUM` in the same way and keeps
    the file live in Salsa and `Workspace::files`; a later reload of the
    file once it is back under the limit, from a watched change or
    another open and close, restores its text.
  - `Err` (any other I/O failure, with the entry left live and unloaded
    as `FileContent::Lazy`): logs a warning and keeps the current Salsa
    state, so a permission or read error never removes a live file or
    installs stale or empty text.
  - Then runs `db.gc_sweep` only when no snapshot is outstanding,
    because a sweep cancels every snapshot as a write does; with a job
    or request running, the idle ticker's sweep reclaims the memos once
    nothing runs (`REQ-9897`). Push mode immediately publishes an empty
    set without a version and remembers a file of the working set that
    has prior diagnostics for the next cross-file check. A file outside
    the working set is forgotten, and delivery planned while it was open
    ends (`SPC-0262`, `REQ-9907`).
  - A close while indexing runs records the file's path in
    `ServerState::synced_while_indexing` for the reconciliation at index
    install.
- **Multi-compilation views**: For a physical file with multiple
  compilation views, document edits (`didOpen`, `didChange`, `didClose`)
  propagate to all `vfs.ids_of(file)` views, diagnostic delivery merges
  across all views (`SPC-0262`), and non-diagnostic document requests
  (`document::locate` -> `vfs.lookup`) answer from the file's primary
  (first compilation's) view.
- **Generated files**: A generated file (`vlie_salsa::is_generated`,
  `SPC-0150`) is indexed, analyzed and delivered like any open or
  workspace file: its compilation errors reach the client through push
  and pull whatever `.vlie.toml` says, and its configurable diagnostics
  only where `[lint].generated` is on (`SPC-0250`, `SPC-0770`). Delivery
  resolves each view's level with that view's own
  `vlie_salsa::source_origin`, with no configuration installed as with
  the setting off, and a reload that changes `[lint].generated` installs
  the affected folder's new `DiagnosticsConfig` in the database, which
  both stages and delivery read. A reload that changes only
  `[lint].exclude`, `[[lint.overrides]]` or rule parameters updates the
  installed `DiagnosticsConfig` in place, so checks run again only in
  the files whose settings changed.
- Each connection's open buffer records its text, document URI, version,
  and negotiated position encoding. A daemon transaction takes these
  owned records with its workspace snapshot and sends versioned
  `workspace/applyEdit` to version-capable owning clients outside the
  writer turn (SPC-0350, SPC-0755).
- `willSave` triggers immediate publish (push mode) or memo warm-up
  (pull mode) for the saved file; `didSave` triggers immediate publish
  of other open files and restarts background usage collection
  (`usages::collect`).
- `workspace/didChangeWatchedFiles`, the native fallback watcher and the
  background scanner (`watch.rs`, `disk_sync.rs`, `SPC-0140`) update the
  VFS (`REQ-8800`), trigger `.vlie.toml` reload or build-file sync
  prompts, and call `delivery::files_changed` once per report. The
  watcher's and scanner's events reach the main loop as `DiskChanged`
  batches from the disk batcher thread, and the scanner's snapshot
  requests as `ScannerSnapshotRequested` events answered from
  `Vfs::snapshot_for_scanner`; both carry the watch generation, and the
  main loop drops any of an earlier generation. Editor overlays take
  priority: the scanner skips every file with an overlay, and a disk
  report of an open document leaves its editor text in place. The main
  loop reads only the files a report names: a directory to rescan is
  read on a `"rescan"` disk job and a membership change is discovered on
  a `"membership"` disk job, each applied when the latest job of the
  current generation ends, and the files, directories and paths that
  wait on them are held in `ServerState::membership` (`SPC-0140`).
  `reload` stops the watcher and scanner, starts a new generation and
  forgets what `membership` held. Each indexing starts native watching
  and requests client coverage before it walks the folders
  (`watch::begin`, `REQ-8633`), so a folder change's reload and the
  indexing it starts watch the new set of folders from the first step.
  The changes reported while the source scan is in flight, by the native
  watcher or by `workspace/didChangeWatchedFiles`, wait in a buffer and
  replay in `install_index` once the scan is applied. A later indexing
  or a reload drops that buffer. Loss of buffered or disk-channel events
  and watch handoffs recover the complete covered configuration, build
  inputs and sources (`SPC-0266`). The scanner starts when the indexing
  ends (`watch::indexed`), and the watchers cover the configuration
  names and files of the extensions indexing loaded without restarting
  (`SPC-0266`).
- Document highlights (`structure.rs`) highlight resolved references
  plus declaration, falling back to same-text identifiers when
  unresolved (`REQ-8802`). CST folding ranges
  (`crates/ide/vlie-ide-symbol-queries/src/structure/folding.rs`,
  `crates/app/vlie-lsp/src/structure.rs`) fold multi-line blocks, class
  bodies, switches, `when` expressions, and lambdas keeping the closing
  brace visible via `end_line - 1`, plus multi-import groups and
  multi-line or consecutive-line comments (`REQ-8802`). One green-tree
  walk collects each node's significant-token bounds from its direct
  tokens and finished children, and folds the comment runs in token
  order. A client's `rangeLimit` bounds the number returned. The walk
  uses an explicit stack and avoids traversing each enclosing block's
  descendants again. `refresh.rs` sends `workspace/foldingRange/refresh`
  on `Cause::Indexed` (`REQ-9835`).

### Request execution, cancellation, and background jobs

Notification and main-loop event handlers alone mutate the writable
`WorkspaceData::db` on the serialized workspace writer; requests
(including commands such as `vlie.restart`, which emits a
`RestartRequested` main-loop event instead of reloading synchronously)
and background jobs never mutate the database in a request handler.
Database-reading work uses cloned `VlieDatabase` snapshots (`REQ-1305`)
on the bounded `vlie-analysis` Rayon workers of the scheduler, with
`VLIE_STACK_SIZE` (`executor.rs`, `REQ-9889`). A daemon session uses the
process-wide scheduler and async runtime (`SPC-0755`), while a
standalone server owns a private scheduler and transport runtime:

- **Dispatch and snapshot handoff (`REQ-1300`)**. Handlers pass a
  request type and a closure to the executor. The type supplies the
  method for cancellation policy. The session writer defers a request
  arriving during an unsettled editor file-operation batch before
  invoking its handler, so file IDs and URIs are read after the batch
  applies. The wait holds no snapshot or analysis permit, and later
  notifications can still run. The writer admits the handler on its
  original connection when the batch settles, or the request fails
  explicitly if the stage fails or the workspace reloads. If a
  file-operation handler unwinds, the writer reloads the workspace
  before the isolation layer reports the failure. During synchronous
  dispatch, `Priority::call` makes the background semaphore available to
  the executor. Interactive requests and admitted background work start
  immediately. When the background budget is full, a background request
  waits asynchronously without a snapshot or worker. After acquiring a
  permit, that request asks for its first snapshot through a
  `SnapshotWanted` event on the main loop. Reruns use the same event.
  Only the workspace writer prepares work and clones the database. The
  worker drops the snapshot before replying, so a write never waits for
  the main loop to poll a response.
- A background request shares its permit with its worker across reruns.
  If the client cancels the request, an active worker keeps its permit
  until it exits. A run that needs a usable workspace index
  (`Reruns::TO_COMPLETION`) releases its permit while it waits for
  indexing and reacquires one before asking for a snapshot. A turn that
  parks while indexing or membership discovery runs stays associated
  with its original connection. A peer completing a scan queues that
  turn back to the original connection's router. Every deferred snapshot
  ask also names its originating workspace identity, so the turn ends if
  the connection has moved to another workspace, even when the two
  workspaces' revision counters agree. A panic during deferred
  preparation reaches its request as `-32603 InternalError`. The waiting
  caller owns a drop guard that releases captured preparation as soon as
  the caller stops waiting. A turn whose work is gone prepares nothing
  and takes no snapshot.
- **Disk-only admission (`executor/jobs.rs`, `REQ-1300`, `REQ-1305`)**.
  Requests and notifications with owned filesystem inputs can submit
  work through `on_disk`, including build-file opening and watcher
  checks that hash changed build inputs for sync prompts (SPC-0264). The
  caller waits for a shared background permit outside the writer. The
  worker holds that permit until it exits, even when the caller cancels.
  Disk work takes no Salsa snapshot and an edit can proceed while the
  worker is blocked on the filesystem. Dispatch captures the client
  trust policy and configuration directory as owned values. The worker
  probes the trust list before and after the disk work and carries the
  resulting trust verdict with its outcome. Completed work returns to
  the originating connection's router, where delivery compares in-memory
  workspace identity, folder membership and generations, and the
  captured trust settings. A change in the worker's trust decisions
  invalidates the outcome. Neither dispatch nor delivery reads the trust
  list. Notification work also checks the watch generation. Request
  cancellation travels with deferred dispatch and is checked before
  starting work and before delivering a result or editor effect.
  Dropping the caller prevents delivery as well. A stale request answers
  `ContentModified`, and client cancellation answers `RequestCancelled`,
  without publishing a disk result or effect.
- **Model freshness checks (`staleness.rs`, `REQ-1132`, `REQ-1305`)**. A
  check of one or more folders is one `on_disk` notification job: it
  loads each model and hashes its build inputs with `check_model`
  (`SPC-0160`), holding no snapshot. Its verdicts, the anchors of the
  stale-model diagnostic and the inputs to watch, are installed only if
  the job's origin still holds, and for each folder only if no later
  check of it has started. When they are refused because the origin
  changed, such as a removed folder or a new trust, folder or watch
  generation, the folders that are still open and have no later check
  are checked again, unless the server is shutting down. A check that
  fails is logged and the last verdict stands.
- **Cancellation and reruns (`REQ-1299`, `REQ-1355`, `REQ-8309`,
  `REQ-8311`, `REQ-9816`–`REQ-9818`, `REQ-9922`)**. `SnapshotVersion`
  records internal changes, reloads, storage rebuilds and database
  writes when work arrives and when each run starts.
- **Semantic gate turns (`session/gate.rs`, `REQ-0643`)**.
  `ServerState::gate_turn` lends the immutable database, file table and
  source layout to a transform's semantic gate (`SPC-0350`), if the
  workspace stands at the revision the caller names. The gate constructs
  an independent `AnalysisDraft` and applies its proposed texts there.
  Discarding the draft on success, error or unwind leaves the editor
  revision and all snapshots intact. Requests already running answer
  once, under their original rerun policy. A real document or internal
  write still cancels work and advances the revision under the usual
  rules.
- **Staged read turns (`session/gate.rs`, `REQ-0668`, `REQ-6221`)**.
  `ServerState::staged_read_turn` validates the same revision and
  supplies immutable input state for one read of a script's staged
  texts. The script reads its own draft while the writer reserves
  admission, and retains that draft for later reads of the same proposed
  texts. A staged read never cancels editor snapshots or starts other
  work again. The script's turn finishes when it drops the loan; later
  writer turns see the original inputs.
- Client `$/cancelRequest` drops the request future and answers
  `-32800 RequestCancelled`. Each executor run shares a cancellation
  handle with the future. Dropping the future releases its unclaimed
  snapshot at once and prevents its resuming worker from obtaining
  further snapshots. A request cancelled while waiting for a permit uses
  no snapshot or analysis thread.
- **Completion superseding (`REQ-1355`)**. `ServerState::completions`
  tracks one in-flight `textDocument/completion` per document across
  reruns. The key is the canonical file path, the decoded library path,
  or the original URI for an unrecognized scheme. A newer completion for
  that document or `didClose` cancels the tracked request. The executor
  releases any unclaimed snapshot, signals the worker, drops the rerun
  receiver and answers `-32800 RequestCancelled` immediately. The worker
  checks cancellation before and after gathering candidates and before
  each eager import. Finishing or dropping a request removes only its
  own generation. Other methods and completions in other documents leave
  the request alone.
- **Deferred initial runs**. A queued request starts on the current text
  after document edits, including a diagnostic pull with
  `Reruns::NEVER`. It has no earlier snapshot to cancel. A reload or
  internal change can invalidate prepared work, in which case the same
  policy applies as for a running request. Jobs with
  `Reruns::AFTER_INTERNAL` also check the write count so an edit that
  reschedules them discards stale queued work.
- Server-cancellable requests (`textDocument/diagnostic`,
  `workspace/diagnostic`, and `semanticTokens/*` when the client
  declares `serverCancelSupport`) use `Reruns::NEVER` and answer
  `-32802 ServerCancelled` on revision cancellation, with `data`
  `{"retriggerRequest": true}` (`SPC-0262`).
- Other document requests, except references and code lenses, use
  `Reruns::AFTER_EDITS`: when a document edit cancels them
  (`internal_changes` unchanged), the executor requests a fresh snapshot
  from the main loop (`SnapshotWanted`) and reruns until they complete,
  so an edit never fails them with an error (`REQ-9818`, `REQ-9922`);
  when an internal change (reload, config change, disk change, usage
  stats) cancels them, they answer `-32801 ContentModified`
  (`REQ-9817`). LSP 3.18 restricts `-32802 ServerCancelled` to
  server-cancellable requests and advises against
  `-32801 ContentModified` for queued content edits, while
  `PriorityLayer` bounds rerun cost.
- A reload cancels the old database before it gives the files new ids
  and counts as a reload in `SnapshotVersion`. No run started before it
  goes on with the work it prepared, since that work names files by
  their old ids, except under `Reruns::TO_COMPLETION`.
- References, available code-lens requests, and irreversible edit
  requests (`workspace/willRenameFiles`) use `on_snapshot_to_completion`
  (`Reruns::TO_COMPLETION`), which reruns after any change, a reload
  included, and prepares each run's work from the server state when the
  run starts. While an indexing of the workspace is in flight
  (`executor::Rebuilds`), such a run, first run included, waits on the
  main loop with no snapshot and starts only once a usable workspace
  index is installed (or when there are no workspace folders)
  (`REQ-9865`, `REQ-9866`). If indexing is cancelled or fails without
  producing a usable index, waiting and subsequent requests that require
  the index fail explicitly (`-32803 RequestFailed` on cancellation,
  `-32603 InternalError` on failure) until a later reload installs a
  usable index.
- **Snapshot mutation guard (`vlie-lsp-session/src/guard.rs`,
  `vlie-lsp-scheduling/src/snapshots.rs`, `REQ-8796`)**: Every snapshot
  handed to the analysis scheduler waits in a `Claim` slot the worker
  takes it from when the run starts. Before a main-loop write of an
  input, `ServerState::before_db_mutation` checks
  `VlieDatabase::outstanding_snapshots()`. Above 16 live snapshots,
  `SnapshotGuard::breach` drops every snapshot no worker has claimed, so
  the write never waits for a queued run to reach a thread, and the
  write's Salsa cancellation stops the runs already running. A run whose
  snapshot the guard dropped ends as a cancellation by that write and
  follows the rules above, so the guard never changes what a request
  answers. Its rerun asks through `SnapshotWanted`, which the main loop
  handles only after the write, once every snapshot of the old revision
  has dropped. The guard keeps weak slots in a `Waiting` list
  (`vlie-lsp-scheduling/src/waiting.rs`), which purges expired slots
  when it doubles what its last purge kept (at least 16), so a burst of
  handoffs does linear total bookkeeping. The turns parked until an
  index is built use the same list with a floor of 64. Small allocations
  are retained across sequential handoffs; large underused allocations
  are reclaimed. Dropping the guard releases the queued snapshots
  without waiting for analysis threads. Document and disk changes check
  before they write: `set_text`/`set_disk_text` (`didChange`,
  existing-file `didOpen`, `didClose`) filter with `VfsChange::writes`,
  and `workspace::replay::sync_sources` admits files through the shared
  VFS disk boundary and checks `vlie_workspace::PendingChanges::writes`
  across every compilation view and the workspace file list before it
  advances `internal_changes`. A change that leaves every view's text
  hash and `undecodable` record as they are, and supplies no
  `new_language`, writes nothing once the input already holds loaded
  text, so it neither cancels snapshots nor reaches the guard; a
  `VfsChange::Modify` with `new_language: Some(_)` or one transitioning
  a `Lazy` input to `Loaded` (including `didOpen` over a lazy file)
  always writes so overlay text and cleared `undecodable` metadata reach
  Salsa without forcing a disk read. A `didChange` of ranged changes
  calls `vlie_parse_queries::queries::edit_open_document` only when they
  change the text; changes that leave it as it was take the whole-text
  path, which writes nothing and records no `ReparseBase`. Each call
  names the write it guards with a `guard::Update`: a document change
  (`didOpen`, `didChange`, `didClose` and the open documents put back
  after an index install or a reload), a disk change (watcher reports,
  the scanner, rescans, membership changes and
  `workspace::replay::sync_sources`), an index install, a classpath
  install, a configuration change, a reload, a usage count update, or a
  memo sweep. The guard logs each breach at `Warning` through
  `window/logMessage`, naming the live snapshot count, the update, the
  background permits taken of the budget's total (read before the breach
  releases anything), the snapshots it released and the claimed ones the
  write cancels, and shows a `window/showMessage` warning once at least
  three breaches fall in a sliding 60-second window, at most once every
  60 seconds.
- **Resuming work (`vlie-lsp-execution/src/resuming.rs`, `REQ-9887`)**:
  Work that runs through `spawn_resuming_job` or `on_snapshot_resuming`
  (`vlie_lsp_execution::Work` for `Resuming`) takes its snapshots from a
  `Snapshots` source rather than holding the one its run started on. The
  source hands that snapshot out first. After that, the work asks for a
  newer snapshot holding none: a `SnapshotRequest` event blocks the
  analysis thread until the main loop handles it, after the write that
  cancelled the last snapshot. The main loop grants a snapshot of its
  current revision only when the run's `Reruns` permit going on after
  the changes since the last snapshot the run took. `SnapshotVersion`
  records workspace reloads and storage-only rebuilds, both of which end
  the run's snapshot sequence. A permitted outer rerun prepares its plan
  from the active database; a storage-only rebuild without an input
  change permits every outer rerun except `Reruns::NEVER`. The main loop
  hands the snapshot over through the guard's `Claim`, which a newer
  superseding request also tracks. A refused, shed or superseded ask
  answers `None`, and the work ends its run as `Run::Cancelled`. That
  run's rerun is decided from the revision of the last snapshot the
  source handed out. The run keeps its lease, background permit
  included, across every snapshot it takes, so the guard and budget
  bounds hold across the rounds of a resuming diagnostics batch
  (`REQ-1300`, `REQ-8796`).
- **Propagated panic classification
  (`vlie-lsp-scheduling/src/execution.rs::unwound`,
  `vlie-lsp-protocol/src/cancellation.rs::revision_cancelled`)**:
  Outside the analysis driver, on `salsa::Cancelled::PropagatedPanic`,
  while holding the snapshot, the executor probes `db.has_stale_load()`
  and `db.unwind_if_revision_cancelled`. Resuming work that unwound
  after taking a newer snapshot holds none, so its source asks the main
  loop instead whether the revision moved since the last snapshot it
  handed out, or a stale lazy load marked it: every writer mutation
  counts itself in `SnapshotVersion` before it cancels the revision, and
  the writer's database sees the mark a snapshot's load made. If a write
  is waiting on the revision or a stale lazy load marked the revision,
  the propagated unwind was caused by cancellation of the waited-on
  query and becomes `Run::Cancelled`; otherwise it becomes
  `Run::Propagated`, skips all reruns (because the same revision would
  fail again), and answers `-32603 InternalError` naming the propagation
  rather than a retryable cancellation (`-32802`), except inside
  `vlie_ide_completion::completion`, which answers an empty list itself
  (`SPC-0300`), while `logging::log_panics` logs the first panic once.
- **Background jobs (`executor::spawn_job`, `spawn_resuming_job`,
  `spawn_disk_job`, `spawn_external_job`,
  `REQ-6049, REQ-6050, REQ-6060`, `REQ-3988`)**: Each job kind carries a
  monotonic generation so superseded results are dropped on the main
  loop (`on_job`, or `on_each_job` for per-document publishes). Snapshot
  jobs, resuming ones included, draw on the `PriorityLayer` background
  budget through `ServerState::background`, like background requests,
  and use `Reruns::AFTER_INTERNAL` (publish, closed-file ticks, warm-up,
  usage collection) or `Reruns::ALWAYS` (library refresh); neither
  reruns across a reload, whose installed index publishes, collects
  usages and refreshes libraries again. `spawn_disk_job` and
  `spawn_external_job` hold no Salsa snapshot, so long scans and
  external builds do not stall editor writes. Disk scans acquire
  background admission; external builds wait outside the analysis lanes.
  Timers and awaits on client replies stay ordinary async tasks.
- **Background usage collection (`usages::Collector`)**: Uses an `Idle`
  / `Running` / `Pending` state machine. Document edits
  (`delivery/documents.rs::document_changed`) transition the collector
  to `Pending` and arm the 200 ms `DebounceElapsed` timer in both push
  and pull modes. `usages::edits_paused` restarts `usages::collect` when
  `Pending`, and `didSave` runs it immediately. Opening and closing
  documents also start collection. The open views and store membership
  are captured for each snapshot, including retries. A result names the
  revision it is of (`SnapshotVersion`). It is delivered only while
  `Running` and while that revision stands. A change such as a file
  changed on disk can follow the run's last look at the database without
  starting a collection, so the main loop then discards the result and
  collects again. A discarded result emits no completion trace. A
  current result traces completion even when its counts and handles are
  unchanged. Only a change to counts or persisted handles triggers a
  database mutation, memo sweep, and `UsagesCollected` refresh.
  `ServerState::usage_collection_ready` reports whether the initial
  counts are installed and the collector is `Idle`. The attached-editor
  script test fixture checks this state alongside the expected document
  text before starting a script, since the initial, a running, or a
  debounced collection can still change its captured revision. The
  collector belongs to the workspace actor and takes a permit for the
  canonical root of each folder, shared by the processes of one user
  cache independently of their daemon build and store format, so those
  on one worktree collect in turn, and sibling worktrees, which share
  its store (`SPC-0175`), don't wait for each other (`REQ-0773`). A run
  takes them before its first query and holds them to its end
  (`vlie-lsp-usage-collection/src/permits.rs`). Its wait for them ends
  once a change cancels its snapshot. The job holds a snapshot only
  while it reads the database. It drops the snapshot before it reads a
  saved file or probes or writes a store, where it reaches no
  cancellation point, so an edit never waits for the disk or for another
  writer of the store (`REQ-6049`). It asks for the same revision again
  (`Snapshots::again`) to encode each batch of missing values. Prepared
  batches retain file IDs and owned entries; encoding resolves the
  source handles on that read. Any input change or storage rebuild in
  between ends the run as cancelled, and its rerun rules apply. A
  semantic gate in between changes no input, so the run and its result
  stand.
- **Turns at the stores (`vlie-lsp-usage-collection/src/turns.rs`,
  `REQ-6049`, `REQ-9909`)**: Collections and the shutdown flush take
  turns at a session's workspace stores. A turn covers one record of the
  files held, one probe or one write and never a query, and `Access`
  waits for it only where its run holds no snapshot. For each folder, a
  run first records which text each saved file holds
  (`CheckoutStore::hold`), then writes missing values, then runs the
  store's daily reclaim, which needs no turn. It records and writes only
  if its revision still stands when its turn comes
  (`Snapshots::current`). A write that already waits on the store can
  still finish after an edit, and it records a text the editor has left.
  Every later run therefore records the current texts in a turn after
  that write, so a reclaim keeps their values. The shutdown flush also
  checks its revision after its last write and runs again when a change
  came during it.
- Requests that need the complete workspace, including file moves, wait
  for the full indexing result before taking their next snapshot.
- **Determinism and isolation (`REQ-9880`, `REQ-9893`)**: Server-facing
  results use fixed deterministic sort keys before serialization:
  diagnostics sort stably by `(range.start, range.end)` over fixed stage
  order in `all_diagnostics`; references and locations sort by
  `(file, range.start)`; workspace symbols sort by score, name length,
  name, and `(file, range.start)`.
  `tests/crates/vlie-lsp-tests/tests/it/invalidation.rs` verifies that
  editing one document does not recompute unaffected documents.

### Diagnostic delivery and partial results

- **Shared analysis driver**. Push, document pulls, save warm-ups and
  workspace pulls use `vlie_analysis::driver` (`SPC-0130`). Document
  pulls and warm-ups analyze one file's views serially. Push publishes,
  closed-file ticks and workspace pulls run `diagnostics_resuming` as
  resuming work, and workspace pulls stream in priority order, starting
  with the active document and then other open documents. A push or
  closed-file batch goes on across the changes its
  `Reruns::AFTER_INTERNAL` permits; a workspace pull is
  server-cancellable (`Reruns::NEVER`), so it runs on its first snapshot
  alone, a change answers it `-32802`, and the client's next pull gets
  the diagnostic stages it finished back as Salsa memo hits. Source
  reports merge compilation views before computing the hexadecimal
  xxHash3 `resultId` over the serialized LSP items. Build descriptors
  receive separate compilation reports (`SPC-0262`).
- **Push order**. Pull clients never receive `publishDiagnostics`. Push
  debounces edits for 200 ms (`REQ-8803`, `REQ-8262`) with a single
  resettable session timer. The main loop checks open versions and skips
  unchanged reports (`REQ-1302`, `REQ-8805`). After publishing open
  files, cross-file checks process the closed files of the working set
  with prior diagnostics in batches of up to 16 per tick (`REQ-8804`,
  `REQ-9907`). Each tick requires the current generation. The queue
  drains without an idle timer. The same driver selects the current
  startup level for editor requests.
- **Partial result streaming (`REQ-9827`)**: `workspace/diagnostic`
  streams chunks of 64 reports (`PARTIAL_CHUNK`) via `$/progress` when
  `partialResultToken` is present. `textDocument/references`,
  `workspace/symbol`, `callHierarchy/incomingCalls`, and
  `callHierarchy/outgoingCalls` deliver their results via a
  request-bound `PartialSender` and pass their chunks through the same
  method-specific capability filter as their ordinary response. They
  return an empty final list when a `partialResultToken` is supplied.
  `PartialResultsLayer` sends every partial result before the response.
  When an internal change interrupts a request that has streamed,
  references retry on the current snapshot and deduplicate previously
  streamed locations. If a location from an earlier attempt is absent
  from the complete answer, the error response ends its token and the
  client discards those results. Other interrupted streaming requests
  end their token with an error.

### Shared mechanisms

- Completion items, code actions, hierarchy items, code lenses and inlay
  hints carry `ResolveData` version 3 with the document URI, content
  hash and a typed `ResolveItem` (`REQ-9921`). Only `resolve.rs` encodes
  and decodes these payloads. An incompatible version returns `None`.
  Locals and anonymous classes require unchanged text. Symbols resolve
  by `SymbolId` across revisions. On changed text, `quickfix` code
  actions follow the occurrence of a shown diagnostic, source actions
  match by kind and title, and Java method rewrites revalidate their
  symbols. A lost action target produces `ContentModified` (`SPC-0370`).
  On changed text, a code lens also requires its declaration at the
  listed range, and `codeLens/resolve` returns `-32801 ContentModified`
  if that check fails (`REQ-9942`, `SPC-0268`).
- **Unified document resolution (`document.rs`)**: Every document
  handler resolves workspace files, `vlie-lib:` URIs, and extracted
  library copies through `document::locate` and `Document::resolve`.
- **Single refresh dispatcher (`refresh.rs`, `REQ-9927`)**: Coalesces
  refresh causes over a 50 ms window (`COALESCE`) and sends only the
  refresh requests the client supports (`diagnostics`, `semanticTokens`,
  `foldingRanges`, `inlayHints`, `inlineValues`, `codeLenses`,
  `libraryContent`). No feature module sends `workspace/*/refresh`
  directly outside `vlie_lsp::refresh::Refresh`;
  `Feature::LibraryContent` delegates to `library::refresh(state)` as
  the dispatcher's one per-document refresh entry. Cause-to-feature
  mapping:
- `LevelReached`: `Diagnostics` (pull mode only) and `SemanticTokens`,
  the two refreshable features whose answers gain content at each level;
  no other refreshable feature answers differently below `FullSemantic`
  (`REQ-1383`).
- `Indexed`: all seven features (`Diagnostics` in pull mode only,
  `SemanticTokens`, `FoldingRanges`, `InlayHints`, `InlineValues`,
  `CodeLenses`, `LibraryContent`).
- `InlayHintSettingsChanged`: `InlayHints` only (telemetry and sync
  changes stale no client answer).
- `ConfigurationChanged`, `FilesChanged`, `DeclarationsChanged`:
  `Diagnostics` (pull mode only), `SemanticTokens`, `InlayHints`,
  `InlineValues`, `CodeLenses`.
- `DocumentEdited`: `InlineValues` only (body edits do not refresh
  `CodeLenses` on every keystroke; lenses refresh on `UsagesCollected`
  after indexing, document open or close, save, or edit pause when usage
  counts or persisted handles change).
- `DocumentPoisoned`: `Diagnostics` (pull mode only), raised off the
  main loop state through the `refresh::Requested` event (`REQ-9942`).
- `UsagesCollected`: `CodeLenses` only.
- Open documents' `file_declaration_hash` (independent of block bodies
  and source positions) is tracked in either delivery mode only when the
  connection can receive a refresh for `DeclarationsChanged`. The
  dispatcher uses the same feature-capability predicate for tracking and
  sending. An initial open records the baseline, and an edit, save, or
  duplicate open records the dirty file ID. The dispatcher compares each
  dirty file's hash once at the end of the refresh window and queues
  `DeclarationsChanged` for a changed or absent baseline. Closing a
  dirty document checks its final content before forgetting it.
  Renumbering clears cached hashes and pending IDs
  (`forget_declarations`). Push diagnostics' separate save-time
  declaration comparison is specified by SPC-0262.
- **Per-request location converter (`convert.rs`)**:
  `vlie_lsp::convert::Converter` converts service `Destination` and
  `TextRange` results into LSP `Location` and `LocationLink` values
  using `UriMapper` and `PositionCodec`. It caches each workspace file's
  and library document's URI and `LineIndex` for the lifetime of a
  single request. The converter resolves each ID to its source input
  once and the URI mapper indexes open compilation views by file ID. It
  serves every place-returning feature (definition, declaration, type
  definition, implementation, references, workspace symbols, type and
  call hierarchies, workspace edits, rename, completion imports, code
  lenses, and inlay hints). Every declaration converts with `full_range`
  as declaration range and `focus_range` (its name) as selection range,
  and `LocationLink.originSelectionRange` is the range of the name the
  request was made on (`name_at` or `library_symbol_at`). Every `file:`
  and `vlie-lib:` URI is constructed through `vlie_lsp::uri` alone
  (never by string concatenation in handlers), with `from_path`
  stripping Windows verbatim prefixes (`\\?\` and `\\?\UNC\`) and
  preserving literal POSIX backslashes. Both URI schemes accept absolute
  paths with an empty or omitted authority (file URIs also accept
  localhost), case-insensitively. Raw query or fragment delimiters,
  spaces, control characters, backslashes, invalid escapes, non-UTF-8
  paths, and NUL bytes cannot name documents. An encoded delimiter
  remains part of the path. Location conversion lives in `vlie-lsp`
  rather than the IDE owner crates because the IDE owner crates is
  unaware of URIs and the negotiated position encoding. Semantic token
  positions encode relative deltas and bypass `Converter`.

### Debug requests

The server advertises
`capabilities.experimental.vlie.requests = ["vlie/syntaxTree", "vlie/itemTree", "vlie/metrics", "vlie/textSearch"]`
(`protocol.rs`, `REQ-9958`):

- `vlie/textSearch` accepts a regular expression `pattern`, an optional
  `scope` (`workspace`, `workspaceAndDeps`, or a `sourceRoot` URI
  object), and `limit` (default 1,000, maximum 10,000). A `sourceRoot`
  URI resolves existing directory symlinks left-to-right before folding
  `.` and `..` or appending missing leaf segments. It returns locations.
  Protocol 4 omits dependency locations for confined clients that lack
  library document support (SPC-0280).

| Method            | Parameters                           | Result                                                                                |
| ----------------- | ------------------------------------ | ------------------------------------------------------------------------------------- |
| `vlie/syntaxTree` | `{ "textDocument": { "uri": ... } }` | Indented `Debug` dump of the document's full CST, or `null` if unknown (`REQ-9957`)   |
| `vlie/itemTree`   | `{ "textDocument": { "uri": ... } }` | Indented `Debug` dump of the document's `ItemTree`, or `null` if unknown (`REQ-9957`) |
| `vlie/metrics`    | Optional `{ "memory": true }`        | JSON object with pipeline, cache, and counter metrics (`REQ-8260`, `REQ-8261`)        |

- `vlie/syntaxTree` and `vlie/itemTree` output human-readable text that
  plugins display rather than parse (format tracks internal tree `Debug`
  output), and resolve library documents through the same
  `document::locate` and `on_document` path.
- `vlie/metrics` returns `availability`, `files`, `openDocuments`,
  `semanticTokenDocuments`, `libraryDocuments`, `workingSet`,
  `workCounts` (relaxed atomic counters from `vlie_analysis::counters`),
  and `phaseTimesMs` (`null` unless `VLIE_PHASES` is set). `workingSet`
  lists the active working-set patterns across workspace folders in
  workspace-folder order (`[]` when unrestricted, `REQ-9907`). The
  server installs each root's `WorkingSet`, `RootModules`, and
  `SourceLayout` claims header with the accepted scan, replaces them on
  reload and workspace-folder changes, and resolves file membership
  outside tracked Salsa queries through the deepest owning workspace
  root (`folder_holding`), consulting that root's own recorded
  `RootModules` assignment for bootstrapped files and its own
  `SourceLayout::module_at` claims for files created after bootstrap
  (including explicit unclaimed catch-all membership, falling back to
  `ModuleAssignments::module_of` only when no root claim covers the
  path), keeping duplicate module IDs and overlapping restricted roots
  independent regardless of workspace-folder order. Protocol 2 reports
  availability, files, working-set patterns, and query memory from the
  shared workspace actor for attached editors. Open-document,
  semantic-token, and library-document counts describe the requesting
  connection.
- With `memory: true`, `vlie/metrics` adds `memory` when RSS is
  available and the database has no snapshots, indexing, usage
  collection, or build sync in flight. Its `rssBytes` and optional
  `peakRssBytes` describe the process before the inspection. `queries`
  lists Salsa memo families as `{ query, memos, bytes }` ordered by
  descending bytes and then name. The ordinary metrics response omits
  `memory`. The inspection skips a busy database so it cannot cancel
  analysis.
- These methods are public protocol surface.

### Performance budgets

This table is the single authoritative home for LSP latency budgets
(other specifications cite it rather than duplicating values). Each
request class has a p95 target for documents up to 5,000 lines (1,000
for semantic tokens and formatting), measured by `cargo xtask bench lsp`
when run manually. The nightly checks in SPC-0830 exercise request
correctness and editing-session memory growth. These latency figures are
goals for the benchmark runs tracked in #4142:

| Class                      | Requests                                                                                                                                                          | Budget                                                                                                  |
| -------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| Syntax                     | document symbol, folding, selection range, document link, linked editing, on-type formatting                                                                      | 20 ms (`REQ-9881`)                                                                                      |
| One document's semantics   | hover, definition, type definition, declaration, implementation, highlight, inlay hint, code action, prepare rename, inline value, code lens, document diagnostic | 50 ms at `FullSemantic` (`REQ-9882`); hover: under 50 ms warm (`REQ-1478`), 100 ms at most (`REQ-1365`) |
| Typing                     | completion, signature help                                                                                                                                        | 50 ms (`REQ-1345`, `REQ-1366`)                                                                          |
| Private references         | references on a private symbol within a single file                                                                                                               | under 20 ms at p95 (`REQ-3900`)                                                                         |
| Semantic tokens            | cold full tokens and cached delta for a 1,000-line file                                                                                                           | 30 ms cold full (`REQ-1380`), 5 ms cached delta (`REQ-1381`), computation under 20 ms (`REQ-8385`)      |
| Formatting                 | full document formatting on a file of up to 1,000 lines                                                                                                           | under 100 ms (`REQ-3902`)                                                                               |
| Package-private references | references on a package-private symbol                                                                                                                            | under 50 ms at p95 (`REQ-1339`)                                                                         |
| Public references          | references on a public symbol with a common name                                                                                                                  | under 200 ms at p95 (`REQ-1340`)                                                                        |
| Cold public references     | first complete common public search after indexing the fixed mixed workspace                                                                                      | under 5 s (`REQ-1338`)                                                                                  |
| Workspace                  | all other references, workspace symbol, call hierarchy, workspace diagnostic                                                                                      | streamed through partial results (`REQ-9827`)                                                           |

### Memory reclamation (`REQ-4014`, `REQ-4016`)

The main loop runs its quiet-period database reclamation actions without
extra cancellation whenever no snapshot is outstanding, no indexing,
usage collection, or build sync is active, and a shared background
permit is available. A pending allocator purge marked by a 64th
`didChange` touches no database state and cancels no snapshot, so the
next one-second idle tick runs it independently of that guard and
without waiting for a quiet period or a background permit. Idle ticks
run neither once shutdown begins:

| Moment                                                 | Action                                                                                                                                                                                                                                                                                                                  |
| :----------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Every 64th `didChange`                                 | Runs `gc_sweep()` immediately after applying the edit and marks an allocator purge due so the next one-second idle tick purges the writer thread's allocator pages and requests a heap purge on all shared analysis workers off the edit path without requiring a quiet period                                          |
| No document open + 2 s quiet                           | Soft flush: clears `workspace.diagnostics` (`REQ-9897`), applies `MemoBudget::Flush` (sets bounded LRU caps to `1`), sweeps, restores pool capacities (including `[analysis] diet_trees`), and purges allocator pages (`mi_collect`); the main loop purges its heap and requests a purge on all shared analysis workers |
| Document open + 30 s quiet                             | Runs `gc_sweep()`, retaining open-document memos up to each query's capacity, then purges the writer thread's allocator pages and requests a heap purge on all shared analysis workers                                                                                                                                  |
| 5 min quiet + >250,000 Salsa structs or >100,000 memos | Clears `workspace.diagnostics` (`REQ-9897`), rebuilds `VlieDatabase` in place via `rebuild_into` (preserving `FileId`s, VFS, per-file durabilities, open documents, and published diagnostics without disk I/O), then runs a soft flush                                                                                 |

The workspace owns one idle ticker, bound to its current leader.
Rehoming or reattaching a connection replaces the ticker and binds the
daemon memory link to the new transport. Departure of the leader stops
the old ticker.

The server loads per-folder persisted handles before reapplying open
documents. Each folder’s store tracks files under its canonical VFS
root, including files added by disk notifications and rename
destinations. The initial scan, editor overlays, and disk events use
`vlie_core::logical_path` on the canonical VFS path for the same store
key. Client URIs retain the editor’s folder spelling.

Background usage collection and `shutdown` both flush missing content
indexes for saved files and missing or stale usage lists for saved open
document views. Unopened files contribute usage counts only from current
archives (`REQ-1007`). The shutdown flush waits for the latest pending
membership discovery to settle before taking its snapshot, including on
a retry after cancellation, so it writes indexes for the reconciled
workspace order. Each run asks the store about every saved file,
whatever the file’s handle names, because a reclaim can have removed the
values since the handle was attached. The worker excludes unsaved editor
text and checks each batch’s store keys before writing. After collection
the main loop attaches new handles to the files whose handle lacked a
table and to those whose values the run wrote (`SPC-0175`). An unsaved
declaration change prevents the worker from replacing saved usage lists
with resolutions from the editor overlay.

The default `[analysis] memory_limit` is 1907 MiB, the largest whole MiB
below the 2 GB target. With a document open, the main loop checks RSS
before handling client activity and on the idle ticker, once indexing
and usage collection finish. At three quarters of the memory limit, it
asks the kernel to release clean pages from idle workspace mappings so
upcoming requests have room for their working sets. Each store skips
this step while a transaction holds its mapping gate. If the attempt
leaves RSS at or above its preceding reading, the server waits a second
before trying again, or until RSS grows by a sixteenth of the limit over
the reading after that attempt, which store pages faulting back in can
do.

With all documents closed, the server checks RSS after each idle flush
or measurement. Above the memory limit, it releases clean pages from
idle workspace mappings and samples RSS again. If RSS still exceeds the
limit, the server rebuilds the database, flushes bounded memos and
purges the allocator. A rebuild preserves the inputs, including source
text. If RSS remains above the limit, another memory-triggered rebuild
waits for growth of at least one eighth of the configured limit beyond
the last post-rebuild reading. A reading at or below the limit or a
change to the limit resets this rule. Zero disables both RSS checks. The
separate memo and struct ceilings still apply. The server traces
`idle memory flushed` once an idle flush and any resulting rebuild
finish. The reference workload and RSS gate are specified in `SPC-0830`.

A daemon that passes its memory budget asks each session it hosts for
memory (`SPC-0755`). The main loop admits a soft flush on the background
lane whatever the quiet time. While a snapshot, indexing, usage
collection or build sync would be cancelled by it, or no background
permit is available, the request stays pending. The daemon repeats it
until the session flushes or the budget holds.

Each idle action runs at most once per quiet period. Client activity
starts a new one, and so does the departure of a connection, whose
closed documents no longer need their analysis. The
background/housekeeping messages (`$/cancelRequest`, `$/setTrace`,
`$/progress`, `window/workDoneProgress/cancel`,
`workspace/didChangeWatchedFiles`) do not reset the quiet timer, whereas
`workspace/diagnostic` pulls do. Soft flushes leave the asynchronous
stub cache writer untouched; the server flushes the stub cache once at
exit.

### Release notice

After the initialized notification, a system language server starts a
background release check (`REQ-0797`) carrying the session log context.
A thread-start failure is logged as a warning. A successful check sends
an informational `window/showMessage` if a newer release in its channel
has not already been announced to the user. The shared CLI state limits
the request and notice frequency (`SPC-0884`). Offline roots, bundled
servers, CI and user opt-outs suppress the check.

## Failure paths

| Source                                                                 | Behavior                                                                                                                                                                                                                                                                                    |
| ---------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Client `$/cancelRequest`                                               | Future dropped; `-32800 RequestCancelled` (`REQ-1299`)                                                                                                                                                                                                                                      |
| Newer `textDocument/completion` for same document, or `didClose` of it | Earlier completion superseded immediately; unclaimed snapshot released, rerun receiver dropped, worker flag tripped; `-32800 RequestCancelled` (`REQ-1355`)                                                                                                                                 |
| New revision during a server-cancellable request                       | `-32802 ServerCancelled` (`REQ-9816`)                                                                                                                                                                                                                                                       |
| Project reload or configuration change mid-request                     | `-32801 ContentModified` (`REQ-9817`); references, available code lenses, and `workspace/willRenameFiles` re-prepare against the rebuilt workspace once a usable index is installed, and fail explicitly (`-32803 RequestFailed` / `-32603 InternalError`) if indexing is canceled or fails |
| Document edit mid-request, for any other request                       | Rerun on the new revision; returns fresh result (`REQ-9818`)                                                                                                                                                                                                                                |
| >16 outstanding snapshots at a database mutation                       | Unclaimed queued snapshots dropped and running work cancelled by the write; each run then follows the cancellation rows above, logged via `window/logMessage`; `window/showMessage` warning at 3+ breaches in 60 s (`REQ-8796`)                                                             |
| Handler panic                                                          | `-32603 InternalError`; server continues serving (`REQ-1297`); a panic inside `vlie_ide_completion::completion` instead answers an empty incomplete list (`SPC-0300`)                                                                                                                       |
| Notification or loopback event handler panic                           | Reported through `window/logMessage` and `window/showMessage`; server continues serving; a document whose change didn't finish answers `-32801 ContentModified` until a `didOpen` of it returns (`REQ-9942`)                                                                                |
| Panic propagated from a Salsa cycle head                               | `-32603 InternalError`; first panic logged once (`REQ-8309`, `REQ-8311`); inside `vlie_ide_completion::completion` an empty incomplete list unless the revision was cancelled (`SPC-0300`)                                                                                                  |
| Malformed body, invalid envelope, batch or invalid response            | Answered with `-32700` or `-32600`; session continues (`REQ-9810`)                                                                                                                                                                                                                          |
| Broken framing, a length past 64 MiB, or a stream ending mid-message   | Reason on standard error; exit `1` (`REQ-9810`)                                                                                                                                                                                                                                             |
| Client sends but doesn't read                                          | Reading stops at the limits of the transport; every request is answered once the client reads                                                                                                                                                                                               |
| Request before `initialize`                                            | `-32002 ServerNotInitialized` (`REQ-1296`)                                                                                                                                                                                                                                                  |
| Duplicate `initialize` or request after `shutdown`                     | `-32600 InvalidRequest` (`REQ-1296`)                                                                                                                                                                                                                                                        |
| Client sends `exit`                                                    | Exit `0` after `shutdown`, `1` otherwise                                                                                                                                                                                                                                                    |
| Client process exits or stdio closes before `exit`                     | Exit `1`, `runtime.shutdown_background` abandons in-flight background work within 5 s (`REQ-8794`, `REQ-9959`)                                                                                                                                                                              |
| Capability or wire form undeclared by client                           | Stripped or downgraded by `CapabilityFilter` (`REQ-9819`, `REQ-9820`)                                                                                                                                                                                                                       |
| Client lists no supported position encoding                            | Defaults to UTF-16 (`REQ-9814`)                                                                                                                                                                                                                                                             |
