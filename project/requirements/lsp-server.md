---
artifact: requirements
topic: lsp-server
revised: 2026-12-31
---

# LSP Server requirements

## REQ-1296

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/lifecycle_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/transport.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server MUST reject a request that arrives before `initialize`
completes.

LSP 3.18 sections:
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-1297

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/cancellation_tests.rs]

When a request handler panics, the LSP server MUST answer that request
with `-32603 InternalError` and keep serving.

LSP 3.18 sections:
[response message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#responseMessage).

## REQ-1299

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/backpressure.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/concurrency_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_executor.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_jobs.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_limits.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/priority_tests.rs]

When the client sends `$/cancelRequest` for an in-flight request, the
LSP server MUST drop the request future and answer
`-32800 RequestCancelled`. The cancelled request MUST release any
unclaimed snapshot and deferred preparation, and MUST NOT acquire
another snapshot.

LSP 3.18 sections:
[cancellation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#cancelRequest).

## REQ-1300

- class: non-functional
- status: approved
- revised: 2026-12-25
- verification: evaluation
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/priority_tests.rs,
  tests/crates/vlie-lsp-scheduling-tests/tests/it/budget.rs,
  tests/crates/vlie-lsp-tests/tests/it/build_state.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_build_prompts.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/concurrency_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/delivery_batch_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_jobs.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/middleware.rs,
  crates/base/vlie-runtime/src/scheduler.rs,
  tests/crates/vlie-runtime-tests/tests/it/scheduler.rs,
  tests/crates/vlie-tests/tests/it/daemon/mcp.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/scheduling.rs]

Completion, hover, and go-to-definition requests MUST NOT wait behind
indexing or diagnostic pushes, or batch work in another daemon session.

## REQ-1301

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-lsp-tests/tests/it/protocol_position.rs]

Positions MUST be stored as UTF-8 byte offsets internally and converted
to the negotiated client encoding only at the LSP boundary.

LSP 3.18 sections:
[position](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#position),
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-1302

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_push.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs]

The LSP server MUST NOT publish diagnostics computed for an older
document version than the one it last received.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-1303

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs]

The LSP server MUST NOT register a dynamic capability before the
availability level that capability needs is reached.

LSP 3.18 sections:
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities),
[client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_registerCapability),
[client/unregisterCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_unregisterCapability).

## REQ-1304

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: judgement
- verifier: person

An LSP-layer protocol cache MUST NOT hold semantic facts; it stores only
ranges, versions, and delta tokens. Retained per-file diagnostic reports
used by workspace pulls live in the shared
`vlie_ide_diagnostic_reports::DiagnosticCache` store below the LSP
layer, keyed by `FileId`, generation, and `AvailabilityLevel`, and are
cleared on cross-file writes and memory reclamation.

## REQ-1305

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [tests/crates/vlie-lsp-tests/tests/it/session_executor.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_jobs.rs,
  tests/crates/vlie-lsp-tests/tests/it/build_state.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_staleness_race.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_build_prompts.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_commands.rs]

An LSP request handler MUST NOT mutate the database; only notification
and main-loop event handlers write. Database-reading requests run on
snapshots. Disk-only request and notification work MUST use bounded
scheduler admission without a snapshot or writer turn. The server MUST
validate the originating session, folder membership, trust and request
cancellation or watch generation before delivering a disk result or
effect. Disk-only work MUST probe filesystem-based trust off the writer.

## REQ-6045

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/06-resolution/UnresolvedReference_backtick_escaped_call_resolves_real_member.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_classpath_method_with_parameters_is_no_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_bare_name.kt]

In a Kotlin file, a simple name MUST resolve to a visible top-level
function or property declared in Kotlin source when the declaration is
in the same package, is imported explicitly by name, or belongs to a
package imported on demand.

`kotlinc` resolves same-package and imported top-level Kotlin-source
functions and properties consistently with compiled classpath
declarations; without this rule, valid Kotlin calls such as `top()`
across files in the same package produce false `K06004` errors.

## REQ-6046

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs]

In a Kotlin file, a top-level declaration imported explicitly by name
MUST take precedence over any declaration of the same simple name in the
file's own package, including declarations in the same file.

`kotlinc` ranks explicit imports above same-package and same-file
declarations, so a file that imports `a.x` and also declares its own `x`
resolves simple name `x` to `a.x`.

## REQ-6047

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs]

When the server proposes an edit—such as a rename, a code action fix, or
a completion import—it MUST either include every change required across
all affected files or refuse the edit with an error, and MUST NOT emit a
partial edit.

Applying only a subset of required changes leaves user source code in an
inconsistent or broken state without the user's consent.

LSP 3.18 sections:
[workspace edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceEdit),
[text edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textEdit).

## REQ-6048

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_completion.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs]

Before sending a proposed edit to the client, the server MUST validate
it and refuse the edit with an error if any of its text changes overlap,
if any target document has changed since the edit was computed, or if
applying the edit would produce unparseable source.

Overlapping, stale, or syntactically invalid edits corrupt open buffers
when applied by the client.

LSP 3.18 sections:
[workspace edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceEdit),
[text edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textEdit).

## REQ-6049

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_rescans.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/usages_contention.rs]

While the server performs background indexing, workspace
synchronization, or usage collection, it MUST continue accepting client
notifications and answering requests without blocking the main event
loop.

Running background indexing or collection on the main loop stalls
interactive editor operations until the background task completes.

## REQ-6050

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

The server MUST catch and log every panic raised during background
indexing, workspace synchronization, or usage collection rather than
silently dropping the failure or terminating the server.

Unlogged background panics leave workspace state incomplete with no
diagnostic record for troubleshooting.

## REQ-6060

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

The server MUST NOT apply any background indexing, workspace
synchronization, or usage-collection result computed for a revision that
has been superseded by a newer revision, and MUST discard stale results
upon completion.

Committing an outdated background result without verifying revision
currency overwrites newer analysis state with stale data.

## REQ-6061

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

Every location or symbol record the server sends for a
declaration—across go-to-definition, declaration, type definition,
implementation, document symbols, workspace symbols, and
hierarchies—MUST set the selection range to the declaration's identifier
name and the full range to the entire declaration.

Returning different spans for the same declaration across navigation and
outline features causes inconsistent cursor placement and highlighting
in editors.

LSP 3.18 sections:
[textDocument/definition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_definition),
[textDocument/declaration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_declaration),
[textDocument/typeDefinition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_typeDefinition),
[textDocument/implementation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_implementation).

## REQ-6062

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

Whenever the server returns a `LocationLink`, it MUST set
`originSelectionRange` to the full identifier name on which the request
was invoked rather than an empty range at the cursor.

An empty origin range prevents editors from accurately underlining the
active symbol token during link navigation.

LSP 3.18 sections:
[textDocument/definition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_definition),
[textDocument/declaration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_declaration),
[textDocument/typeDefinition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_typeDefinition),
[textDocument/implementation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_implementation).

## REQ-6217

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  crates/ide/vlie-ide-completion/src/completion.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/it/completion_public.rs]

The service and LSP layers MUST scope symbol resolution, navigation,
hover, completion, and references strictly to the enclosing
compilation's module and classpath view without leaking symbols across
unrelated modules.

## REQ-8794

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When the client process dies or sends `exit`, the LSP server MUST shut
down gracefully.

LSP 3.18 sections:
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize),
[exit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#exit),
[shutdown](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#shutdown).

## REQ-8796

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/snapshot_guard.rs,
  tests/crates/vlie-lsp-tests/tests/it/scheduling_snapshot_slots.rs,
  tests/crates/vlie-lsp-scheduling-tests/tests/it/snapshots.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/delivery_batch_tests.rs,
  tests/crates/vlie-lsp-scheduling-tests/tests/it/budget.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_executor.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_replay.rs,
  tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs]

When more than 16 database snapshots are outstanding at a mutation, the
server SHOULD force-abort them, and warn the user when that happens
three or more times in 60 seconds.

## REQ-8797

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/document_sync.rs]

When a document is opened, the server MUST compute its diagnostics
immediately, bypassing the edit debounce.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics),
[textDocument/didOpen](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_didOpen).

## REQ-8798

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/document_sync.rs]

The server MUST apply the changes of one `didChange` notification in
order, interpreting each change's range in the coordinates left by the
changes before it, per LSP 3.17.

LSP 3.18 sections:
[textDocument/didChange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_didChange).

## REQ-8799

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_save.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_membership.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/overlay.rs,
  tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/document_sync.rs]

When a document is closed, the server MUST revert its content to disk
and publish an empty diagnostic set for it.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics),
[textDocument/didClose](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_didClose).

## REQ-8800

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/watched_files.rs]

The server MUST apply `workspace/didChangeWatchedFiles` create, change,
and delete events to the VFS.

LSP 3.18 sections:
[workspace/didChangeWatchedFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeWatchedFiles).

## REQ-8801

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

Every LSP request handler MUST answer correctly for an empty file, a
cursor at end of file, and a request with no results.

LSP 3.18 sections:
[language features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#languageFeatures).

## REQ-8802

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_folding.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_structure.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The server MUST provide folding ranges for blocks, import groups, and
comments from the CST, and document highlights for occurrences of the
symbol at the cursor within the file.

LSP 3.18 sections:
[textDocument/foldingRange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_foldingRange),
[textDocument/documentHighlight](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentHighlight).

## REQ-8803

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs]

The server SHOULD compute diagnostics 200 ms after the last edit to a
file, so rapid edits produce a single publish.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-8804

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-diagnostic-reports-tests/tests/it/diagnostics_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_push.rs]

The server SHOULD publish diagnostics for open files first, then for
files with existing diagnostics, batching several files per publish
tick.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-8805

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session_delivery_push.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs]

The server MUST re-publish a file's diagnostics only when they differ
from the last published set.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-8807

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_request_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The server SHOULD register capabilities dynamically as availability
advances, and when the client lacks dynamic registration, register all
statically and return partial or empty results until ready.

LSP 3.18 sections:
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities),
[client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_registerCapability),
[client/unregisterCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_unregisterCapability).

