---
id: SPC-0110
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-0400,
    REQ-0401,
    REQ-1030,
    REQ-1031,
    REQ-1032,
    REQ-1033,
    REQ-1034,
    REQ-1035,
    REQ-1036,
    REQ-1037,
    REQ-1038,
    REQ-1039,
    REQ-1040,
    REQ-1041,
    REQ-1042,
    REQ-1043,
    REQ-1044,
    REQ-1045,
    REQ-1046,
    REQ-1047,
    REQ-1048,
    REQ-1097,
    REQ-3513,
    REQ-7390,
    REQ-7404,
    REQ-7920,
    REQ-7921,
    REQ-7927,
    REQ-8302,
    REQ-8307,
    REQ-8388,
    REQ-8389,
    REQ-8538,
    REQ-9101,
    REQ-6214,
  ]
---

# Salsa query database (`vlie-salsa`)

## Status

| Dimension            | Current state                                                                                                                                                                                                                                                                                                |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation state | **Implemented** — production database, `Db` trait, inputs, interned IDs, VFS bridge, and `AvailabilityLevel` are live on `salsa` 0.28                                                                                                                                                                        |
| Owning crate         | `crates/base/vlie-salsa` (`src/{lib,db,db/rebuild,draft,inputs,interned,declaring,refinement,rule_params,core_types,cancellation,parse_observations,text_source,vfs_bridge,well_known}.rs`); compiler options in `crates/base/vlie-compiler-options`; diagnostic baselines in `crates/base/vlie-diagnostics` |

## Scope

This specification owns Vlie's incremental query database
(`vlie-salsa`): the `Db` trait, `VlieDatabase`, Salsa inputs and
interned identifiers, durability and mutation rules, stored-value and
equality contracts, cancellation and cycle recovery, concurrency bounds,
and event hooks. All analysis stages (parsing, `ItemTree` extraction,
name resolution, type inference, flow, and diagnostics) run as Salsa
tracked queries with per-file or per-function granularity and input
durability tiers so Salsa tracks dependencies automatically and a single
IDE keystroke never triggers full project re-analysis; the trade-off is
designing query granularity and input durability carefully. Query
invalidation firewalls and LRU eviction policy live in `SPC-0120`;
multi-file parallel scheduling lives in `SPC-0130`.

## Boundary

| Concept       | Meaning                                                                                                            |
| ------------- | ------------------------------------------------------------------------------------------------------------------ |
| Input         | External data (file text, classpath, project/compiler/diagnostic settings); mutating one bumps the global revision |
| Tracked query | Memoized function re-executed only when an input or upstream query it read changed                                 |
| Durability    | Expected change frequency (`LOW`, `MEDIUM`, `HIGH`) controlling fast-path validation                               |
| Snapshot      | Read-only `Clone` of `VlieDatabase` sharing the underlying `salsa::Storage`                                        |
| Revision      | Global monotonic counter bumped on every write; older snapshots cancel on demand                                   |

Every tracked query in the workspace takes `&dyn Db`, the single
database trait defined in `crates/base/vlie-salsa/src/lib.rs` and
implemented by `VlieDatabase` (`REQ-1030`). Using one `Db` trait rather
than one Salsa database trait per domain or separate database types lets
every tracked query compose across crates without trait-object adapters,
cyclic trait bounds, or incompatible database types, while sharing
snapshots and cancellation state. The trade-off is that most workspace
crates depend on `vlie-salsa` (rebuilding when `Db` or an input
changes), crates cannot keep private databases with isolated inputs or
durability, and `&dyn Db` does not restrict which queries a crate may
call; architectural layering is enforced by Cargo crate dependencies
(`SPC-0100`) instead. A query is called as a function of its module,
never as a method of the database. `Db` carries the getters of the
singleton handles and the writes the VFS bridge needs. Each setter of a
singleton other than `Db::set_workspace` is a method of `VlieDatabase`
alone.

### Dependencies

`vlie-salsa` depends only on `salsa` (`0.28`), `vlie-core`,
`vlie-extension-abi`, `rowan`, `dashmap`, `parking_lot`, `rustc-hash`,
`smol_str`, and `tracing` (`crates/base/vlie-salsa/Cargo.toml`). It
depends on no parser, HIR, or semantic crate (`REQ-9101`). Domain
tracked queries (`lexed`, `diet_cst`, `full_cst` in
`vlie-parse-queries`, `item_tree` in `vlie-declaration-index`, and
later-stage queries in their owning crates) live outside `vlie-salsa` to
prevent upward dependencies from the database crate onto domain types.
The trade-off is that `vlie-parse-queries` depends directly on
`vlie-salsa` and `salsa`, so the parser cannot be built or reused
without Salsa and callers needing database-backed parses must depend on
`vlie-parse-queries` rather than `vlie-salsa` alone.

### Inputs and interned types

`VlieDatabase` holds per-file `SourceFile` handles in a shared
`Arc<DashMap<FileId, SourceFile>>`, availability in an `Arc<AtomicU8>`,
observational `Arc<FullParseObservations>`, and all singleton input
handles inside a private `HIGH`-durability
`#[salsa::input] struct Handles` (`crates/base/vlie-salsa/src/db.rs`).
Storing singleton handles inside `Handles` guarantees that any query
reading a singleton — including observing `None` before workspace
bootstrap — records a Salsa dependency and re-runs when the handle is
set or updated (`REQ-0400`).

The shared-source index depends on workspace membership and nonempty
logical source paths, so text-only edits retain it. It records only
paths with more than one compilation view. Physical edit planning and
the declaring-file query both use it (SPC-0700).

