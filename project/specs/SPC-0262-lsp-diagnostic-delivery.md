---
id: SPC-0262
artifact: spec
status: live
revised: 2026-12-24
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
    REQ-9942,
    REQ-9997,
  ]
---

# LSP diagnostic delivery

## Status

| Field          | Value                                                             |
| -------------- | ----------------------------------------------------------------- |
| Implementation | Implemented                                                       |
| Owning modules | `crates/vlie-lsp/src/delivery.rs`, `diagnostics.rs`, `refresh.rs` |

Pull diagnostics (`textDocument/diagnostic`, `workspace/diagnostic`, `workspace/diagnostic/refresh`), debounced push diagnostics (`textDocument/publishDiagnostics`), save-triggered recomputation (`willSave`/`didSave`), Markdown code-span messages, multi-compilation view merging, and build-descriptor compilation diagnostics are all implemented in `crates/vlie-lsp`.

## Scope

This specification defines how `vlie-lsp` delivers diagnostics to LSP 3.18.0 clients in pull or push mode from one shared diagnostic computation. Diagnostic semantics, suppression, and severity resolution are owned by `SPC-0230` and `SPC-0240`, and overall LSP transport and cancellation rules by `SPC-0260`.

## Boundary

This specification governs the owning workspace crate(s) listed in `## Status`. Callers interact exclusively through the public traits, Salsa queries, and data structures documented in `## Behaviour`; cross-layer dependencies follow the workspace layer hierarchy enforced by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Delivery mode selection and shared computation

```mermaid
flowchart LR
 ANA["vlie_analysis driver & compilation_diagnostics"] --> DIAG["vlie_lsp::diagnostics (file_diagnostics_from_reports, compilation_reports)"]
 DIAG --> PULL["Pull mode (textDocument/diagnostic, workspace/diagnostic)"]
 DIAG --> PUSH["Push mode (200 ms debounced publishDiagnostics)"]
 REF["vlie_lsp::refresh (50 ms coalesce)"] --> PULL
```

- **Mutually exclusive modes (`REQ-9858`)**: `Delivery::configure` (`delivery.rs`) selects `Mode::Pull` when the client declares `textDocument.diagnostic` (`Negotiated::pull_diagnostics`) and `Mode::Push` otherwise. A pull client never receives `textDocument/publishDiagnostics`. Supporting both modes as mutually exclusive choices backed by one query avoids denying pull clients workspace diagnostics or wasting work on closed files (as push-only does), avoids leaving clients without `textDocument.diagnostic` support with no diagnostics (as pull-only does), and prevents duplicate diagnostics from running both simultaneously. Reconsider defaulting to pull mode if a widely used editor client advertises `textDocument.diagnostic` pull support while mishandling `workspace/diagnostic/refresh` such that users see stale diagnostics.
- **Shared driver (`SPC-0130`)**. Push and workspace pulls flatten each physical file's views into contiguous analysis units. The server resolves jobs from the client's `jobs` initialization option, `VLIE_JOBS`, project `[analysis] jobs`, then automatic detection, and treats that count as a maximum: a batch runs as many of those workers as the background budget has permits free when it starts, beyond two it leaves for other background requests, and serially when that is fewer than two (`SPC-0260`). `Schedule::PriorityFirst` places the most recently opened, edited or saved document's views before other open views. Document pulls and save warm-ups use `diagnostics_for` with `Schedule::Given` and `Jobs::Serial`.
- **Rendering**. `file_diagnostics_from_reports` merges precomputed diagnostics, resolves each diagnostic's level before configuration per view from `vlie_salsa::diagnostic_level` (`REQ-3418`), applies configured severities through `DiagnosticsConfig::resolve_severity_in` with each view's `vlie_salsa::source_origin`, drops disabled codes and converts byte ranges with `PositionCodec`. Tags and related information are absent.
- **Internal-error logging (`delivery.rs::log_internal_errors`, `REQ-9822`)** checks the outgoing codes against `DiagnosticKind::JInternalError.code()` (`J90001`) and `DiagnosticKind::KInternalError.code()` (`K90001`). Push and pull delivery log each matching message with its document URI through `window/logMessage` at type `Error` when sending a changed file report.
- The driver runs only the diagnostic stages available at the current startup level.
- **Partial file reports (`REQ-1228`)**. Push and pull delivery append `[partial analysis]` to each diagnostic message when any view of its physical file has a partial analysis report. The rendered items also carry `data.partial = true`, which reaches clients that declare diagnostic data support. The marker is part of the serialized items used to compute `resultId`. Streamed workspace reports use the same capability filter as the workspace response.
- **Stable `resultId` (`REQ-9855`)**: `diagnostics::result_id` hashes the JSON-serialized `Vec<LspDiagnostic>` with `xxh3_64` (16 hex digits), so two revisions yielding identical diagnostics produce the same `resultId`.
- **Markdown messages (`REQ-9877`)**: When the client declares `markupMessageSupport` (`pull_markup` in pull mode, `publish_markup` in push mode), `diagnostics::markdown_message` escapes template prose and wraps each interpolated argument in a CommonMark code span (stripping surrounding single quotes from placeholders such as `'{0}'`).