## REQ-8808

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_indexing_percentage.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_indexing_wire.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs]

The server SHOULD report indexing progress through `$/progress` as
"Indexing: N/M files" with a percentage, ending when full semantic
availability is reached.

LSP 3.18 sections:
[progress](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#progress),
[work-done progress](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workDoneProgress).

## REQ-8809

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/stage_contract.rs]

`textDocument/semanticTokens/full` MUST classify class names as `class`,
methods as `method`, and locals as `variable` in Java and Kotlin files,
falling back to lexical classification for unresolved identifiers.

LSP 3.18 sections:
[textDocument/semanticTokens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_semanticTokens).

## REQ-9810

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-ipc-tests/tests/it/jsonrpc_envelope.rs,
  tests/crates/vlie-ipc-tests/tests/it/jsonrpc_frame.rs,
  crates/base/vlie-ipc/src/jsonrpc/frame.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/lifecycle_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_uinteger.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_transport.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_uri.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/transport.rs,
  tests/crates/vlie-tests/tests/it/daemon/address/mapped.rs,
  tests/crates/vlie-tests/tests/it/editor_replay.rs,
  tests/crates/vlie-tests/tests/it/editor_bridge.rs,
  tests/crates/vlie-xtask-core-tests/tests/it/rpc_api.rs,
  tests/crates/vlied-tests/tests/it/transport_path_stream.rs,
  tests/crates/vlied-tests/tests/it/transport_streams.rs,
  tests/crates/vlied-tests/tests/it/transport_streams_listen_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

The LSP server MUST implement the Language Server Protocol version
3.18.0 over stdin/stdout JSON-RPC.

3.18.0 is the latest release, so a first server built against 3.17 would
start one version behind and need a migration before it shipped.

LSP 3.18 sections:
[base protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#baseProtocol).

## REQ-9811

- class: non-functional
- status: approved
- revised: 2026-11-14
- verification: judgement
- verifier: person

When the Language Server Protocol project publishes a release later than
the version the server implements, the record MUST state, before the
next Vlie minor release, whether the server adopts it.

A version pinned with no adoption rule goes stale without anyone
deciding it should, which is how the record came to pin 3.17 after 3.18
shipped. The project owner judges whether the statement was made in
time.

LSP 3.18 sections:
[base protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#baseProtocol).

## REQ-9812

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/bridge_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/poison_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/router_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_limits.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/backpressure.rs,
  tests/crates/vlie-tests/tests/it/editor_bridge.rs,
  tests/crates/vlied-tests/tests/it/transport_streams.rs,
  tests/crates/vlied-tests/tests/it/transport_streams_listen_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

The LSP server MUST handle every request and notification that the LSP
[3.18 metaModel](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#metaModel)
defines, in the direction the metaModel gives it.

The protocol itself would accept a server that leaves features out. The
owner chose full coverage, so notebook sync, document color, inline
values and telemetry are in scope with every other feature.

LSP 3.18 sections:
[lifecycle](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#lifeCycleMessages),
[window features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#windowFeatures),
[document synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_synchronization),
[notebook synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#notebookDocument_synchronization),
[workspace features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceFeatures),
[language features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#languageFeatures).

## REQ-9813

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_settings.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs]

The LSP server MUST NOT advertise a capability, in its `initialize`
result or by registration, whose requests it doesn't answer as the 3.18
specification defines.

A client reads an advertised capability as a promise and shows its
feature to the user, so a capability answered emptily or wrongly looks
like a broken editor.

LSP 3.18 sections:
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities),
[client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_registerCapability),
[client/unregisterCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_unregisterCapability).

## REQ-9814

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_position.rs]

When a client declares no position encodings, or declares only encodings
the server doesn't support, the LSP server MUST use UTF-16 positions.

The 3.18 specification makes UTF-16 the mandatory encoding and the
default when a client sends no `positionEncodings`.

LSP 3.18 sections:
[position](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#position),
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-9815

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_assist.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_position.rs]

Internal source positions MUST be byte offsets, converted to and from
the position encoding negotiated at `initialize` only at the LSP
boundary. Signature-help label offsets describe a separate string and
MUST count UTF-16 code units regardless of the negotiated document
position encoding.

An earlier lexer requirement names UTF-16 as the only boundary encoding,
which contradicts the negotiation the server specification states. This
obligation keeps byte offsets inside and lets the boundary use whichever
encoding was negotiated.

LSP 3.18 sections:
[position](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#position),
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-9816

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_request_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/cancellation_tests.rs]

The LSP server MUST answer `-32802 ServerCancelled` only for a request
the 3.18 specification lets a server cancel: a document or workspace
diagnostic pull, or a semantic tokens request from a client that
declares `serverCancelSupport`.

The specification says the code "should only be used for requests that
explicitly support being server cancellable", and a client that receives
it for any other request has no defined way to recover.

LSP 3.18 sections:
[response message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#responseMessage),
[cancellation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#cancelRequest).

## REQ-9817

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/cancellation_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/reference_retries.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_navigation.rs,
  tests/crates/vlie-bench-tests/tests/bench_api.rs]

When an internal state change, such as a project model reload,
invalidates a running request that the server may not cancel, the LSP
server MUST answer that request with `-32801 ContentModified` unless it
uses the retry policy described below.

The 3.18 specification reserves `ContentModified` for this case, and
clients hide it from the user and may retry, so the user sees no error
for work the server threw away. References, available code-lens
requests, and `workspace/willRenameFiles` MUST instead re-prepare
against the current workspace after an internal change or reload.
References MUST wait for indexing or explicitly report its failure or
unavailability. A reference request that already streamed a location
that the completed retry excludes MUST return `ContentModified` so the
client discards the obsolete partial result. Rebuilding failures are
reported explicitly (`REQ-9865`, `REQ-9866`).

LSP 3.18 sections:
[response message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#responseMessage),
[cancellation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#cancelRequest).

## REQ-9818

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/cancellation_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/snapshot_guard.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_navigation.rs]

When a document change arrives while a request that the server may not
cancel is running, the LSP server MUST answer that request with a result
computed on either the old or the new document state. A references
request whose already streamed location is absent from the completed
retry returns `ContentModified` to prevent an obsolete result from being
retained.

The 3.18 specification says a server "should NOT send" `ContentModified`
because of a content change in its unprocessed messages, since a result
computed on the older state "might still be useful for the client".

LSP 3.18 sections:
[request message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#requestMessage),
[textDocument/didChange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_didChange).

## REQ-9819

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capability_sets.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capabilities.rs]

The LSP server MUST NOT send a message, structure, property or value
that the 3.18 specification gates on a client capability, unless the
client declared that capability.

A client that never declared, for example, `snippetEditSupport` or
`workspace.inlayHint.refreshSupport` can misapply or reject what it
receives, and the specification says servers "shouldn't" send gated
forms.

LSP 3.18 sections:
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities).

## REQ-9820

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/protocol_capability_sets.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capabilities.rs]

When a client supports the non-deprecated form of a structure, the LSP
server MUST NOT send that structure's deprecated form.

3.18 deprecates forms such as `MarkedString` in hover, and keeps them
only for clients that support nothing newer.

LSP 3.18 sections:
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities).

## REQ-9821

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_log_registry.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_logging.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs]

The LSP server MUST send `$/logTrace` only at the trace level the client
last set through `initialize` or `$/setTrace`, and send none while that
level is `off`.

LSP 3.18 sections:
[set trace](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#setTrace),
[log trace](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#logTrace).

## REQ-9822

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/cancellation_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs]

When the LSP server recovers from a failure that leaves no trace in any
result, such as a handler panic or a failed project sync, it MUST report
the failure through `window/logMessage` with type `Error`.

A recovered failure otherwise disappears, and the editor's server log is
the one place a user looks when a feature stops working. This includes
the recovered failures reported as `J90001` or `K90001` in a file
report.

LSP 3.18 sections:
[window/logMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_logMessage),
[response message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#responseMessage).

## REQ-9942

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/poison_tests.rs]

When the handler of a notification or of a server-internal event panics,
the LSP server MUST keep running and report the panic through
`window/showMessage`. When a panic or a Salsa cancellation interrupts a
`didOpen`, `didChange` or `didClose`, the server MUST answer requests
for that document with `-32801 ContentModified` until it has applied a
later `didOpen` of it. A Salsa cancellation MUST NOT be reported.

No response carries a notification's failure, and ending the server
loses the state of every open document. A change that stopped part way
leaves a text the server can't vouch for, and only a `didOpen` sends the
whole text again.

LSP 3.18 sections:
[window/logMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_logMessage),
[response message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#responseMessage).

## REQ-9823

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs]

When a failure disables a feature for the rest of the session, such as a
project model that fails to load, the LSP server MUST tell the user
through `window/showMessage`.

A failed project sync MUST show the error text through an error-level
`window/showMessageRequest` with **Show Log** and **Retry** actions. If
the client rejects an active failure request, the server MUST send the
error text through `window/showMessage`. **Retry** MUST reschedule the
affected workspace folder through the normal trust gate when its notice
is still active. An incomplete model MUST produce a warning that names
the failed builds. The LSP server MUST show each continuous sync failure
or incomplete condition once per folder.

A user who sees only empty results can't tell a disabled feature from a
symbol with no references.

LSP 3.18 sections:
[window/showMessageRequest](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessageRequest),
[window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessage).

## REQ-9824

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs,
  tests/crates/vlie-lsp-tests/tests/it/build_state.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_build_prompts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_sync_contracts.rs]

When a build file of a trusted workspace folder changes on disk and
configuration doesn't set project sync to automatic, the LSP server MUST
ask the user through `window/showMessageRequest` whether to sync the
project. When the folder isn't trusted, the server MUST NOT ask and MUST
NOT sync under either setting: it refuses at once, as REQ-0757 states,
and reports the refusal through `window/logMessage`. Duplicate reports
of the same observed change MUST produce at most one prompt. An
unreadable input MUST NOT be treated as empty content, and recreation
after an observed deletion MUST start a new observation. Prompt
observations MUST be retired with the live build-input or workspace
folder membership, and stale checks MUST NOT restore retired entries.

A sync runs the build tool, which can take minutes and download
dependencies, so the user decides when it runs. Asking is the default I
chose; automatic sync is the configured alternative. A prompt in an
untrusted folder would offer a sync the server then has to refuse, so
the question is asked only where the answer can be acted on.

LSP 3.18 sections:
[window/showMessageRequest](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessageRequest),
[window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessage).

## REQ-9953

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/window.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/first_sync.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/watch_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_commands.rs]

When a session starts with, or is given, a workspace folder that holds a
Maven, Gradle, or Bazel descriptor and no synced project model, the LSP
server MUST offer to sync it. A trusted folder with project sync set to
automatic MUST start the sync without asking. For every other such
folder the server MUST ask through `window/showMessageRequest`, once per
folder and session, and an accepted sync MUST pass the same trust check
as `vlie.sync`.

Without a model the server analyzes the folder with no dependencies, and
a user who opens a project for the first time otherwise sees them
missing with no explanation. The question comes from the server so that
every editor gets it. An untrusted folder is asked about too: accepting
reports the refusal and the command that grants trust, which tells the
user why the dependencies stay unknown.

LSP 3.18 sections:
[window/showMessageRequest](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessageRequest),
[window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessage).

## REQ-9825

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs,
  tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs]