- **Per-file input (`crates/base/vlie-salsa/src/inputs.rs`,
  `crates/base/vlie-salsa/src/text_source.rs`)**: `SourceFile`
  (`file_id`, `text: SourceText`, `content_hash`, `language`, `path`,
  plus defaulted `reparse_base: Option<Arc<ReparseBase>>`,
  `persisted: Option<Persisted>`,
  `raw_undecodable: Option<Arc<Undecodable>>`,
  `shared: Option<SharedContent>`, and `collect_lowering_facts: bool`).
  `SourceText` is a two-variant enum: `Loaded(Arc<str>)` for eager text
  and `Lazy(LazyText)` for unloaded text behind a known `content_hash`.
  `LazyText::try_new` rejects `ContentHash::UNKNOWN` with
  `LazyTextError::UnknownHash`. `SourceFile::content` and
  `SourceFile::undecodable` read `SourceFile::text` directly so every
  caller records a Salsa input dependency at the input's durability. For
  `Loaded`, they return the stored `&Arc<str>` and `raw_undecodable`
  without I/O; for `Lazy`, they read `content_hash` and invoke the
  attached `TextLoader` on first use. A per-slot `parking_lot::Mutex`
  serializes cold loads across concurrent snapshots and compilation
  views (after a lock-free `OnceLock::get` fast path), verifying the
  decoded hash against `content_hash` and caching
  `(Arc<str>, Option<Arc<Undecodable>>)` in a shared `OnceLock` so
  repeated reads, snapshots, multi-compilation views, and rebuilt
  databases read the disk at most once. Even if a caller's input
  `content_hash` diverges from the slot's expected hash, the loader is
  still invoked so the pipeline receives the mismatch event. On a hash
  mismatch or load failure (`HashMismatch`, `Deleted`, `TooLarge`,
  `Unreadable`), `LazyText` leaves the slot uninitialized, marks the
  current Salsa revision stale via `Db::mark_stale_load`, and unwinds
  with `salsa::Cancelled::Local` so no query ever observes text that
  does not match its hash. `LazyText` checks
  `db.unwind_if_revision_cancelled()` and `db.call_cancelled()` before
  and after loading (releasing its load lock automatically on unwind) so
  cancellation leaves the input consistent. `SourceFile::is_loaded`
  reads `SourceFile::text` observationally via Salsa's raw leaked-field
  access without registering a Salsa dependency and must only be called
  from test, telemetry, or non-tracked boundaries. `ReparseBase` holds
  the previous full and diet green trees and diagnostics, their
  language, the edit description (`old_text`, `edit_range`, `inserted`),
  and `tokens: Option<Arc<TokenCacheSnapshot>>`, which stores the
  updated token snapshot as owned, parser-independent data
  (`base_content_hash`, `content_hash`, `language`, `source`,
  `tokens: Arc<[vlie_syntax_kind::Token]>`, `offsets`, `diagnostics`,
  and opaque encoded `checkpoints: Arc<[u8]>`) with derived structural
  `PartialEq`/`Eq` so `vlie-salsa` keeps no dependency on
  `vlie-parse-queries` (`REQ-9101`, `REQ-6215`).
  `VlieDatabase::rebuild_into` preserves `text` (keeping `Lazy` inputs
  unloaded), `reparse_base`, `raw_undecodable`, and `shared` alongside
  the other per-file fields.
- **Singleton inputs tracked via `Handles`**: `Workspace`
  (`files: Arc<[FileId]>` in deterministic discovery order, and
  `copy_keepers: BTreeSet<FileId>`, the members a copy that decodes to
  the same text was left out for, which no query reads and the change
  pipeline consults to decide when to rediscover membership; accessed
  via `Db::workspace` and `Db::set_workspace`), `ClasspathInput`,
  `LanguageVersions` (per-file overrides, resolved default, and the
  original detected compiler retained across configuration reloads and
  database rebuilds), `ModuleAssignments`, `FileCompilations`,
  `CompilerOptions`, the ordered folder `DiagnosticsConfig` handles,
  `ClasspathCompleteness`, `DefaultBuild`, `ModulePlacements`,
  `SourcePaths`, `ExternalDiagnostics`, `CompletionStats`,
  `ActiveExtensions`, `ExtensionConfigFiles`, and workspace-wide
  `RenameOptions` and `ExtractLocalOptions` (`SPC-0770`). Production
  bootstrap and database rebuilds construct workspace, classpath, and
  build-model singletons at `HIGH` durability, and `DiagnosticsConfig`,
  `ExtensionConfigFiles`, and `CompletionStats` at `MEDIUM` durability,
  so `LOW`-durability editor writes take Salsa's durability fast path
  (`REQ-1033`).
- **Folder diagnostic configuration and per-rule parameters**: `Handles`
  stores an ordered list of canonical slash-separated workspace folder
  paths and `DiagnosticsConfig` handles.
  `source_diagnostics_config_index` is a tracked lookup from
  `SourceFile::path` that selects the deepest containing folder index
  (falling back to index `0` for outside files), and
  `source_diagnostics_config` returns the handle at that index; a change
  to one folder backdates lookups whose selected index or handle stays
  equal. Single-project callers install one fallback configuration.
  `DiagnosticsConfig::rule_params` (defaulted empty) stores per-rule
  parameters as `BTreeMap<SmolStr, BTreeMap<SmolStr, RuleParamValue>>`.
  `vlie_salsa::rule_params` and `rule_params_for_code`
  (`crates/base/vlie-salsa/src/rule_params.rs`) resolve the folder index
  through `source_diagnostics_config_index` and read one rule's
  `RuleParams` through the tracked
  `folder_rule_params(db, code, folder_index)` query. On live reload, a
  parameter-only `.vlie.toml` edit updates
  `DiagnosticsConfig::rule_params` in place via `set_rule_params`,
  leaving the handle, `source_diagnostics_config`, and `check_enabled`
  untouched while `folder_rule_params` backdates for every rule whose
  parameters did not change.
- **Generated-source provenance and
  `DiagnosticsConfig::lint_generated`**:
  `vlie_salsa::is_generated(db, source)` is a memoized query over
  `SourceFile::path`, `ModuleAssignments::generated_roots` and
  `ModuleAssignments::workspace_roots`, so a file's provenance is an
  input-derived value that backdates when a root change leaves it
  unchanged. `DiagnosticsConfig::lint_generated` (defaulted `false`,
  `.vlie.toml` `[lint].generated`) is read, by
  `vlie_salsa::check_enabled` and severity resolution alike, only for a
  configurable diagnostic in a generated file, so a change to it re-runs
  just the checks it switches, and a diagnostic that is not configurable
  records no dependency on the setting or on provenance (`SPC-0250`,
  `SPC-0150`).
- **Settings by path and `DiagnosticsConfig::path_lints`**: only two
  tracked queries read this field: `source_diagnostics_config`, which
  matches the globs against one `SourceFile::path` and returns the
  file's `FileDiagnosticsConfig`, and `checked_buckets`, which collects
  the distinct ones of the files of the workspace, of each module, of
  each compilation, and of the default options, across every workspace
  folder. Both compare by the settings the globs select, so an edit in
  place backdates for every file whose settings stay the same
  (`SPC-0250`).
