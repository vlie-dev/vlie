---
id: SPC-0262
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-9827,
    REQ-9830,
    REQ-9832,
    REQ-9855,
    REQ-9856,
    REQ-9857,
    REQ-9858,
    REQ-9877,
    REQ-9887,
    REQ-9907,
    REQ-9942,
    REQ-9944,
    REQ-9997,
  ]
---

# LSP diagnostic delivery

## Status

| Field          | Value                                                                                                                                                                                                                                                                                        |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | Implemented                                                                                                                                                                                                                                                                                  |
| Owning modules | `crates/ide/vlie-ide-diagnostic-reports/src/lib.rs`, `crates/ide/vlie-ide-diagnostic-reports/src/cache.rs`, `crates/app/vlie-lsp-delivery/src/`, `crates/app/vlie-lsp-session/src/delivery.rs`, `delivery/`, `refresh.rs`, `crates/app/vlie-lsp-protocol/src/diagnostics.rs`, `diagnostics/` |

Pull diagnostics (`textDocument/diagnostic`, `workspace/diagnostic`,
`workspace/diagnostic/refresh`), debounced push diagnostics
(`textDocument/publishDiagnostics`), save-triggered recomputation
(`willSave`/`didSave`), Markdown code-span messages, multi-compilation
view merging, and build-descriptor compilation diagnostics are all
implemented in `crates/app/vlie-lsp`.

## Scope