When a command the LSP server executes yields a document for the user to
see, such as the build file of the current module, the server MUST ask
the client to open it through `window/showDocument` if supported. The
server MUST report a rejected or unsuccessful request as a warning.

LSP 3.18 sections:
[window/showDocument](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showDocument),
[window/showMessage](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_showMessage).

## REQ-9826

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session_progress.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/window.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/contracts/tool.rs,
  tests/crates/vlie-project-tests/tests/it/sync_core_api/tool_execution.rs,
  crates/workspace/vlie-sync-dispatch/src/sync/mod.rs]

When the client cancels a server-initiated work-done progress through
`window/workDoneProgress/cancel`, the LSP server MUST stop the work that
progress reports.

LSP 3.18 sections:
[window/workDoneProgress/cancel](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#window_workDoneProgress_cancel).

## REQ-9827

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_workspace_pull.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_navigation.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/partial_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_partial_streams.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs]

When a references, workspace symbol, call hierarchy or workspace
diagnostic request carries a `partialResultToken`, the LSP server MUST
report its results through `$/progress` as they are found, all of them
before the response, and return an empty final result.

These four requests search the whole workspace, so the first results can
reach the user long before the last. The 3.18 specification requires the
final response to be empty when partial results were sent. A client
stops listening on the token once the response arrives, so a result sent
after it is lost.

LSP 3.18 sections:
[partial results](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#partialResults),
[progress](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#progress),
[textDocument/references](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_references),
[workspace/symbol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_symbol),
[callHierarchy/incomingCalls](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_incomingCalls),
[callHierarchy/outgoingCalls](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_outgoingCalls),
[workspace/diagnostic](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_diagnostic).

## REQ-9828

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs]

The LSP server MUST send `telemetry/event` only while the user has
enabled telemetry in configuration, and send none by default.

Telemetry leaves the user's machine through the editor, so it is off
until the user turns it on. Off by default is the choice I made.

LSP 3.18 sections:
[telemetry/event](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#telemetry_event).

## REQ-9829

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/wire/window_tests.rs]

A `telemetry/event` the LSP server sends MUST carry no source text, file
path, symbol name or project name.

Each of these can identify a user's code or employer, and the server
can't know where the editor forwards the event.

LSP 3.18 sections:
[telemetry/event](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#telemetry_event).

## REQ-9830

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_save.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs]

When a document is saved, the LSP server MUST recompute the diagnostics
of the other open documents that depend on it, without waiting for the
edit debounce.

A save is the moment a user expects the rest of the project to reflect
an edit, such as a changed method signature.

LSP 3.18 sections:
[textDocument/didSave](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_didSave),
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-9831

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When the client sends `textDocument/willSaveWaitUntil` and configuration
enables format on save, the LSP server MUST return the edits that format
the whole document.

LSP 3.18 sections:
[textDocument/willSaveWaitUntil](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_willSaveWaitUntil).

## REQ-9832

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_save.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs]

When the client sends `textDocument/willSave` for a document, the LSP
server MUST start computing the diagnostics of the document about to be
saved at once, bypassing the edit debounce.

The user has stopped typing, so the debounce that protects against
recomputing on every keystroke only delays the result.

LSP 3.18 sections:
[textDocument/willSave](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_willSave).

## REQ-9833

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The LSP server MUST analyze the code cells of a notebook whose cell
language is Kotlin as one Kotlin script in cell order, and serve every
language feature in each cell.

A Kotlin notebook runs its cells in order in one session, so a
declaration in one cell is visible in every later cell. Kotlin is the
only notebook language I chose to serve, because Java notebooks have no
kernel in common use.

LSP 3.18 sections:
[notebook synchronization](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#notebookDocument_synchronization).

## REQ-9834

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/hierarchy_calls.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/expect_actual.rs]

`textDocument/declaration` MUST return the matching `expect` declaration
for a Kotlin `actual` declaration or a reference to one, and the
definition location for every other symbol. The match MUST distinguish
enclosing classes and overloads and respect source-set refinement when
the build supplies it.

Java and Kotlin separate a declaration from its definition only for
Kotlin multiplatform `expect` and `actual`.

LSP 3.18 sections:
[textDocument/declaration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_declaration).

## REQ-9835

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

When a configuration change alters the folding ranges of open documents,
the LSP server MUST send `workspace/foldingRange/refresh`.

LSP 3.18 sections:
[workspace/foldingRange/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_foldingRange_refresh).

## REQ-9836

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

`textDocument/inlineCompletion` MUST return, as inline text, the
candidate that `textDocument/completion` ranks first at the same
position, leaving out the postfix templates, which rewrite more than the
typed prefix.

Vlie has no model that writes multi-token suggestions, so the inline
suggestion is the ranked completion the user would otherwise pick from a
list. That is the default I chose.

LSP 3.18 sections:
[textDocument/inlineCompletion](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlineCompletion),
[textDocument/completion](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_completion).

## REQ-9837

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/boundaries.rs,
  tests/crates/vlie-ide-decorations-tests/src/library_contract.rs,
  tests/crates/vlie-ide-decorations-tests/src/view_lenses.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs]

The LSP server MUST return a code lens above each type, method,
constructor, field and Kotlin property declaration, showing how many
references find references reports for it.

LSP 3.18 sections:
[textDocument/codeLens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeLens),
[codeLens/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_resolve).

## REQ-9839

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

When the client supports `codeLens/resolve`, the LSP server MUST answer
`textDocument/codeLens` without counting references or implementations,
and count them only when the client resolves the lens.

A file can hold hundreds of declarations and the editor shows only the
visible ones, so counting every lens up front wastes a workspace search
on each lens nobody sees.

LSP 3.18 sections:
[textDocument/codeLens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeLens),
[codeLens/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_resolve).

## REQ-9942

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

`codeLens/resolve` MUST return `-32801 ContentModified` when the lens's
document is gone, or when its text has changed and the declaration no
longer resolves at the listed range. When the text matches the listed
lens's content hash or the declaration still resolves at the listed
range, the server MUST compute the current count.

LSP 3.18 sections:
[codeLens/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_resolve).

## REQ-9840

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/conformance.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When an edit in one document changes a count shown in a code lens of
another open document, the LSP server MUST send
`workspace/codeLens/refresh`.

LSP 3.18 sections:
[workspace/codeLens/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_refresh).

## REQ-9841

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

Every command the LSP server returns in a code lens MUST carry a
`tooltip` saying what running it does.

LSP 3.18 sections:
[textDocument/codeLens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeLens),
[codeLens/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_resolve).

## REQ-9842

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/document_link_address_boundaries.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-tests/tests/it/view_document_links.rs]

`textDocument/documentLink` MUST return a link for every `http` or
`https` URL that appears in a comment or a string literal.

LSP 3.18 sections:
[textDocument/documentLink](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentLink),
[documentLink/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#documentLink_resolve).

## REQ-9843

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests:
  [tests/crates/vlie-analysis-tests/tests/it/documentation_references.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_markup_work_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/documentation_targets.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_documentation.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/document_link_address_boundaries.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-tests/tests/it/view_document_links.rs,
  tests/layers/semantic/kotlin/ReferencesInKDoc.kt,
  tests/crates/vlie-ide-tests/tests/it/multiplatform_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

`textDocument/documentLink` MUST return a link to the target declaration
for every resolved `{@link}`, `{@linkplain}` and `@see` reference in a
Javadoc comment, and every resolved `[name]` reference in a KDoc
comment.

LSP 3.18 sections:
[textDocument/documentLink](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentLink),
[documentLink/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#documentLink_resolve).

## REQ-9844

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/view_colors.rs,
  tests/crates/vlie-ide-decorations-tests/src/boundaries.rs,
  crates/frontend/vlie-name-resolution/src/constant/kotlin.rs]

`textDocument/documentColor` MUST return the color of every Jetpack
Compose `Color(...)` call and every `android.graphics.Color.rgb` or
`android.graphics.Color.argb` call whose arguments are constant
expressions.

Java and Kotlin have no color literal, and these Android calls are the
color values JVM code most often writes. Limiting the feature to them is
the default I chose.

LSP 3.18 sections:
[textDocument/documentColor](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentColor).

## REQ-9845

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/boundaries.rs,
  tests/crates/vlie-ide-decorations-tests/src/view_colors.rs]

`textDocument/colorPresentation` MUST return an edit that rewrites the
color call in its original form, keeping the same function and argument
style, with the picked color's values.

LSP 3.18 sections:
[textDocument/colorPresentation](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_colorPresentation).

## REQ-9846

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_selection.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/selection_trailing_trivia.rs]

`textDocument/selectionRange` MUST return, for each requested position,
the ranges of the syntax nodes that enclose it, from the innermost token
to the whole file, with no two ranges equal.

