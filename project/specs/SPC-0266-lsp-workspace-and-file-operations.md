---
id: SPC-0266
artifact: spec
status: live
revised: 2026-12-24
states:
  [
    REQ-6951,
    REQ-9862,
    REQ-9863,
    REQ-9864,
    REQ-9865,
    REQ-9866,
    REQ-9867,
    REQ-9868,
    REQ-9869,
    REQ-9944,
    REQ-9950,
    REQ-9951,
    REQ-0756,
    REQ-9953,
  ]
---

# LSP workspace folders, configuration, and file operations

## Status

| Field          | Value                                                                                                            |
| -------------- | ---------------------------------------------------------------------------------------------------------------- |
| Implementation | Implemented                                                                                                      |
| Owning modules | `crates/vlie-lsp/src/workspace.rs` (`workspace/{settings,file_ops}.rs`), `crates/vlie-service/src/file_moves.rs` |

Workspace folder updates, editor settings (`workspace/configuration` +
`vlie lsp --settings-schema`), dynamic and native fallback file
watchers, `.vlie.toml` and extension-config live reloading, and all
eight LSP file-operation handlers (`willCreate`, `willRename`,
`willDelete`, `didCreate`, `didRename`, `didDelete`) are implemented.

## Scope

This specification defines how `vlie-lsp` keeps its workspace model,
settings, file watchers, and source files synchronized with the editor's
workspace folders and file operations. Underlying VFS and project model
rules live in `SPC-0140` and `SPC-0160`, rename semantics in `SPC-0360`,
and build-sync prompting in `SPC-0264`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Workspace folders (`REQ-9862`)

- Initial workspace folders come from `initialize` (`workspaceFolders`,
  falling back to `rootUri`).
- `workspace/didChangeWorkspaceFolders` updates `ServerState::roots`,
  clears sync notices and pending outcomes for removed folders
  (SPC-0264), and triggers `state.reload`. Reload cancels outstanding
  analysis on the old database before it reassigns file IDs
  (`SPC-0260`). The server reindexes all active folders into a fresh
  `VlieDatabase`, preserves open-document overlays, loads each folder's
  persisted LMDB store, re-requests editor configuration, and
  re-registers file watchers without restarting.
- Outgoing URIs are mapped back under the client's workspace folder
  paths via `UriMapper` (`server.rs`), while VFS comparisons
  canonicalize the longest existing ancestor (`Vfs::canonical_path`) so
  symlinks (such as `/var` vs. `/private/var`) match cleanly.

### Editor settings and `.vlie.toml` (`REQ-9863`, `REQ-9864`, `REQ-9950`, `REQ-9951`)

- **Settings schema
  (`crates/vlie-lsp/src/workspace/settings.rs::SETTINGS`, `REQ-9951`)**:
  All eight editor settings live in one static `SETTINGS` table read by
  `EditorSettings::from_sections` and exported as a JSON Schema (draft
  2020-12) via `vlie lsp --settings-schema` (`REQ-9952`).
  `settings_schema` emits flat dotted keys because editor declarations
  such as VS Code's `contributes.configuration` use dotted keys, letting
  plugins compare key by key without flattening, while `Setting::value`
  splits on `.` when reading `workspace/configuration`.
  `EditorSettings::from_sections` reads fields exclusively through
  `Setting::flag` and `Setting::choice` to prevent drift between the
  schema and server parsing, enforced by the unit test
  `the_settings_table_is_what_the_server_reads`.

| Key                               | Type / values            | Default | Refresh on change                                                                                |
| --------------------------------- | ------------------------ | ------- | ------------------------------------------------------------------------------------------------ |
| `vlie.telemetry`                  | `boolean`                | `false` | None (affects subsequent events only)                                                            |
| `vlie.sync`                       | `"ask"` \| `"automatic"` | `"ask"` | None (affects subsequent build syncs)                                                            |
| `vlie.inlayHints.types`           | `boolean`                | `true`  | `workspace/inlayHint/refresh`                                                                    |
| `vlie.inlayHints.parameterNames`  | `boolean`                | `true`  | `workspace/inlayHint/refresh`                                                                    |
| `vlie.inlayHints.lambdaReceivers` | `boolean`                | `true`  | `workspace/inlayHint/refresh`                                                                    |
| `vlie.inlayHints.lambdaReturns`   | `boolean`                | `true`  | `workspace/inlayHint/refresh`                                                                    |
| `vlie.formatOnSave`               | `boolean`                | `false` | None (affects subsequent save requests)                                                          |
| `vlie.captureBuildDiagnostics`    | `boolean`                | `true`  | None (affects subsequent build syncs; a sync with it `false` logs at `Info` that capture is off) |