LSP 3.18 wire definitions:
[push diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics),
[document diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_diagnostic),
[workspace diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_diagnostic),
[pull diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_pullDiagnostics),
[workspace/diagnostic/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#diagnostic_refresh).

This specification defines how `vlie-lsp` delivers diagnostics to LSP
3.18.0 clients in pull or push mode from one shared diagnostic
computation. Diagnostic semantics, suppression, and severity resolution
are owned by `SPC-0230` and `SPC-0240`, and overall LSP transport and
cancellation rules by `SPC-0260`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Delivery mode selection and shared computation

```mermaid
flowchart LR
 ANA["vlie_analysis driver & compilation_diagnostics"] --> SVC["vlie_ide_diagnostic_reports (shared reporting)"]
 SVC --> DIAG["vlie_lsp::diagnostics (file_diagnostics_from_reports, descriptor_reports)"]
 DIAG --> PULL["Pull mode (textDocument/diagnostic, workspace/diagnostic)"]
 DIAG --> PUSH["Push mode (200 ms debounced publishDiagnostics)"]
 REF["vlie_lsp::refresh (50 ms coalesce)"] --> PULL
```

- **Mutually exclusive modes (`REQ-9858`)**: `Delivery::configure`
  (`delivery.rs`) selects `Mode::Pull` when the client declares
  `textDocument.diagnostic` (`Negotiated::pull_diagnostics`) and
  `Mode::Push` otherwise. A pull client never receives
  `textDocument/publishDiagnostics`. Supporting both modes as mutually
  exclusive choices backed by one query avoids denying pull clients
  workspace diagnostics or wasting work on closed files (as push-only
  does), avoids leaving clients without `textDocument.diagnostic`
  support with no diagnostics (as pull-only does), and prevents
  duplicate diagnostics from running both simultaneously. Reconsider
  defaulting to pull mode if a widely used editor client advertises
  `textDocument.diagnostic` pull support while mishandling
  `workspace/diagnostic/refresh` such that users see stale diagnostics.
- **Shared driver (`SPC-0130`)**. Push and workspace pulls flatten each
  physical file's views into contiguous analysis units. The server
  resolves jobs from the client's `jobs` initialization option,
  `VLIE_JOBS`, project `[analysis] jobs`, then automatic detection, and
  treats that count as a maximum: a batch runs as many of those workers
  as the background budget has permits free when it starts, beyond two
  it leaves for other background requests. All editor sessions in a
  daemon share that budget, and each batch runs serially when that is
  fewer than two (`SPC-0260`). `Schedule::PriorityFirst` places the most
  recently opened, edited or saved document's views before other open
  views. Push publishes, closed-file ticks and workspace pulls run the
  batch on `diagnostics_resuming` as resuming work
  (`vlie-lsp-delivery/src/batch.rs`, `SPC-0260`): the plan is made on
  the run's first snapshot, a round a change cancels requeues the whole
  batch on a newer snapshot the executor grants within the same Salsa
  storage under the run's rerun rules, and the diagnostic stages whose
  dependencies retain valid values and durability come back as Salsa
  memo hits (`REQ-9887`, SPC-0110). A storage rebuild ends the run's
  snapshot sequence, so an allowed outer rerun prepares its own plan. A
  push or closed-file batch's `Reruns::AFTER_INTERNAL` grants a round
  after an internal change. A workspace pull is server-cancellable, so
  its `Reruns::NEVER` grants none: a change ends the pull with
  `-32802 ServerCancelled`, and the client's next pull finds the stages
  the cancelled one finished memoized. Every report is rendered on the
  snapshot of the round that produced it, and build descriptors on the
  snapshot of the round that finished. Document pulls and save warm-ups
  use `diagnostics_for_streaming_at` with `Schedule::Given` and
  `Jobs::Serial` on the request's own snapshot.
- **Rendering**. `file_diagnostics_from_reports` merges precomputed
  diagnostics, resolves each diagnostic's level before configuration per
  view from `vlie_salsa::diagnostic_level` (`REQ-3418`), selects the
  configuration from the view's workspace folder on the same snapshot
  (`REQ-9944`), applies configured severities through
  `FileDiagnosticsConfig::resolve` with each view's
  `vlie_salsa::source_origin`, drops disabled codes and converts byte
  ranges with `PositionCodec`. Related locations share the request's
  converter for the report, reading each related file's text and line
  index once even when many findings refer to it. Tags, code-description
  links and related information pass through the client capability
  filter.
- **Internal-error logging
  (`vlie-lsp-delivery/src/lib.rs::log_internal_errors`, `REQ-9822`)**
  checks the outgoing codes against
  `DiagnosticKind::JInternalError.code()` (`J90001`) and
  `DiagnosticKind::KInternalError.code()` (`K90001`). Push and pull
  delivery log each matching message with its document URI through
  `window/logMessage` at type `Error` when sending a changed file
  report.
- The driver runs only the diagnostic stages available at the current
  startup level, reduced by the per-file parse-error or parse-duration
  cap (`SPC-0240`). Push and pull share the content-keyed parse
  observation and untracked stage selection. A parse performed during
  warm-up or Kotlin declaration hashing retains its cap when a later
  pull reads the memo.
- **Partial file reports (`REQ-1228`)**. Push and pull delivery append
  `[partial analysis]` to each diagnostic message when any view of its
  physical file has a partial analysis report. The rendered items also
  carry `data.partial = true`, which reaches clients that declare
  diagnostic data support. The marker is part of the serialized items
  used to compute `resultId`. Streamed workspace reports use the same
  capability filter as the workspace response.
- **Provider identifier**. The static capability and dynamic
  registration announce `vlie`, a single provider with inter-file
  dependencies and workspace diagnostics. A document or workspace pull
  may omit the optional identifier or select `vlie`. An explicitly
  different identifier returns `InvalidParams` before planning
  diagnostics.
- **Stable `resultId` (`REQ-9855`)**: `diagnostics::result_id` hashes
  the JSON-serialized `Vec<LspDiagnostic>` with `xxh3_64` (16 hex
  digits), so two revisions yielding identical diagnostics produce the
  same `resultId`.
- **Markdown messages (`REQ-9877`)**: When the pull client declares
  `textDocument.diagnostic.markupMessageSupport`,
  `diagnostics::message::markdown_message` escapes template prose and
  wraps each interpolated argument in a CommonMark code span (stripping
  surrounding single quotes from placeholders such as `'{0}'`). The
  lines of an argument are joined with single spaces, because a blank
  line would end the span, and an argument that begins and ends with a
  space gets one more at each end, because a renderer strips one. An
  empty argument, which no span can hold, and a placeholder without an
  argument keep the template's quotes. The compilation names of an
  ` [only in <comp>, ...]` suffix are escaped as template prose is. Push
  reports and pull clients without markup support carry plain-text
  messages. The capability filter renders the Markdown content of a
  diagnostic to plain text, including diagnostics listed in code
  actions, while preserving literal plaintext messages.

### Working-set scope

`delivery.rs::delivered_views` and the targets of the delivery batches
apply one rule before any work is planned (`REQ-9907`): delivery
analyzes a file that a document of the connection has open, or whose
module is in the working set (`ServerState::file_in_working_set`,
`SPC-0260`). No working set holds every file.

- A closed file outside the working set is no target of a workspace pull
  or a closed-file tick, and a document pull, a save warm-up and the
  diagnostics that code actions and refactor options read (`Shown`) get
  no views for it, so its bodies are never analyzed for diagnostics. A
  document pull answers an empty report. Build descriptor diagnostics
  are compilation-wide and stay.
- An open document admits its physical file across all its compilation
  views, and no other file of the module.
- Navigation and name resolution read every module.
- Admission is read when work starts, so work that waits for a
  background permit can't analyze a file that has since left it.
  Document pulls and warm-ups take their views from the server state at
  each start. A batch records how often a close had withdrawn a file
  when it was planned (`vlie-lsp-delivery/src/batch.rs::Admission`) and
  ends, before its first round or a resumed one, when that count moved.
  The close that moved it publishes the open documents again in push
  mode, which also queues the closed files anew, and a workspace pull
  answers `-32802 ServerCancelled`. A round already running on the
  closing revision is not stopped, and its report for the closed
  document is discarded.

### Pull mode

- **`textDocument/diagnostic` (`REQ-9855`, `REQ-9997`)**: Runs on a
  snapshot via `on_snapshot` (server-cancellable, `Reruns::NEVER`).
  Returns `RelatedUnchangedDocumentDiagnosticReport` when
  `previousResultId` matches `report.result_id`, and
  `RelatedFullDocumentDiagnosticReport` otherwise (with
  `related_documents: None`). A pull for a poisoned document answers
  `-32801 ContentModified` (`SPC-0260`, `REQ-9942`). When the URI does
  not name a workspace source file, the handler checks
  `descriptor_reports` for a matching module build descriptor.
- **`workspace/diagnostic` (`REQ-9856`, `REQ-9827`)**. The batch
  delivers open files first (active open file first, then other open
  files in workspace order) and closed files in workspace order, merging
  cached and uncached reports into that exact sequence. Workspace pulls
  retain complete (`!report.partial`) per-file reports in the shared
  `vlie_ide_diagnostic_reports::DiagnosticCache` on `WorkspaceData`,
  guarded by a monotonic generation and the database's
  `AvailabilityLevel`. On a single-file `didChange` edit whose
  `CrossFileSurface` (declaration hash plus Kotlin `contract { ... }`
  effects) is unchanged, only the edited views, cached files whose
  diagnostics hold a `related` location into an edited view, and cached
  files with a pre-deduplication `J06010` source-path miss are
  invalidated; untouched files render from their retained reports
  without re-running evicted Salsa memos. Cross-file surface changes,
  edits started against an empty cache, open/close/disk/index/classpath/
  configuration/reload/gate writes, availability-level changes,
  unfinished document changes, and idle memory reclamation (`flush` and
  `rebuild`) clear the cache. For uncached targets, as each physical
  file's last view arrives, the server merges all its views into one
  report; a target lacking a source input has no driver event, so its
  slot is completed with an empty source report before later targets are
  emitted. A file one of whose views a change cancelled gets no report,
  since the pull then ends. Matching `previousResultIds` yield unchanged
  reports. Clean files without a prior result are omitted. Files the
  pull leaves out that have a prior nonempty result, such as closed
  files outside the working set or deleted paths, receive empty full
  reports in deterministic sorted URI order. A poisoned document is
  reported like any other, from the text the server holds. Build
  descriptors follow the sources. With a `partialResultToken`, every 64
  reports form a `WorkspaceDiagnosticReportPartialResult` sent via
  `$/progress`. A final short chunk carries any remainder and the
  response has an empty `items` list. The pull is server-cancellable
  whatever the client declares, so its batch takes no second round: a
  change answers it `-32802 ServerCancelled`, after any chunks it
  already streamed, and the client pulls again.
- **`workspace/diagnostic/refresh` (`REQ-9857`)**: For a connection that
  supports any declaration-related refresh, `refresh.rs` keeps the open
  document's `vlie_ide_invalidation::file_declaration_hash` (which
  excludes block bodies and positions). Edits and saves mark the
  document dirty. At the end of the 50 ms refresh window the dispatcher
  compares each dirty document's current hash against its baseline once.
  A change or an absent baseline after renumbering queues
  `DeclarationsChanged`. `Refresh` coalesces declaration changes with
  `Cause::Indexed`, `Cause::ConfigurationChanged`,
  `Cause::FilesChanged`, `Cause::DocumentPoisoned` (a document change
  that didn't finish, `REQ-9942`), or `Cause::LeftWorkingSet` (a
  document outside the working set closed, `REQ-9907`) over the window
  and sends `workspace/diagnostic/refresh` if `mode == Mode::Pull` and
  the client declares `workspace.diagnostics.refreshSupport`. The daemon
  bridge also requests a diagnostic refresh from a supporting editor
  after restoring its session on daemon loss (SPC-0755).