LSP 3.18 sections:
[textDocument/selectionRange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_selectionRange).

## REQ-9847

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-navigation-targets-tests/src/binary_replacement.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/hierarchy_calls.rs,
  tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs]

`callHierarchy/incomingCalls` MUST list every method, constructor,
initializer and Kotlin property accessor in the workspace that calls the
item, including calls through a method reference or a callable reference
and the accessor calls of a Kotlin write, with the range of each call.

LSP 3.18 sections:
[textDocument/prepareCallHierarchy](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_prepareCallHierarchy),
[callHierarchy/incomingCalls](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_incomingCalls).

## REQ-9848

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-navigation-targets-tests/src/body_hierarchy.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/contracts.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/hierarchy_calls.rs,
  tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

`callHierarchy/outgoingCalls` MUST list every method, constructor and
Kotlin property accessor that the item's body calls, library members and
the accessors a Kotlin write calls included, with the range of each
call.

LSP 3.18 sections:
[callHierarchy/outgoingCalls](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_outgoingCalls).

## REQ-9849

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

`typeHierarchy/supertypes` MUST list every direct supertype of the item,
library and JDK types included.

LSP 3.18 sections:
[textDocument/prepareTypeHierarchy](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_prepareTypeHierarchy),
[typeHierarchy/supertypes](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#typeHierarchy_supertypes).

## REQ-9850

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/implementation_contract.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/query_boundaries.rs,
  tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/implementation_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-inference-tests/tests/it/known_subtypes.rs]

`typeHierarchy/subtypes` MUST list every direct subtype of the item
declared in the workspace, local and anonymous classes and Kotlin object
expressions included.

LSP 3.18 sections:
[typeHierarchy/subtypes](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#typeHierarchy_subtypes).

## REQ-9851

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_labels.rs]

`textDocument/linkedEditingRange` MUST link a Java statement label with
every `break` and `continue` that names it, and a Kotlin `label@` with
every `@label` that names it.

Labels are the only names in either language whose every use sits in one
file next to the declaration and must change with it. Linking them is
the default I chose; other names go through rename, which checks for
conflicts.

LSP 3.18 sections:
[textDocument/linkedEditingRange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_linkedEditingRange).

## REQ-9852

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-navigation-targets-tests/src/additional_boundaries.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/binary_replacement.rs,
  tests/crates/vlie-ide-navigation-targets-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/binary_callables.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/binary_views.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_moniker.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/moniker_erasure.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/references_and_usages.rs,
  tests/crates/vlie-ide-tests/tests/core/navigation_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/core_moniker_compiled.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

`textDocument/moniker` MUST return, for the declaration at or referenced
from the position, a moniker whose identifier is the same for every
reference to that declaration from any project that compiles against it.

Cross-repository indexes match symbols by moniker, so an identifier that
differs between the declaring project and a consumer breaks the match.

LSP 3.18 sections:
[textDocument/moniker](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_moniker).

## REQ-9853

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/contracts.rs,
  tests/crates/vlie-ide-decorations-tests/src/inline_values_contract.rs,
  tests/crates/vlie-ide-decorations-tests/src/view_inline_values.rs]

`textDocument/inlineValue` MUST return a variable lookup for each local
variable and parameter that is in scope and referenced within the
requested range, up to the stopped location.

The debugger evaluates the lookups, so the server names only what is
visible at the stop, and Vlie runs no JVM to produce a value itself.

LSP 3.18 sections:
[textDocument/inlineValue](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlineValue).

## REQ-9854

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural

When an edit or a configuration change alters the inline values of an
open document, the LSP server MUST send `workspace/inlineValue/refresh`.

LSP 3.18 sections:
[workspace/inlineValue/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_inlineValue_refresh).

## REQ-9855

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_wire.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs]

`textDocument/diagnostic` MUST return the document's diagnostics with a
`resultId`, and an `unchanged` report when they are the same as the
result the client's `previousResultId` names.

LSP 3.18 sections:
[textDocument/diagnostic](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_diagnostic).

## REQ-9856

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_wire.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_workspace_pull.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_document_race.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/document_sync.rs]

`workspace/diagnostic` MUST report the diagnostics of every source file
in the workspace, with an `unchanged` report for each file whose result
matches the `previousResultIds` the client sent.

LSP 3.18 sections:
[workspace/diagnostic](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_diagnostic).

## REQ-9857

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_save.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_membership.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_changes.rs]

When an edit, a sync or a configuration change alters the diagnostics of
a file other than the one edited, the LSP server MUST send
`workspace/diagnostic/refresh` to a client that pulls diagnostics.

A pulling client asks again only for the document it changed, so without
the refresh a dependent file keeps showing diagnostics that are no
longer true.

LSP 3.18 sections:
[workspace/diagnostic/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#diagnostic_refresh).

## REQ-9858

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_wire.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs]

When the client supports pull diagnostics, the LSP server MUST NOT also
publish diagnostics through `textDocument/publishDiagnostics`.

A client merges diagnostics by source, so the same diagnostic arriving
by push and by pull shows twice.

LSP 3.18 sections:
[pull diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_pullDiagnostics),
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-9859

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

`textDocument/rangesFormatting` MUST return edits that format each
requested range exactly as `textDocument/rangeFormatting` would format
that range alone.

LSP 3.18 sections:
[range and multiple-range formatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_rangeFormatting).

## REQ-9860

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-formatter-tests/tests/it/range.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_on_type.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When the user types `}`, `;` or a newline,
`textDocument/onTypeFormatting` MUST return edits that indent the
affected lines as the formatter would, changing no other line.

Changing only the lines the keystroke affected keeps the cursor and the
rest of an unfinished edit where the user left them.

LSP 3.18 sections:
[textDocument/onTypeFormatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_onTypeFormatting).

## REQ-9861

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs]

`textDocument/prepareRename` MUST return the identifier's range and
current name for a symbol rename accepts, and an error stating the
reason for a symbol rename refuses.

The user learns that a rename will fail before typing a new name, which
the specification and the record otherwise leave open.

LSP 3.18 sections:
[textDocument/prepareRename](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_prepareRename),
[textDocument/rename](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_rename).

## REQ-9862

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session_disk_jobs.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_membership.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-sync-inputs-tests/tests/build_inputs.rs,
  tests/crates/vlie-lsp-tests/tests/it/watch_registration_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/watch_public.rs]

When the client adds or removes a workspace folder, the LSP server MUST
add or remove that folder's projects without a restart. Watch coverage
MUST survive superseded or failed client registration and the departure
of the watching connection from a shared workspace.

LSP 3.18 sections:
[workspace/workspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_workspaceFolders),
[workspace/didChangeWorkspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeWorkspaceFolders).

## REQ-9863

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_workspace_settings.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs]

When the client supports `workspace/configuration`, the LSP server MUST
read its editor settings for each workspace folder with that folder as
the scope.

Two folders can hold projects with different settings, such as a Java 8
library beside a Java 25 service.

LSP 3.18 sections:
[workspace/configuration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_configuration).

## REQ-9864

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_workspace_settings.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs]

When the client sends `workspace/didChangeConfiguration`, the LSP server
MUST apply the changed settings to every later result without a restart.

LSP 3.18 sections:
[workspace/didChangeConfiguration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeConfiguration),
[client/registerCapability](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#client_registerCapability).

## REQ-9865

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops/physical.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/overlay.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_file_ops.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs]

When the client is about to rename a `.java` or `.kt` file whose
top-level type has the file's old name, `workspace/willRenameFiles` MUST
return the edit that renames that type and every reference to it. Move
planning MUST use physical path identity and deduplicate equivalent
requests, including those from overlapping directory moves.

Java requires a public top-level type to match its file name, so
renaming the file alone breaks the build.

LSP 3.18 sections:
[workspace/willRenameFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willRenameFiles).

## REQ-9866

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops/physical.rs,
  tests/crates/vlie-script-tests/tests/it/edits.rs,
  crates/ide/vlie-ide-rename/src/file_moves.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_file_moves/physical_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_file_moves/effects_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/file_move_work_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_file_moves/joined_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_package_names.rs,
  tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_file_ops.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/overlay.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_file_moves.rs]

When the client is about to rename or move a directory under a source
root, `workspace/willRenameFiles` MUST return the edit that changes the
package declaration of each file in it and every reference to those
packages. Exact and subtree selection MUST avoid enumerating unrelated
workspace members. Every owning compilation MUST agree on the package
and the merged physical edit.

LSP 3.18 sections:
[workspace/willRenameFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willRenameFiles).

## REQ-9867

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/file_ops/physical.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_package_names.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_file_ops.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_file_ops_guard.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  editors/vscode/test/e2e/file-ops.test.ts]

When the client creates an empty `.java` or `.kt` file under a source
root, the LSP server MUST insert the package declaration the directory
implies and, for a `.java` file, a class named after the file — via
`workspace/didCreateFiles` and `workspace/applyEdit` for clients that
declare `workspace.applyEdit`, or via `workspace/willCreateFiles`
(guarded against re-entry) for clients that do not. Package names and
Java type names MUST obey their owning compilation's language level, and
Kotlin package names MUST be escaped where required. A directory with an
unrepresentable package MUST receive no starting text.

LSP 3.18 sections:
[workspace/willCreateFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willCreateFiles),
[workspace/didCreateFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didCreateFiles),
[workspace/applyEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_applyEdit).

## REQ-9868

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_membership.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_rescans.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_actor_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs]

When the client reports created, renamed or deleted files through
`workspace/didCreateFiles`, `workspace/didRenameFiles` or
`workspace/didDeleteFiles`, the LSP server MUST reflect them in every
result it computes afterwards, without waiting for the file watcher.

LSP 3.18 sections:
[workspace/didCreateFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didCreateFiles),
[workspace/didRenameFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didRenameFiles),
[workspace/didDeleteFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didDeleteFiles).

## REQ-9869

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/workspace_protocol_tests.rs]

`workspace/willDeleteFiles` MUST answer with no edit.