- **First sync (`REQ-9953`)**: Folders present at `initialized` or added
  later that were never synced are offered a sync once the latest
  settings request is answered; an answer to an earlier request is
  ignored (`SPC-0264`).
- **Reading settings**: At `initialized` and on
  `workspace/didChangeConfiguration`, the server requests the `vlie`
  section per folder via `workspace/configuration` (or reads
  `params.settings.vlie` directly for clients without
  `workspace/configuration`). The first folder setting a key wins;
  unknown keys and wrong-typed values are ignored. Keys set in
  `.vlie.toml` override editor settings so CI (`vlie check`) and every
  editor agree on project configuration instead of diverging per user.
- **Live `.vlie.toml` and extension-config reload (`REQ-9950`)**:
  Changing `.vlie.toml` updates language versions, extensions, and
  `DiagnosticsConfig` Salsa inputs in place from the first folder upward
  (`ServerState::apply_project_config`) rather than calling
  `ServerState::reload`, avoiding dropping the database and re-scanning
  every file just to update configuration inputs. After applying the new
  configuration, the server republishes open documents in push mode and
  sends `Cause::ConfigurationChanged` refreshes across all five features
  affected by language versions: diagnostics, semantic tokens, inlay
  hints, inline values, and code lenses. Whenever `ServerState::reload`
  does replace `VlieDatabase`, it clears `delivery.set_config(None)` and
  `project_config = None` so no diagnostic pull reads a
  `DiagnosticsConfig` handle from the dropped database. Format settings
  are not part of this update: each formatting request reads the
  `[format]` tables of the nearest `.vlie.toml` of its document
  (`FormatConfigs`, `SPC-0770`), which re-reads a changed file on the
  next request. A malformed `.vlie.toml` is shown once via
  `window/showMessage` and defaults apply until fixed. Changing an
  extension config file (such as `lombok.config` or its imported paths)
  reloads `ExtensionConfigFiles`, updates watchers if imports changed,
  and refreshes diagnostics.

### File watchers (`watch.rs::begin`, `watch_natively`, `spawn_background_scanner`)

- **Extension configuration coverage (`REQ-1497`)**: The watchers start
  before the extensions of the indexing are loaded, so they cover the
  configuration names of the bundled extensions at first. When indexing
  ends (`watch::indexed`), and when an extension configuration import
  changes, `refresh_config_watch` compares the names and files the
  loaded extensions read with those the watchers cover. The native
  watcher reads the shared set for every event and so takes a new name
  at once, and it watches each new imported file outside the folders; a
  client registers its watchers again. Nothing restarts, so no change is
  lost meanwhile.
- **Client dynamic watchers**: When the client declares
  `workspace.didChangeWatchedFiles.dynamicRegistration`, the server
  registers watchers (replacing any prior registration under
  `"vlie:watched-files"`) for `**/*.{java,kt,kts}`, build files
  (`build.gradle`, `build.gradle.kts`, `settings.gradle`,
  `settings.gradle.kts`, `pom.xml`), `**/.vlie.toml`, and extension
  config files. Clients supporting relative patterns receive
  folder-relative globs plus an explicit watcher for an active
  `.vlie.toml` or imported extension config located above the workspace
  folders.
- **Native fallback watcher**: When the client does not support dynamic
  watcher registration, `watch_natively` starts
  `vlie_vfs::NativeWatcher::forwarding` over all workspace roots and
  external imported extension config files, excluding `.git` and
  `.vlie`.
