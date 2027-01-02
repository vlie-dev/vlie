---
id: SPC-0150
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-8875,
    REQ-1110,
    REQ-1111,
    REQ-1112,
    REQ-1113,
    REQ-1114,
    REQ-1115,
    REQ-1117,
    REQ-7028,
    REQ-7029,
    REQ-7421,
    REQ-7423,
    REQ-7904,
    REQ-8723,
    REQ-6038,
    REQ-6039,
    REQ-9509,
    REQ-6223,
    REQ-0734,
    REQ-3222,
    REQ-8854,
  ]
---

# Workspace bootstrap (vlie-workspace)

## Status

| Field                | Value                                                                                                                                                                                                                                                           |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | Implemented                                                                                                                                                                                                                                                     |
| Owning crate         | `vlie-workspace` (`bootstrap/`, `bootstrap.rs`, `kmp_metadata.rs`, `config.rs`, `changes.rs`, `interner.rs`, `working_set.rs`), `vlie-workspace-extensions` (`extensions.rs`), `vlie-workspace-git` (`delta.rs`, `git_scope.rs`, `attach.rs`, `ref_overlay.rs`) |
| Related crates       | `vlie-project-model` (`repo_group.rs`), `vlie-vfs`, `vlie-salsa`, `vlie-analysis`                                                                                                                                                                               |

## Scope

Bootstrap is exposed through `bootstrap.rs` and implemented by stage
under `bootstrap/`: `model.rs` and `synced.rs` resolve roots and
compilations, `discovery.rs`, `walk.rs`, and `dedup.rs` select and read
sources, `scan.rs` holds scan records, `classpath.rs`, `platform.rs`,
and `archives.rs` resolve the library pool, and `apply.rs` and
`inputs.rs` install the scanned workspace. `layout.rs` retains source
claims for subsequent changes.

This specification defines how a workspace on disk is discovered,
scanned, and installed as Salsa inputs in `vlie-workspace`: project
detection, source-root union and deduplication, multi-compilation views,
module and compiler-option assignment, source-path handling,
classpath-incomplete gating, target-version configuration, and
classpath/toolchain wiring. Incremental change application after
bootstrap is specified in SPC-0140, and project sync model schemas live
in SPC-0160.

## Startup tracing

Debug-level `tracing` spans cover convention project detection
(`stage="project_detection"`) and workspace bootstrap
(`stage="workspace_bootstrap"`), including synchronous bootstrap,
off-loop discovery and reading, and application of the scan for CLI and
LSP callers (REQ-8875). Each span carries `root` and records
`file_count` on completion. The daemon opens a workspace at its
canonical root. A language server without the daemon detects and
discovers it at the root the editor named. Convention detection records
zero source files because it identifies directories. Discovery counts
admitted paths, reading counts read attempts, and application and
synchronous bootstrap count installed file IDs (including compilation
views). The spans add no Salsa reads and include no source text,
classpaths, or environments. The source walks carry their own stage
spans as specified in SPC-0140.

## Boundary