Deleting a type leaves references that the user has to fix one by one,
and an automatic edit that removed them would hide what the deletion
broke. Returning no edit is the default I chose.

LSP 3.18 sections:
[workspace/willDeleteFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willDeleteFiles).

## REQ-9870

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_commands.rs]

`workspace/executeCommand` MUST run every command the LSP server lists
in its `executeCommandProvider`, and answer any other command with
`-32602 InvalidParams`. A provided malformed folder URI MUST receive the
same error before any workspace folder is selected.

LSP 3.18 sections:
[workspace/executeCommand](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_executeCommand).

## REQ-9871

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs]

When the client rejects an edit the LSP server sent through
`workspace/applyEdit`, the server MUST tell the user the command didn't
complete, with the client's `failureReason` where it gives one.

LSP 3.18 sections:
[workspace/applyEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_applyEdit).

## REQ-9872

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/session/refactor_options.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostic_code_actions.rs]

When the client supports workspace edit metadata, an edit that a
refactoring sends through `workspace/applyEdit` MUST carry
`isRefactoring: true`.

A client can then group the edit as one undoable refactoring.

LSP 3.18 sections:
[workspace/applyEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_applyEdit).

## REQ-9873

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural

When the client supports snippet edits, a code action that inserts
generated code MUST place a tab stop at each part the user is expected
to replace, such as a generated method body or a new variable's name.

LSP 3.18 sections:
[workspace edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceEdit),
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9874

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs,
  crates/ide/vlie-ide-declaration-rendering/src/library.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_document_positions.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_facade_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_memo_positions.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract/names.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_rendering_contract/source_scan.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/library_source_contract.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/mocked_library_queries.rs,
  tests/crates/vlie-ide-declaration-rendering-tests/tests/it/render_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_sources.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_uri.rs,
  tests/crates/vlie-test-mocks-tests/tests/it/ports.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When the client supports `workspace/textDocumentContent`, a location the
LSP server returns inside a library or JDK class MUST open as read-only
content: the class's source where a source archive exists, and a stub
rendered from its bytecode otherwise. The location MUST name the archive
view the requesting compilation reads, so a class read at a release, or
in one source set of a Kotlin Multiplatform composite metadata archive,
opens that view's copy again. The server MUST accept a library address
with its empty authority written (`vlie-lib:///<archive>/<path>`) or
omitted (`vlie-lib:/<archive>/<path>`) as the same document, emit the
written form, and refuse a nonempty authority, a relative path, or a
malformed escape as invalid params.

A user who navigates to `String.format` expects to read its declaration,
and a path inside a jar file opens nothing in most editors.

LSP 3.18 sections:
[workspace/textDocumentContent](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_textDocumentContent).

## REQ-9875

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/library_changes.rs]

When the content behind a library document the LSP server served
changes, such as a stub replaced by a newly found source archive, the
server MUST send `workspace/textDocumentContent/refresh` for the library
document whose content changed.

LSP 3.18 sections:
[workspace/textDocumentContent/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_textDocumentContentRefresh).

## REQ-9876

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When the client supports code action documentation, the LSP server MUST
provide documentation for every code action kind it offers.

LSP 3.18 sections:
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9877

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/protocol_capability_sets.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capabilities.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_wire.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_code_spans.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_diagnostic_markup.rs]

When a pull client supports Markdown diagnostic messages, a diagnostic
message that quotes code, such as a type or a member name, MUST show
that code formatted as code.

LSP 3.18 sections:
[pull diagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_pullDiagnostics).

## REQ-9878

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/handler_assist.rs,
  tests/crates/vlie-lsp-tests/tests/it/constructor_calls.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/signature_help.rs]

When the cursor is past the last parameter of a signature with no
variable-arity parameter, `textDocument/signatureHelp` MUST mark no
parameter of that signature as active.

Highlighting the last parameter there tells the user an extra argument
fits where it doesn't.

LSP 3.18 sections:
[textDocument/signatureHelp](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_signatureHelp).

## REQ-9879

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural

Semantic tokens MUST classify a Java statement label and a Kotlin label,
at its declaration and at every use, as the token type `label`.

LSP 3.18 sections:
[textDocument/semanticTokens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_semanticTokens).

## REQ-9880

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/invalidation.rs]

An edit to one document MUST NOT recompute any LSP result for another
document whose inputs the edit didn't change.

Every result the server recomputes without need is paid on every
keystroke, so an edit's cost has to stay with the documents it affects.

## REQ-9881

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/tools/vlie-bench-interactive/src/lsp.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml]

Document symbol, folding range, selection range, document link, linked
editing range and on-type formatting requests SHOULD each answer within
20 ms at p95 for a document of up to 5,000 lines.

These requests read only the open document's syntax, so nothing but the
document's own size can justify a slower answer. The 20 ms budget is the
default I chose.

## REQ-9882

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/tools/vlie-bench-interactive/src/lsp.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  tests/crates/vlie-bench-interactive-tests/tests/public_api.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  .github/workflows/lsp-budgets.yml]

Once the server is at full semantic availability, definition, type
definition, declaration, implementation, document highlight, inlay hint,
code action, prepare rename, inline value, code lens and document
diagnostic requests SHOULD each answer within 50 ms at p95 for a
document of up to 5,000 lines.

The record already sets 50 ms as the goal for a warm interactive
response. These requests answer about one document, so each has to meet
that goal on its own.

## REQ-9883

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests:
  [tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  tests/crates/vlie-bench-interactive-tests/tests/public_api.rs,
  tests/crates/vlie-runtime-tests/tests/scheduler.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_refresh_contracts.rs,
  .github/workflows/lsp-budgets.yml,
  tests/crates/vlie-bench-tests/tests/bench_api.rs]

After a one-character edit inside a method or function body of an open
5,000-line document, the edited document's syntax tree SHOULD be current
again within 5 ms.

Every syntax request about the document waits for its current tree, so
the edit and the syntax answer share the editor's latency budget.

## REQ-9884

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

The syntax diagnostics the LSP server reports for an open document MUST
include every syntax error inside method, constructor, initializer,
function and lambda bodies.

Today parser diagnostics come from the diet parse, which skips bodies,
so a user typing inside a method would see none of the syntax errors
there.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-9885

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs,
  tests/crates/vlied-tests/tests/it/workspace_bench.rs,
  tests/crates/vlied-tests/tests/allocator_contract.rs]

`vlie bench` MUST report the memory that each never-evicted query
retains per workspace file, `diet_cst` and `item_tree` included.

No figure for these queries exists, and one of them alone can exceed the
2 GB goal on a large workspace.

## REQ-9886

- class: non-functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

`vlie bench` MUST measure a workspace of at least 100,000 source files
and report peak memory after indexing, time to full parse availability
and the time to re-analyze after an edit inside one body.

The record's speed and memory goals are claims about large workspaces,
and today no benchmark runs one.

## REQ-9887

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/delivery_batch_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_resuming_contracts.rs]

When an edit cancels work in progress in the server, the results already
computed for files the edit didn't affect MUST be kept and reused.

The batch rule that `vlie check` follows abandons every finished result
on any cancellation, which in an editor means throwing work away on each
keystroke.

## REQ-9891

- class: functional
- status: approved
- revised: 2026-12-20
- verification: static
- tests: [tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs]

The availability levels in the code MUST be the levels the record's
specifications name, with one model shared by every specification and
every caller.

A common order keeps registration and request execution consistent while
the workspace loads.

## REQ-9893

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_pool_contract.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_shared_workers.rs,
  tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs]

The LSP server MUST return the same result for the same request on the
same inputs, whatever the worker count and whatever order earlier
requests ran in.

A result that changes between identical requests makes a diagnostic
flicker in the editor and a refactoring produce a different edit each
time it runs.

## REQ-9894

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  crates/tools/vlie-bench-interactive/src/lsp.rs,
  tests/crates/vlie-bench-interactive-tests/tests/session_api.rs,
  .github/workflows/lsp-budgets.yml]

Within one second of `initialized`, the LSP server SHOULD answer the
syntax-only requests for every open document, whatever the size of the
workspace.

An open document needs only its own text for these answers, so making
the user wait for the workspace to load gives them nothing in return.

## REQ-9905

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/spelling_tests.rs,
  tests/layers/semantic/java/ReferencesToKotlin.java,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs]

Find references on a Kotlin declaration MUST include every Java use of
it through its JVM name, such as a file facade class `FooKt`, a property
accessor `getName`, a `Companion` member, and a name given by
`@JvmName`, `@JvmStatic`, `@JvmField` or `@JvmOverloads`, and an
internal function or accessor with its module suffix.

Rename edits every reference that find references reports, so a missed
Java use leaves the mixed-language build broken after a rename.

LSP 3.18 sections:
[textDocument/references](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_references).

## REQ-9907

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/check_cli.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/working_set.rs,
  tests/crates/vlied-tests/tests/it/check_core_contract.rs,
  tests/crates/vlied-tests/tests/it/load_scope_contract.rs,
  tests/crates/vlied-tests/tests/it/scope_lookup_contract.rs,
  tests/crates/vlied-tests/tests/it/scope_engine.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_attach.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_working_set_attach.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_working_set_tests.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/model.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/working_set.rs,
  tests/crates/vlie-lsp-tests/tests/it/session/diagnostics.rs]

When the project model names a working set of modules, the server MUST
analyze bodies and report diagnostics only for files in those modules,
while still resolving names and references into every other module.

An engineer in a monorepo of thousands of modules works in about ten of
them, so analyzing the rest in full spends memory and time on code
nobody is reading.

## REQ-9908

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The LSP server MUST serve every language feature in a `build.gradle.kts`
or `settings.gradle.kts` file, resolving names against the Gradle Kotlin
DSL API of the build's Gradle version.

A Kotlin user opens the build script in the first minute, and an editor
that shows it full of unresolved names looks broken.

## REQ-9910

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/database.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-salsa-tests/tests/it/availability_levels.rs,
  tests/crates/vlie-ide-tests/tests/it/view_signature.rs]

During startup the server's availability level MUST only rise,
progressing strictly through `Lexical`, `OpenFilesParsed`,
`FullyParsed`, and `FullSemantic` in that order.

