---
id: SPC-0268
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-9837,
    REQ-9839,
    REQ-9942,
    REQ-9840,
    REQ-9841,
    REQ-9870,
    REQ-9871,
    REQ-9872,
    REQ-9939,
    REQ-9941,
    REQ-0756,
    REQ-9825,
  ]
---

# LSP code lenses and commands

## Status

| Field          | Value                                                                                                   |
| -------------- | ------------------------------------------------------------------------------------------------------- |
| Implementation | Implemented                                                                                             |
| Owning modules | `crates/ide/vlie-ide-decorations/src/lenses.rs`, `crates/app/vlie-lsp/src/{lenses,commands,actions}.rs` |

Reference and implementation code lenses (Java and Kotlin), lazy
`codeLens/resolve`, `workspace/codeLens/refresh`, the single command
registry (`workspace/executeCommand`), and server-applied edits
(`workspace/applyEdit`) via `vlie.applyCodeAction` are all implemented.

## Scope

LSP 3.18 wire definitions:
[code lenses](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeLens),
[execute command](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_executeCommand),
[apply edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_applyEdit),
[codeLens/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_resolve),
[workspace/codeLens/refresh](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeLens_refresh).

This specification defines the code lenses `vlie-lsp` displays above
Java and Kotlin declarations, the commands advertised through
`executeCommandProvider` and dispatched by `workspace/executeCommand`,
and how editing commands apply workspace edits through the client.
Reference and implementation search semantics live in `SPC-0280` and
`SPC-0290`, code actions in `SPC-0370`, and window prompts/notifications
in `SPC-0264`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Code lenses (`vlie_ide_decorations::lenses`, `vlie_lsp::lenses`)

- **Registration**: `textDocument/codeLens` (with
  `resolveProvider: true`) registers at `FullSemantic`
  (`crates/app/vlie-lsp-protocol/src/registration.rs`). Library
  documents list reference lenses for their resolved declarations, with
  symbols identifying the document's archive view.
- **References lens (`REQ-9837`)**: Placed on the declaration name range
  of every class, interface, enum, record, annotation, object, method,
  Kotlin top-level function, constructor, field, and Kotlin property. A
  Kotlin constructor has it at its `constructor` keyword; one written
  without the keyword has none, because the class's lens counts its
  calls. The lens resolves through a bounded Salsa memo of exact
  reference targets (`reference_lens_targets`), using the symbol's
  archive view for library declarations and counting uses through every
  copy with the same usage identity (`SPC-0270`). The memo supplies the
  count and command locations together, including zero references. A
  repeated resolve reuses its targets while dependencies hold. The
  workspace decoration memo budget sets the capacity of this memo and
  the inlay-hint body memo together. A flush keeps one entry in each;
  restoration permits their normal bounded reuse. After an edit the
  search reuses unchanged per-file confirmed keys (`SPC-0290`).
- **Implementations lens (`REQ-9939`)**:
- Always shown (even at count `0`) on declarations that must be
  implemented: interfaces (`Interface`, `FunInterface`), `abstract` or
  `sealed` classes, `abstract` methods/properties, and non-`static`,
  non-`private` interface members, because `0` is informative when an
  implementation is required.
- Shown only when at least one implementation/override exists
  (`vlie_ide_symbol_queries::implementation::is_implemented`) on
  optionally overridable declarations: non-`final` Java classes/methods,
  Kotlin `open` classes/methods/properties, non-`final` Kotlin
  `override` methods/properties inside extendable classes, and enums,
  which the class bodies of their constants extend. An implementation is
  whatever go to implementation returns, so the `actual`s of an `expect`
  declaration count (`SPC-0280`). Nearly every Java class and method is
  overridable, so displaying `0 implementations` above each would bury
  useful counts.
- **Lazy vs. eager counting (`REQ-9839`, `REQ-9841`)**:
- When the client declares `codeLens.resolveSupport` for `command`
  (`Negotiated::code_lens_resolve_command`), `textDocument/codeLens`
  returns each lens with its `range` and a `ResolveData` payload
  (`ResolveItem::Lens { symbol: SymbolId, counts: LensKind }`), and
  `codeLens/resolve` computes the locations and attaches the command. A
  lens with an existing command or a client without command resolve
  support returns unchanged from the resolve request. Lazy resolution
  avoids running hundreds of workspace searches before rendering a large
  file.