### Push mode, open, and save hooks

- **`textDocument/didOpen` (`REQ-8797`, `REQ-9858`, `REQ-9927`)**. The
  opened document becomes the most recently active file. Push mode
  bypasses the debounce and schedules diagnostics for every open
  document if the open changed the database, since that write cancels
  in-flight publishes. If the database is unchanged, it publishes the
  opened document before rechecking closed files with prior diagnostics.
  Pull mode warms the opened document's Salsa memos. Database changes
  request `Cause::FilesChanged` to refresh dependent features.
  `refresh::document_opened` records an initial declaration hash only
  for clients that support declaration-related refreshes. A duplicate
  open queues a comparison without replacing the prior baseline.
- **Open files**. Document edits and disk changes debounce for 200 ms. A
  single timer task per delivery session (spawned through the
  `DebounceTimer` port) resets to the latest edit generation and ends
  when the delivery state drops, so rapid edits do not accumulate
  sleeping tasks. The current debounce, configuration changes and save
  hooks submit open views to the driver on a snapshot, which runs the
  stages of the current startup level, so no type, flow or semantic
  finding is published before `FullSemantic`. The main loop publishes
  open files before build descriptors, checks document versions
  (`REQ-1302`), and suppresses matching result IDs (`REQ-8805`). The
  version reaches clients that declare
  `textDocument.publishDiagnostics.versionSupport`; the server checks
  the version before publication for every push client.