- **Per-compilation compiler options (`CompilerOptions`)**:
  `CompilerOptions` stores per-compilation parsed `JavacOptions` in
  `by_compilation: BTreeMap<CompilationId, Arc<JavacOptions>>` beside
  `by_module` and `default`. `CompilerOptions::owner_of` says which of
  them states a file's options, checking `by_compilation`, then
  `by_module`, then `default`, and `CompilerOptions::of_file` and
  `javac_options_of` read those. Compiler options are not placed on
  `vlie_salsa::Compilation`, so queries reading a compilation's
  classpath archives do not depend on its `javac` options and an
  argument change does not invalidate classpath reads.
- `CompilerOptions` records which Maven and Gradle compilations and
  standalone build modules lack a compiler home.
  `FileCompilations::jar_releases` maps compilation IDs to dependency
  archive releases. `VlieDatabase::rebuild_into` copies both inputs,
  including these fields, so `gc_sweep` preserves option checks and
  archive selection across analysis waves.
- **Interned handles (`crates/base/vlie-salsa/src/interned.rs`)**:
  `Name`, `InternedPath`, `JarId`, and `TypeId`. `TypeId::new` names the
  declaring file of a shared Kotlin multiplatform source in the origin
  it interns (`SPC-0700`), and `clippy.toml` bans the generated
  `TypeId::new_raw`. A compiler-plugin schema origin interns the
  producing body's location, the call's occurrence index in its
  expression arena, and ordered column names. The file is canonicalized
  to its declaring file. Absolute source ranges and column provenance do
  not enter the key. A source-map-only edit leaves the schema's `TypeId`
  and cross-file readers valid; navigation reads the current source map
  on demand.
- **Thread-safe handles**: The handle of every `#[salsa::input]` struct,
  `SourceText`, `LazyText`, `ReparseBase`, `TokenCacheSnapshot`, and
  `FileId` are `Send + Sync`, verified by compile-time assertions in
  `crates/base/vlie-salsa/src/db.rs` (`REQ-1044`). A guard test reads
  the sources of the crate and fails for an input that no assertion
  names.

## Behaviour

`vlie_salsa::is_test_source(db, file)` reads the file's compilation from
`FileCompilations::by_file` and its test membership from
`FileCompilations::tests` (SPC-0160). Both are Salsa input dependencies.

`FileCompilations` stores the effective `KotlincOptions`, a shared map
of module archive coordinates, target platform, direct friends and
refinement edges of each compilation. The tracked
`FileCompilations::refinement` derives the refinement graph from those
edges once per table: each source set's ancestors and the targets it's
compiled for. A compiler invocation keeps the ordered raw arguments
alongside the language and API versions, JVM target, JDK release
(`-Xjdk-release`), and default mode, module name, opt-ins, explicit API
mode, whether `-Wextra` turns on kotlinc's extra warnings (which
`-nowarn` silences along with every other `Counterpart::Kotlinc`
warning), ordered JSR-305 settings (`-Xjsr305`), explicit JSpecify mode
(`-Xjspecify-annotations`), ordered per-annotation/per-package
nullability overrides (`-Xnullability-annotations`), friend paths,
language features, which hold progressive mode and the context-parameter
opt-in, and plugin options. It also keeps the version of the compiler
that the build runs (`compiler_version`), which no argument states, or
none where the build doesn't give it. `resolve_target_versions` puts it
into `TargetVersions::kotlin_compiler` (SPC-0180).
`java_nullability_settings_of` gives each file's effective
`JavaNullabilitySettings`, which one tracked query per `SourceFile`
derives from its compilation's `KotlincOptions` and `TargetVersions`:
the language version gives the default modes, and the compiler version
decides whether the `jakarta.annotation` annotations
(`KotlincChange::JakartaAnnotations`), the annotation of Vert.x
(`KotlincChange::VertxAnnotations`) and the mutability annotations
(`KotlincChange::JavaMutabilityAnnotations`) count, and whether the
defaults of one scope have to agree
(`KotlincChange::JavaScopeDefaults`). Java plugin entries retain the
plugin name and arguments. These records are data only. Build
diagnostics distinguish `BuildKotlinc` from `BuildJavac`. A tracked
lookup returns each file’s effective options so a change to an unrelated
classpath can leave its target versions unchanged.

### Analysis tracing

Stage tracing is observational. The span guard runs inside executing
query bodies and extracts only file paths and immutable body addresses
after the debug filter enables it. File path inspection uses Salsa's
debug field access without registering a dependency. Timing and logging
never affect query results or cancellation.

### Writing and durability

Only the LSP main loop or the CLI main thread mutates inputs via
`&mut self` (handling LSP notifications, VFS change batches, CLI
bootstrap, and project reloads); read-only request handlers clone
`VlieDatabase` directly rather than using a `Snapshot<T>` wrapper
(`REQ-1031`, `REQ-8302`). LSP request handlers
(`crates/app/vlie-lsp-session/src/executor/requests.rs::on_snapshot`
taking `Fn(&VlieDatabase)`) and service functions (the IDE owner crates
taking `&VlieDatabase` where the answer depends on the availability
level, and `&dyn Db` elsewhere) receive immutable references, enforcing
`REQ-1031` and `REQ-1230` at compile time while only the LSP main loop
or CLI main thread holds `&mut VlieDatabase`.

Because a Salsa write waits until every other handle on the same
database drops, a writer thread never holds a cloned `VlieDatabase`
handle across a `&mut VlieDatabase` mutation. In `vlie-lsp`, ordinary
read requests share a warm snapshot. A command that selects different
disk or editor text, a different file list, or a diagnostic severity
floor builds independent Salsa storage from stable file IDs and owned
workspace inputs through `rebuild_into`. Read handles of the editor
remain valid and its revision and memos are untouched. The private
database has an input table and singleton data proportional to the files
and configuration inputs. Text and immutable classpath data retain their
shared allocations. Its query memos start cold and are released with the
private state; it copies no workspace memo. Parallel query drivers
(`vlie-analysis`) clone one handle per worker inside a scoped thread
pool and join all workers before returning.

Trial edits use the owning `AnalysisDraft` type, which rebuilds
independent Salsa storage from workspace inputs at the same memory cost
described above. Before-state diagnostics and admission read the
workspace through its warm read handles. The first changed trial input
constructs the draft. An empty or refused transaction and a check
without fixes construct none. Fixpoint passes reuse one draft, and
temporary source operations accept a mutable draft. Draft analysis can
change its inputs without cancelling editor snapshots. The draft owns
all trial memos and input changes, which disappear on return, panic, or
cancellation.