Allowing the availability level to fall back during startup would
withdraw diagnostics, completions, or navigation results that the editor
has already displayed.

## REQ-9911

- class: functional
- status: approved
- revised: 2026-11-15
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/protocol_position.rs]

At `initialize`, the LSP server MUST choose the first of UTF-8, UTF-32
and UTF-16, in that order, that the client lists in
`general.positionEncodings`.

Vlie's positions are byte offsets, so UTF-8 needs no conversion. UTF-32
needs only a count of characters, and UTF-16 needs the line index.

LSP 3.18 sections:
[position](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#position),
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-9912

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs,
  .github/workflows/lsp-budgets.yml]

After a one-character edit inside a method or function body of an open
5,000-line document, the edited document's diet tree SHOULD be current
again within 5 ms.

The diet tree keeps a body's tokens in a stub so it stays lossless, so
an edit inside a body changes it, and the item tree every other query
reads is built from it. Without this bound, each keystroke lexes and
diet-parses the whole file even when the full parse is incremental.

## REQ-9913

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithArrayNotation_beside_later_stage_errors.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_beside_later_stage_errors.java,
  tests/diagnostics/java/04-visibility-and-access/InaccessibleType_003.java]

Java name resolution MUST resolve a use of a Kotlin source declaration's
JVM name to that declaration: a property's accessor, such as `getSize()`
and `setSize(int)` for `var size: Int`, to the property, and a file
facade class, such as `BoxKt` for `Box.kt`, to the file's top-level
declarations.

Because javac compiles Java against the bytecode classes kotlinc
emits—which expose these JVM-synthesized accessor and file-facade
names—a mixed Java-Kotlin project that javac accepts would otherwise
suffer false J06005 and J06001 resolution errors. Cross-language find
references and rename also depend on this resolution.

## REQ-9914

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedRParen_numeric_parenthesized_operands_before_arrow.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_kotlin_suspend_result_bound.java,
  tests/diagnostics/java/11-call-application/ArgumentTypeMismatch_kotlin_suspend_nothing_negative.java,
  tests/diagnostics/java/01-syntax/ExpectedSemicolon_parenthesized_operand_before_arrow.java]

Java type inference MUST give a Kotlin source declaration's type, read
from Java, as the JVM type kotlinc compiles it to: `Int` as `int`,
`Int?` as `Integer`, `String` as `java.lang.String`, and `List<String>`
as `java.util.List<String>`.

javac reads those JVM types from the class file, so reading Kotlin's own
types instead produces false errors such as J08008 on `b.count() + 1`
and J08001 on `java.util.List<String> names = b.names()`.

## REQ-9917

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_invisible_java_field_without_getter.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_bare_call_prefers_java_property_over_function.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_call_through_java_property.kt,
  tests/diagnostics/kotlin/06-resolution/FunctionExpected_call_through_overridden_java_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_unresolved_bare_name.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_mapped_java_property_on_source_subclass.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_property_over_private_field.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_property_comes_before_an_extension.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_inherited_java_getter_by_bare_name.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_classpath_method_with_parameters_is_no_property.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_backtick_escaped_call_resolves_real_member.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceJavaRecord.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceJavaMappedMembers.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidRecord.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceBinaryRecord.kt,
  tests/diagnostics/kotlin/06-resolution/JavaSubclassInheritedKotlinGetterSyntheticProperty.kt]

In a Kotlin file, a property read `r.name` through an instance receiver,
or a bare `name` through an implicit one, MUST resolve to the Java
getter Kotlin exposes as `name` when the type of `r` declares no member
named `name` that the code can access and a Java class declares the
getter. A Java field the code can't access, such as a private one, MUST
yield to the property when the code can access the getter, and a field
it can access MUST come before the property. The property MUST come
before an extension property of the same name. A call `r.name(x)` MUST
invoke the value of the property where no method takes the arguments. In
a bare call `name(x)`, a value that is a function or has an `invoke` of
its own MUST come before a function declared further out than the
receiver. Kotlin maps `getName()` to `name`, `getURL()` to `url`,
`getHTMLText()` to `htmlText`, and `isOpen()` to `isOpen`, and treats
only an instance method with no parameters, no type parameters of its
own, and a non-`void` return type as a getter, so a type-qualified
`J.name` with a static `getName()`, `m.orDefault` on a `HashMap`, and
`b.generic` with `<T> T getGeneric()` stay unresolved. A getter that
overrides a member of a mapped type whose Kotlin type declares it as a
function, such as `ArrayList.isEmpty()` overriding
`Collection.isEmpty()`, MUST NOT be exposed as a property, while a
Kotlin override of a Java getter preserves the property. A Java record
component and a Java annotation element MUST be exposed as a read-only
property of the accessor's own name, including through class-file
declarations.

kotlinc exposes Java getters as synthetic properties, so without this
rule go-to-definition, hover, find references, and rename miss every
such read, and reading a Java source class's getter from Kotlin triggers
a false K06004 error.

## REQ-9920

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/ide/vlie-ide-symbol-queries/src/symbol.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/binary_callables.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/binary_views.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/core_symbol_ids.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/library_key.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/library_key_metadata.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/moniker_erasure.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/persisted_usages.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_documents.rs,
  tests/crates/vlie-ide-tests/tests/it/view_library_copies.rs]

Every feature that identifies a symbol across requests or in a stored
index MUST use a single canonical symbol identity that distinguishes any
two declarations (including overloads of the same top-level function),
qualifies each library declaration with its archive, and remains stable
across edits that do not modify the declaration.

Library members in different archives MUST share a usage identity when
their binary owner, raw JVM member name, and complete JVM descriptor
agree, while their location identities MUST retain the exact archive
view. Kotlin property and accessor uses MUST share the property's JVM
signature identity, and mapped Kotlin built-in members MUST share the
equivalent Java member's usage identity. Members lacking a JVM signature
MUST share their binary owner, member name, and unique erased signature;
only metadata overloads with ambiguous erasure retain distinct
archive-specific usage identities. This lets find references, reference
lenses and incoming calls find every equivalent library member use while
distinguishing overloads.

## REQ-9921

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

When a resolve request, such as `codeAction/resolve`,
`completionItem/resolve`, or a hierarchy follow-up, carries payload data
produced for an older revision of a document that has since changed, the
server MUST NOT apply or act on the stale data, and MUST compute its
response against the document's current text.

Acting on stale offsets after an edit corrupts the document—for example,
a remove-import fix resolved after a subsequent edit would delete
whatever text now occupies the recorded offsets.