### Pull mode

- **`textDocument/diagnostic` (`REQ-9855`, `REQ-9997`)**: Runs on a snapshot via `on_snapshot` (server-cancellable, `Reruns::NEVER`). Returns `RelatedUnchangedDocumentDiagnosticReport` when `previousResultId` matches `report.result_id`, and `RelatedFullDocumentDiagnosticReport` otherwise (with `related_documents: None`). A pull for a poisoned document answers `-32801 ContentModified` (`SPC-0260`, `REQ-9942`). When the URI does not name a workspace source file, the handler checks `compilation_reports` for a matching module build descriptor.
- **`workspace/diagnostic` (`REQ-9856`, `REQ-9827`)**. On a cancellable snapshot, `diagnostics_for_streaming` delivers open files first and the rest in workspace order. As each physical file's last view arrives, the server merges all its views into one report. Matching `previousResultIds` yield unchanged reports. Clean files without a prior result are omitted. A poisoned document is reported like any other, from the text the server holds. Build descriptors follow the sources. With a `partialResultToken`, every 64 reports form a `WorkspaceDiagnosticReportPartialResult` sent via `$/progress`. A final short chunk carries any remainder and the response has an empty `items` list.
- **`workspace/diagnostic/refresh` (`REQ-9857`)**: `refresh.rs` compares each open document's `vlie_service::file_declaration_hash` (which excludes block bodies and positions) against its prior hash; when declarations change, or on `Cause::Indexed`, `Cause::ConfigurationChanged`, `Cause::FilesChanged`, or `Cause::DocumentPoisoned` (a document change that didn't finish, `REQ-9942`), `Refresh` coalesces causes over a 50 ms window and sends `workspace/diagnostic/refresh` if `mode == Mode::Pull` and the client declares `workspace.diagnostics.refreshSupport`.

### Push mode, open, and save hooks

