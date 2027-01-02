---
id: SPC-0266
artifact: spec
status: live
revised: 2027-01-02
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

| Field          | Value                                                                                                                                                                                                                                                                                                                                                                                                                       |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | Implemented                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Owning modules | `crates/app/vlie-lsp-session/src/workspace.rs` (`workspace/{settings,file_ops,protocol,replay}.rs`), `crates/app/vlie-lsp-session/src/disk_sync.rs` (`disk_sync/{command,membership,rescan}.rs`), `crates/app/vlie-lsp-session/src/watch.rs`, `crates/app/vlie-lsp-watch/src/session_watch.rs` and `session_watch/registration.rs`, `crates/app/vlie-lsp-disk-changes/src/`, `crates/ide/vlie-ide-rename/src/file_moves.rs` |

Workspace folder updates, editor settings (`workspace/configuration` +
`vlie lsp --settings-schema`), dynamic and native fallback file
watchers, `.vlie.toml` and extension-config live reloading, and the LSP
file-operation handlers (`willCreate`, `willRename`, `willDelete`,
`didCreate`, `didRename`, `didDelete`) are implemented.

## Scope

LSP 3.18 wire definitions:
[workspace features](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceFeatures),
[configuration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_configuration),
[watched files](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeWatchedFiles),
[workspace/workspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_workspaceFolders),
[workspace/didChangeWorkspaceFolders](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeWorkspaceFolders),
[workspace/didChangeConfiguration](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didChangeConfiguration),
[workspace/willCreateFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willCreateFiles),
[workspace/didCreateFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didCreateFiles),
[workspace/willRenameFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willRenameFiles),
[workspace/didRenameFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didRenameFiles),
[workspace/willDeleteFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willDeleteFiles),
[workspace/didDeleteFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_didDeleteFiles),
[workspace/applyEdit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_applyEdit).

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
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Workspace folders (`REQ-9862`)

The daemon bridge restores folder changes in editor order and mirrors
configuration across a daemon restart (SPC-0755).

- Initial workspace folders come from `initialize` (`workspaceFolders`,
  falling back to `rootUri`).
- `workspace/didChangeWorkspaceFolders` updates `ServerState::roots`,
  clears sync notices and pending outcomes for removed folders
  (SPC-0264), and triggers `state.reload`. Reload cancels outstanding
  analysis on the old database before it reassigns file IDs
  (`SPC-0260`). The server reindexes all active folders into a fresh
  `VlieDatabase`, preserves open-document overlays, loads each folder's
  persisted LMDB store, re-requests editor configuration, and
  re-registers file watchers without restarting. Folder attachment
  changes invalidate connection-bound disk work, as do changes to the
  shared workspace's folder union (`SPC-0260`).