- **Watch before the walk (`REQ-8633`)**: `ServerState::index` calls
  `watch::begin` before it starts the source scan, so the client's
  watchers are registered, or the native watcher runs, and the disk
  batcher is live while `discover_workspace` and the file reads run.
  While the scan is in flight (`ServerState::scanning_sources`),
  `files_changed` takes the changes of both sources, coalesced per path,
  into `Watch::buffered` instead of applying them; a buffer past 65,536
  events becomes one `Created` event per folder, which the pipeline
  expands as a rescan of each. `install_index` replays the buffer
  through `files_changed` after it applies the scan and rereads the
  paths a close or a disk change settled during the scan
  (`resync_after_indexing`). Superseding the indexing (a reload or a
  later `index`) drops the buffer, because the scan that follows reads
  the disk after those changes. A scan that ends without installing, a
  failed one or one cancelled over a database that is already fully
  indexed, leaves that database, so the main loop replays the buffer
  onto it and starts the background scanner again. A client that
  registers watchers answers asynchronously, and the scan never waits
  for it.
- **Background scanner and batching**: In both dynamic-watcher and
  native-watcher modes, `watch::indexed` spawns, once indexing has
  installed the classpath, `vlie_vfs::BackgroundScanner` over
  `vlie_workspace::discover_sources` of the workspace folders, feeding
  the disk sink `watch::begin` created, so it reports as new only the
  files indexing would add, with a configurable pass interval,
  discovery-walk cadence, and pass trigger
  (`ServerState::set_scanner_interval`,
  `ServerState::set_scanner_walk_every_n_cycles`,
  `ServerState::set_scan_trigger`, and `vlie_lsp::serve_with`),
  answering snapshot requests on the main loop from
  `state.vfs.snapshot_for_scanner()` (`REQ-1095`, `REQ-8259`). Events
  from both `NativeWatcher` and `BackgroundScanner` share one counted
  `DiskSender` (`DISK_EVENT_CHANNEL_CAPACITY`) and are batched and
  coalesced per path by `vlie_vfs::spawn_disk_batcher` under the
  server's `Debouncer` (configurable via
  `ServerState::set_disk_debouncer`, defaulting to a 50 ms window,
  50-event bulk threshold, 500 ms bulk window, and 2 s hard deadline,
  `REQ-8256`) before emitting `DiskChanged`. A watcher or scanner that
  fails to start is reported through `window/logMessage`, and the other
  keeps running.
- **Watch generations (`REQ-9862`)**: Every `DiskChanged` batch and
  `ScannerSnapshotRequested` event carries the generation of the watch
  that produced it. `ServerState::reload`, which a folder change runs,
  stops the watcher and scanner and advances the generation, so a batch
  buffered across the reload is dropped instead of reaching the new
  database, and a scanner of the old generation gets no snapshot and
  stops.
- **Dispatch (`disk_sync.rs::files_changed`)**: Each report is coalesced
  per path first. Build-file changes prompt or run `vlie sync` for the
  deepest containing folder (`REQ-9824`); `.vlie.toml` and extension
  config changes reload configuration; source and directory changes go
  to `disk_sync.rs::sync_paths`, which validates the files a report
  names with `Vfs::validate_disk_events`, so each file is read once
  whatever chain of events names it and neither an excluded path nor a
  file over the size limit is ever interned, and applies them as one
  batch through `vlie_workspace::apply_disk_changes`, which classifies
  each file by whether the workspace lists it (`SPC-0140`), preserving
  open-document overlays, skipping rereads whose decoded `ContentHash`
  and `Undecodable` record are unchanged (`REQ-1094`), and ignoring
  repeated deletions. A created directory, such as a watched root the
  server's watcher reports after an error, is never walked on the main
  loop: it is walked and read on a `"rescan"` disk job with the VFS's
  `DiskReader` (`DiskStage::read`), and the latest rescan of the current
  watch generation is applied with `Vfs::apply_disk_stage`, which keeps
  the editor text of a file opened since and leaves a path a later
  report settled as that report read it (`REQ-6049`, `REQ-8255`). A new
  file joins the workspace at once, under the module of the nearest file
  beside or above it (`vlie_workspace::place_arrivals`), and a batch
  that brings or removes a file, or edits a member into or out of a
  group of copies that decode to the same text, starts a background
  discovery of the folders, and the latest one of the current watch
  generation places new files as indexing would, views included, retires
  what a copy that decodes to the same text displaces, and rejects what
  indexing would skip (`SPC-0150`), off the main loop. A discovery
  result that changes membership, rejects a file, or only changes the
  order of the workspace's list or a file's metadata calls
  `delivery::files_changed`, because the list's order decides which of
  two declarations of one type is the duplicate (`REQ-9857`,
  `REQ-9927`). A member discovery displaces while an editor holds it
  stays until the editor closes it. Closing a document the workspace
  doesn't list, or one that discovery left waiting while it was open,
  waits on the same discovery.