- **`textDocument/didOpen` (`REQ-8797`, `REQ-9858`, `REQ-9927`)**. The opened document becomes the most recently active file. Push mode bypasses the debounce and schedules diagnostics for every open document if the open changed the database, since that write cancels in-flight publishes. If the database is unchanged, it publishes the opened document before rechecking closed files with prior diagnostics. Pull mode warms the opened document's Salsa memos. Database changes request `Cause::FilesChanged` to refresh dependent features. `refresh::document_changed` records the opened document's declaration hash.
- **Open files**. Document edits and disk changes debounce for 200 ms. The current debounce, configuration changes and save hooks submit open views to the driver on a snapshot, which runs the stages of the current startup level, so no type, flow or semantic finding is published before `FullSemantic`. The main loop publishes open files before build descriptors, checks document versions (`REQ-1302`), and suppresses matching result IDs (`REQ-8805`).
- **Poisoned documents (`REQ-9942`)**. Push delivery doesn't single out a poisoned document: a later publish computes it from the text the server holds. Its `didChange` is dropped, so it arms no debounce.
- **Close (`REQ-8799`)**. Closing, of a poisoned document too, restores disk content and immediately publishes an empty set without a version. If the file had diagnostics, the server retains its URI and records the empty result ID so a clean disk report needs no further notification.
- **Closed files (`REQ-8804`)**. After open reports for a cross-file trigger, the main loop queues closed files with prior nonempty reports in file ID order. Each `publish-closed` snapshot job analyzes up to 16 files together. The main loop sends changed reports without versions, clears missing files, removes clean files from consideration and skips reopened files. A closed file is a delivery target only while it holds a prior report, as a `PriorReport` demand of the diagnostic scope (`SPC-0220`), so the full-CST diagnostics that recheck runs are the one case of a closed file receiving them without a request. Another tick starts only while the generation is current and the queue has work. No idle timer drives this queue. A workspace reload remaps open IDs and clears old closed reports.
- **`textDocument/willSave` (`REQ-9832`)**: Bypasses the 200 ms debounce — immediately schedules a push publish for the saved document in push mode, or spawns a `warm` background job in pull mode to populate Salsa memos before the client pulls.
- **`textDocument/didSave` (`REQ-9830`)**: In push mode, immediately schedules a publish of all other open documents (excluding the saved document) without waiting for the debounce; in both modes, notifies `refresh::document_changed`.

### Multi-compilation views and build descriptors

- **Multi-compilation merging (`diagnostics.rs::merged_views_from`)**: When a physical file belongs to multiple compilations, each view resolves its own per-file base level (`vlie_salsa::diagnostic_level`) and configured severity (`DiagnosticsConfig::resolve_severity_in`, with the view's `vlie_salsa::source_origin`) before diagnostics are merged across views (keeping the most severe level when two views report the same diagnostic at different feature-gated levels); diagnostics reported by only a subset of views receive a ` [only in <comp>, ...]` suffix (prefixed with `<module>:` when views span multiple modules), matching `vlie check`.
- **Compilation-level diagnostics (`diagnostics.rs::compilation_reports`, `REQ-9997`)**: Position-less module diagnostics from `vlie_analysis::compilation_diagnostics` are delivered on each module's build descriptor (`pom.xml`, Gradle build file, or `.vlie/project.json`) with an empty range at `0:0`. Push publishes descriptors without a document version, emitting an empty report only to clear a prior non-empty one; `workspace/diagnostic` and `textDocument/diagnostic` include them. `-Werror` (`J33002`) is intentionally omitted because delivery does not evaluate compilation-wide warning totals.

## Failure paths

A cancelled driver batch resumes the snapshot executor's Salsa cancellation unwind. Diagnostic pulls answer `-32802 ServerCancelled` on revision cancellation. Push and warm-up jobs use `Reruns::AFTER_INTERNAL`. Finished units remain reusable through Salsa memoization.

Pull mode holds no per-file `resultId` cache on the server (the client supplies `previousResultId` on every request). Push mode stores last-published `result_id`s in `Delivery::published` (per `FileId`) and `Delivery::published_descriptors` (per descriptor path), and `Refresh::declarations` stores per-open-file `DeclarationHash`es.

| Source                                        | Behavior                                              |
| --------------------------------------------- | ----------------------------------------------------- |
| New revision during a document/workspace pull | `-32802 ServerCancelled`; client retries (`REQ-9816`) |
| Unknown or stale `previousResultId`           | Full diagnostic report returned                       |
| Document edited before push job returns       | Stale report dropped on version mismatch (`REQ-1302`) |
| Client without pull support                   | Debounced push delivery (`Mode::Push`)                |