`VlieDatabase::with_event_hook` installs a callback for Salsa events of
that database and its clones. Independent storage starts with its own
observer; `VlieDatabase::rebuild_into` keeps the observer of the
receiving database. With `vlie_salsa::storage=trace` selected in the log
filter, the database logs storage creation and query executions under a
storage identity. Logs distinguish fresh trial or rebuilt storage from
reuse of a warm workspace, including executions on other workers. An
ordinary database with the target disabled installs no callback.

Each registered `FileId` has one live `SourceFile` (`REQ-1032`). In
`crates/base/vlie-salsa/src/vfs_bridge.rs`, `VfsChange::Create` and
`VfsChange::CreateLazy` register a fresh input or update the registered
input in place. `VfsChange::CreateLazy` carries a `LazyText` directly
and installs `SourceText::Lazy` with its known `content_hash` without
reading disk, sharing the same create/update helper as
`VfsChange::Create`. A repeated create rewrites the text, hash,
language, path, and undecodable record and clears any reparse base and
shared artifact handle. `VfsChange::Modify` updates text to
`SourceText::Loaded`, updates its hash on the existing input (including
always writing when transitioning a `Lazy` input to `Loaded`, even when
the decoded hash matches), and clears any reparse base and shared
artifact handle when it rewrites the text. It never changes the
language, because a file that moves to another extension is a deletion
and a creation, and compares the stored `raw_undecodable` record
independently because different bytes can decode to the same text.
Single ranged editor edits use `edit_open_document` to update the same
input, clear `shared` when text changes, and retain an incremental
reparse base (see `SPC-0470`).

`VfsChange::Create` and `VfsChange::Modify` apply the change's
durability to each field they write (`REQ-1033`). A modification with
the same hash and undecodable record, no explicit language, and no
increase in recorded durability leaves the Salsa revision unchanged;
lowering `raw_undecodable` durability updates the recorded file
durability, and a durability increase on either `Create` (for a held
file) or `Modify` rewrites all fields, including `file_id`, `persisted`,
`reparse_base`, and `shared`, at the raised durability.

`VfsChange::Delete` empties the content, resets its hash to
`ContentHash::UNKNOWN`, and clears the undecodable record, reparse base,
persisted reader, and shared artifact handle at `LOW` before removing
the file from the lookup map (`REQ-1097`). A subsequent create registers
a fresh input for that `FileId`.

| Input or operation                            | Durability of written fields                                                                                                                                                                                                     |
| --------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Singleton handles in `Handles`                | `HIGH`, with `MEDIUM` for `set_extension_config_files`.                                                                                                                                                                          |
| Workspace and build-model singletons          | `HIGH` for `Workspace`, `ClasspathInput`, `LanguageVersions`, `ModuleAssignments`, `FileCompilations`, `CompilerOptions`, `ClasspathCompleteness`, `DefaultBuild`, `ModulePlacements`, `SourcePaths`, and `ExternalDiagnostics`. |
| Configuration and usage singletons            | `MEDIUM` for `DiagnosticsConfig`, `ExtensionConfigFiles`, and `CompletionStats`.                                                                                                                                                 |
| Fresh `SourceFile`                            | All fields take the source durability, including `MEDIUM` for scanned disk files and `LOW` for editor overlays. Library inputs can use `HIGH`.                                                                                   |
| VFS create of a held file or VFS modification | Each written field takes the change's durability. A create or modification that raises the conservative recorded tier rewrites every field.                                                                                      |
| Single ranged editor edit                     | `LOW` on content, hash, and reparse base, and on the undecodable record when it is cleared.                                                                                                                                      |
| File deletion                                 | `LOW` on the cleared fields.                                                                                                                                                                                                     |

The file lookup entry records the conservative minimum durability across
the `SourceFile`'s fields through `set_file_durability`. Writing any
field at a lower durability — including updating only `raw_undecodable`
at `LOW` — lowers the recorded tier so later raises know a field sits
below the target tier. On a `VfsChange::Create` for a held file or a
`VfsChange::Modify` that raises this conservative tier, such as closing
an editor overlay onto saved text, the bridge rewrites every field even
when the text matches. It keeps the file identity, path, persisted
reader, and language, applying an explicit language if supplied, and
clears the reparse base even when it is already empty. Salsa reports
each write at the field's old durability, so readers can observe the
transition before taking the fast path at the new durability
(`REQ-8388`, `REQ-8389`). Salsa cannot backdate an equal memo whose
result becomes less durable, because its readers must observe the lower
durability. For a saved file opened with identical text, the first real
editor edit lowers the text's durability to `LOW` and can re-execute
dependent queries even if their values are equal. Subsequent body-only
edits at `LOW` can backdate equal declaration results.

### Extension host

`VlieDatabase` holds an immutable `Arc<dyn ExtensionHost>` outside
Salsa. `Db::extension_host` exposes the runtime-neutral interface, and
`Db::active_extensions` reads an `ActiveExtensions` value in the
high-durability `Handles` input. The value carries each loaded
extension's id, content hash, qualified-name candidates and
declaration-stage options, with the project enable and disable lists. It
derives structural equality. `set_extension_host` derives the input from
the supplied host and writes it through Salsa before replacing the host
when identities or options change. The write cancels and waits for
snapshots, which each hold their own reference to the matching immutable
host. A database rebuilt from inputs retains that host; a new database
starts with an empty host. The workspace installs the composite Starlark
and Wasmtime host during extension discovery (`SPC-0330`, `SPC-0333`).

### Stored values and equality

- **Dependency tracking**: Every query records every input and tracked
  query it reads (`REQ-0400`).
- **No syntax nodes or non-thread-safe cells**: Salsa stores
  `rowan::GreenNode` (`ParseResult` in `vlie-parse-queries`), never
  `SyntaxNode` (`REQ-1034`). No Salsa input, interned type, tracked
  struct, or tracked query return holds a `rowan::SyntaxNode`,
  `rowan::SyntaxToken`, or typed-AST wrapper (`REQ-0401`), because Rowan
  red nodes and wrappers are `Rc`-backed (`!Send + !Sync`) and unstable
  across revisions; Salsa 0.28's `Send + Sync` storage bounds enforce
  this transitively at compile time. Queries instead return owned data
  and stable pointers — `CstPtr` (owned identity in `vlie-hir-queries`,
  resolved in `O(depth)` via `CstPtr::node_in_file` with the owning
  body's base offset), `FileAstId` (`vlie-declaration-index`, resolved
  via `declaration_node`), `Arc<rowan::GreenNode>` (re-rooted via
  `ParseResult::cst`), and `TextRange`/`SyntaxKind` — paying the cost of
  re-resolving nodes in consuming queries. Consumers materialize a
  transient `SyntaxNode` view on demand (via `ParseResult::cst`) for
  short operations such as lowering, formatting, or cursor lookup,
  paying the small view-construction cost in exchange for `Send + Sync`,
  revision-safe `GreenNode` sharing. No `AstPtr` type exists in the
  codebase. No type reaching a Salsa query, input, or `VlieDatabase`
  contains `Rc`, `RefCell`, or `Cell` (`REQ-3513`).