### File operations (`REQ-9865`–`REQ-9869`)

`workspace::options` advertises `willCreate` for `**/*.{java,kt,kts}`
files and `didCreate`, `didRename`, `didDelete`, `willRename`, and
`willDelete` for both `**/*.{java,kt,kts}` files and `**/*` folders:

- **`workspace/willCreateFiles` (`REQ-9867`)**: For clients declaring
  the `create` resource operation, returns a `WorkspaceEdit`
  (`documentChanges` with `CreateFile { ignoreIfExists: true }` + text
  insert) for empty new `.java` or `.kt` files: the directory-implied
  `package` declaration, plus `public class <Stem> {\n}\n` for `.java`
  files whose stem is a valid Java identifier.
- **`workspace/willRenameFiles` (`REQ-9865`, `REQ-9866`)**: Runs via
  `executor::on_snapshot_to_completion` (`Reruns::TO_COMPLETION`) after
  `FullSemantic` is reached, over
  `vlie_service::file_moves::moved_files`: each run resolves the moved
  paths and the edit context against the server state when it starts,
  reruns after any change, a reload included, and waits while the
  workspace indexes, running only once a usable workspace index is
  installed and failing explicitly if indexing is cancelled or fails.
  Type and package renames run in `workspace/willRenameFiles` rather
  than `workspace/didRenameFiles` plus `workspace/applyEdit` because
  post-move edits land as a separate undo step and race the user's next
  edit.
- Renaming a `.java` or `.kt` file whose top-level type matches the old
  file stem renames that type and all references via
  `vlie_service::rename`. Renaming a `.kt` file without `@file:JvmName`
  also updates Java references to its `*Kt` facade class.
- Moving a file or directory across packages updates each moved file's
  `package` declaration (preserving file annotations/headers), rewrites
  imports across the workspace (re-placing each rewritten import,
  static, wildcard, and aliased ones included, at the position its new
  path takes in the file's import layout, so a block organized before
  the move is organized after it, and editing a block with a comment
  between its imports in place), adds imports when same-package or
  package-wildcard access no longer brings a declaration into scope, and
  rewrites old-package qualifiers at references to moved declarations
  (`vlie_service::file_moves`). The edit covers top-level types and
  Kotlin top-level functions and properties. Each function overload
  contributes its own references, and a single import brings the moved
  overloads of that name into scope. A moved file also gains imports for
  declarations it used from its original package that stay there. A
  short Kotlin string-template reference counts as unqualified access.
  The qualifier matcher reads package name tokens across trivia and
  accepts backticks around Kotlin identifiers. When a new package
  declaration and an import edit share a starting offset, one edit
  writes the package declaration before the imports. The editor performs
  the move.
- **`workspace/willDeleteFiles` (`REQ-9869`)**: Always returns `None`.
- **`workspace/didCreateFiles`, `didRenameFiles`, `didDeleteFiles`
  (`REQ-9868`)**: Synchronize affected files and directories into the
  VFS and Salsa immediately, before file-watcher notifications arrive.
  The LSP tracks each added file in the store for its canonical folder,
  including the destination of a rename. If the editor opens a workspace
  source first, `include_open_file` adds it to the workspace file list
  so the declaration fingerprint includes it before shutdown
  (`SPC-0175`).

## Failure paths

| Source                                           | Behavior                                                              |
| ------------------------------------------------ | --------------------------------------------------------------------- |
| Rename refuses the renamed type                  | `willRenameFiles` returns `None`; the file move proceeds              |
| New directory implies no valid package           | `willRenameFiles` returns `None`; the move proceeds                   |
| Client lacks `create` resource operation         | `willCreateFiles` returns `None`                                      |
| Client lacks `workspace/configuration`           | Settings read from `didChangeConfiguration` notification payload only |
| Changed `.vlie.toml` is malformed                | Shown once via `window/showMessage`; defaults hold until fixed        |
| `.vlie.toml` created above all workspace folders | Requires `vlie.restart` (not covered by folder watchers)              |