- **Poisoned documents (`REQ-9942`)**. Push delivery doesn't single out
  a poisoned document: a later publish computes it from the text the
  server holds. Its `didChange` is dropped, so it arms no debounce.
- **Close (`REQ-8799`)**. Closing, of a poisoned document too, restores
  disk content and immediately publishes an empty set without a version.
  If a declaration comparison is pending, the dispatcher checks the
  final content before forgetting the file, so a saved declaration still
  refreshes dependent documents when the editor closes it within the
  collection window. If the file had diagnostics, the server retains its
  URI and records the empty result ID so a clean disk report needs no
  further notification. For a file outside the working set the server
  instead drops its push state and queued recheck, and requests
  `Cause::LeftWorkingSet`, so a pull client that supports refresh pulls
  again (`REQ-9907`).
- **Closed files (`REQ-8804`)**. After open reports for a cross-file
  trigger, the main loop queues closed files with prior nonempty reports
  in file ID order. Each `publish-closed` snapshot job analyzes up to 16
  files together. The main loop sends changed reports without versions,
  clears missing files, removes clean files and their retained result
  IDs from consideration and skips reopened files. A closed file is a
  delivery target only while it holds a prior report, as a `PriorReport`
  demand of the diagnostic scope (`SPC-0220`), so the full-CST
  diagnostics that recheck runs are the one case of a closed file
  receiving them without a request. Another tick starts only while the
  generation is current and the queue has work. No idle timer drives
  this queue. A workspace reload remaps open IDs and clears old closed
  reports. Before queuing, the server drops and clears the closed files
  outside the working set, and it rejects a closed-file report for one,
  so a scope that another editor's reload changes applies to pending
  rechecks (`REQ-9907`).