- **Full-parse observations**: `FullParseObservations` holds the latest
  slow full parse per file and its content hash outside Salsa, shared by
  database clones and preserved across input rebuilds. Observation reads
  occur only at untracked diagnostic boundaries (`SPC-0240`). Removing a
  file removes its observation.
- **Availability outside Salsa**: `AvailabilityLevel` lives in
  `VlieDatabase::availability: Arc<AtomicU8>`, outside Salsa storage,
  because availability describes service readiness rather than source
  facts. Advancing it via `set_availability`
  (`crates/base/vlie-salsa/src/db.rs`) uses a monotonic
  `compare_exchange_weak` (`Release`/`Relaxed`) loop that only raises
  the level and silently ignores values `<= current`, paired with
  `Ordering::Acquire` loads in `availability`, so request handlers can
  rely on availability never regressing once observed while advancing it
  bumps no revision, invalidates no memoized query, and cancels no
  in-flight query (`REQ-1035`, `REQ-7920`). Because `Arc<AtomicU8>` is
  shared across all `VlieDatabase` clones without acquiring the Salsa
  write lock and Salsa does not track reads of `availability`, a query
  that branched on it would memoize a stale result across readiness
  transitions. `availability` and `set_availability` are therefore
  methods of `VlieDatabase`, not of `Db`, so a query that takes
  `&dyn Db` and reads the level does not compile. An entry point outside
  Salsa takes `&VlieDatabase` and reads it; code that a tracked query
  also calls takes an `AvailabilityLevel` argument. A reader snapshot
  can observe a level out of step with the Salsa revision it is
  querying.
- **Return modes**: Every Salsa input field, interned struct field, and
  tracked function declares its return mode explicitly (`REQ-1036`) so
  call cost is visible at the declaration site — preventing accidental
  copies of large owned values (`returns(ref)`), making cheap `Arc`
  refcount-bump clones explicit so callers can hold results without
  borrowing the database (`returns(clone)`), and copying scalars
  directly (`returns(copy)`). Choosing the wrong mode (for example,
  `returns(clone)` on a large owned value) copies on every call, so
  authors and reviewers verify each annotation.

| Mode             | Use                                                                                    |
| ---------------- | -------------------------------------------------------------------------------------- |
| `returns(ref)`   | Large owned values borrowers read in place, such as `text: SourceText` and collections |
| `returns(clone)` | Default for queries; diagnostic queries return `Arc<[Diagnostic]>`                     |
| `returns(copy)`  | Small scalar results and handles                                                       |

- **Structural `PartialEq` and backdating**: In Salsa 0.28, backdating
  rests solely on `PartialEq` comparing new and old query results after
  re-execution. `PartialEq` is therefore derived and structural, never a
  lossy summary (`REQ-1037`), and a non-derivable field is a signal to
  reshape the type rather than write a proxy impl.
  `tests/crates/vlie-salsa-tests/tests/it/partial_eq_guard.rs` enforces
  this across all workspace crates, failing on any hand-written
  `impl PartialEq` missing from its `REVIEWED` table (`REQ-1038`) or any
  stale entry (`REQ-1048`). It reads each `impl` header whole, over
  however many lines, and leaves out a comparison with another type. The
  table records the reason for each comparison. `IndexIdentity` keys the
  merged and source-set caches in `SPC-0740`. It holds an immutable
  archive index alive and compares and hashes its allocation. Salsa
  still compares the returned indexes structurally. `ExpandedAliasType`
  compares every field and visits each pair of shared nodes once.
  `LazyText` compares `expected_hash` and `Arc::ptr_eq` on its shared
  slot, so replacing a lazy input with a new slot or loaded text always
  invalidates while equal slots share one hash-verified text.
  `PathGlobs` compares the patterns its compiled matcher is a pure
  function of, because the matcher type has no equality to derive from.
  `BitSet`, the dataflow state of `vlie-cfg-queries`, compares its width
  and its whole canonical tree, as a derive would, and is hand-written
  only to count the nodes a comparison visits in `flow_state_words`.
- **Declaration equality.** `TypeDecl` compares `type_index` and the
  declaration kind structurally, including the reading compilation for
  view-dependent declarations. Only the derived member cache is
  excluded. Callers share O(1) member lookups by index or name. Changes
  to a superclass, an interface, or a method's type-parameter bounds
  invalidate `type_decl` (`REQ-7927`). The test
  `editing_a_supertype_invalidates_the_memo` in
  `crates/infer/vlie-type-hierarchy/src/supertypes/mod.rs` verifies that
  `parameterized_supertypes` reflects an edited hierarchy (`REQ-7404`).
- **Pointer-identity fallback.** `Persisted` holds a type-erased item
  tree. It compares the content hash and `Arc::ptr_eq`, so a new
  allocation can trigger recomputation while a changed tree cannot
  backdate (`REQ-8307`).