For a confined attachment (`SPC-0755`), project model loading supplies
canonical daemon-side paths for discovery and classpath scanning.
Manifest classpath traversal opens an archive through the common
filesystem scope and parses the manifest from that same handle. It skips
entries outside the grants and reports refused paths. Request-derived
processor archives, patch archives, generated-class fingerprints,
declared modules, and Kotlin metadata archive reads use authorized
handles. Archive repair reads the same opened file. Starlark source and
configuration reads and directory enumeration use authorized handles
(SPC-0140), with size and type checks on the opened files.
Model-relative source roots, module directories, and attached
generated-root paths join onto the workspace root via
`vlie_core::join_path`, which delegates to native `Path::join` on
ordinary roots (preserving symlink parent traversal) and joins relative
components with native separators under Windows verbatim (`\\?\`) roots.

`vlie-workspace` sits as the bridge layer above `vlie-vfs`,
`vlie-salsa`, and `vlie-sync-dispatch` so `vlie-vfs` and `vlie-salsa`
remain independent (REQ-1000). It exposes a two-phase scan-and-apply
pipeline so callers can perform filesystem and archive I/O off the Salsa
database thread, alongside synchronous convenience wrappers:

| Entry point                                                                                 | Phase                 | Effect                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ------------------------------------------------------------------------------------------- | --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `discover_workspace` / `DiscoveredWorkspace::read`                                          | Off-loop scan         | Resolves modules, walks source roots with progress counts, and reads files into a `WorkspaceScan` without touching `Db` or `Vfs`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `scan_workspace`                                                                            | Off-loop scan         | Shorthand for `discover_workspace` followed by `read`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `apply_workspace_scan` / `bootstrap_workspace`                                              | Main-loop apply       | Registers per-root `SourceEncoding`s on `Vfs`, interns primary files and secondary compilation views (`FileView`), creates `SourceFile` inputs through `apply_vfs_changes` (one per `FileId`: a file the database already holds is updated through its setters, `REQ-1032`) at `MEDIUM` (at `LOW` when an editor overlay supplies the text, `REQ-1033`), installs `Workspace` via `Db::set_workspace`, merges workspace-level Salsa inputs, and raises availability to `AvailabilityLevel::FullyParsed`. Returns `BootstrapReport`, whose `layout` (`SourceLayout`) keeps every scanned module's source-root claims in walk order, merged across folders with `SourceLayout::extend`, and whose `working_set` (`WorkingSet`) and `file_modules` (`RootModules`) carry the root's captured working-set patterns, matched module IDs, and per-file root-local module ownership (`REQ-9907`). |
| `scan_classpath`                                                                            | Off-loop scan         | Opens the library stub cache outside Salsa queries and detects the JDK (`ct.sym` or runtime image), per-compilation `--release` and toolchain JDK platforms, Kotlin stdlib, dependency JARs (with source attachments), and `--patch-module` archives into a `ClasspathScan` plus any deduplicated `ClasspathWarning`s (`UnreadableToolchain` or `UnresolvedArchive`).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `apply_classpath` / `bootstrap_classpath` / `bootstrap_classpath_roots`                     | Main-loop apply       | Writes `ClasspathInput`, returns the scan's `ClasspathWarning`s, and advances availability to `AvailabilityLevel::FullSemantic`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `apply_language_versions` / `diagnostics_config`                                            | Main-loop config      | Reads `.vlie.toml` `[project]` defaults and `[lint]` rules (`config.rs`) and writes `LanguageVersions` defaults and `DiagnosticsConfig`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `collect_extensions` / `apply_extensions` / `read_extension_config`                         | Scan + apply          | Loads bundled and trusted `.vlie/extensions/` Starlark plugins (`extensions.rs`) and installs the host, structural `ActiveExtensions` input, and `ExtensionConfigFiles` input.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `apply_validated_changes`                                                                   | Incremental update    | Applies validated post-bootstrap VFS changes, giving a created file the database doesn't hold the views and records its `SourceLayout` claims at its path (SPC-0140, REQ-9906).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `Discovery::of` / `reconcile_membership`                                                    | Off-loop scan + apply | Discovers every root as `discover_workspace` does, then makes the members what that discovery selects: a selected file that isn't a member joins with the module, compilation, versions, placement and views `discover_workspace` gives it; a member no longer selected, such as one a copy that decodes to the same text earlier in discovery order displaces, leaves with its views; an arrival discovery skips is rejected; and the members are listed in bootstrap's order. A file an editor overlay holds is left as it is and waits, a displaced member included, until the editor closes it; a file under a directory the walk couldn't read is neither retired nor rejected; and a change of order or metadata alone is reported as `ChangeSummary::rearranged`.                                                                                                                   |
| `place_arrivals`                                                                            | Incremental update    | Places arrivals at once, ahead of the discovery that confirms them: each joins the end of `Workspace::files` with the metadata of the first member in the nearest directory holding one, and no views, until `reconcile_membership` places it as `discover_workspace` would or retires it, for a caller that discovers off its main loop, such as the language server.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `add_text_file`                                                                             | Single check          | Adds a source text no file holds, such as `vlie check --stdin`'s, as a workspace member at the given path, with the metadata of the first member in the nearest directory holding one, or else of the first member of its language that the default build compiles. The default build compiles it.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `bootstrap_without_sources`                                                                 | Single check          | Bootstraps a root without reading any source file under it, for a text checked outside any workspace.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `apply_watch_changes`                                                                       | Incremental update    | `apply_disk_changes` followed, when a file arrived or left or an edit may have formed or broken a group of copies that decode to the same text, by `reconcile_membership` over a fresh `Discovery`, for a caller with no main loop, such as `vlie check --watch`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `discover_sources` / `DiscoveredWorkspace::source_files`                                    | Off-loop scan         | The source files `discover_workspace` would index under each root, after its pruning and deduplication of files that decode alike, as the background scanner's discovery walk (SPC-0140).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `prepare_sibling_attach` / `prepare_sibling_attach_with_progress` / `apply_prepared_attach` | Off-loop + apply      | Attaches a worktree against an optional warm `SiblingBase` and `ContentInterner` partitioned by `(TenantId, RepoGroupId)`. Validates `SiblingBase` structure and `SnapshotIdentityNamespace` before delta or fast-rebase attach, rejecting corrupted snapshots to rebuild via cold discovery. Unchanged files reuse `Arc<str>` source text, `Arc<ItemTree>`, and `Arc<WordFilter>` without disk reads, preserving validated base `FileId` assignments via `Vfs::reserve_snapshot_namespace` so matching ordinary item trees apply zero-copy. The cache selects the Java parser entry point and adopts compact units to the reading file without reparsing; only delta files are read from disk. Returns `AttachReport` with the validated `Option<Arc<SiblingBase>>` (omitted if unrepresentable) and `SessionRetention`.                                                                  |
| `bootstrap_workspace_interned` / `attach_sibling_workspace`                                 | Sync convenience      | Runs `prepare_sibling_attach` followed by `apply_prepared_attach` for cold interned bootstrap or delta sibling attach.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `refresh_sibling_base`                                                                      | Incremental refresh   | Rebuilds a session's disk-only `Option<Arc<SiblingBase>>` and `SessionRetention` after post-bootstrap disk updates without exposing open editor overlays to siblings, compacting exported snapshot IDs when live IDs exceed the density bound within `MAX_FILE_COUNT` (without mutating the live `Vfs`) and returning `None` if the snapshot cannot validate.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |

A proposed-text check (`vlie check --overlay`, SPC-0750) bootstraps a
private workspace from disk and applies proposals through validated
changes. A proposed source the layout does not admit joins the snapshot
through `add_text_file`. The retained workspace and its compilation
views remain available for other calls.

`vlie check`, `vlie fmt`, and `vlie lsp` run this bootstrap pipeline
when loading a workspace, populating the Salsa workspace with every
recognized Java and Kotlin source file of the detected project
(REQ-8723). `vlie-workspace` reads only files on disk
(`.vlie/project.json`, `.vlie.toml`, source files, and archives) and
never spawns Gradle, Maven, or build wrapper scripts; any pre-answer
build sync runs beforehand through
`vlie_sync_dispatch::ensure_model_current` under the workspace trust
gate (`SPC-0160`). A daemon session reuses the initial bootstrap and
reconciles disk changes through the workspace change layer until its
model or other bootstrap inputs change (`SPC-0755`).
`BootstrapFingerprint` holds the inputs of an editor workspace and reads
them again through the path the folder was named by, since the search
for `.vlie.toml` goes upward from that path. The inputs stay current for
a folder named by another path than its canonical one, and change when a
symbolic link leads to another folder. `ProjectSettings` is what a
configuration gives one project: its settings, the canonical path of its
folder, and the path-scoped lint settings as they apply to the project.
`BootstrapSettings` holds it, so two paths of one root or of one
configuration file are the same inputs, also for a configuration above a
linked root, while two links that the globs of such a configuration tell
apart are not. `same_settings` compares two configurations without a
project. Both `apply_workspace_scan` and `apply_classpath` merge across
multiple workspace roots so multi-root LSP workspaces accumulate files,
modules, compilations, and classpath entries cleanly.

## Behaviour

### Temporary source revisions

`with_temporary_sources` in `vlie-workspace::placement` accepts an
exclusively owned `VlieDatabase`, a file table, a `SourceLayout`, and
proposed text, path, create, and delete changes. It places text overlays
in a clone of the file table, installs those texts in every compilation
view of each edited file and updates moved paths. It places created
files through `apply_validated_changes`, adds them to workspace
membership for the trial, and removes deleted members. A created file
the layout does not admit takes the placement `add_text_file` would give
it. A create can name the id an earlier revision gave its path, so a
handle made on that revision resolves in this one.
`with_temporary_sources` rejects invalid or reserved preferred IDs
(`!FileId::is_valid()`) with `TemporarySourceError::InvalidFileId`,
reuses valid IDs already within the cloned VFS's shared allocator range
when free, and falls back to fresh allocation for unreserved sparse IDs
without advancing the allocator. The callback reads the trial database
and receives the trial database, the temporary file table, and the IDs
of created views.

The workspace bridge saves the original source inputs and placement
records before mutation. On return or unwind it restores the original
source handles, texts, paths, content hashes, durability, decoding and
cached-artifact handles, workspace membership, and placement inputs. It
removes the temporary created inputs and discards the cloned file table.
No on-disk text is consulted for restoration, so preexisting editor and
Git-ref overlays retain their snapshot contents. The semantic gate uses
this operation (SPC-0350).

Bootstrap walks each compilation’s `kmp_depends_on` graph and includes
inherited source roots once. Shared files have a view in the declaring
source set and each refining compilation. A refining view reads the file
in its compilation's own context, its classpath, language settings and
`actual` classes, and declares nothing: the declaring source set's view
names every declaration (`SPC-0700`). A declaration's signature
therefore resolves against the declaring source set's class path,
whichever compilation reads it (`SPC-0720`). A Common view omits the JDK
platform. Friend access runs from the requesting compilation to the
named friend and does not imply the reverse edge. Compilation Kotlin
arguments take precedence over module defaults.

```mermaid
flowchart LR
 D["discover_workspace / scan_workspace (I/O)"] --> A["apply_workspace_scan (Db + Vfs)"]
 A --> P["AvailabilityLevel::FullyParsed"]
 SC["scan_classpath (JDK + JARs)"] --> AC["apply_classpath (Db)"]
 AC --> FS["AvailabilityLevel::FullSemantic"]
```

### Snapshot identity namespace and ownership

Preferred `FileId`s carried across sibling attach and seeded bootstrap
cross a trust boundary and are validated before any VFS allocation:

- **`vlie-core`** defines `FileId`'s 31-bit non-reserved range
  (`0..=FileId::MAX_INDEX`, high bit `FileId::RESERVED_BIT` reserved,
  `FileId::INVALID = u32::MAX`) and `SnapshotIdentityNamespace`
  (`MAX_FILE_ID = (1 << 26) - 1`, `SPAN_FACTOR = 16`, `SLACK = 1024`,
  per-snapshot bound
  `max_id_exclusive(file_count) = min(file_count * 16 + 1024, MAX_FILE_ID + 1)`
  and `0` for empty snapshots, uniqueness, and
  `id_count <= file_count`).
- **`vlie-store`** validates archived `FileId`s at `bytecheck` time
  (`rkyv_with::ArchivedStoredFileId`, quarantining corrupt entries for
  recovery on reopen) and re-exports `SnapshotIdentityNamespace` and
  `SnapshotIdentityError`.
- **`vlie-vfs`** owns sparse `FileId` storage (`BTreeMap`), bounded
  allocation, and `Vfs::reserve_snapshot_namespace` (`SPC-0140`).
  Multi-root attaches where an earlier root already occupies a preferred
  ID keep the earlier root's IDs intact and assign disjoint fresh IDs to
  the attaching root.
- **`vlie-workspace`** validates `SiblingBase` (path-table alignment,
  path uniqueness, and `SnapshotIdentityNamespace::validate`) in
  `prepare_sibling_attach`, carries the validated namespace into
  `apply_fast_attach`, validates `WorkspaceScan::seeded` preferred IDs
  against `discovered.len()` before mutating `Vfs` in
  `apply_workspace_scan` (compacting trusted shrunk subsets while
  discarding and cold-rebuilding corrupted scans), and publishes
  `Option<Arc<SiblingBase>>` from `build_sibling_base`,
  `apply_fast_attach`, and `refresh_sibling_base` only after
  normalization and validation succeed.

### Source-root union and deduplication

`resolve_modules`
(`crates/workspace/vlie-workspace/src/bootstrap/model.rs`) unions up to
three sources of source roots in priority order, with first writer
winning for per-path metadata (`path_versions`, `path_modules`,
`path_compilations`, `path_placements`):

1. **Synced project model (`.vlie/project.json`)**: Uses the build
   tool's resolved modules, source roots (filtering out resource roots
   with `language: None`), per-root exclude patterns, per-compilation
   flags, and declared generated-source roots (such as
   `target/generated-sources/`), so generated sources are indexed like
   any other source root (REQ-7421).
2. **Convention detection**: Falls back to
   `vlie_sync_dispatch::detect_project` (Gradle, Maven, and Bazel build
   layout heuristics) when no synced model exists or the synced model
   lists no source roots; falls back further to walking `workspace_root`
   directly when no build files exist.
3. **Unconditional catch-all**: Always walks `workspace_root` last
   (skipping build/VCS output directories) so partial syncs or
   unrecognized layouts never drop recognized Java or Kotlin files
   (REQ-1110). Even in unsynced workspaces,
   `crates/workspace/vlie-vfs/src/exclusion.rs` lets
   `vlie_core::GENERATED_SOURCE_DIRS` (`target/generated-sources/`,
   `target/generated-test-sources/`, `build/generated/`,
   `build/generated-src/`) override the built-in `target/` and `build/`
   exclusions so generated sources are indexed.

To avoid indexing republished copies of the same file (for example,
Guava's `LocalCache.java` under `guava/src` and multiple
`guava-gwt/target/` directories), discovery deduplicates identical files
using a 64-bit hash of the decoded content that
`vlie_vfs::DiskReader::read` returns with each root's encoding, with the
file's undecodable byte record, so `vlie-workspace` never reads source
text from the filesystem itself (`earlier_copy_owner`, REQ-1008,
REQ-7029):

- The hash key mixes the decoded content with the parent directory when
  the filename is `module-info.java` and with the module's
  `JavaModulePlacement` (`SourcePath` or `Patch`), so identical
  descriptors in distinct `--module-source-path` or `--patch-module`
  directories are preserved (REQ-1117).
- Only admitted files can keep copies. An excluded path cannot suppress
  an admitted source that decodes to the same text.
- Unreadable files are treated as new so I/O failures surface downstream
  rather than silently dropping files.
- `WorkspaceScan::model_fingerprint` captures the loaded project model
  and convention roots for the salted persistent workspace store
  (SPC-0175). `BootstrapReport` carries the same fingerprint to the
  batch and benchmark callers, and the language server uses it on the
  background scan.
- The scan records each kept file a copy was left out for
  (`WorkspaceScan::copy_keepers`), and `apply_workspace_scan` stores
  them in `Workspace::copy_keepers`, an input no query reads: an edit to
  a kept file may end the match and bring its copy back, so
  `apply_disk_changes` asks for a reconciliation when one changes
  (`SPC-0140`).
- A file over the VFS size limit is left out of the scan by its size
  before it is read (`DiskReader::fits`), and `apply_workspace_scan`
  interns no file whose read reports it over the limit or fails, so an
  oversized file never gets a `FileId` (`REQ-1089`).
- The walk records each directory it couldn't read for a reason other
  than the directory's absence (`WorkspaceScan::unread`,
  `Discovery::leaves_unknown`). What lies under one is unknown, not
  gone, so a reconciliation keeps the members it holds and leaves its
  arrivals waiting (`REQ-8266`). Excluded directories that can contain
  neither admitted files nor generated sources are omitted from this
  failure report. `SourceLayout` records unread directories and selected
  files whose fingerprint or source read failed. Confirmed absence
  (`NotFound` or `NotADirectory`) during walking, fingerprinting,
  bootstrap reads, or reconciliation reads leaves the path absent.
  Reconciliation reports other source read failures while placing
  arrivals. `Discovery::into_layout` merges the layouts of all
  discovered folders in order. A finite check rejects an incomplete
  layout and a subsequent call discovers it again so restored access
  brings the source into the workspace. A sibling attach rebases layout
  claims onto its own root, including the logical directory in each JPMS
  source-path placement, so a newly arrived file is placed in the
  destination worktree's module.
- A duplicate is skipped only when `shares_copy` confirms the current
  compilation can safely rely on the keeper's copy: either side has no
  compilation (catch-all or unstated edges), or the current compilation
  reaches the keeper in the compilation dependency graph and every
  direct dependent of the current compilation also directly depends on
  the keeper (preserving 1-hop visibility).

### Multi-compilation views and module assignment

`apply_workspace_scan` populates the workspace, module, and compilation
Salsa inputs from the resolved roots:

- **`Workspace`**: Stores `Workspace { files: Arc<[FileId]> }` in
  deterministic discovery order, accessed through `Db::workspace` and
  installed via `Db::set_workspace`. Deterministic ordering ensures
  earlier declarations win within the same visibility rank.
- **`ModuleAssignments`**: A standalone Salsa singleton modeled on
  `LanguageVersions`. It maps each `FileId` to its module ID (the synced
  module's `id` or a convention module's root directory), records
  inter-module `dependencies` edges, and stores `declared_modules`
  (REQ-6964). In `apply_workspace_scan`, `path_modules` entries resolve
  through `vfs.lookup(path)` rather than matching canonicalized
  `vfs.file_path(file_id)` so `ModuleAssignments` never silently ends up
  empty and leaves cross-module checks inert. Files discovered only by
  the catch-all remain unassigned (REQ-1111). Sealed-type hierarchy
  checks use this map to verify same-module inheritors (REQ-7904).
  Revisit this standalone singleton if a unified project-model Salsa
  input supersedes the parallel per-concern singletons
  (`ModuleAssignments`, `FileCompilations`, `LanguageVersions`,
  `CompilerOptions`), or if cross-module analyses need richer graph
  structure beyond file-to-module membership and
  `dependencies`/`declared_modules` maps.
- **Own-project dependency**: A module dependency on the module itself
  (a `module_deps` entry whose id is the module's) gives each
  compilation in that entry's scope an edge to the module's named
  compilation, `main` by default, when the module has a compilation of
  that name. A compilation never gets an edge to itself.
- **`FileCompilations`**: Maps each `SourceFile` (`FileId`) to at most
  one `CompilationId` (`(module, compilation)`) and records each
  compilation's archive list, intra-module `depends_on` edges, platform
  archive, `--patch-module` archives (`PatchArchive { module, path }`),
  and class output location (`class_output_dir`), recording a resolved
  path, confirmed absence, or unknown location. Explicit `-d` takes
  precedence over `CompilationConfig::java_output`. An empty operand
  resolves to the build working directory. When neither is recorded,
  version 4 or newer Maven and Gradle models state absence and older or
  Bazel models leave the location unknown. A relative Bazel `-d` uses
  the sync-recorded execution-root-resolved directory when known. Both
  `scan_classpath` and `synced_modules` select each JVM compilation's
  Java platform through the same helper: a compilation with `--release`
  reads `ct.sym` at that release (unless `--enable-preview` targets the
  compiling JDK), while an unrestricted compilation reads its toolchain
  JDK's runtime image or the detected host JDK's full runtime image
  (`release: None`), never inheriting a release-filtered sibling's
  `ct.sym` view. The workspace default JDK view
  (`jdk_view_release_across`) aggregates all modeled roots and stays on
  the runtime image whenever any Java compilation across any root is
  unrestricted or enables preview on its compiling JDK. Its `tests` set
  holds the project model's test compilation IDs (SPC-0160). The shared
  file predicate reads the file's compilation and that set, so a change
  to either input changes test-source membership.
- **Secondary compilation views**: When multiple compilations share a
  physical source root (for example, a Kotlin Multiplatform common
  source set or a root compiled under two tasks or multi-release
  variants), the first compilation owns the primary `FileId` and each
  subsequent compilation receives a distinct secondary
  `FileId`/`SourceFile` view via `Vfs::add_view`, with its own
  `CompilationId`, `TargetVersions`, and `ModulePlacement`. Modeling
  shared roots as per-compilation views avoids threading `CompilationId`
  through query call sites, maintaining separate Salsa databases, or
  unioning classpaths (which would hide target-specific errors). Views
  of a Kotlin Multiplatform source set share the identities of its
  declarations, while two compilations that share a root and refine no
  common owner of it each declare its classes. A nearer visible
  declaring view shadows a farther view of the same physical file,
  including views reached through refinement, inherited classpaths, and
  module edges. Distinct physical source files retain their declaration
  identities. `ClasspathInput` remains a single ordered pool across
  compilations so each library class has one `TypeId`. Revisit this
  per-file compilation view design if single-compilation workspace
  benchmark overhead exceeds 5%.
- **Unknown-module semantics**: Module-comparing diagnostics treat an
  unknown or unassigned module as non-firing (REQ-1112):
  `K14036 SealedInheritorInDifferentModule` fires only when both sides
  resolve to different known modules. Compilation-scoped Java checks
  (`J05001 DuplicateClass`, `J05015 DuplicatePackageInfo`, `J06010`
  deduplication, and `J25047` compiled-descriptor matching) and Kotlin
  package-scoped redeclaration checks (`K05001`, `K05002`) compare files
  by `CompilationScope` equality (`Compilation(CompilationId)`, else
  `BuildModule(SmolStr)`, else `Workspace`), excluding source-path
  files: a file in a recorded compilation or a known build module never
  matches an unassigned file (satisfying REQ-1112 when one side has an
  unknown module), while two unassigned files in an unsynced workspace
  with neither compilations nor module assignments both have `Workspace`
  scope and compare workspace-wide.
- **Scoped type visibility**: `vlie-declaration-index` scopes
  declaration visibility by module dependencies and compilation edges
  recorded in `ModuleAssignments` and `FileCompilations`. Unassigned
  catch-all files and modules without complete dependency edges
  (`deps: None`) fall back to workspace-wide visibility.
- **Generated-source provenance (`REQ-7423`)**: `apply_workspace_scan`
  records synced source roots marked `generated: true` in
  `ModuleAssignments::generated_roots`, and
  `ModuleAssignments::is_declared_generated` tells whether one of them
  holds a file. `vlie_salsa::is_generated(db, source)` (a memoized query
  over the file's path and `generated_roots`) is true for such a file
  and for a file under a conventional generated-source directory
  (`vlie_core::is_generated_source_path`), so unsynced workspaces
  classify the same layouts. The directories are matched below the
  workspace root: `apply_workspace_scan` records each canonical root in
  `ModuleAssignments::workspace_roots`,
  `ModuleAssignments::below_workspace_root` strips the outermost one
  that holds the path, and a workspace checked out under such a
  directory is therefore not generated for that. A path outside every
  root is matched whole. `vlie_salsa::source_origin(db, file)` gives
  `SourceOrigin::Generated` or `Written`. Provenance is per path, so
  every compilation view of a file agrees, and a file that arrives after
  bootstrap under a generated root is classified on arrival. Editor
  services (rename) refuse a generated declaration through
  `is_generated`.
- **Three tiers**: a generated file is indexed (item tree, type index,
  resolution) and analyzed like any source file; its non-configurable
  compiler errors are always reported; its configurable diagnostics,
  lints and compiler warnings, run only where `[lint].generated` is on
  (`SPC-0250`, `SPC-0770`). Compilation-wide diagnostics and class-file
  diagnostics have no source owner, so their checks take no file's
  provenance. `-Werror`'s `J33002` follows the warnings the compilation
  reports, so a warning that is off in a generated file does not raise
  it (`SPC-1833`).

Gold fixtures specify explicit module assignments via a
`// MODULE: <id>` directive following a `// ===== file: ... =====`
header.

### Source path

`ProjectConfig` omits a dedicated `source_path` field: `-sourcepath` and
`--source-path` live in `java_compiler_args` as
`JavacOptions::source_path`, distinguishing `None` (option absent) from
`Some(vec![])` (empty option value). When a synced module's `javac`
options specify `-sourcepath` or `--source-path`, `JavacOptions`
resolves each entry against the module directory. After walking all
compiled source roots and before running the catch-all, bootstrap walks
each source-path entry and admits any Java file not already claimed by a
compiled root:

- The file is added to the workspace after compiled files (so compiled
  declarations take precedence), assigned to its module, and assigned to
  no compilation.
- The `SourcePaths` Salsa input records both the set of source-path
  files and each module's logical source-path roots (REQ-9509). A
  compilation whose own `java_compiler_args` give it another source path
  than its module's, or none, has its own entry
  (`SourcePaths::by_compilation`). `SourcePaths::entries_of_compilation`
  reads that entry first, then the module's. `SourcePaths::default` is
  the source path of a file or compilation no build module owns, so a
  build module given no source path has none. Guava's `compile-java9`
  execution passes `-sourcepath src` for the module descriptor beside a
  default compilation that passes `-sourcepath doesnotexist`, so the
  descriptor lies on its source path and `J25047` stays silent.
- Source-path files resolve as types for the compiled files whose
  compilation has them on its source path, in the order of its entries,
  or depends on a compilation that has (`SPC-0600`) — including types
  declared under a package or name mismatched to their file path (for
  example, `q.A` in `p/A.java`).
- Source-path files emit no diagnostics in `all_diagnostics` (including
  cases where `javac` under default `-implicit:class` attributes them),
  are excluded from `J05001` and `J05003` duplicate checks, and
  contribute no descriptors to `module_graph`: a `module-info.java` at a
  source-path root triggers `J25047` on compiled files outside the
  source path, patch locations, and the compilation's class output
  directory (`SPC-1460`), while compiled files remain in the unnamed
  module for access checks.

### Classpath-incomplete and default-build gating

- **`ClasspathCompleteness`**: A Salsa input tracked via
  `VlieDatabase::handles`, marks per `FileId` (primary file or secondary
  compilation view): files owned by the catch-all, files owned by
  convention-detected Maven or Gradle modules when the workspace has no
  loadable synced model, and synced compilation views whose model is
  incomplete (`CompilationConfig::classpath_incomplete`,
  `CompilationConfig::generated_sources_incomplete`, a compilation
  transitively depending on a producer with
  `generated_sources_incomplete`, a module with non-empty
  `unresolved_dependencies`, a module or source root under a failed
  nested build in `failed_builds`, or a compilation named in an
  `unresolved_only` failure report of a model without per-compilation
  flags). Completeness is evaluated per compilation view, so an
  incomplete view (such as a KMP target whose classpath failed to
  resolve, an Android compilation missing its required SDK, or a test
  compilation with a failed test-only generator) does not suppress
  diagnostics on a complete sibling view of the same source file. A
  Maven compilation with a declared generator output missing after an
  interrupted or skipped generation or processor compilation phase uses
  this same incomplete view even when dependency-list recovery resolves
  its classpath. The same per-root claims classify files admitted after
  the initial scan. Membership merges across workspace roots and is
  recomputed on re-index, so files claimed by a complete synced
  compilation, including a merged nested build (REQ-9762), regain full
  classpath diagnostics. At the shared diagnostic emission boundary,
  `process_diagnostics` in
  `crates/analysis/vlie-analysis/src/composition.rs`, only the 12
  unresolved-symbol and import diagnostics (`UnresolvedImport`,
  `PackageDoesNotExist`, `StaticImportNotFromClassOrInterface`,
  `UnresolvedQualifierSegment`, `UnresolvedName`, `UnresolvedMethod`,
  `UnresolvedField`, `UnresolvedTypeRef`, `KUnresolvedImport`,
  `KUnresolvedTypeRef`, `KUnresolvedReference`,
  `KUnresolvedReferenceWrongReceiver`) are suppressed identically across
  `vlie check` and `vlie lsp` (REQ-1113, REQ-1115), while syntax,
  structural, and intra-file semantic diagnostics plus navigation and
  outline remain active (REQ-1114). Keeping catch-all and incomplete
  synced views rather than excluding them preserves navigation and local
  checks for partial syncs and unrecognized layouts (REQ-1110),
  accepting the trade-off that genuine unresolved references in
  classpath-incomplete views go unreported.
- **Configuration advisories:** `J33061` reports the number of
  classpath-incomplete source files per workspace root. `J33062` reports
  missing JVM JDK or Kotlin stdlib libraries once per workspace,
  aggregating all affected compilations. Both are compilation-level
  warnings (SPC-1833, REQ-7514). Workspace scans record the root build
  descriptor and convention module descriptors when present, preferring
  the synced model’s build system for the root descriptor and allowing
  configuration warnings to be reported there before a build is synced.
- **`DefaultBuild` interaction**: When a workspace has a synced project
  model, files not claimed by any synced module (including nested
  modules listed only in inactive Maven profiles and catch-all-only
  files) are also placed in `DefaultBuild::unbuilt` (REQ-9760). A loaded
  model remains authoritative when it names no compiled source roots,
  such as a Maven reactor containing only an aggregator POM. Convention
  and catch-all files in that workspace are outside the default build.
  The scan and the stored source layout for subsequent file arrivals use
  the same model-presence decision. In `process_diagnostics`,
  `ClasspathCompleteness` filters the unresolved-symbol and
  missing-import-target kinds first, and `DefaultBuild` then drops the
  remaining diagnostics whose level in the file
  (`vlie_salsa::diagnostic_level`) is `Error`, a warning that a language
  feature makes an error included, and keeps the others. In an unsynced
  workspace, only `ClasspathCompleteness` applies, so syntax,
  structural, and non-classpath semantic errors remain active alongside
  warnings.

### Target language versions, compiler options, and configuration

- **`LanguageVersions`**: `apply_workspace_scan` records per-file
  `TargetVersions` (Java version, `--release` flag, `--enable-preview`,
  `-XDforcePreview`, compiler JDK version, Kotlin version, and Kotlin
  compiler release) only where a root has build-declared versions, a
  pinned compiler, or options that differ from the workspace defaults.
  The scanner decides whether a root has an override before raising an
  unpinned compiler to its target. `apply_language_versions`
  (`config.rs`) overlays `[project]` defaults from `.vlie.toml` so
  unoverridden files inherit workspace configuration. The detected
  compiler is retained across reloads, and an unpinned default compiler
  is raised to at least the resolved Java target. For prospective paths,
  `SourceLayout::source_targets_at` uses the same placement and
  compilation claims as incremental creation. It supplies each owning
  compilation's deepest source root and language levels, substituting
  the current default for unpinned claims. File operation requests use
  these records before the destination exists.
- **`CompilerOptions`**: Stores per-module (`by_module`) and
  per-compilation (`by_compilation`) parsed `JavacOptions`, build
  descriptors, and fingerprinted annotation-processor archives
  (`processor_archives`, fingerprinted across both module-level and
  compilation-level options). Every module of a project model has a
  `by_module` entry, parsed from its `compiler.java_compiler_args` or
  empty where the model records none, so it is a build module whose
  compilations keep their own level, compiler, and build descriptor.
  Entries in `CompilerOptions::by_compilation` are populated only when a
  compilation has its own `java_compiler_args`, a Gradle-inferred module
  path, or missing manifest `Class-Path` entries. Per-compilation
  options receive `--system` from that compilation's own toolchain JDK
  when targeting Java 9 or later against a non-workspace toolchain
  (REQ-9985), and resolve relative `-processorpath` entries against the
  owning build module's directory (`module_dir`). Missing processor
  archives are omitted; refused and unreadable processor entries also
  produce warnings. A resolved dependency is reopened through
  `vlie_sync_core::ResolvedJar::open`; a failed authorized open is
  reported as an unreadable archive. Bootstrap resolves build
  descriptors against the canonical workspace root when available and
  records unpinned Maven and Gradle compilers separately from the JDK
  used to read class files.
- **Gradle module-path inference (REQ-6962)**: Mirrors Gradle 7+
  `JavaCompile`'s default `modularity.inferModulePath` behavior, which
  Gradle does not expose in task compiler arguments. When
  `config.build_system == Some("gradle")`, a compilation has a
  `module-info.java` at the root of any of its `source_roots`, and its
  parsed `JavacOptions::module_path` is empty,
  `JavacOptions::for_build_compilation` in `vlie-compiler-options`
  infers the module path from the ordered compilation classpath using
  the bootstrap archive metadata probe (`declared_archive_module` in
  `vlie-binary-archives`). Only entries declaring a module are kept: an
  archive or class directory holding `module-info.class` (at root, or
  under `META-INF/versions/N/` for a multi-release archive) or an
  archive with manifest attribute `Automatic-Module-Name`; plain
  archives whose automatic module name comes solely from the filename
  stay on the classpath. When inference yields a non-empty module path
  for a compilation without its own `java_compiler_args`, bootstrap
  creates a per-compilation entry in `CompilerOptions::by_compilation`
  and excludes inferred module-path entries from manifest `Class-Path`
  missing-entry checks (`missing_manifest_class_path`). The manifest
  scan follows local file URI references with percent escapes decoded
  and relative segments resolved against each archive, visiting each
  resolved path once. Non-file references do not add local missing-path
  facts. All downstream readers (`module_graph`, `J33021` option checks,
  and archive ranking) read `JavacOptions::module_path` rather than
  re-inferring. Gradle builds setting
  `modularity.inferModulePath = false` without explicit `--module-path`
  are still inferred because sync does not record that property, and
  generated `module-info.java` files absent from disk before a build are
  not detected.
- **Maven module-path inference (REQ-6964)**: For a Maven compilation
  with `module-info.java` in a source root and an empty effective module
  path, the same option-selection decision selects JAR dependencies and
  explicitly modular class directories in compilation classpath order.
  Maven sync records compiler arguments and the compilation classpath;
  it does not record javac's inferred module path. The compilation's own
  arguments replace the module arguments when present. A non-empty
  effective module path is used as given; filename-derived automatic
  modules participate in inference. The Gradle forked-command-line flag
  has no bearing on Maven module-path inference.

- **`ModulePlacements`**: Stores JPMS `SourcePath` and `--patch-module`
  placements per `FileId`. Explicit `ModuleConfig::java_module` entries
  take precedence; when `ModuleConfig::java_module` states no placement,
  `root_module_placement` derives `ModulePlacement::Patch { name }` from
  the build module's `JavacOptions::patch_modules`
  (`--patch-module <module>=<dir>(:<dir>)*` in `java_compiler_args`,
  resolved against the workspace root) (REQ-6796).
  `ModulePlacement::SourcePath` comes exclusively from
  `ModuleConfig::java_module` or the gold harness
  (`--module-source-path` directory patterns do not derive placements),
  and `--patch-module` options inside `@argfile` arguments are not read
  from `java_compiler_args`.
- **`ExternalDiagnostics`**: Stores captured `javac` diagnostics and
  processor-generated class files from sync capture when present in
  `.vlie/`.
- **Source paths** use the canonical root for both ordinary source roots
  and source-path entries. The walk skips nested symlinks, so it can
  reuse the path of each regular file without resolving every ancestor
  again during discovery.
- **Encodings**: Registers each source root's `-encoding` as a
  `SourceEncoding` on `Vfs` before reading and interning files.
- **Extensions**: `collect_extensions` / `apply_extensions`
  (`extensions.rs`) load bundled and trusted `.vlie/extensions/`
  Starlark plugins into a Starlark host and install it together with a
  Wasmtime host in `ExtensionHosts`, whose declaration host implements
  the `ExtensionHost` port. It installs their structural
  `ActiveExtensions` and `ExtensionConfigFiles` inputs (SPC-0333).

### Git source scope

`vlie_workspace_git::GitScope` selects Java and Kotlin sources within a
trusted workspace and its trusted repository. All commands disable
`core.fsmonitor` and optional locks. The working-tree reader uses
NUL-delimited porcelain v2 status, including untracked but excluding
ignored files. The staged reader selects index changes. Both return
workspace-relative native paths, change kinds, and unfiltered HEAD blob
bytes in one `git cat-file --batch` invocation when blobs are present.
Renames identify the original path and its HEAD blob. A merge-base
reader lists Java, Kotlin and Kotlin script paths changed between the
merge base of a ref and HEAD that still exist at HEAD. It verifies HEAD
without reading working-tree status, so uncommitted changes to build or
project configuration inputs do not affect the committed scope. Missing
Git, a root outside a working tree, an unborn HEAD, failed Git commands,
and lack of trust have explicit fallback reasons. The working-tree and
staged readers also return a fallback when a build or project
configuration input (including a referenced build input that was edited
or deleted) has changed since HEAD, using the same build-input
classification as the worktree delta, and report unmerged working-tree
conflicts as `GitFallback::GitFailed`. The caller can use these reasons
to select the whole workspace (`REQ-0734`, `REQ-3222`, `REQ-8854`).
`GitScope::ref_delta` and `bootstrap_ref_overlay` (`ref_overlay.rs`)
extend this reader to load a second, read-only `Vfs` and Salsa `Db` view
at a resolved Git ref without a worktree (`SPC-0140`, `REQ-6223`).

### Repository group identity

`discover_common_dir` and `discover_repo_group` (`repo_group.rs` in
`vlie-sync-dispatch`, re-exported by `vlie-workspace`) name the Git
repository a workspace root belongs to without starting `git`, so
sibling worktrees of one repository share one `RepoGroupId`. From the
canonical root and then each ancestor, discovery looks for a `.git`
entry. On Unix it stops at a filesystem boundary; on other platforms it
runs to the filesystem root. In a confined worker the walk also stops at
the workspace grant. Git file reads and directory observations use
authorized handles, so a linked or special entry cannot admit an
external Git directory.

- **`.git` directory**: A directory holding `HEAD`, `objects/` and
  `refs/` is the common directory. Any other `.git` directory is skipped
  and the walk continues, as `git` does.
- **`.git` file**: Its first line, `gitdir: <path>`, is resolved against
  the directory holding the file; the path need not be UTF-8 on Unix.
  Reads of `.git` and `commondir` files are capped at 64 KiB. When
  `<gitdir>/commondir` exists, the common directory is the path it
  names, relative to `<gitdir>`; when it does not exist, `<gitdir>`
  itself is. An unreadable `commondir`, a malformed file, or a target
  that is not a Git directory ends the search with no repository. Linked
  worktrees thus share their repository's common directory, and a
  submodule has its own.
- **No repository**: A root with no enclosing repository has no group.
  `repo_group_id` then gives it a group of its own, named by its
  canonical path.
- **Id**: `RepoGroupId` is the BLAKE3 hash of the canonical common
  directory, shown as 64 lowercase hex digits. It is local to one
  machine.
- **Cache path**: `RepoGroupId::cache_dir(cache_root)` and
  `vlie_core::repo_group_cache_dir` compute
  `<cache_root>/repos/<hex id>`. They only compute the path. The
  directory holds the group's workspace stores (`SPC-0175`) and, under
  `models/`, the model templates that project sync keeps for the
  repository (`SPC-0160`).
- **Worktree directory**: `WorktreeLocation::of` returns the group with
  the directory whose `.git` entry the walk found, or the canonical root
  itself outside a repository. Paths that worktrees share are relative
  to it.

### Classpath and toolchain platforms

`scan_classpath` assembles the `JarEntry` pool for `ClasspathInput`. The
pool's order is the prefetch priority (`SPC-0740`): the JDK platform
archives come first, then the Kotlin stdlib, then the dependencies in a
stable order.

1. **Workspace JDK**: Opens the detected JDK's `ct.sym` at the synced
   project's target release when available, or falls back to the
   detected JDK runtime image (`jrt` / `modules`).
2. **Per-compilation `--release` views**: Loads additional `ct.sym`
   release views named by individual compilations. `ct.sym` views are
   never wired as `--system`.
3. **Kotlin JVM platforms**: A JVM compilation with Kotlin sources reads
   `ct.sym` at its `-Xjdk-release` (`KotlincOptions::jdk_release`) when
   set (and served by `ct.sym`), else its toolchain JDK's runtime image,
   or the detected host JDK's runtime image when `java_home` is unset or
   names a JDK with the same known feature version as the host. A home
   with no readable `release` file is still inspected for its runtime
   image. An unreadable image warns and uses the fallback below,
   independently of `javac`'s `--release` view. Both `scan_classpath`
   and `synced_modules` call the same helper so `scan_classpath` always
   places the archive assigned to `Compilation::kotlin_platform` (when
   it differs from `Compilation::platform`) in the pool.
4. **Alternate toolchain JDKs**: When a compilation reads a runtime
   image and names a toolchain JDK whose feature version differs from
   the detected JDK's or is unknown, `scan_classpath` attempts to open
   that JDK's runtime image. When `check_jdk_readable` fails,
   `toolchain_platform` returns an
   `UnreadableToolchain { home: PathBuf, reason: String }` warning,
   including when the home has been removed. The warning names the
   missing runtime image paths or the cause of the read failure. It is
   deduplicated per toolchain `home`, printed as `warning: ...` by
   `vlie check`, and logged via `tracing::warn!` by `vlie lsp`. It
   suggests repairing or installing the JDK and running
   `vlie sync --resync`. Bootstrap uses the detected JDK's `ct.sym` at
   the Java compilation's `-source` level, or at the toolchain's known
   feature version when no source level is supplied. Kotlin uses the
   known feature version since its JVM target does not restrict JDK
   APIs. When there is no such release or `ct.sym` view, bootstrap uses
   the detected JDK's runtime image (REQ-6038, REQ-6039).
5. **Libraries and patches**: Adds the Kotlin standard library, resolved
   dependency JARs (with `.with_sources` source JAR associations),
   unanalyzed module outputs, and `--patch-module` archive files
   (archive files only, resolved against the module directory via
   `patch_archives`). Each multi-release dependency or patch has one
   entry per distinct release its readers request. The release is the
   compilation's `--release` or, in its absence, the feature version of
   its toolchain JDK or detected host. Plain archives and class
   directories share one entry with `release: None` (SPC-0740). A Kotlin
   Multiplatform composite metadata archive has one entry per source set
   it holds, most specific first, each with the same path and content
   hash (SPC-0730).

### Kotlin Multiplatform metadata dependencies

`kmp_metadata::kmp_source_sets` records, in
`vlie_salsa::Compilation::kmp_source_sets`, the source sets of each
composite metadata archive on a compilation's classpath that the
compilation reads, most specific first. Only a compilation whose target
is common records them. A platform compilation compiles against the
platform artifacts its build resolves, and a composite archive declares
none of them, so the platform compilation reads none of the archive's
source sets.

- **Depending platforms**: The platform compilations of a common
  compilation are the module's compilations that the project model marks
  `kmp_default_source_set` (SPC-0160), whose target is not common, and
  whose `kmp_depends_on` closure holds the common compilation. Only the
  default source set of a target compilation, such as `jvmMain`,
  `jsMain` or `androidDebug`, resolves dependencies of its own; a source
  set the build links into several compilations, such as `androidMain`
  under every Android variant, or an intermediate source set such as
  `jvmAndAndroidMain`, is not one. The project-model refinement graph
  (`vlie_project_model::refinement::depending_platforms`) owns the
  traversal and bounds it with a visited set.
- **Visible source sets**: Each archive's dependency record gives the
  library's `group:module`. For each depending platform, the variants
  its `kmp_variants` record names for that library feed
  `ProjectStructure::visible_source_sets` and
  `ProjectStructure::visible_source_sets_for` (SPC-0730), together with
  the consuming compilation's `kmp_metadata_visibility` rule (SPC-0160).
  When a platform's `kmp_variants` record omits the library, bootstrap
  checks `ModuleConfig::compilation_dependencies` (SPC-0160) for a
  concrete (non-composite) archive with the same `group:module` (such as
  a plain Java POM JAR whose Gradle variant carries no
  `org.jetbrains.kotlin.platform.type` attribute); a composite metadata
  archive alone does not qualify. If a concrete archive is present, the
  platform contributes `PlatformResolution::ConcreteArtifact`, narrowing
  the intersection to the library's common source sets rather than
  hiding the library. Otherwise a library omitted from a present record
  contributes an empty variant set: the resolved-platforms rule excludes
  that platform from the intersection, while the all-platforms rule
  hides the library. A platform with no `kmp_variants` record is left
  out, so the recorded platforms decide; when no platform has a record,
  or the archive has no coordinates, the compilation reads the source
  sets that every published variant a consumer resolves on its own
  includes (SPC-0730).
- The classpath scan opens each composite archive once to list its
  source sets, and the module sync opens each once more, through one
  `CompositeArchives` cache, to read its structure. An open reads only
  the archive's entry list and its structure document.

## Failure paths

- **Unreadable project structure**: An archive whose project structure
  document is missing or malformed is not a composite archive to
  bootstrap. It has plain entries, and a malformed document fails the
  archive's index (SPC-0730).
- **Missing or partial sync**: Source coverage is preserved because
  convention detection and the unconditional catch-all always run after
  `.vlie/project.json`. Loading the model never runs a build tool
  (REQ-8722).
- **Malformed or newer model**: A `.vlie/project.json` that can't be
  read or parsed returns a warning naming the error and suggesting
  `vlie sync --resync`, and bootstrap proceeds as unsynced, with
  convention detection and no synced classpath. A model whose `version`
  is newer than `PROJECT_CONFIG_VERSION` returns a warning naming both
  versions, suggesting updating Vlie or running `vlie sync --resync`
  with this version, and loads with every field this Vlie knows
  (REQ-1127).
- **Incomplete model**: A model with a non-empty `failed_builds` loads,
  returns a warning listing each failed build's path and error in
  `BootstrapReport::model_warning` for the caller to report (REQ-8661).
  The CLI reports this warning through its explicit warning sink and LSP
  emits it through the subscriber once. Any compilation marked
  `classpath_incomplete` or `generated_sources_incomplete` (plus
  compilations transitively depending on a producer with
  `generated_sources_incomplete`), any module with
  `unresolved_dependencies`, any outer module or root under a failed
  nested build, and any compilation reported in an `unresolved_only`
  failure entry of a model without per-compilation flags has its views
  placed in `ClasspathCompleteness` so missing-model gaps do not emit
  false unresolved-symbol errors.
- **Unlisted nested build reactors**: Files discovered only by the
  catch-all (such as an unlisted same-kind sub-build or a failed nested
  sync) have no dependency classpath beyond the JDK and Kotlin stdlib;
  `ClasspathCompleteness` suppresses unresolved-symbol noise on those
  files while retaining syntax and local semantic diagnostics.
- **Unreadable toolchain JDK**: Returns a
  `ClasspathWarning::UnreadableToolchain { home, reason }` from
  `scan_classpath`, `apply_classpath`, and `bootstrap_classpath` and
  degrades cleanly through the `toolchain_platform` fallback chain
  without aborting bootstrap.
- **Missing dependency archive**: Leaves the archive off
  `ClasspathInput` and returns a `ClasspathWarning::UnresolvedArchive`
  naming it, without aborting bootstrap.
- **Undecodable source files**: Decoding errors recorded by
  `Vfs::disk_reader` are stored on the `SourceFile`'s `raw_undecodable`
  field (or cached alongside decoded text on a lazy slot and read via
  `SourceFile::undecodable`) so downstream syntax and encoding
  diagnostics report them without panicking.
- **Corrupted sibling or seeded snapshot**: A `SiblingBase` with
  invalid, reserved, out-of-range, overly sparse, or duplicate preferred
  `FileId`s (or mismatched or duplicate relative paths) is rejected in
  `prepare_sibling_attach` with a warning, falls back to cold
  `discover_workspace` and `read`, and rebuilds a validated
  `Option<Arc<SiblingBase>>` on apply. A `WorkspaceScan` with corrupted
  or untrusted seeded preferred IDs discards all untrusted scan data
  before mutating `Vfs` and rebuilds from disk through cold
  `discover_workspace` and `read`; only a trusted shrunk subset whose
  base namespace validated compacts its preferred IDs in place. An
  unrepresentable workspace exceeding `MAX_FILE_COUNT` omits its
  published snapshot (`None`) rather than publishing invalid IDs.