- Otherwise, `textDocument/codeLens` computes counts eagerly in the
  initial response.
- Every resolved lens attaches command `vlie.showReferences` with title
  `"<N> reference(s)"` or `"<N> implementation(s)"`, a descriptive
  `tooltip`, and arguments `[documentUri, rangeStart, locations]`.
  Locations that `Converter` cannot map are skipped and logged so the
  displayed count matches the shown list.
- **Resolve after edits (`REQ-9942`)**: `codeLens/resolve` reads the
  lens's document through `on_document_to_completion`. Listing and
  resolve retry internal changes and re-prepare the document and URI
  mapper on the current snapshot. When the content hash matches the
  payload, it computes the current count directly. After an edit, the
  `SymbolId` must resolve and the current list from
  `vlie_ide_decorations::lenses::code_lenses` or `library_code_lenses`
  must contain that symbol with the same lens kind at the lens's range
  in the negotiated position encoding. Otherwise the server returns
  `-32801 ContentModified` and the client requests a fresh lens list.
  The
  [Java and Kotlin session test](../../tests/crates/vlie-lsp-tests/tests/it/session.rs)
  `code_lens_resolve_checks_the_declaration_range_after_edits` covers
  moved and deleted declarations and edits that preserve the range.
  `code_lens_resolve_rejects_kind_removed_by_edit` covers an
  implementation lens that disappears while the reference lens remains.
- **Refresh (`REQ-9840`)**: `vlie_lsp::refresh::Refresh` sends
  `workspace/codeLens/refresh` (coalesced over 50 ms) after
  `Cause::Indexed`, `Cause::ConfigurationChanged`,
  `Cause::FilesChanged`, `Cause::DeclarationsChanged`, and
  `Cause::UsagesCollected` (when background usage collection installs
  changed counts or persisted handles). Plain body keystrokes do not
  trigger a refresh.
- **Run and debug lenses out of scope**: Run and debug lenses for `main`
  entry points and tests are out of scope because Vlie does not run a
  JVM or build tool; editor integrations own those lenses.

### Command registry (`crates/app/vlie-lsp/src/commands.rs`, `REQ-9870`)

`executeCommandProvider` and `experimental.vlie.commands` advertise the
exact `COMMANDS` table that `workspace/executeCommand` dispatches; any
unregistered command name returns `-32602 InvalidParams`.
Editor-specific commands belong to each editor integration under
`editors/<editor>/`, not to `vlie-lsp`'s command registry.

| Command                    | Arguments                    | Behavior                                                                                                                                                                                                                                                                                                                                          |
| -------------------------- | ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `vlie.sync`                | `[documentUri?]`             | Checks `ServerState::is_folder_trusted` for each target folder: logs the trust refusal with its remedy (`SPC-0160`) and starts no build for untrusted folders (`REQ-0756`); emits `SyncAccepted` for trusted folders and reloads once all syncs finish if at least one publishes a model. Completion notices and retry are defined in `SPC-0264`. |
| `vlie.restart`             | none                         | Emits `RestartRequested` to re-index from disk on the main loop, preserving open-document overlays                                                                                                                                                                                                                                                |
| `vlie.showReferences`      | `[uri, position, locations]` | Returns `arguments[2]` (the location array) when invoked on the server                                                                                                                                                                                                                                                                            |
| `vlie.openBuildFile`       | `[documentUri?]`             | Finds the folder's Gradle, Maven, or Bazel build descriptor on a disk-only job and opens it via `window/showDocument` or returns its location (REQ-9825)                                                                                                                                                                                          |
| `vlie.explainActionKind`   | `[codeActionKind]`           | Displays the kind's explanation via `window/showMessage` (`Info`), or returns `InvalidParams` if unsupported                                                                                                                                                                                                                                      |
| `vlie.applyCodeAction`     | `[ResolveData]`              | Recomputes the validated edit on the current document and sends `workspace/applyEdit` (`REQ-9941`)                                                                                                                                                                                                                                                |
| `vlie.refactorWithOptions` | `[ResolveData]`              | Asks for the action's options, computes the edit on the current document and sends `workspace/applyEdit` (`SPC-0370`)                                                                                                                                                                                                                             |
| `vlie.completion.accepted` | `[SymbolId]`                 | Records the symbol in the session recency list (`SPC-0300`) and returns `null`; a missing or malformed argument is refused with `InvalidParams`.                                                                                                                                                                                                  |