- **Incremental equivalence testing**: Incremental property tests
  (`tests/crates/vlie-analysis-tests/tests/incremental_property.rs`)
  verify that mutating inputs and re-querying matches a fresh database
  (`REQ-1039`). `assert_incremental_matches_fresh` takes a workspace of
  Java and Kotlin files and a sequence of steps, each an edit, a create
  or a delete applied through `apply_vfs_changes` with the workspace's
  membership updated, and after every step compares each present file
  with a database built from the same texts: its complete `Diagnostic`
  values, related locations and other context included, and the
  intermediate observables below. A re-created path keeps its `FileId`
  and its place in the workspace. Multi-file cases cover a supertype
  edit seen through another file's subclass, a Kotlin declaration used
  from Java and a Java declaration used from Kotlin, a file deleted and
  re-created, the rename of a used method, class and file, and an
  overridden method that moves, which changes only a diagnostic's
  related location. A further case raises the availability level over a
  Java and Kotlin workspace and requires that no query runs again
  (`REQ-1035`). The harness deliberately compares intermediate semantic
  observables in addition to `all_diagnostics`, because a backdating
  defect can produce identical diagnostics while leaving memoized
  results corrupt: `visible_names_at` and the name lookups at every
  scope of every function and Kotlin class initialization body, the
  `parameterized_supertypes` chain of every top-level class and member
  class (not of local or anonymous classes), and, for every function,
  the `inference` result (binding, expression and call-target types,
  rendered structurally) and the Kotlin `fn_inferred_return_type`. A
  `TypeKind::TypeParam` prints its owner's origin, name and index,
  together with tracked probe outputs for its declared type parameters
  and bounds (reading `type_decl` directly for `Source` and
  `MethodTypeParams` owners, and
  `vlie_hir_queries::inner_method_type_params` for
  `InnerMethodTypeParams` owners), so a stale method type-parameter
  owner or bound changes the observable. Cases edit a generic method by
  shifting its `member_index` (inserting and removing a sibling member),
  renaming it in place, reusing its `(member_index, name)` slot with a
  same-named overload of a different bound, changing its bound in place
  within one file and across files, and doing the same for a method of a
  Java local or anonymous class, a generic method of a Kotlin object
  expression (`DeclOrigin::InnerMethodTypeParams`), and an
  expression-bodied Kotlin generic function, alongside a
  `TestDb::with_logs` execution-count test confirming that a body-only
  edit backdates both a caller's `inference` and `type_decl` reader, an
  unrelated-class declaration edit in the same file backdates
  `MethodTypeParamsDecl`, and a bound edit re-executes both
  (`REQ-2475`). Any change that adds or widens a memo lands with a
  mutation-vs.-fresh test (`REQ-8538`; see `TESTING_GUIDELINES.md`).
- **Generated schema identity**. The DataFrame inference test
  `dataframe_schema_identity_backdates_cross_file_reader` shifts the
  producing function's source without changing its body, checks the same
  interned `TypeId`, verifies that another file's caller inference does
  not execute, and compares the mutated result with a fresh database
  (`REQ-8538`).
- **Generic bound edit diagnostics**. The Java gold fixture
  `EditChangesGenericMethodBound.java` changes a method type parameter's
  bound in its declaration file and checks that a caller in another file
  reports the same error after incremental and fresh analysis
  (`REQ-1039`).
- **`SalsaValue` and manual retention opt-outs**: A value Salsa retains
  across revisions implements `SalsaValue` unless its type is `'static`
  (`REQ-1046`), and a type carrying the database lifetime derives it, so
  the compiler checks structurally that no field borrows storage a later
  revision could replace. The derive accepts a field whose whole type is
  `'static` or implements the trait. A field type that names `'db` is
  not `'static`, so every type nested in it needs the trait, `'static`
  ones included: a foreign type Salsa does not implement the trait for,
  such as `SmolStr`, `TextRange` or `la_arena::Idx<T>`, blocks the
  field, and the orphan rule keeps Vlie from adding the implementation.
  A field blocked only by its `SmolStr` keys
  (`TypeIndex::by_package_name`, `TypeIndex::by_package`,
  `SourceTopLevelIndex::by_package_name`, `FileImportMap::explicit`)
  carries `#[salsa_value(unsafe(prove(...)))]`, whose bound on the
  field's `'db` part keeps that part compiler-checked.
  `unsafe(non_salsa_values)`, which removes the check for a whole query,
  is limited to twenty-one tracked queries whose values hold foreign
  types throughout: `function_body` (`la_arena::Arena<T>`,
  `la_arena::ArenaMap` and `la_arena::Idx<T>` ids in the body, source
  map and scopes) and `body_sites` (`la_arena::Idx<T>` keys beside
  `TextRange`, `TextSize` and `SmolStr` values), `flow_plan`
  (`la_arena::Idx<T>` keys in owned control instructions), and
  `flow_skeleton` (`la_arena::Idx<T>` keys in owned control-flow points
  and edges) in `vlie-hir-queries`; `inference_acyclic`,
  `inference_cyclic_inner` (behind `inference_cyclic`),
  `inference_complete_inner` (behind `inference_complete`),
  `body_inference_with_facts` (behind `body_lowering_facts`, storing
  `ExprId`, `PatId`, `BindingId`, and `ScopeIdx` keys of
  `InferenceResult`, `InferenceExtras`, and `BodyLoweringFacts`, plus
  the `BindingId` of a local's `DefId`), and
  `completed_capture_relation` (owned capture relations with
  `BindingId`, `ExprId`, and `ScopeIdx` indices) in
  `vlie-inference-bodies`; `body_constants` (`ExprId` and `BindingId`
  keys), `visible_names_in_scope` (its interned `ScopeIdx` argument and
  the `BindingId` of a local or captured candidate), `body_uses`
  (`ScopeIdx` keys and `SmolStr` names) and `scope_answers` (its
  `ScopeIdx` argument, `BindingId` answers and `SmolStr` keys) in
  `vlie-name-resolution`; `body_flow_graph` (`la_arena::Idx<T>` keys in
  owned graph blocks, nested graphs and operations),
  `not_effectively_final_locals` (`BindingId` keys),
  `single_write_analysis` (`BindingId` and `MemberId` keys),
  `collection_mutation_analysis` (`BindingId` keys), and
  `nullability_flow` (`ExprId` and `BindingId` keys) in
  `vlie-cfg-queries`; `file_references` (the `BindingId` of a
  `DefKind::Local` key and `TextRange` values) in `vlie-analysis`; and
  `confirmed_references` (`OnceLock<Box<[KeyedReference]>>` with owned
  stable keys and ranges), and `reference_lens_targets`
  (`OnceLock<LensTargets>` with owned file ids and byte ranges) in the
  IDE owner crates. Every other tracked query derives or accepts its
  value: `file_import_map`, `member_closure`, which keeps each member as
  a `ClosureMember` of declaring type and member index and spells it as
  `ResolvedName::Member` outside the memo, and
  `workspace_named_subtypes`, an `FxHashMap` of interned `TypeId`s,
  among them. Every opt-out carries a `// SAFETY:` comment directly
  above its attribute, past doc comments and other attributes, that
  names the blocking type in backticks without leaning on another
  opt-out's comment, and says why the value still holds no borrow
  (`REQ-1040`). `vlie-core` and `vlie-diagnostics` declare no `salsa`
  dependency in any dependency table (`REQ-1047`), so common types reach
  Salsa values as `'static` owned data.
  `tests/crates/vlie-salsa-tests/tests/it/salsa_value_guard.rs` enforces
  both rules: it scans every Rust source under `crates/` with comments
  and string literals masked, fails on an `unsafe(non_salsa_values)`,
  `unsafe(prove(...))` or `unsafe(prove_safe_to_retain_manually)`
  opt-out whose comment is missing, empty, a cross-reference (a phrase
  such as "as on" or "like" before a backticked name that is not a
  type), or names no type, reporting file, line and item, and fails when
  either `crates/base/vlie-core/Cargo.toml` or
  `crates/base/vlie-diagnostics/Cargo.toml` names a Salsa package
  directly, renamed, inherited from the workspace, or under a
  target-specific table. It pins no opt-out count.