LSP 3.18 sections:
[codeAction/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeAction_resolve),
[completionItem/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#completionItem_resolve),
[callHierarchy/incomingCalls](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#callHierarchy_incomingCalls),
[typeHierarchy/subtypes](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#typeHierarchy_subtypes).

## REQ-9922

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_shutdown_discovery.rs,
  tests/crates/vlie-lsp-tests/tests/it/snapshot_guard.rs]

When a document edit arrives while a document request is in flight, the
server MUST re-evaluate and answer the request against the edited
revision, and MUST NOT fail the request with a `ContentModified` or
similar edit-conflict error.

Interactive features such as hover and go-to-definition must continue
returning valid answers seamlessly while the user types, rather than
rejecting in-flight requests with `ContentModified`.

LSP 3.18 sections:
[request message](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#requestMessage),
[textDocument/didChange](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_didChange).

## REQ-9924

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

Every document request the server answers for a workspace file—including
document symbols, folding ranges, selection ranges, document highlights,
monikers, signature help, and semantic tokens—MUST also be answered for
a library document, whether the client opened it via its `vlie-lib` URI
or via an extracted file copy.

Users navigating into JDK or dependency sources expect full editor
support rather than empty responses for library documents.

LSP 3.18 sections:
[language features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#languageFeatures).

## REQ-9925

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs]

A diagnostic-backed code action MUST be offered only for a diagnostic
the server actually sent to the client—matching the severity, message,
and range sent—and MUST NOT be offered for any diagnostic disabled by
configuration.

Computing code actions directly from unfiltered analysis diagnostics
would surface `quickfix` code actions for diagnostics the user
explicitly turned off or whose published severity and range differ.

LSP 3.18 sections:
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9926

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-tests/tests/it/protocol_capability_sets.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capabilities.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

The server MUST NOT send a client any LSP representation the client did
not declare support for in its capabilities—such as Markdown
documentation in signature help, a symbol kind or completion item kind
outside the client's declared value set, or a deprecation tag—and MUST
send the appropriate fallback representation in its place.

Respecting negotiated client capabilities prevents editors with limited
markup or enum support from misrendering or rejecting server responses.

LSP 3.18 sections:
[capabilities](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#capabilities).

## REQ-9927

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle/document_sync.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_refresh_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_membership.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_disk_changes.rs]

When a workspace event other than a direct edit to an open document can
change a feature's output for that document—such as declarations
changing in another file, a file being created or deleted, a project
sync completing, settings changing, or indexing finishing—the server
MUST send the corresponding LSP refresh request (such as semantic
tokens, inlay hints, code lenses, or diagnostics refresh) to any client
that declared support for it.

Without cross-file and workspace-driven refresh notifications, open
documents retain stale decorations such as semantic tokens when
dependent declarations change elsewhere in the workspace.

LSP 3.18 sections:
[workspace/diagnostic/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#diagnostic_refresh),
[workspace/semanticTokens/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#semanticTokens_refreshRequest),
[workspace/inlayHint/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_inlayHint_refresh),
[workspace/inlineValue/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_inlineValue_refresh),
[workspace/codeLens/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_refresh),
[workspace/foldingRange/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_foldingRange_refresh).

## REQ-9929

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/analysis/vlie-analysis-symbols/src/argument_labels.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/spelling_contract.rs,
  tests/crates/vlie-inference-tests/tests/it/kotlin_constructors.rs,
  tests/crates/vlie-lsp-tests/tests/it/constructor_calls.rs,
  tests/crates/vlie-ide-tests/tests/core/spelling_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/layers/semantic/kotlin/ReferencesInKDoc.kt,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

Definition, find references, document highlights, and rename MUST agree
on which symbol a name in the source denotes: every name that find
references counts as a use of a symbol MUST resolve to that same symbol
under go-to-definition, be highlighted with it, and be edited by rename.

For example, `Foo` in `new Foo()` MUST resolve to the same target across
all four operations rather than treating it as the constructor in find
references and as the type in go-to-definition. The name after `?.` in a
Kotlin safe call, such as `size` in `k?.size`, MUST be covered like any
other member name.

The target of a Kotlin `++`, `--` or compound assignment to the property
of a Java getter names two symbols, the getter and the setter.
Definition MUST lead to both, find references and document highlights
MUST cover the uses of either, and rename MUST change both.

A Kotlin constructor call such as `Foo(1)` MUST likewise resolve to the
constructor overload that accepts the supplied arguments.

A Kotlin operator that calls a function by convention, such as the `+`
of `a + b` for `plus`, is a use of that function at the operator:
definition, find references and document highlights MUST agree on it,
and rename MUST refuse the function, because the operator has no name to
edit. The index of `a[i] += v` calls both `get` and `set`: find
references counts it for each, and definition leads to `get`.

A Kotlin construct that calls a convention function without naming it is
a use of that function too: the `by` of a delegated property, the
iterable of a `for` loop, the entry of a destructuring declaration and
the callee of a call of a value. Find references MUST count it, and
rename MUST refuse the function. Definition at `by` MUST lead to
`getValue`. At the other constructs the source names something else, and
definition MUST follow that name.

LSP 3.18 sections:
[textDocument/definition](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_definition),
[textDocument/references](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_references),
[textDocument/documentHighlight](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_documentHighlight),
[textDocument/rename](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_rename).

## REQ-9930

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/usages_tests.rs,
  tests/layers/semantic/kotlin/ReferencesByConvention.kt,
  tests/crates/vlie-ide-tests/tests/core/hierarchy_tests.rs]

Every language feature and code action the LSP server offers for Java
MUST also be offered for Kotlin with the same behavior, and each MUST be
tested in both languages, unless one language has no corresponding
construct.

Both languages share the same user-facing capabilities, so diagnostics,
`quickfix` code actions (such as removing unused imports and adding
missing imports), navigation, and refactoring features MUST maintain
parity and test coverage across Java and Kotlin.

LSP 3.18 sections:
[language features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#languageFeatures).

## REQ-9931

- class: functional
- status: approved
- revised: 2026-12-26
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlied-tests/tests/it/format_organization.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_import_comments.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_layout.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs,
  tests/crates/vlie-ide-tests/tests/core/imports_rewrite_tests.rs]

The LSP server MUST offer a `source.organizeImports` code action for any
Java, Kotlin, or Kotlin script file whose import block is not organized,
removing imports reported as unused (including K50001 in Kotlin) unless
the file has a name that doesn't resolve, in which case it keeps every
unused import, removing duplicate imports, ordering the remaining
imports, and leaving every other part of the file unchanged. In a Java
file it MUST also import each unresolved type name that has exactly one
importable candidate, and none for a name with several, and apply the
on-demand thresholds of `REQ-3313` without changing what any name of the
file means.

When the import block is already organized, the server MUST NOT offer
the `source.organizeImports` code action, because editors commonly
invoke it on save and returning a redundant action would rewrite clean
files on every save.

LSP 3.18 sections:
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9932

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/code_action_registry_contracts.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostic_code_actions_public.rs,
  tests/crates/vlie-testsuite/tests/it/library_call_fixes.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_layout.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_fixpoint.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_batch.rs,
  tests/crates/vlie-ide-tests/tests/it/code_action_batch_imports.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server MUST offer a `source.fixAll` code action for a Java,
Kotlin, or Kotlin script file that applies, in one edit, every fix the
file's shown diagnostics offer that needs no choice from the user, and
none that does.

The project owner's feature review of 2026-11-15 lists fix-all among the
code actions this branch serves. A fix needs a choice when it has
several candidates, such as an unresolved `Helper` that two packages
declare, so fix-all imports a type only when one candidate exists, and
the user picks among several through the `quickfix` code action.

LSP 3.18 sections:
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9933

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capability_sets.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_capabilities.rs]

When a client supports preferred code actions, the LSP server MUST mark
a `quickfix` code action `isPreferred` exactly when it is the only fix
its diagnostic offers.

An editor applies the preferred fix from one keystroke, so marking one
of two import candidates would pick a package for the user. A
remove-import fix and an add-import fix with a single candidate are each
their diagnostic's only fix.

LSP 3.18 sections:
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9935

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/inlay_hints.rs,
  tests/crates/vlie-ide-decorations-tests/src/library_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

For a Java or Kotlin call argument that is a literal or `null`, the LSP
server MUST return an inlay hint of kind `Parameter` naming the
parameter the argument binds to, such as `timeout:` before `30` in
`connect(host, 30)`, and none for a Kotlin named argument or a parameter
whose name is absent from the source, the library's class file and its
attached source archive.

A literal says nothing about what it means, so `connect(host, 30, true)`
reads only with the names. A named argument already shows its name, and
a library compiled without parameter names would show `arg0`, which
tells the reader nothing.

LSP 3.18 sections:
[textDocument/inlayHint](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlayHint),
[inlayHint/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#inlayHint_resolve).

## REQ-9936

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

When indexing ends, a declaration or a workspace file changes, or the
inlay hint settings change, the LSP server MUST send
`workspace/inlayHint/refresh` to a client that declares
`workspace.inlayHint.refreshSupport`, and never to one that doesn't.

A hint in one file shows a type another file declares, so renaming
`Helper` to `Service` leaves `: Helper` hints in every open file until
the client asks again, and only the refresh tells it to.

LSP 3.18 sections:
[workspace/inlayHint/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_inlayHint_refresh).

## REQ-9937

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- elaborates: REQ-8483
- tests: [tests/crates/vlie-ide-decorations-tests/src/boundaries.rs,
  tests/crates/vlie-ide-decorations-tests/src/contracts.rs,
  tests/crates/vlie-ide-decorations-tests/src/inlay_hints.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_settings.rs]

The editor settings `vlie.inlayHints.types`,
`vlie.inlayHints.parameterNames`, `vlie.inlayHints.lambdaReceivers` and
`vlie.inlayHints.lambdaReturns`, each on unless set to `false`, MUST
turn the type hints, the parameter name hints, the lambda receiver hints
and the lambda result hints off separately, each from the next inlay
hint result after the setting changes, with no restart.

An editor's own toggle hides every hint at once, so a user who wants the
types and finds the parameter names noisy has no way to keep one kind
without this setting.

LSP 3.18 sections:
[textDocument/inlayHint](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlayHint),
[inlayHint/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#inlayHint_resolve).

## REQ-9938

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/contracts.rs,
  tests/crates/vlie-ide-decorations-tests/src/inlay_hints.rs,
  tests/crates/vlie-ide-decorations-tests/src/library_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server MUST give an inlay hint a tooltip with the documentation
of the type or parameter it names, and each label part that names a
declaration that declaration's location, on `inlayHint/resolve` for a
client that resolves them and in the list for one that doesn't.

A hint `: Map<String, Helper>` is where a reader asks what `Helper` is,
so its part has to lead to the declaration, and computing every tooltip
while listing the hints of a long file would cost the documentation of
every type in it.

LSP 3.18 sections:
[textDocument/inlayHint](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlayHint),
[inlayHint/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#inlayHint_resolve).

## REQ-9939

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-ide-decorations-tests/src/view_lenses.rs]

The LSP server MUST return an implementations code lens above each
interface, abstract class, Kotlin `sealed` class, abstract method, and
interface instance method, as well as above any other overridable class
or method that has at least one implementation, showing the count of
implementations that `textDocument/implementation` reports for it.

Non-abstract concrete classes and methods with zero implementations MUST
NOT display a `0 implementations` code lens, because showing a lens
above every non-`final` Java method clutters the editor and obscures the
meaningful counts.

LSP 3.18 sections:
[textDocument/codeLens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeLens),
[codeLens/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_resolve).

## REQ-9940

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs]

When a `textDocument/codeAction` request's trigger kind is `Automatic`
and it names no `only` kinds, the LSP server MUST leave out source
actions.

An editor sends that request each time the cursor stops, to decide
whether to show a light bulb, and shows `quickfix` and `refactor.*` code
actions there, leaving out `source.*` actions, so organize imports and
fix-all would be computed for nothing on every move. A request that
names a kind, such as `source.organizeImports` on save, still gets it.

LSP 3.18 sections:
[textDocument/codeAction](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction).

## REQ-9941

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_actions.rs]

For a client that can't resolve a code action's edit but accepts
`workspace/applyEdit`, each code action MUST carry a command that
computes its edit when the user runs it and applies the edit through
`workspace/applyEdit`.

Computing every action's edit when the list is requested costs one
transaction per action on each request, most of which the user never
runs, and an edit computed then can be outdated by the time the user
picks it.

LSP 3.18 sections:
[codeAction/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeAction_resolve),
[workspace/applyEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_applyEdit).

## REQ-9943

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-ide-semantic-tokens-tests/src/edge_cases.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_token_modifiers.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs]

`textDocument/semanticTokens` MUST give the `readonly` modifier to every
use of a Java local variable or parameter that is effectively final and
of every Kotlin `val`.

A Java reader can't tell `int n = 1;` that nothing reassigns from one a
loop writes, and the flow analysis that decides lambda capture already
knows which is which, so the editor shows what the compiler checks.

LSP 3.18 sections:
[textDocument/semanticTokens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_semanticTokens).

## REQ-9944

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/delivery.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-testsuite/tests/folder_diagnostics.rs,
  tests/crates/vlie-analysis-tests/tests/it/configuration_diagnostics.rs]

With several workspace folders open, the LSP server MUST report each
file's diagnostics at the severities of the `.vlie.toml` of the deepest
workspace folder that holds the file, with the first folder as the
fallback for files outside the workspace.

`vlie check` reads a file's severities from its own project, so a folder
that silences a code there sees the code silenced in the editor too, and
the first folder's configuration doesn't decide every other folder's.

## REQ-9946

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlie-ide-semantic-tokens-tests/src/contracts.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_token_modifiers.rs,
  tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_tokens_contract.rs]