The main-loop handler for `RestartRequested` calls `ServerState::reload`
(`REQ-1305`).

`vlie.sync` and `vlie.openBuildFile` accept an omitted document URI or
one file URI. A supplied non-file URI, non-string argument or extra
argument returns `-32602 InvalidParams` before selecting any folder.
Only the omitted argument selects folders without a document.

The disk worker uses the project crate's `folder_holding` helper, also
used by `vlie.sync`, to resolve a supplied document to the deepest
containing folder by physical path. With an omitted argument it searches
folders in their given order. The preferred regular-file names within
each folder, in order, are `build.gradle.kts`, `build.gradle`,
`pom.xml`, `settings.gradle.kts`, `settings.gradle`, `MODULE.bazel`,
`WORKSPACE.bazel`, `WORKSPACE`, `BUILD.bazel`, and `BUILD`. `WORKSPACE`
requires an exact-case directory entry. The project crate owns discovery
and the returned path retains the folder's spelling. A missing
descriptor answers `RequestFailed`. A capable client receives
`window/showDocument` and the command answers `null`. Other clients
receive a location with a zero range. Read-only opening is available in
untrusted folders. The worker checks trust before and after discovery,
and the delivery turn validates the captured settings and membership
without filesystem I/O. A changed trust decision or membership, or
request cancellation, invalidates the disk result and prevents opening a
document (`SPC-0260`).

### Server-applied edits (`crates/app/vlie-lsp/src/actions.rs::apply`, `REQ-9871`, `REQ-9872`)

`vlie.applyCodeAction` supports clients that cannot resolve
`CodeAction.edit` lazily via `codeAction/resolve` (`REQ-9941`):

- Before `FullSemantic`, a valid command returns `null` without sending
  an edit (`REQ-8807`).
- Uses the same current-document checks as `codeAction/resolve`
  (`SPC-0370`). A `quickfix` code action follows its diagnostic anchor,
  a source action matches by kind and title, a rewrite follows its
  method symbol, and extract local revalidates the anchored expression
  range and text hash. A stale target returns `-32801 ContentModified`.
- Builds a validated `RefactoringTransaction`, converts it to an LSP
  `WorkspaceEdit`, and sends `workspace/applyEdit` labeled with the
  action's title.
- Sets `metadata: { isRefactoring: true }` when the action kind is a
  refactoring (`CodeActionKind::is_refactoring`) and the client declares
  `workspaceEdit.metadataSupport` (`REQ-9872`).
- If the client responds with `applied: false`, notifies the user
  through `window/showMessage` (`Error`) including the client's
  `failureReason` (`REQ-9871`).

## Failure paths

| Source                                         | Current behavior                                                                                                            |
| ---------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `codeLens/resolve` for a stale lens            | `-32801 ContentModified` if the document is gone or an edit leaves no matching declaration at the listed range (`REQ-9942`) |
| `codeLens/resolve` with invalid/missing `data` | Returns the incoming `CodeLens` unchanged                                                                                   |
| Unknown command name                           | `-32602 InvalidParams` (`REQ-9870`)                                                                                         |
| `vlie.applyCodeAction` on a stale/missing fix  | `-32801 ContentModified` (or `-32602 InvalidParams` if document is gone)                                                    |
| `vlie.refactorWithOptions` with a bad answer   | `-32803 RequestFailed` with the reason and no edit (`SPC-0370`)                                                             |
| Client rejects `workspace/applyEdit`           | User notified via `window/showMessage` (`Error`) with `failureReason` (`REQ-9871`)                                          |

The
[Java and Kotlin session test](../../tests/crates/vlie-lsp-tests/tests/it/session.rs)
`code_lens_resolve_rejects_a_removed_document` covers the stale lens
response after the document is removed.