- **In-memory only**: The Salsa query graph stays in memory and is never
  serialized (`REQ-1041`); persistent workspace indexes live in
  `vlie-store` (LMDB) as inputs attached via `SourceFile::persisted`
  (`SPC-0175`).

### Cancellation and cycle recovery

Any `set_*` mutation bumps the revision and sets Salsa's cancellation
flag; concurrent read snapshots unwind with `salsa::Cancelled` at the
next tracked-query checkpoint. A finite daemon call or a script run
additionally installs a `CallCancellation` on its database. Each clone
registers its own Salsa cancellation token with that call, and a fresh
database created within the call registers itself. The call checks its
stop flag between units even when a Salsa write resets a handle's local
cancellation token. Finishing the call releases the registered tokens
before another call can use the database (`SPC-0755`). The shared
scheduler clears the finite-call thread-local scope when admitting work.
Only tasks belonging to the same call explicitly carry its cancellation
state to the worker.

- **Unwind required**: No Cargo profile (`dev`, `debugging`, `release`,
  or `dist`, which inherits from `release`) sets `panic = "abort"`
  (`REQ-1045`, documented above `[profile.release]` in root
  `Cargo.toml`). Although `panic = "abort"` appears to offer a
  release/`dist` binary-size and speed win, Salsa signals cancellation
  by unwinding with `salsa::Cancelled` and the analysis driver
  (`SPC-0130`) and LSP layer (`SPC-0260`) catch unwinds at their
  boundaries, so setting `panic = "abort"` would turn every cancelled
  LSP request (such as an LSP keystroke cancelling an in-flight query)
  or superseded batch into an immediate process death. Consequently,
  release and `dist` binaries intentionally retain unwind tables and
  landing pads, and every panic path in the server must remain
  unwind-safe (see `CODING_GUIDELINES.md`). Cargo's profile setting
  prevents Rust panics from aborting, though it does not prevent
  native/FFI dependencies from aborting directly.
- **LSP handling (`crates/app/vlie-lsp-protocol/src/cancellation.rs`,
  `crates/app/vlie-lsp-session/src/executor/reruns.rs`, `SPC-0260`)**:
  The request executor classifies revision cancellations by request kind
  and change source (`Reruns`). Server-cancellable requests
  (`textDocument/diagnostic`, `workspace/diagnostic`, and
  `semanticTokens/*` when the client declares `serverCancelSupport`) use
  `Reruns::NEVER` and answer `-32802 ServerCancelled`, with the
  retrigger data of `SPC-0262`, on any revision cancellation (edit or
  internal change). Ordinary document requests use
  `Reruns::AFTER_EDITS`: document edits rerun them on the new revision
  so an edit never fails them (`REQ-9818`, `REQ-9922`), while internal
  changes (project reload, configuration change, disk change, usage
  stats) return `-32801 ContentModified` (`REQ-9817`). References,
  available code-lens requests, and irreversible pre-move edits
  (`workspace/willRenameFiles`) use `Reruns::TO_COMPLETION`,
  re-preparing from server state across edits, internal changes, and
  reloads while waiting for a usable workspace index (`REQ-9865`,
  `REQ-9866`) and failing explicitly if rebuilding is cancelled or
  fails. The snapshot mutation guard (`REQ-8796`) only drops snapshots
  no run has claimed yet, so a run it stops ends as cancelled by that
  write and follows these same rules. The analysis driver probes the
  snapshot on `salsa::Cancelled::PropagatedPanic`. A pending write or a
  stale lazy load in the same revision (`Db::has_stale_load`) cancels
  the batch. Otherwise the boundary records an internal error in the
  affected file's partial diagnostic report (`SPC-0130`, `SPC-0240`). A
  propagated panic reaching the request executor without a pending write
  or stale lazy load maps to `-32603 InternalError`.
- **Cancelling one call
  (`crates/base/vlie-salsa/src/cancellation.rs`)**: A finite daemon
  call, a script run, and the workspace load before it each have a
  `CallCancellation`. `CallCancellation::cancel` unwinds the queries of
  the call on every thread that works on it with
  `salsa::Cancelled::Local` (`REQ-0788`). A write and a handle of no
  call go on. Salsa drops a request that arrives when a handle's
  outermost query returns, so `Db::call_cancelled` answers between two
  queries, and the thread that watches a script repeats `cancel` until
  the run ends (`SPC-0330`).
- **Cycle recovery**: The untracked `inference` dispatcher selects
  bounded `inference_acyclic` or uncapped `inference_cyclic` (backed by
  `inference_cyclic_inner`) for the first stage when
  `SourceFile::collect_lowering_facts` is `false`, and routes opted-in
  files through bounded `body_inference_with_facts`. Opted-in bodies
  that may participate in a cycle retain `BodyLoweringFacts` inside
  their uncapped `inference_cyclic_inner` and `inference_complete_inner`
  memos, and `body_inference_with_facts` projects from those memos
  without entering any cycle or running a second walk. Kotlin bodies
  with candidate capturing writes and their class members use uncapped
  `inference_complete` to consume grounded assignment types from that
  stage. It also supplies omitted types to the inference graph.
  Revalidation of member values receives an owned lexical environment
  and does not read the enclosing completing query. Completed members
  share their ancestor's `completed_capture_relation`, which also
  participates in the fixpoint graph. Potentially cyclic queries
  (`inference_cyclic_inner`, `inference_complete_inner`,
  `completed_capture_relation`, `implicit_return`,
  `source_field_constant`, `view_matters`, `supertypes_in_view`) recover
  via fixpoint iteration from a `cycle_initial` seed (such as an empty
  `InferenceResult` in `infer_body_cycle_initial`); `Error` types
  produced during recovery propagate as ordinary values without
  triggering extra iterations (`REQ-7921`). Bodies in a cycle run at
  least twice (seed plus recovered pass) and cyclic-dependent types
  collapse to `Error`. Cycle recovery interacting with cross-thread
  blocking is the primary source of potential parallel/serial result
  divergence, monitored via `vlie_inference_bodies::cycle_initials`
  (`counters::CYCLE_SEEDS`, which must remain invariant across worker
  counts) and
  `tests/crates/vlie-analysis-tests/tests/it/jobs_invariance.rs`. The
  declaration hierarchy in `vlie-name-resolution` also uses the uncapped
  fixed-point query `source_supertypes`. A supertype name whose lookup
  returns to the class it is written on starts from no supertypes, and
  one that settles on no answer keeps none (SPC-0600).