- Outgoing URIs are mapped back under the client's workspace folder
  paths via `UriMapper` (`server.rs`), which converts stored
  `/`-separated logical paths back into native OS paths
  (`vlie_core::path_from_logical`) before stripping the deepest matching
  canonical workspace root (`Vfs::canonical_path`, keeping this
  connection's spelling on ties) for existing files, diagnostic
  `relatedInformation` locations, and newly created paths
  (`UriMapper::path_uri`). Workspace-folder ownership lookups use
  `vlie_sync_dispatch::folder_holding`, which resolves the longest
  existing ancestor of the path and each candidate folder. It normalizes
  parent segments below a missing directory and selects the deepest
  match. VFS comparisons use `Vfs::canonical_path`. Both handle symlinks
  (such as `/var` vs. `/private/var`), Windows verbatim or 8.3
  short-path aliases, and differing drive-letter cases, including
  overlapping roots and missing target files.

### Editor settings and `.vlie.toml` (`REQ-9863`, `REQ-9864`, `REQ-9950`, `REQ-9951`)

- **Settings schema
  (`crates/app/vlie-lsp-protocol/src/settings.rs::SETTINGS`,
  `REQ-9951`)**: All ten editor settings live in one static `SETTINGS`
  table read by `EditorSettings::from_sections` and exported as a JSON
  Schema (draft 2020-12) via `vlie lsp --settings-schema` (`REQ-9952`).
  The same table supplies the dotted key list in
  `experimental.vlie.settings` (SPC-0260). `settings_schema` emits flat
  dotted keys because editor declarations such as VS Code's
  `contributes.configuration` use dotted keys, letting plugins compare
  key by key without flattening, while `Setting::value` splits on `.`
  when reading `workspace/configuration`.
  `EditorSettings::from_sections` reads fields exclusively through
  `Setting::flag`, `Setting::choice` and `Setting::text` to prevent
  drift between the schema and server parsing, enforced by the unit test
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
| `vlie.syncEnvironmentFile`        | `string`                 | `""`    | None (affects subsequent build syncs; `SPC-0160`)                                                |
| `vlie.syncLoginShell`             | `boolean`                | `false` | None (affects subsequent build syncs; `SPC-0160`)                                                |

- **First sync (`REQ-9953`)**: Folders present at `initialized` or added
  later that were never synced are offered a sync once the latest
  settings request is answered; an answer to an earlier request is
  ignored (`SPC-0264`). A delayed sync acceptance starts no build for a
  folder that has left the workspace or become untrusted. A progress
  reply for a removed or superseded sync ends without running its build.
- **Reading settings**: At `initialized` and on
  `workspace/didChangeConfiguration`, the server requests the `vlie`
  section per folder via `workspace/configuration` (or reads
  `params.settings.vlie` directly for clients without
  `workspace/configuration`). A client declaring dynamic configuration
  notifications receives one empty `workspace/didChangeConfiguration`
  registration, independently of configuration pull support. A pull
  client waits for registration to settle before the initial pull;
  changes received during registration coalesce into that pull. A push
  client processes settings notifications and offers first syncs without
  waiting for the registration response. Rejection or a five-second
  timeout is logged; a pull client then proceeds with the pull. Later
  configuration changes never register again. The first folder setting a
  key wins; unknown keys and wrong-typed values are ignored. A
  configuration response must return one section per requested item in
  request order, including null for an unavailable section. A response
  of a different length is logged and leaves the current settings in
  force. Project settings in `.vlie.toml` govern analysis. The server
  loads the nearest `.vlie.toml` found upward from each workspace folder
  as named by the client, falling back to the user configuration when no
  ancestor file exists. Each file takes its diagnostic configuration
  from the deepest workspace folder containing its canonical path, using
  workspace order to break ties and falling back to the first folder for
  files outside all folders (`REQ-9944`). Language versions, extensions
  and analysis settings come from the first folder.
- **Live configuration and extension-config reload (`REQ-9950`)**: A
  watched `.vlie.toml` change reloads each workspace folder whose
  ancestor chain reaches that file with no nearer configuration. A
  watched user configuration change reloads folders with no ancestor
  configuration, including when the user file is deleted. Creating,
  editing or deleting a configuration updates the affected folder's
  settings in the existing database
  (`ServerState::apply_project_config`); deleting it selects the next
  applicable ancestor, user configuration, or built-in defaults. The
  parsed compiler tables are cached with each folder configuration
  (`SPC-0770`), and changes in the first folder participate in
  workspace-wide change detection. When the first folder’s
  workspace-wide settings change, the server installs the extension host
  and its structural `ActiveExtensions` input together. When applicable
  settings change, the server schedules push diagnostics (unchanged
  result IDs suppress publications) and sends
  `Cause::ConfigurationChanged` refreshes for diagnostics, semantic
  tokens, inlay hints, inline values and code lenses. A workspace reload
  clears the cached folder configurations, configured baseline paths,
  and working sets. Reconciling `roots` updates retained folder
  configurations, baseline paths, and installed `DiagnosticsConfig`
  entries by canonical root identity across middle removals, tail
  removals, and same-index root replacements, even when the trigger
  predicate reports no file-level match. Indexing installs each
  workspace folder's configuration in workspace folder order, including
  when a canceled source scan installs no sources. A connection's own
  workspace lists its folders in client order. A shared one (`SPC-0755`)
  keeps the folders it has in place and appends a joining connection's
  new folders in that client's order, then any other in path order, each
  spelled as the first connection that brought it did. Its first folder
  supplies the workspace-wide settings. A URI the server sends to a
  connection spells a folder as that connection does, whatever another
  connection calls it. A failed scan that leaves an unconfigured
  database installs every folder's configuration before replaying
  watcher events. A configuration event that reaches a folder before
  indexing installs settings initializes every folder in the same order.
  Format requests read the `[format]` tables of each document's nearest
  `.vlie.toml` or user configuration on demand (`FormatConfigs`,
  `SPC-0770`). Root configuration, per-document formatting and import
  layout lookup share a warning for an ignored workspace `[daemon]`
  table, once per configuration file until the file or table is removed.
  Checking for removed configurations reads their paths outside the
  notice mutex and clears only the generation observed before the check,
  leaving any replacement notice active. A malformed selected
  configuration is shown once per configuration file via
  `window/showMessage`, including when several folders share it.
  Defaults apply to the affected folders and a successful load clears
  the notice. When client trust is unspecified, the server checks the
  first folder’s per-user trust decision each second in a background
  task, waking the main loop only when the installed extension trust
  differs. A changed decision reloads extensions in place, refreshes
  configuration watchers and diagnostics, warns once per canonical
  folder and session about skipped extensions (`REQ-0792`), and clears
  that condition when no extensions remain skipped so a later revocation
  warns again (`REQ-9823`). Changing an extension config file (such as
  `lombok.config` or its imported paths) reloads `ExtensionConfigFiles`,
  updates watchers if imports changed, and refreshes diagnostics.

### File watchers (`watch.rs::begin`, `watch_natively`, `spawn_background_scanner`)

- **Configuration coverage (`REQ-1497`, `REQ-9950`)**: Watchers start
  before indexing loads extensions, so they cover the configuration
  names listed by the bundled host manifests at first.
  `refresh_config_watch` runs when indexing installs configurations and
  when indexing ends, when an interrupted first scan installs settings,
  when an extension configuration import changes, on project or selected
  user configuration events, and when extension trust changes. It
  compares the extension configuration names and files and the active
  project and user configuration files with the shared watch coverage.
  Folder globs cover `.vlie.toml` files inside workspace folders. A
  folder without its own `.vlie.toml` gains explicit coverage of every
  place it can inherit a configuration from: the `.vlie.toml` of each
  directory above it and the user file, whether or not the file exists.
  That coverage persists for the watch generation, so deleting,
  recreating or shadowing one of these files leaves it unchanged. When
  the directory of the user file doesn't exist, the deepest missing
  ancestor is watched in its place, and a report of it rereads the
  configuration. Reindexing the same roots retains these paths and
  previously known extension imports until the new configuration is
  read. Named import paths include missing files, so their creation is
  observable. Covered import paths and incoming file and ancestor
  notifications compare in canonical native filesystem form, including
  symlink aliases. The client's watchers are the distinct patterns that
  the configurations and the build inputs need together. Only a change
  to that set advances the desired watch revision. Physical native watch
  targets follow each change while the client hasn't confirmed the
  desired revision.
- **Client dynamic watchers**: When the client declares
  `workspace.didChangeWatchedFiles.dynamicRegistration`, the server
  registers watchers (replacing any prior registration under
  `"vlie:watched-files"`) for `**/*.{java,kt,kts}`, the files a sync
  reads by their names (`BuildInputs::name_patterns`, `SPC-0160`),
  everything under `buildSrc/`, the published model
  `.vlie/project.json`, `**/.vlie.toml`, and extension config files. The
  names with no directory share one pattern, and each name that a
  directory must hold, such as `gradle/*.versions.toml`, has its own.
  Clients supporting relative patterns receive folder-relative globs and
  explicit relative watchers for covered configurations and build
  inputs. Other clients receive glob patterns including their paths. A
  missing imported configuration, baseline, or build input whose parent
  does not exist gains a watch on the deepest missing ancestor with an
  existing parent; creation of that ancestor recomputes coverage.
  Imported files of arbitrary names receive explicit coverage even
  inside a folder.
- **Client watch handoff**: The workspace writer owns the desired watch
  revision, the connection that registers it, its pending request and
  its last confirmed registration. Only one registration or removal
  request is in flight on that connection. A confirmed registration
  persists until its removal is acknowledged. A successful reply for a
  superseded revision records what needs removal, then the writer
  requests the newest coverage. Only confirmation of the desired
  revision retires native coverage. Rejection or five seconds without an
  answer is logged and selects native coverage for the rest of the
  connection, retaining any confirmed registration. The writer never
  waits for an answer. A departed owner loses its registration state;
  the surviving connection rehomes native watching, the scanner and
  registration through a new workspace generation and indexing.
- **Native fallback watcher**: `watch_natively` starts
  `vlie_vfs::NativeWatcher::forwarding_with_kind` through the
  `WatchRuntime` port over workspace roots and known external build
  trees before indexing and during a client watch handoff. It remains
  active for clients that lack or fail registration. Within the
  workspace it excludes `.git` and `.vlie` except the published model
  and explicitly covered inputs, while preserving `ChangeKind::Deleted`
  events for removed dot-named directories and symlinked external-import
  or configuration ancestors. Both the exclusion and the patterns read a
  path below its folder, so a folder that lies in a `.git`, `.vlie` or
  `buildSrc` directory is watched as any other. Watch targets resolve
  existing directory symlinks left-to-right before folding `.` and `..`
  or appending missing tail segments, keeping final non-directory file
  symlinks intact. External configuration and build files are covered by
  non-recursive parent watches, using the deepest existing ancestor for
  missing parent directories. The shared input and configuration sets
  filter external sibling events. Physical watch targets are recomputed
  when coverage changes or a freshness check finds a newly available
  external build directory.
- **Build inputs (`watch_inputs`, `REQ-1132`)**: Each freshness check
  returns the folder's `BuildInputs` (`SPC-0160`), even without a
  published model. They name files of any name and places outside the
  folders. The server covers what the standing patterns miss: a client
  registers again with a watcher for each such file, for each build
  directory outside the folders, and for the sources of each included
  build's plugin project, whose files can have any name, with the same
  conventional build patterns as workspace folders. Native coverage of
  external files and build tree roots watches their parents so
  replacement and recreation remain observable. When the covered set
  changes, every folder is checked once more, so a change made before
  the watch began is seen. A reported path triggers a check of every
  folder whose inputs it affects (`staleness::changed`): an input file,
  a directory that holds one, or a new build file or directory in a
  build tree. A folder whose first check hasn't landed is checked for
  every change below it, whether the watcher names the path as the
  editor opened the folder or by its physical name. Watched-file events
  and the `didCreate`, `didRename` and `didDelete` file operations all
  go through it. `window::build_sync` uses this same discovery to
  identify build inputs and retire its prompt observations when an
  accepted check removes paths from membership. The workspace holds the
  observations across native and client watch reports and across reloads
  of live folders. Removing a folder releases its observations and
  removes that folder from pending check scopes. A disconnected editor
  loses its own checks. Live reports enter new disk admission through
  their originating connections if indexing advances the watch
  generation (SPC-0264).
- **Watch before the walk (`REQ-8633`)**: `ServerState::index` calls
  `watch::begin` before it starts the source scan, so the native watcher
  and disk batcher run while `discover_workspace` and the file reads run
  and the client establishes registration asynchronously. While the scan
  is in flight (`ServerState::scanning_sources`), `files_changed` takes
  the changes of both sources into the path-indexed `CoalescedEvents`
  buffer, instead of applying them. Reports coalesce incrementally in
  first-arrival order, keeping one event per path. A buffer past 65,536
  distinct paths records complete coverage loss and discards events.
  `install_index` replays the buffer through `files_changed` or recovers
  complete coverage after it applies the scan and rereads the paths a
  close or a disk change settled during the scan
  (`resync_after_indexing`). Superseding the indexing (a reload or a
  later `index`) drops the buffer, because the scan that follows reads
  the disk after those changes. A scan that ends without installing, a
  failed one or one cancelled over a database that is already fully
  indexed, leaves that database, so the main loop replays the buffer
  onto it and starts the background scanner and trust monitor again. A
  client that registers watchers answers asynchronously, and the scan
  never waits for it.
- **Complete recovery**: Buffered-event overflow, a bounded disk channel
  that drops events, a native root recovery report, and a completed or
  failed client watch handoff request complete coverage recovery. If
  indexing is reading sources, recovery waits for the scan to land.
  Otherwise the writer rereads effective project and user configuration
  and baselines for every workspace folder, updates coverage, and
  schedules extension configuration discovery, model freshness checks
  including external build inputs, and source rescans through disk jobs.
  Configuration imports outside the workspace are reread by extension
  discovery. The latest extension configuration recovery applies only to
  the same watch generation and configuration revision. Installing
  extension configuration when project settings change supersedes any
  pending recovery read, even when the configuration names are
  unchanged. A model freshness check (`SPC-0260`) cannot update coverage
  after its watch generation is superseded. Source rescans preserve open
  overlays and later settled disk reports.
- **Background scanner and batching**: In both dynamic-watcher and
  native-watcher modes, `watch::indexed` spawns, once indexing has
  installed the classpath, `vlie_vfs::BackgroundScanner` over
  `vlie_workspace::discover_sources` of the workspace folders, feeding
  the disk sink `watch::begin` created, so it reports as new only the
  files indexing would add, with a configurable discovery-walk cadence
  and pass trigger (`ServerState::set_scanner_walk_every_n_cycles`,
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
  stops the watcher and scanner and advances the generation, as does
  starting another index. A batch buffered across the reload is dropped
  instead of reaching the new database, and a scanner of the old
  generation gets no snapshot and stops. A connection-owned registration
  request can remain pending across generations, but its superseded
  coverage cannot become current.
- **Dispatch (`workspace.rs::files_changed`)**: Each report is coalesced
  per path first. A client watched-file event with an unknown change
  type is ignored. Workspace, user, and extension configuration changes
  go through their configuration reload handlers before build prompt
  selection. Extension reloads coalesce into one reload per batch.
  Conventional build files and discovered build inputs are candidates
  for a disk-only prompt check (`window::build_sync`, `REQ-9824`). The
  worker verifies admission using the same build-tree and VCS-root
  boundary rules as discovery. It resolves physical identity and selects
  the deepest containing folder whose build admits the input, or the
  first folder in workspace order whose build names an external input.
  It probes trust and hashes only the reported build files. The check
  has no database snapshot and its delivery validates the originating
  connection and watch generation (SPC-0260, SPC-0264). Source and
  directory changes go to `disk_sync.rs::sync_paths`, which validates
  the files a report names with `Vfs::validate_disk_events`, so each
  file is read once whatever chain of events names it and neither an
  excluded path nor a file over the size limit is ever interned, and
  applies them as one batch through
  `vlie_workspace::apply_disk_changes`, which classifies each file by
  whether the workspace lists it (`SPC-0140`), preserving open-document
  overlays, skipping rereads whose decoded `ContentHash` and
  `Undecodable` record are unchanged (`REQ-1094`), and ignoring repeated
  deletions. A created directory, such as a watched root the server's
  watcher reports after an error, is never walked on the main loop: the
  VFS prepares a `DiskStagePlan` with the held paths and its
  `DiskReader`; the `"rescan"` disk job walks and reads the plan's
  admitted or already held files (`DiskStagePlan::read`). The latest
  rescan of the current watch generation is applied with
  `Vfs::apply_disk_stage`, which keeps the editor text of a file opened
  since and leaves a path a later report settled as that report read it
  (`REQ-6049`, `REQ-8255`). A new file joins the workspace at once,
  under the module of the nearest file beside or above it
  (`vlie_workspace::place_arrivals`), and a batch that brings or removes
  a file, or edits a member into or out of a group of copies that decode
  to the same text, starts a background discovery of the folders, and
  the latest one of the current watch generation places new files as
  indexing would, views included, retires what a copy that decodes to
  the same text displaces, and rejects what indexing would skip
  (`SPC-0150`), off the main loop. A discovery result that changes
  membership, rejects a file, or only changes the order of the
  workspace's list or a file's metadata calls `delivery::files_changed`,
  because the list's order decides which of two declarations of one type
  is the duplicate (`REQ-9857`, `REQ-9927`). A member discovery
  displaces while an editor holds it stays until the editor closes it.
  Closing a document the workspace doesn't list, or one that discovery
  left waiting while it was open, waits on the same discovery. Every
  applied background or finite discovery replaces the source layout in
  workspace folder order, clearing resolved unread paths. Rereading
  paths settled during indexing uses the same VFS batch validator,
  including exclusions, size limits, decoding and unread-path recording,
  and preserves overlays held by any attached editor. The replay
  restores compilation membership lost during indexing as needed, and
  checks for input changes before canceling snapshots. A disk batch
  records unread file or directory paths in the layout and logs the read
  failure, so discovery can retry them. A finite command that refreshes
  that workspace reports an error if verification or discovery cannot
  read a source file or directory for a reason other than confirmed
  absence. The next refresh discovers an incomplete layout again
  (`SPC-0140`, `SPC-0755`).

### File operations (`REQ-9865`–`REQ-9869`)

`workspace::options` advertises `didCreate`, `didRename`, `didDelete`,
`willRename`, and `willDelete` for both `**/*.{java,kt,kts}` files and
`**/*` folders. `ServerState::initialize` advertises `willCreate` for
`**/*.{java,kt,kts}` files only when the client does not declare
`workspace.applyEdit` and declares the `create` resource operation, so
editors declaring `workspace.applyEdit` do not raise confirmation
dialogs or re-entrant `CreateFile` loops on file creation:

- **`workspace/didCreateFiles` starting text (`REQ-9867`)**: For clients
  declaring `workspace.applyEdit`, newly created empty `.java` or `.kt`
  files receive their starting text (the directory-implied `package`
  declaration, plus `public class <Stem> {\n}\n` for `.java` files whose
  stem is a valid Java type identifier at every owning compilation's
  source level) through a `workspace/applyEdit` request carrying only
  plain `TextDocumentEdit`s. Package resolution canonicalizes both the
  source roots and target path via `Vfs::canonical_path` and uses the
  deepest root of each owning compilation according to the workspace
  layout. An unclaimed path uses the deepest indexed root and current
  workspace default, falling back to raw prefix matching when no
  canonical root matches. This covers symlinked workspace folders,
  Windows 8.3 short paths, verbatim prefixes, and differing drive-letter
  cases. Every owning compilation must agree on the package. Java
  segments are ordinary identifiers at its source level, including `_`
  in Java 8 and contextual keywords where identifiers are legal. Kotlin
  segments use backticks where required. A directory segment containing
  a dot, invalid UTF-8, or a name the language cannot represent is
  refused. No starting text is inserted for an invalid package. A
  per-connection in-flight guard prevents duplicate
  `workspace/didCreateFiles` notifications from double-inserting
  starting text. An open document named by the notification, including
  through a path alias, receives its current URI and version in the edit
  when the client supports document changes. The guard clears on
  completion of that specific edit or deletion of the file or an
  enclosing directory, including a rename away from that path. A delayed
  completion cannot release a newer guard. Rejection or transport
  failure of `workspace/applyEdit` is logged at `warn`.
- **`workspace/willCreateFiles` (`REQ-9867`)**: Returns `None` for
  clients declaring `workspace.applyEdit`. For clients that do not
  declare `workspace.applyEdit` and declare the `create` resource
  operation, returns a `WorkspaceEdit` (`documentChanges` with
  `CreateFile { ignoreIfExists: true }` + text insert) at most once per
  canonical path until `workspace/didCreateFiles` or
  `workspace/didDeleteFiles` arrives, preventing re-entrant loops. Each
  creation guard holds at most 1,024 paths. When full, it skips
  additional starting-text edits until a guarded path is released.
- **`workspace/willRenameFiles` (`REQ-9865`, `REQ-9866`)**: Runs via
  `executor::on_snapshot_to_completion` (`Reruns::TO_COMPLETION`) after
  `FullSemantic` is reached, over
  `vlie_ide_rename::file_moves::moved_files`: each run resolves the
  moved paths and the edit context against the server state when it
  starts, reruns after any change, a reload included, and waits while
  the workspace indexes, running only once a usable workspace index is
  installed and failing explicitly if indexing is cancelled or fails. A
  physical move plan resolves canonical source and destination paths
  against that run's snapshot using the VFS's ordered live-path index.
  The destination keeps the requested final path component, including a
  case-only rename on a case-insensitive filesystem. Exact and subtree
  selection visits only matching files; identical requests and
  consistent nested moves share a single traversal. Conflicting
  destinations for one source or multiple sources targeting one path
  refuse the edit. The service expands each physical source into its
  compilation views and collects semantic edits using the checked
  destination package and levels. Package validation uses the same
  language rules as creation. Reference discovery retains compilation
  context. The service combines import additions, removals and changed
  paths for each physical source before rendering its import block. Each
  inserted or rewritten path must be spellable in every view. Package
  and import insertions sharing an anchor receive one edit. It merges
  equivalent or disjoint text changes by physical path, refuses
  incompatible overlaps or differing source contents, and validates the
  merged transaction against every affected view. Each physical source
  receives one text document edit using the ordinary versioned
  conversion and client URI mapping. A package move refuses a top-level
  class name already declared in the destination package in the file's
  compilation view, and two moved files that declare one class name in
  the destination where either compilation sees the other. A class whose
  file leaves the destination in the same request doesn't hold its name,
  so two files of one name can swap their packages. It also refuses a
  move:
  - That leaves Java code in a named package using a class of the
    default package, which Java can't import (JLS 7.5).
  - That parts a use from a declaration with package access (JLS 6.6.1),
    whichever of the two moves: a type, a member, a constructor called
    with `super(...)` or by leaving it out, or a method that a class of
    the file overrides, a local or an anonymous one included. A
    protected declaration can part from a use only where a subclass has
    access to it (JLS 6.6.2).
  - That brings a declaration into reach which changes what code means
    or keeps it from compiling, whichever of the two moves. A method of
    a subclass, a Kotlin or a local one included, or the accessor of a
    Kotlin property, would override or hide a package-private method, or
    has its erasure (JLS 8.4.8). The parameters are compared by the
    override relation of `SPC-0280`, and a type that doesn't resolve
    counts as a match. Only a `static` method that hides a `static` one
    with the same primitive or `void` result, and whose `throws` clause
    adds no checked exception (JLS 8.4.8.3), is accepted, and any Kotlin
    member beside a `static` one. A call could mean an overload or a
    constructor that its arguments fit. Or a class would inherit a
    package-private member with a name that code in the class uses for a
    declaration around it, or for a Java local that it captures (JLS
    6.4.1).
  - That gives a package a name which a file there, or one with a
    wildcard import of the package, takes from another wildcard import
    or from a package that every file sees: a class, or a Kotlin
    property or function with as many parameters.
  - Of a file of a named module into the default package.
  - Of a package's last file into a package that the module already
    exports or opens, to modules that don't include those of the
    directive for the old package.

  A move has no limit on its size, because an edit of a part of it would
  leave code that doesn't compile. Each pass over the moved files, the
  names they declare and the files of the workspace stops when the
  revision is cancelled, and then answers nothing. Where a file goes is
  looked up by its physical path, not searched in the list of moves.

  A refused move answers no edit, and the server says why through
  `window/showMessage`, or in the client's log where the client doesn't
  declare it. A rerun that succeeds says nothing. Type and package
  renames run in `workspace/willRenameFiles` rather than
  `workspace/didRenameFiles` plus `workspace/applyEdit` because
  post-move edits land as a separate undo step and race the user's next
  edit.

- Renaming a `.java` or `.kt` file whose top-level type matches the old
  file stem renames that type and all references via
  `vlie_ide_rename::rename`. Renaming a `.kt` file without
  `@file:JvmName` also updates Java references to its `*Kt` facade
  class.
- Moving a file or directory across packages updates each moved file's
  `package` declaration (preserving file annotations/headers), rewrites
  imports across the workspace (re-placing each rewritten import,
  static, wildcard, and aliased ones included, at the position its new
  path takes in the file's import layout, so a block organized before
  the move is organized after it, and editing a block with a comment
  between its imports in place), adds imports when same-package or
  package-wildcard access no longer brings a declaration into scope, and
  rewrites old-package qualifiers at references to moved declarations
  (`vlie_ide_rename::file_moves`). A wildcard import of a package that
  the move leaves without a file in it or below it, in the workspace and
  on the classpath, is removed. A Kotlin use qualified by the old
  package gains an import when its declaration moves to the default
  package. The edit covers top-level types and Kotlin top-level
  functions, properties and type aliases. The package declaration and
  the imports that it adds end their lines as the file does. Each
  function overload contributes its own references, and a single import
  brings the moved overloads of that name into scope. A moved file also
  gains imports for declarations it used from its original package that
  stay there. A short Kotlin string-template reference counts as
  unqualified access, and so does an operator that calls a moved
  extension function. The qualifier matcher reads package name tokens
  across trivia and accepts backticks around Kotlin identifiers. When a
  new package declaration and an import edit share a starting offset,
  one edit writes the package declaration before the imports. The editor
  performs the move.
- In a `module-info.java` the types that `uses` and `provides` name take
  their new package. The `exports` and `opens` of a package that the
  move leaves without a file in the module go to the packages its files
  move to, one directive for each, with the same target modules; a
  directive goes away where another gives the new package to those
  modules. A package that keeps a file keeps its directives, and the new
  package gets none.
- A Javadoc or KDoc link to a moved declaration, or in a moved file to
  one that stays, keeps its target. A name with its package takes the
  new one. A simple name gains the package unless the file's own package
  or an import, one the move adds included, gives it that name, because
  an import that only a comment uses is an unused one. In Java, a link
  from a named package to a class of the default package stays as it is.
- **`workspace/willDeleteFiles` (`REQ-9869`)**: Always returns `None`.
- **`workspace/didCreateFiles`, `didRenameFiles`, `didDeleteFiles`
  (`REQ-9868`)**: Feed the entire notification through the same
  coalesced, validated disk-event pipeline as file watchers. Individual
  source files reach the VFS and Salsa before a watcher reports them. A
  directory creation or move stages the whole notification off the
  writer; its deletions and arrivals apply together in one batch.
  Reports received during that stage are coalesced with the pending
  batch, and only the latest stage of the current watch generation
  applies. Later requests wait before their handlers run, with no
  snapshot or background permit held, and editor notifications continue
  through the writer. File operations reported during indexing keep that
  same request barrier until replay settles them. A reload or failed
  stage releases waiting requests with an explicit error. The LSP tracks
  each added file in the store for its canonical folder, including the
  destination of a rename. If the editor opens a workspace source first,
  `include_open_file` adds it to the workspace file list so the
  declaration fingerprint includes it before shutdown (`SPC-0175`).

## Failure paths

| Source                                                   | Behavior                                                              |
| -------------------------------------------------------- | --------------------------------------------------------------------- |
| Rename or package move is refused                        | `willRenameFiles` returns `None`, says why; the file move proceeds    |
| New directory implies no valid package                   | `willRenameFiles` returns `None`; the move proceeds                   |
| Client lacks `applyEdit` and `create` resource operation | New files receive no starting text edit                               |
| Client lacks `workspace/configuration`                   | Settings read from `didChangeConfiguration` notification payload only |
| Changed `.vlie.toml` is malformed                        | Shown once via `window/showMessage`; defaults hold until fixed        |
| `.vlie.toml` created above all workspace folders         | Requires `vlie.restart` (not covered by folder watchers)              |