- **`textDocument/willSave` (`REQ-9832`)**: Bypasses the 200 ms debounce
  — immediately schedules a push publish for the saved document in push
  mode, or spawns a `warm` background job in pull mode to populate Salsa
  memos before the client pulls.
- **`textDocument/didSave` (`REQ-9830`)**: In push mode, compares the
  saved file's declaration hash against the one recorded for the
  diagnostic publication baseline. When that hash changes, it
  immediately schedules a publish of the other open documents whose
  compilations can read the saved file. In both modes,
  `refresh::document_changed` queues a declaration comparison for the
  refresh window when the client supports it.

### Multi-compilation views and build descriptors

- **Multi-compilation merging
  (`vlie_ide_diagnostic_reports::merge_reported_views`)**: When a
  physical file belongs to multiple compilations, each view resolves its
  own per-file base level (`vlie_salsa::diagnostic_level`) and
  configured severity (`FileDiagnosticsConfig::resolve`, with the view's
  `vlie_salsa::source_origin`) before diagnostics are merged across
  views (keeping the most severe level when two views report the same
  diagnostic at different feature-gated levels); diagnostics reported by
  only a subset of views receive a ` [only in <comp>, ...]` suffix
  (prefixed with `<module>:` when views span multiple modules), matching
  `vlie check`.
- **New files in a shared root (`REQ-9906`)**: A file new on disk joins
  the workspace at once in at most one compilation, and in the others
  when the membership discovery that runs off the main loop is applied
  (`SPC-0140`). A document opened in between is published at once
  (`REQ-8797`) from the one view it has. Applying the discovery gives
  the open document its other views, with the editor's text, and
  schedules a publish of the open documents, which replaces that report
  with the merged one.