### Concurrency

| Operation                                         | Access              | Effect on other queries         |
| ------------------------------------------------- | ------------------- | ------------------------------- |
| LSP request (hover, completion, go-to-definition) | Snapshot (`Clone`)  | None; runs concurrently         |
| LSP notification (file edit, config/model reload) | Exclusive `&mut db` | Cancels all in-flight snapshots |
| Background diagnostics / usage collection         | Snapshot (`Clone`)  | Cancelled by the next write     |

| Work                  | Granularity                                               |
| --------------------- | --------------------------------------------------------- |
| Parsing               | Per file                                                  |
| `ItemTree` extraction | Per file                                                  |
| Name resolution       | Per file, with dependency queries for imports and members |
| Type inference        | Per function body (`FunctionLoc`)                         |
| Diagnostics           | Per file across stages                                    |

`VlieDatabase` is `Send + Clone` and deliberately **not** `Sync`:
`salsa::Storage` embeds a thread-local `ZalsaLocal` query stack beside
shared `Arc<Zalsa>` state. Internal synchronization locks across
`vlie-salsa` and all workspace crates use `parking_lot::{Mutex, RwLock}`
(enforced via `clippy.toml` `disallowed-types`) so Salsa cancellation
unwinds never poison locks (`REQ-1013`). Parallel APIs bound the
database on `D: Db + Clone + Send + 'static` and never `+ Sync`
(`REQ-1042`). Callers clone one handle per worker on the spawning thread
before entering the worker scope and move each clone onto its worker
(`REQ-1043`), as `fan_out` in
`crates/analysis/vlie-analysis/src/driver.rs` does (`SPC-0130`). Rayon's
`map_init(|| db.clone, ...)` cannot compile because its closure captures
`&D` across threads (requiring `D: Sync`), and cloning per work item is
forbidden because it allocates a `ZalsaLocal` (`RefCell<QueryStack>` and
page cache) per item instead of per worker; `StorageHandle<Db>` with
`into_storage` is the supported counterpart when spawning workers
without an existing database to clone. Each per-worker clone allocates
its own `ZalsaLocal` query stack and page cache, so baseline worker
memory scales with worker count. Compile-time assertions in
`crates/base/vlie-salsa/src/db.rs` guarantee that any change causing
`VlieDatabase` to lose `Send` or `Clone` fails to compile in
`vlie-salsa` (`REQ-7390`).

### Testing

```rust
let (db, sf) = TestDb::single_java("class A {}");
let parse = full_cst(db.db, sf);
assert!(parse.errors.is_empty);
```

`TestDb` lives in the test-only crate `vlie-test-mocks`
(`tests/crates/vlie-test-mocks/src/test_db.rs`), which builds without
its default features for a test crate that needs no other substitute.
`TestDb::new` and `TestDb::with_logs` (using a `parking_lot` mutex)
initialize `VlieDatabase` at `AvailabilityLevel::FullSemantic`, provide
helpers for adding Java/Kotlin files (`add_java`, `add_kotlin`,
`add_file_at`, `load_fixture`, `seal_workspace`, `set_file_text`), and
expose `&VlieDatabase` / `&mut VlieDatabase` via `db` / `db_mut` and
`Deref` / `DerefMut`. `TestDb::at_availability` and
`TestDb::with_logs_at` start at a specified level for startup tests.
`QueryRecorder` is the callback behind the workspace logs.
`QueryRecorder::observe_drafts` collects the storage trace for a trial
operation, with one query list per independently created storage.
`timed_parse_observations` and `with_parse_time` give a database a parse
clock that a test sets for the full parses of its own thread.

### In-place database rebuild and snapshot accounting

`VlieDatabase::rebuild_into` copies every input from the current
database into a caller-constructed empty database: every `SourceFile`
under its `FileId` (preserving its recorded per-file durability and
editor text), every singleton input (copied in one exhaustive call so
adding a handle without copying fails to compile, with `HIGH` durability
for workspace/build-model/classpath inputs and `MEDIUM` durability for
`DiagnosticsConfig`, `ExtensionConfigFiles`, and `CompletionStats`),
with every folder configuration handle recreated in order and every
field of each `DiagnosticsConfig` including `lint_generated`,
`rule_params`, `group_overrides`, `baseline`, and `path_lints`, and the
availability level. Dropping the old database releases intern tables and
fixpoint memos that LRU eviction never frees.

An input handle belongs to the Salsa storage that created it. Across a
database replacement, callers retain stable `FileId`s and owned values
and resolve source and singleton input handles from the active database.
The loaded CLI workspace holds its configuration in the database itself.
The language server marks a storage rebuild in its snapshot version,
refusing an in-run read across the replacement and preparing a fresh run
when its rerun rules permit one (`SPC-0260`).

`VlieDatabase::outstanding_snapshots` reports live database clones so
the language server only runs idle reclamation when no request snapshot
is active and guards main-loop mutations against runaway snapshot
accumulation (`SPC-0260`).

## Failure paths

- **Write during read**: Mutating an input cancels in-flight snapshot
  queries by unwinding with `salsa::Cancelled`, caught at the driver
  (`vlie-analysis`) or LSP (`vlie-lsp`) boundary.
- **Lossy `PartialEq`**: A proxy equality suppresses invalidation
  silently; `partial_eq_guard.rs` and incremental property tests are the
  primary defenses.
- **Misplaced `+ Sync` bound**: Bounding a generic driver on `Db + Sync`
  fails to compile because `salsa::Storage` holds thread-local
  `ZalsaLocal` state.
- **External lock across Salsa**: Holding an external lock while
  invoking a tracked query risks deadlock against Salsa's internal query
  synchronization (`REQ-1013`).