`textDocument/semanticTokens` MUST mark each use of a Kotlin name that a
smart cast narrows at that use with a custom `smartCast` modifier, and
each Kotlin `var` and each reassigned Java local or parameter, at its
declaration and its uses, with a custom `mutable` modifier, both of
which the legend lists.

A smart cast changes which members a name has at one use and not
another, and a `var` reads like a `val` at its uses, so without the
marks the editor shows neither of the two things a Kotlin reader most
needs to see.

LSP 3.18 sections:
[textDocument/semanticTokens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_semanticTokens).

## REQ-9950

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_project_config.rs,
  tests/crates/vlie-lsp-tests/tests/it/server_public.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_server_indexing.rs,
  tests/crates/vlie-lsp-tests/tests/it/watch_public.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_watcher_event_contract.rs,
  tests/crates/vlie-lsp-tests/tests/it/delivery.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_workspace_changes.rs]

When the `.vlie.toml` file that the LSP server reads changes on disk,
the server MUST reload and apply the updated configuration to every
subsequent analysis and diagnostic result without requiring a server
restart.

Editor sessions stay open for hours, so a user who enables, disables, or
reconfigures a rule in `.vlie.toml` expects the editor diagnostics to
reflect the change immediately, matching the behavior of `vlie check` on
its next invocation.

LSP 3.18 sections:
[workspace/configuration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_configuration),
[workspace/didChangeConfiguration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeConfiguration).

## REQ-9951

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-lsp-tests/tests/it/protocol_settings.rs]

The editor settings schema that the LSP server publishes MUST list the
exact set of `vlie.*` settings the server reads, including each
setting's type, default value, and description.

Maintaining one authoritative schema in the server and verifying it
against the settings the server actually reads prevents editor plugin
declarations from drifting and exposing removed or unrecognized options
that have no effect.

LSP 3.18 sections:
[workspace/configuration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_configuration),
[workspace/didChangeConfiguration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeConfiguration).

## REQ-9955

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_log_registry.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_logging.rs]

The `vlie lsp` process MUST write its log to stderr and nothing but
protocol messages to stdout, keeping the events the `tracing` filter
directive in `VLIE_LOG` passes, or the one in `RUST_LOG` when `VLIE_LOG`
is unset, or warnings and errors when neither is set, except a warning
or error that the server sends the attached client typed through
`window/logMessage`, which stderr carries only when no client is
attached or the send fails.

Without a log, a warning the server raises goes nowhere, and an editor
plugin that captures stderr shows the user nothing; a log line on stdout
would corrupt the protocol stream.

LSP 3.18 sections:
[base protocol](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#baseProtocol).

## REQ-9956

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_log_registry.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_logging.rs,
  tests/crates/vlie-analysis-tests/tests/it/driver_execution.rs,
  tests/crates/vlie-analysis-tests/tests/it/analysis_driver.rs,
  crates/base/vlie-runtime/src/context.rs,
  tests/crates/vlie-runtime-tests/tests/it/context.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs]

While the client's active trace level (as last set through `initialize`
or `$/setTrace`) is `messages` or `verbose`, the LSP server MUST forward
each log event accepted by its log filter, except a warning or error
sent typed through `window/logMessage`, to the client as a `$/logTrace`
notification, setting `message` to the event's level and message and,
only when the trace level is `verbose`, setting `verbose` to the event's
target and structured fields. While the trace level is `off`, the server
MUST NOT send `$/logTrace` notifications for log events.

Forwarding filtered log events over `$/logTrace` ensures that clients
unable to read the server's stderr—such as clients connecting over a
socket or hiding stderr—still observe server warnings and diagnostics in
their trace view at the user-selected trace level.

LSP 3.18 sections:
[set trace](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#setTrace),
[log trace](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#logTrace).

## REQ-9957

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server MUST answer `vlie/syntaxTree` with the text of the syntax
tree of the document a `textDocument` identifier names, and
`vlie/itemTree` with the text of its item tree, for a workspace file and
a library document alike, and answer `null` for a document it doesn't
hold.

A user who reports a wrong outline, fold or diagnostic can then show the
tree the server built, from the editor, without building Vlie from
source.

## REQ-9958

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server MUST list the method of every custom request it answers,
and only those, in `capabilities.experimental.vlie.requests` of its
`initialize` result.

A plugin then offers a command only when the server it talks to answers
it, so a plugin newer than its server never sends a request the server
refuses with `MethodNotFound`.

LSP 3.18 sections:
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-9959

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/protocol_limits.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs,
  tests/crates/vlie-tests/tests/it/lsp_process/recovery.rs]

When the process that `initialize`'s `processId` names exits, or the
server's input closes, before the client sends `exit`, the `vlie lsp`
process MUST exit with code 1 within five seconds, whatever background
work is running, including during daemon reconnect and replay.

An editor that crashes sends no `exit`, and a server left running holds
its memory and the workspace's index store until the user finds and
kills it.

LSP 3.18 sections:
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize),
[exit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#exit),
[shutdown](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#shutdown).

## REQ-9963

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server's `initialize` result MUST set `serverInfo.name` to
`"vlie"` and set `serverInfo.version` to the workspace's SemVer version
with no `v` prefix, matching the version reported by `vlie version` and
`vlie --version`.

An editor plugin that launches the server over stdio reads the version
from the `initialize` response, so `serverInfo.version` MUST match the
CLI version output to keep version-compatibility checks consistent
regardless of how the plugin queries the binary.

LSP 3.18 sections:
[initialize](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#initialize).

## REQ-9971

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/rename_textual_occurrences_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/rename_public.rs,
  tests/crates/vlie-ide-tests/tests/core/references_tests.rs,
  tests/crates/vlie-ide-tests/tests/core/spelling_tests.rs,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleReference_invisible_getter_of_java_property.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_class_file_setter.kt,
  tests/diagnostics/kotlin/04-visibility-and-access/InvisibleSetter_of_java_property.kt,
  tests/diagnostics/kotlin/06-resolution/OverloadResolutionAmbiguity_java_property_among_accessor_overloads.kt,
  tests/diagnostics/kotlin/06-resolution/TypedReceiverConformanceInvalidRecord.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_property_over_private_field.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedReference_java_property_pairs_with_open_nullness.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_java_property_without_setter.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_java_property_without_setter_distinct_nullness.kt,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_visibility.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_search.rs,
  tests/crates/vlie-ide-symbol-queries-tests/tests/it/reference_families.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/jvm_names.rs]

In a Kotlin file, a write to the property of a Java getter (REQ-9917),
`r.name = v`, MUST resolve to the setter paired with the getter,
`setName` for `getName` and `setOpen` for `isOpen`. The setter is an
instance method with any return type, no type parameters of its own, and
one parameter that isn't a `vararg` and has the getter's type. A type
whose nullness Java leaves open matches either nullness, and a
`@NotNull` type MUST NOT match a `@Nullable` one. A parameter of a
supertype of the getter's type matches where a superclass or interface
pairs the accessors these override. `++`, `--` and a compound assignment
that writes back MUST resolve to the getter and the setter. A property
whose getter has no such setter MUST be read-only, and a write to it is
reported as K21002 ValReassignment. A write whose setter the code can't
access is reported as K04003 InvisibleSetter, unless it can't access the
getter either, which is reported as K04002 alone.

Find references on the setter MUST list each such write, and renaming
the setter MUST rewrite the write to the new setter's property. A rename
that starts at a `++`, `--` or compound assignment MUST rename the
getter to the new name and the setter to the name paired with it.

kotlinc compiles the write to a call of the setter, so a write that
resolves to the private field behind it reports a false K04002, and
renaming the setter leaves the Kotlin code broken.

## REQ-9972

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-bench-harness-tests/tests/servers_contracts_api.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/registration_tests.rs]

The server MUST advertise only newline and `}` as on-type formatting
triggers. It MUST also handle explicit `;` requests under `REQ-9860`. It
MUST change only leading whitespace on the affected line, use the
client's tab size for indentation and line fitting, and leave lines
starting inside literals or comments and braces following other code
untouched. When syntax recovery prevents formatter indentation, each
open bracket contributes one level, excluding a bracket closed at the
start of the line.

LSP 3.18 sections:
[textDocument/onTypeFormatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_onTypeFormatting).

## REQ-9997

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/delivery.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_delivery_contracts.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_diagnostic_wire.rs,
  tests/crates/vlie-lsp-tests/tests/it/handler_workspace_pull.rs,
  tests/crates/vlie-lsp-tests/tests/it/protocol_descriptor_reports.rs,
  tests/crates/vlie-lsp-tests/tests/it/session_diagnostics_tests.rs]

The language server MUST deliver each compilation-level diagnostic of a
build module on the module's build descriptor, its `pom.xml`, its Gradle
build file, or `.vlie/project.json` where it has neither, with an empty
range at the start of the file, in push and in workspace pull delivery.

A diagnostic with no source position has no source file to sit on, and
the descriptor holds the options that cause it.

LSP 3.18 sections:
[textDocument/publishDiagnostics](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_publishDiagnostics).

## REQ-8547

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-semantic-tokens-tests/src/semantic_token_modifiers.rs,
  tests/crates/vlie-ide-tests/tests/it/editor_legend.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/semantic_tokens.rs]

`textDocument/semanticTokens` MUST mark Kotlin extension functions and
properties `extension`, and each Kotlin use of a nullable or platform
value `nullable` or `platformType`; MUST classify resolved overloaded
operators as `operator`; MUST measure every token length in the
negotiated position encoding; and every editor integration that shows
semantic tokens MUST map every legend entry beyond LSP 3.17.

Highlighting is where analysis shows on every screen, and an editor that
is told of a modifier it has no style for shows nothing for it.

LSP 3.18 sections:
[textDocument/semanticTokens](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_semanticTokens).