- **Compilation-level diagnostics
  (`vlie-lsp-delivery/src/descriptors.rs`, `REQ-9997`, `REQ-9907`)**:
  Position-less module diagnostics from
  `vlie_ide_diagnostic_reports::report_compilations` are delivered on
  each module's build descriptor (`pom.xml`, Gradle build file, or
  `.vlie/project.json`) with an empty range at `0:0`, at the level the
  files of the compilation give them (`SPC-0250`). When a workspace
  folder has an active working set (`REQ-9907`), descriptor
  initialization and module-owned compilation findings are filtered by
  the folder's installed working-set selection before grouping by
  descriptor path (including shared descriptor paths) across push,
  workspace pull, and document pull, with duplicate module IDs across
  workspace folders kept independent by root-qualified compilation keys;
  workspace-level configuration advisories (`J33061` and `J33062`)
  remain active. Delivery indexes descriptor reports by canonical path,
  grouping aliases that name the same file, and looks up source paths
  directly in this index. It retains the descriptor's path spelling for
  standalone reports and their order. Push publishes descriptors only
  once `FullSemantic` is reached so an incomplete index never clears
  live descriptor reports, emits descriptors without a document version,
  and emits an empty report only to clear a prior non-empty one
  (including when a reload removes a module from the working set). A
  pending descriptor publication can arrive between source publications,
  including a close and the ensuing closed-file recheck.
  `workspace/diagnostic` and `textDocument/diagnostic` include
  descriptor reports. Configuration advisories `J33061` and `J33062`
  with no build descriptor are deduplicated by code and optional
  arguments and shown through `window/showMessage` once per active fault
  in both delivery modes. A baseline hides such an advisory when it
  records it on the `.vlie/project.json` of the advisory's workspace
  root, or of the first configured folder when the advisory is about no
  single root (`REQ-1269`). `-Werror` (`J33002`) is intentionally
  omitted because delivery does not evaluate compilation-wide warning
  totals.
- **Stale-model diagnostic (`staleness.rs`,
  `vlie-lsp-delivery/src/descriptors.rs::descriptor_reports`,
  `REQ-1132`)**: A disk-only freshness check (`SPC-0260`) computes each
  workspace folder's `check_model` (`SPC-0160`) when indexing installs a
  scan, when a path its build inputs cover changes, after complete watch
  coverage recovery (`SPC-0266`), and when a sync ends without
  reloading. The check canonicalizes the diagnostic anchor paths, so
  aliases share one identity. Delivery publishes `J33063` with an empty
  range at `0:0` on each anchor of a stale folder (including the model
  itself when its recorded feature level is too low or hashes are
  missing), beside any compilation diagnostic of that file, in push,
  document pull and workspace pull. A file that stops being a build file
  with something on it gets an empty report: push clears what it
  published there, and a workspace pull answers empty for a file the
  client holds a result for that it no longer reports. A client holds
  one list per file, so while a build file is open, or closed with
  source diagnostics still rechecked, such as a `build.gradle.kts`, its
  one report holds both its source diagnostics and what goes on it as a
  build file. Closing a build file schedules a publication of the latter
  again.

## Failure paths

A document pull or warm-up whose driver batch a change cancelled resumes
the snapshot executor's Salsa cancellation unwind. A resuming batch
whose executor refuses a newer snapshot ends its run as cancelled.
Diagnostic pulls answer `-32802 ServerCancelled` on revision
cancellation, with `data` `{ "retriggerRequest": true }`, as every
server-cancellable request does. Push, closed-file and warm-up jobs use
`Reruns::AFTER_INTERNAL`: an internal change, such as new usage counts,
lets a push batch go on on the newer revision, and an edit drops it,
because the edit's debounced publish does its work again. The stages of
finished units remain reusable through Salsa memoization.

Pull mode holds no per-file `resultId` cache on the server (the client
supplies `previousResultId` on every request). Push mode stores
last-published `result_id`s in `Delivery::published` (per `FileId`) and
`Delivery::published_descriptors` (per descriptor path) and
`Delivery::saved_declarations` (per-open-file declaration publication
baselines). For connections with declaration-related refresh support,
`Refresh::declarations` stores per-open-file `DeclarationHash`es and
`Refresh::pending_declarations` records dirty file IDs until the next
refresh window. Closing a file removes both entries. File-ID renumbering
clears both collections.

| Source                                        | Behavior                                              |
| --------------------------------------------- | ----------------------------------------------------- |
| New revision during a document/workspace pull | `-32802 ServerCancelled`; client retries (`REQ-9816`) |
| Unknown or stale `previousResultId`           | Full diagnostic report returned                       |
| Document edited before push job returns       | Stale report dropped on version mismatch (`REQ-1302`) |
| Client without pull support                   | Debounced push delivery (`Mode::Push`)                |
