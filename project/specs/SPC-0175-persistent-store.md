---
id: SPC-0175
artifact: spec
status: live
revised: 2027-01-01
states:
  [
    REQ-1162,
    REQ-6223,
    REQ-8620,
    REQ-8622,
    REQ-8628,
    REQ-8632,
    REQ-9895,
    REQ-9896,
    REQ-9897,
    REQ-9898,
    REQ-9899,
    REQ-0772,
    REQ-9909,
    REQ-8303,
    REQ-8304,
    REQ-8305,
    REQ-8306,
  ]
---

# Persistent store (vlie-store)

## Status

| Field                | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | Implemented                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Owning crate         | `vlie-store` (`lib.rs`, `lease.rs`, `lock.rs`, `maintenance.rs`, `open.rs`, `read.rs`, `reclaim.rs`, `references.rs`, `registry.rs`, `retention.rs`, `writer.rs`, `table.rs`, `rkyv_with.rs`, `sys.rs`, `fault.c`)                                                                                                                                                                                                                                                                                                                                                            |
| Related crates       | `vlie-item-tree` (`persist.rs`, `persist/batch.rs`, `persist/checkout.rs`, `persist/handles.rs`, `persist/workspace.rs`), `vlie-project-model` (`cache_identity.rs`, `repo_group.rs`), `vlie-ide-workspace-indexes` (`lib.rs`), `vlie-ide-text-search` (`text_search.rs`), `vlie-ide-symbol-search` (`workspace_symbols.rs`), `vlie-ide-invalidation` (`declarations.rs`, `portable.rs`), `vlie-ide-symbol-queries` (`usages.rs`), `vlie-name-resolution` (`word_filter.rs`, `subtype_edges.rs`), `vlie-library-index` (`disk_cache.rs`), `vlie-analysis` (`driver/costs.rs`) |

## Scope

This specification defines Vlie's persistent LMDB store (`vlie-store`)
and the per-file index persistence layer
(`vlie-declaration-index::persist`): database layout, framing and
checksums, multi-version key prefixing, crash atomicity, cross-process
concurrency, and validated reads of archived values. The Salsa
dependency graph, CSTs, HIR bodies, and inference results are never
persisted. Library stub cache eviction and archive prefetching are
specified in SPC-0170.

## Boundary

### Environments

Vlie opens two LMDB environments through `vlie_store::Store::shared`
(`heed` 0.23.1, starting from a map of 1 GiB that doubles on `MapFull`),
each placed in a `format-4` (`STORE_FORMAT_VERSION = 4`) subdirectory.
`StoreOptions` names the limits an environment runs with, and its
defaults are the ones Vlie ships: the first map size (`map_size`, 1
GiB), the largest one (`max_map_size`, no limit), how long a write waits
for a peer (`writer_wait`, two seconds) and how many entries one reclaim
step collects (`reclaim_batch`, 4,096). `StoreOptions::open` and
`StoreOptions::open_worktree` open a store within other limits, and a
store this process already has open keeps the limits it was opened with.
Both entry points validate limits before touching the filesystem or
store registry. The initial map must be a representable page multiple of
at least two pages and the maximum must be at least that large. Reclaim
batches must be nonzero and their scan cap representable. Lock deadlines
use checked monotonic-clock addition, and a zero wait is valid. LMDB
(`heed`) is selected over `redb` (which copies values onto the heap on
read) and SQLite (page-cache overhead), providing memory-mapped reads
and non-blocking cross-process readers.

A confined worker analyzes without persistent stores. LMDB opens its
environment and locks by pathname, so it cannot use the authorized
filesystem handles of the workspace. Its store boundary refuses opens
and maintenance before any directory or file is touched. Missing caches
are handled as ordinary cache misses, and the classpath scan skips the
reconciliation of the library caches without a warning.

| Environment          | Directory                                                                                               | Purpose                                                                                                                                          |
| -------------------- | ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Workspace store      | `$XDG_CACHE_HOME/vlie/repos/<repo-group-id>/<salt>/format-4` (`vlie_def::persist::workspace_store_dir`) | Per-file workspace indexes shared by `vlie check` and `vlie lsp` in every worktree of a repository.                                              |
| Shared library store | `$XDG_CACHE_HOME/vlie/stubs/format-4` (`vlie_stubs::disk_cache::default_cache_dir(None)`)               | Library `ClassStub`s, archive `JarClassIndex`es, archive `LibrarySymbolIndex`es, and JDK module descriptors shared across workspaces (SPC-0170). |

Each store format has its own environment and its own recovery and
writer locks. Two builds using different formats can retain and update
their workspace indexes concurrently (REQ-0772, REQ-1162, REQ-9899).
Format 4 requires reserving the file extent before committing metadata.
Format 3 writers can publish a commit before extending the physical
file, so their commits cannot safely share the format 4 integrity
protocol. Opening format 4 creates its own environment beside format 3;
its reads, writes, integrity markers and explicit maintenance never act
on the adjacent format 3 store. The existing recovery leases continue to
protect live formats during retention.

The group is the workspace root's `RepoGroupId` (SPC-0150), 64
hexadecimal digits that every worktree of one repository shares. A root
outside any repository is a group of its own. The salt is an xxHash3-64
digest of the project-model fingerprint, selected JDK feature and
release-file digests (including explicit compilation JDKs), Kotlin
standard-library content digest, and configured target versions, in 16
hexadecimal digits. The model fingerprint includes the synced model when
present, as well as convention detection with normalized module paths
and order. Each path in the model that lies in the worktree counts
relative to the worktree's top directory, so worktrees with one model
and one toolchain open the same environment (REQ-6223). It retains
sorted normalized non-root failed nested build paths (without volatile
tool error text) and the model-derived incomplete compilation set, while
excluding the sync timestamp, build-file freshness digests, root failure
entries, and volatile error text. Source discovery captures this
fingerprint and passes it to the CLI, benchmark, and LSP store open.
Both environments use the platform user cache directory fallback when
`XDG_CACHE_HOME` is unset.

Each checkout, the canonical directory of one workspace root, retains
the four salted stores of its group that it opened last. A store records
each checkout's last successful opening in `opened-<checkout id>`: a
monotonically increasing sequence number and the checkout's directory. A
checkout whose directory no longer exists retains nothing. The group
keeps the union of what its checkouts retain, and an opening prunes
every other store of the group. Opening and retention serialize through
`retention.lock` in the group's directory. A peer waits for the lock as
long as a write waits for its own, two seconds, then proceeds without
the store. Pruning skips any directory whose format has an open recovery
lease. Such a store counts toward no checkout's four, and a later
opening prunes it once it is closed. The process-local shared-store
registry (`registry.rs`) holds environments weakly (`Live(Weak<Store>)`,
alongside `Busy` and `Closing` states synchronized with a condition
variable) rather than retaining a strong `Arc` for the life of the
process. Every open environment is owned strictly through explicit
leases (`lease.rs`):

- `StoreLease` (`LeaseKind::Session` or `LeaseKind::Worktree`): held by
  live sessions (`vlied` `WorkspaceSession` / `Loaded`, `vlie-lsp`
  `WorkspaceData` and `VlieDatabase` library-cache lease from
  `vlie-workspace::scan_classpath` / `apply_classpath`,
  `vlie-library-index` `LibraryCacheLease` and active `Prefetch`
  workers) and workspace checkouts
  (`vlie-declaration-index::persist::CheckoutStore`).
- `ReaderLease`: held by concurrent live readers
  (`vlie-declaration-index::persist` `CheckoutReader` attached to
  `SourceFile::persisted`, `vlie-library-index` query-time reads in
  `disk_cache` and `symbol_cache`, and live `vlie_store::inspect`
  scans). Dropping a worktree's `CheckoutStore` or a session lease
  leaves concurrent readers valid until their last `ReaderLease` drops.
  `vlie-declaration-index::persist::detach` releases persisted reader
  handles on reload, and `vlie-workspace::with_temporary_sources`
  restores saved persisted handles on return or unwind without leaking
  leases.
- `PublisherLease`: held by archive content publishers from the moment
  they begin producing content until they publish or give up
  (`vlie-library-index` queries, `Prefetch`, and `cache_writer`).
- `RecoveryLease`: OS-level lock on `recovery.lock`, held shared by
  every open `Store` and by `inspect`, and acquired exclusively by
  corruption recovery, `compact`, `clear`, and unused-format pruning.

When the last lease on an environment drops, `Store::drop` marks the
registry entry `Closing`, closes the LMDB mapping and its borrowing
table handles before releasing `RecoveryLease`, and removes the entry
from the registry while waking any thread waiting to reopen that path. A
failed open or write drops any temporary lease on error or unwind and
leaves no lease or registry entry behind. Retiring closed idle handles
releases their `RecoveryLease`, allowing repository-group retention and
explicit maintenance within the same process to prune or replace idle
stores while leaving live environments and stores of other format
versions intact. The project-local `.vlie/cache/index` and the stores in
`<cache>/index` keyed by a project directory are not read. A successful
open removes the recognized unused LMDB format directories of both that
belong to the project, and each index directory once empty. It leaves a
store in `<cache>/index` until no build has opened or written it for a
week, because a build of an earlier format may run beside this one and
still use it (REQ-0772). Redirected paths, open formats and unrelated
files are preserved. No entries are copied.

`vlie doctor` reports both environment directories and the sum of
regular-file sizes without opening LMDB. It skips nested symbolic links
and reports zero bytes for an environment directory that does not exist.

### Tables (`vlie_store::Table`)

Every environment opens `meta` plus eleven named LMDB databases
(`Table::ALL`). Values are prefixed with an 8-byte `xxHash3-64` checksum
and, except the `body_cost` table's raw integers, serialized with
`rkyv`:

| Table (`Table` variant)                | Key format                                                                                                                                                                                                                                                                                                                                           | Value                                                                                                                                                                                                                                                                                                                                              | Populated by                                                                                   |
| -------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- |
| `meta`                                 | `format`, `writer`, `last-compaction`, `used:<table>:<ver>`, archive registry (`archive:`, `content:`, `retired:`, `retire-seq`), `checkout:<id:16>`, `ref:<id:16><identity:16>`, `cref:<content_hash:16><identity:16><id:16>`, `touch:<content_hash:16>`, `reclaimed`, `reclaiming`                                                                 | Format, writer, compaction and version timestamps, archive ownership, retirement sequence and markers, and the content each checkout holds                                                                                                                                                                                                         | `vlie-store`                                                                                   |
| `item_tree` (`ItemTree`)               | `<ver:4><content_hash:16><reading:1>` (`content_key`)                                                                                                                                                                                                                                                                                                | `ItemTree` (`FORMAT_VERSION = 27`)                                                                                                                                                                                                                                                                                                                 | `vlie-item-tree::persist::ItemTreeIndex` (`content_indexes`)                                   |
| `word_index` (`WordIndex`)             | `content_key`                                                                                                                                                                                                                                                                                                                                        | Per-file identifier `WordFilter` (version 7)                                                                                                                                                                                                                                                                                                       | `vlie-source-index::word_filter::WordFilterIndex` (`content_indexes`)                          |
| `trigrams` (`Trigrams`)                | `content_key`                                                                                                                                                                                                                                                                                                                                        | Per-file trigram set for text search                                                                                                                                                                                                                                                                                                               | `vlie_ide_text_search::text_search::TrigramIndex` (`content_indexes`)                          |
| `symbols` (`Symbols`)                  | `<ver:4><identity:16><content_hash:16>` (`path_key`)                                                                                                                                                                                                                                                                                                 | Per-file outline `FileSymbols`                                                                                                                                                                                                                                                                                                                     | `vlie_ide_symbol_search::workspace_symbols::OutlineIndex` (`content_indexes`)                  |
| `declaration_hash` (`DeclarationHash`) | `content_key`                                                                                                                                                                                                                                                                                                                                        | Per-file `DeclarationHash` for the declaration fingerprints                                                                                                                                                                                                                                                                                        | `vlie_ide_invalidation::declarations::DeclarationHashIndex` (`content_indexes`)                |
| `subtype_edges` (`SubtypeEdges`)       | `path_key`                                                                                                                                                                                                                                                                                                                                           | Per-file `SubtypeEdges`: each declared type's stable binary name with the supertypes it spells, Kotlin type aliases included, and the hashed names that link the file to other files (`SPC-0270`), version 2                                                                                                                                       | `vlie-source-index::subtype_edges::SubtypeEdgesIndex` (`content_indexes`)                      |
| `usage` (`Usage`)                      | `path_key`                                                                                                                                                                                                                                                                                                                                           | `StoredUsages`: one `FileUsages` (`stamp` + resolved symbol usages with receiver/expected context) per declaration state, each with the checkouts that read it (`NEEDS_CURRENT_CHECK = true`, checked against the closure or workspace fingerprint the stamp names, `SPC-0270`)                                                                    | `vlie_ide_symbol_queries::usages::UsageIndex` (`workspace_indexes`, LSP background collection) |
| `stubs` (`Stubs`)                      | `<ver:4><jar_hash:16><class_path>` (`archive_key`)                                                                                                                                                                                                                                                                                                   | `ClassStub` (`CACHE_FORMAT_VERSION = 94`)                                                                                                                                                                                                                                                                                                          | `vlie-library-index::disk_cache`                                                               |
| `decl_index` (`DeclIndex`)             | `<ver:4><jar_hash:16>[release:2]<schema:4><stub_format:4>`; symbol index `<ver:4><jar_hash:16>symbols\0<symbol_schema:4><schema:4><stub_format:4><release flag and 2>[<source_set flag>source_set]`; Kotlin class flag `<ver:4><jar_hash:16>kotlin\0\0<presence_schema:4><schema:4><stub_format:4><release flag and 2>[<source_set flag>source_set]` | `JarClassIndex` including embedded Kotlin stubs, version 59; `LibrarySymbolIndex` (`LIBRARY_SYMBOL_SCHEMA_VERSION = 3`) under the symbol key (`SPC-0270`); `ClassReferences` (`CLASS_REFERENCES_SCHEMA_VERSION = 1`) under the same key with the marker `classref` (`SPC-0740`); whether the archive has a class with Kotlin metadata (`SPC-0740`) | `vlie-library-index::disk_cache`                                                               |
| `type_index` (`TypeIndex`)             | `path_key`                                                                                                                                                                                                                                                                                                                                           | `FileTypes` with package, top-level class names and optional Kotlin facade, version 2                                                                                                                                                                                                                                                              | `vlie-declaration-index::persist::TypeIndexPersist`                                            |
| `body_cost` (`BodyCost`)               | `<ver:4><kind:1><content_hash:16>`                                                                                                                                                                                                                                                                                                                   | Little-endian `u64` nanoseconds of measured inference wall time: a body's, or a file's bodies plus its collection (`COST_FORMAT_VERSION = 1`), written by `vlie_analysis::StoreCosts`                                                                                                                                                              | `vlie-analysis::StoreCosts`                                                                    |

A file-keyed table has one of two layouts (`Table::keying`):

- **Content tables** hold what follows from a file's text alone. The key
  names the content hash and how the parser reads the text: the
  language, with a `module-info.java` descriptor told from another Java
  file. Every file with that text shares the entry, in any worktree.
- **Path tables** hold what also depends on where a file is or what
  compiles it. The key's `path_identity` is an xxHash3-128 digest of the
  length-delimited module and compilation names and of the path. The
  path, and a module named by its directory, count relative to the
  worktree's top directory, so a file has one identity in every
  worktree, and two compilation views of one shared source have two. A
  path outside the worktree stays absolute.

## Behaviour

### Sharing between worktrees

`CheckoutStore` (`vlie-declaration-index::persist`) is one workspace's
view of the shared store: the `Store`, the `Checkout` it records
references as, and the worktree directory its keys are relative to.

- **References.** `meta` records, for every checkout, the content hash
  each of its files holds (`ref:`) and when the checkout last loaded,
  with its directory (`checkout:`). `CheckoutStore::hold` records the
  exact set, so a file that is gone gives up its reference. It computes
  the change in the write transaction that makes it, so of two calls at
  once the later to commit decides the whole set. An unchanged set
  writes nothing, except that the load time is refreshed once it is an
  hour old. `vlie check`, the benchmark and the language server call it
  before they probe the store, so no reclaim removes an entry a session
  is about to read. `vlie check` calls it again after the analysis, and
  the language server before each background write, which releases the
  files deleted while it runs. A file with an unsaved buffer counts with
  the content its disk holds. `persist` also records the files it writes
  in the transaction that writes their entries.
- **Isolation.** A write removes no entry of another content hash. An
  edit in one worktree therefore never changes what a sibling reads for
  the text it holds.
- **Item trees** are stored without what a path decides. The class a
  compact compilation unit declares implicitly has no name in the stored
  tree, and the reader names it after its own file.
- **Usage lists** depend on other files' declarations, so the value
  under one key holds a list per declaration state with the checkouts
  that claim each. A write moves the writing checkout's claim to the
  list with the current stamp. A claim counts only while its checkout
  holds the key's file with the key's content, and the write drops every
  other claim and each list left without one. Stamps count paths from
  the workspace root (`SPC-0270`), so worktrees with equal declarations
  share one list.
- **Reclaim.** `Store::reclaim(limit)` removes every entry, of any table
  version, that no checkout references and whose content was last taken
  up or given up at least `limit` ago (`touch:`). Each checkout records
  forward references under `ref:<checkout><identity>` alongside an
  atomic reverse index `cref:<content><identity><checkout>` in `meta`,
  so content ownership, path-entry ownership, and per-file checkout
  holders are answered directly by bounded prefix probes without
  materializing all live references or checkouts. A path entry needs a
  reference to its identity and content, a content entry one to its
  content. Gone checkouts are discovered in bounded cursor steps over
  `checkout:`, and each gone checkout gives up its references as of its
  last load in bounded batches of 4,096 keys, rechecking the checkout
  record and directory presence in each write transaction and deleting
  the checkout record only after its final batch. Malformed `checkout:`
  or `ref:` records fail the step with `StoreError::Corrupt` rather than
  stalling cursor progress. An entry without a recorded time counts from
  the pass that finds it. An entry that stays loses, by the same limit,
  the claims of checkouts that gave its content up, through the function
  `Store::retire_claims_with` registers for its table. Only values of
  the process's own table version are rewritten.
- **Bounded steps and races.** Reclaim does not materialize every
  candidate key, live reference, or checkout up front. It walks
  `checkout:`, each file-keyed table, and the `touch:` prefix in bounded
  cursor steps (`StoreOptions::reclaim_batch` candidates per step, with
  read scans capped at 16 times as many keys per step and resumed
  strictly after the last scanned key via `Bound::Excluded` range
  cursors guarded by `sys::try_read`). The production `scan_bounded`
  decision advances the cursor until either limit or the end of the
  cursor. `Store::reclaim_pass` exposes independently paced steps:
  `prepare` reads one bounded batch and closes its read transaction, and
  `ReclaimStep::commit` applies one write transaction that rechecks
  ownership via `cref:` and touch timestamps for every key it deletes or
  rewrites, so an entry or touch record a checkout took up between the
  read and write stays. Stale `touch:` records are pruned in bounded
  steps before any newly observed untimed entries are stamped in bounded
  steps, so an untimed entry survives the pass that finds it even at
  `Duration::ZERO`. `reclaimed` is recorded only after every phase
  finishes; a step failure leaves earlier committed steps intact, rolls
  back the failed write transaction atomically, and lets the next pass
  finish from the start.
- **Schedule.** `Store::reclaim_if_due` runs the pass at most once a day
  with a limit of seven days (`UNREFERENCED_RETENTION`), after
  `vlie check`, the benchmark or the language server writes its indexes.
  `Store::reclaim_pass_if_due` claims the pass in a write transaction
  (`reclaiming`), so one of several callers runs it. Explicitly
  canceling an unfinished pass with `ReclaimPass::cancel` releases its
  own claim, as does completing the pass. `Store::reclaim_if_due`
  explicitly cancels on failure. Dropping an unfinished pass performs no
  database access; its claim expires after an hour, just as when a
  process dies or claim cleanup fails. Claim release preserves a
  replacement claim or one held by another caller. Daemon garbage
  collection runs the pass with the same limit on every open store.

### Lazy loading and persistence lifecycle (`vlie-declaration-index::persist`)

Derived per-file indexes are persisted rather than CSTs or inference
memos because startup profiling exhibits a fixed per-file startup cost
(`0.123 s + 276 us/file`, `R^2 = 0.983`) with opening-file analysis
accounting for only 5% of median time-to-first-diagnostic (3-6x
inference speedups barely move TTFD and doubling the classpath leaves
TTFD unchanged). Persisted indexes must preserve both cold/warm session
invariance and worker-count (`--jobs`) invariance (REQ-8304).

- **Opening**: `open_workspace_store(project_root, indexes)` uses the
  user cache and loads the project-model fingerprint.
  `open_workspace_store_in` accepts an explicit cache base. Both
  delegate to
  `open_workspace_store_for_model_in(project_root, cache, model, indexes)`,
  which opens `Store::open_worktree`, registers each index's version via
  `Store::use_table_version` and returns a `CheckoutStore`. If the store
  cannot be opened, the warning is logged and analysis proceeds cold.
- **Workspace types and JVM facades**. The tracked per-file
  `indexed_file_types` projection reads the persisted type-name entry or
  collects names from the live declarations. It backdates when an edit
  leaves the package, class names, and facade unchanged, so the
  workspace type and facade indexes can reuse their aggregate results
  (SPC-0120).
- **Kotlin top-level declarations**. The per-file `file_top_levels`
  query reads the names, visibilities and kinds of a file's top-level
  functions, properties and typealiases from its current archived item
  tree in place, without loading the tree. A file without a valid
  matching archive is read through the regular item-tree query. The
  module tables read this projection, which backdates when a body edit
  changes the content hash alone (SPC-0120, SPC-0270, SPC-0600).
- **Zero-decode startup probe (`load`)**: `probe_paths` groups indexes
  by key layout and calls `Store::present_masks` once per group to
  compute a `u16` bitmask of present tables per `SourceFile` without
  copying or deserializing any payload. `attach` checks the current
  path, compilation, language and hash before assigning each matching
  file a `Persisted { content_hash, tables_mask, reader }` handle on its
  `SourceFile` Salsa input. Persisted per-file payloads enter Salsa
  exclusively as an input (`SourceFile::persisted`, REQ-1041), never as
  query results; library archive inputs use `Durability::HIGH` while
  workspace files use lower durability so workspace edits never
  revalidate library-only queries.
- **Archived reads** use unaligned `rkyv` archives because LMDB places
  values after variable-length keys. `with_archived` reads both the
  persisted handle and current content hash as Salsa dependencies. It
  requires a known matching hash and the table bit. The key of a path
  table comes from the file's current path and compilation, so a file
  that moves or changes its compilation reads nothing stored for what it
  was. `Store::access` and `with_archived` copy the payload out of the
  mapping, verify its checksum, and validate the owned copy with
  `bytecheck`, including range ordering (`ArchivedRange`) and
  non-reserved `FileId` bounds (`ArchivedStoredFileId`, rejecting
  `FileId::INVALID` and high-bit-reserved values). Their callbacks
  finish before the read transaction ends. Only owned names and
  coordinates cross into Salsa constructors. `stored` and `Store::get`
  deserialize on demand for callers that require owned values, and
  `stored` adopts the value to the current file: its ID, and the name of
  an implicit class.
- **Batched atomic write-back (`persist`)**: After probing the current
  keys with `present_masks`, `persist` encodes only missing or
  non-current entries (checking `I::is_current` when
  `NEEDS_CURRENT_CHECK` is true) in batches of `BATCH_FILES = 512`.
  Files with one text encode a content entry once. Each batch commits
  its entries and its files' references in one atomic LMDB write
  transaction (REQ-9909). `Batch` exposes the steps one by one. Only
  `Batch::of` and `Batch::encode` read the database, so the language
  server holds no snapshot while it waits on the store (`SPC-0260`). The
  batch stores stable file IDs and owned store entries. Encoding
  reacquires each source input from the database, and encoded values
  carry only file IDs and owned data when passed to the store.
  `Presence` and handles tell what a store held when it was probed. A
  reclaim can remove values since, so write-back always probes the store
  and never relies on a handle. `Batch::encode` leaves out a missing
  file or one whose content or compilation changed since the batch was
  made.
- **Table coverage** differs by caller. `vlie check` reads and writes
  item trees and type names. The benchmark writes all seven content
  indexes. The language server loads all eight indexes and refreshes
  changed or invalid persisted handles after background usage
  collection. Collection and shutdown both write missing content indexes
  for saved files and missing or stale usage lists for saved open
  document views. They skip overlays whose content differs from disk.
  Word filters use version 7. Trigram and outline entries use version 2.
  Declaration hash entries use version 4. Subtype edges use version 2.
  Usage lists use version 22. A list is reusable while its stamp holds:
  the fingerprint of the declarations its file reaches, or for a
  dependency the subtype edges do not track, the workspace declaration
  fingerprint (`SPC-0270`). When an unsaved overlay changes
  declarations, the writer preserves the saved usage lists and writes
  only content indexes for other saved files.

The `body_cost` table takes its version from the constant
`COST_FORMAT_VERSION` rather than `build_version`, so builds of one
format share its costs. Its entries are never pruned: the table holds
one entry per distinct body and file content measured, until its version
is retired. It is written only by a batch `vlie check`, after its shared
queries are warm, and read by the next one to order bodies and files by
measured cost (`SPC-0130`). A write replaces the earlier cost under the
same key, and a store a peer holds for writing records nothing and logs
at debug level.

### Shared archive registry

In `meta`, `archive:<path hash>` stores the content digest for a path.
Empty `content:<digest><path hash>` entries let a prefix scan find the
remaining paths for a digest. Each hash occupies 16 bytes. An unchanged
scan checks both directions in a read transaction. A changed scan
updates both directions before testing which digests lost their last
path.

The same transaction deletes the retired digest's stubs and release
indexes, advances the monotonic little-endian `u64` counter `retire-seq`
in `meta` from `disk_seq` to `new_seq = disk_seq + 1`, and always
records `retired:<digest> = new_seq` for each newly retired digest. That
retiring transaction caps its marker-pruning cutoff at `disk_seq`, so it
may prune only markers from earlier retirements and never its own
`new_seq` markers before `txn.commit()` publishes `new_seq` to
concurrent local or peer publishers; a newly recorded marker can first
be pruned by a subsequent write transaction once every pre-retirement
local and peer publisher lease has ended. Legacy empty `retired:`
markers are treated as sequence `1`; malformed non-8-byte `retire-seq`
or non-empty, non-8-byte `retired:` values fail with
`StoreError::Corrupt`. Writers check `Writer::archive_publishable`
inside the commit transaction, rejecting a write whenever the content
carries a `retired:` marker or the archive's `archive:<location>` entry
is already registered to a different content hash, while keeping
unregistered standalone archives cacheable; registering a digest again
clears its marker.

Every open store maintains a per-process liveness lock file
(`publishers/p-<pid>-<nonce>.lock`, exclusively locked for the lifetime
of the environment) and a 16-byte complemented epoch file
(`publishers/p-<pid>-<nonce>.seq`, encoding `(min_seq, !min_seq)` or
`u64::MAX` when idle). Opening creates and exclusively locks a temporary
staging file (`t-<pid>-<nonce>.lock`) ignored by peer scans, initializes
`p-<pid>-<nonce>.seq` to `u64::MAX`, and atomically renames the locked
file to `p-<pid>-<nonce>.lock`, so a concurrent peer scan can never
unlink a live opener's lock file. Acquiring a `PublisherLease` pins a
provisional lower bound in memory and in the process's `.seq` file
before reading the committed `retire-seq` from LMDB (without taking
`writer.lock` or writing LMDB), then refines the lease and `.seq` file
to the observed committed sequence; registration fails cleanly if the
store is corrupt or the epoch file cannot be updated. Dropping or
committing a lease updates the process's `.seq` file, and a crashed
peer's unlocked `p-*.lock` and `.seq` files are cleaned up automatically
by later writers. Inside write transactions (`Writer::update_archives`,
`PublisherLease::publish`, `Store::publish_with_leases`, and
`Store::compact`), the store validates that all batch leases belong to
the same environment, computes the minimum active start sequence across
remaining local leases and all live peer `.seq` files under
`writer.lock`, and prunes every eligible `retired:<digest>` marker with
`retired_at <= cutoff` in that same write transaction. Overlapping
post-retirement peer leases therefore do not pin older retirement
markers once pre-retirement leases end.

- **Database rebuilds between waves (REQ-9897).** Before the first
  rebuild, `collect_with_timings_sweeping` calls `carry_item_trees` for
  every indexed file. With a workspace store, it persists missing trees
  and reloads the handles. Without a store, after a write failure or
  when the reload is incomplete, a shared `MemoryReader` supplies the
  remaining serialized item trees under their content keys through the
  same `Persisted` input. When a file needing that fallback already
  carries a valid persisted handle for the same content hash and other
  tables, `carry_item_trees` attaches a deduplicated `OverlayReader`
  (shared per underlying reader) that serves `ItemTreeIndex` from
  `MemoryReader`, delegates all other tables and path identities to the
  existing reader, and preserves its existing table bits alongside
  `ItemTreeIndex`. The batch has fixed file contents, so `rebuild_into`
  copies the persisted input data into each fresh source input without
  extracting declarations again.

### Format versioning and multi-build sharing

- **Store-level format (`STORE_FORMAT_VERSION`)**: Every environment
  lives under `<dir>/format-<N>`, so an incompatible change to its
  layout or publication protocol opens a parallel directory without
  disturbing older builds.
- **Table-level format (`Store::use_table_version`)**: Each process must
  call `Store::use_table_version(table, version)` once per table before
  any read or write on that table, registering a `u32` format version.
  For workspace tables,
  `vlie-declaration-index::persist::build_version(I::FORMAT_VERSION)`
  hashes `I::FORMAT_VERSION` together with the running binary's size and
  modification time so any rebuild automatically gets a distinct key
  namespace.
- **Online compaction**: daemon GC clears stale reader slots, applies
  the version-retention policy to every table of each open store,
  reclaims unreferenced entries, and synchronizes the environments. LMDB
  reuses the released pages in the existing mapping, preserving the file
  identity for concurrent processes. Maintenance attempts every open
  store and reports all failures.
- **Version prefixing and retention**: Every read, write and `retain`,
  and the removal of a retired archive's entries, prefixes keys with the
  table's 4-byte big-endian version (`Writer::retain` strips the 4-byte
  version prefix before passing keys to the caller predicate). Retention
  and prefix deletion remove keys through a write cursor without loading
  payloads or collecting a separate list of every doomed key. Entries
  written by another version are invisible (treated as misses) and left
  untouched, so multiple Vlie builds safely share one store (REQ-0772,
  REQ-1162). `use_table_version` timestamps each declared version in
  `meta` (`used:<table>:<ver>`) and retains the 4 most recently declared
  versions (`RETAINED_VERSIONS = 4`), pruning entries of older versions.
  The time of a declaration is later than that of every other version of
  the table, also when the clock went back since, so the version in use
  is never the one that goes. Each declaration record must contain
  exactly a four-byte version suffix and an eight-byte timestamp.
  Inspection or pruning that finds a malformed record marks the store
  corrupt; pruning never uses an incomplete version as a deletion
  prefix. A shared store therefore holds up to four versions of each
  table, plus 4 bytes per key.

### Explicit maintenance

- `vlie_store::inspect` reports the current format directory, file count
  and total file lengths, entry counts by table and retained version,
  each version's last declaration time, the last writer version and the
  last physical compaction time. An absent data file reports a missing
  store without creating its directory or files. On an environment that
  is already live in this process, inspection acquires a `ReaderLease`
  without holding the registry busy slot; otherwise it takes the busy
  slot for a transient read-only open. The probe takes a shared
  `RecoveryLease`, probes the writer lock without waiting, and releases
  the writer lock before scanning an LMDB read transaction. A held
  writer lock returns `StoreError::ReadOnly` with its holder. Live
  environments use the guarded store read path, including resize
  adoption and corruption quarantine. Transient reads check the extent
  before and after starting the transaction. Inspection skips symbolic
  links and reports empty data files and corruption markers as corrupt,
  without clearing the store or declaring a new writer or version.
- `vlie_store::compact` acquires the exclusive registry slot, refusing
  with `StoreError::ReadOnly` whenever any live lease holds the
  environment open in this process (or waiting for a closing handle to
  finish), then takes the nonblocking exclusive writer lock and
  exclusive `RecoveryLease`. A peer lease also prevents replacement and
  returns a read-only error. The operation copies the environment with
  LMDB copy-compaction into a temporary directory beside the format
  directory, records `last-compaction` in the copy's `meta` as a
  little-endian `u64` nanosecond timestamp since the Unix epoch,
  synchronizes the copy, preserves the data file's permissions, and
  atomically replaces `data.mdb`. The lock files retain their identity.
  The report gives the old and new data file lengths. Every table and
  retained version is preserved. A missing data file reports a missing
  store and creates nothing.
- `vlie_store::clear` takes the same exclusive locks and removes the
  data file, LMDB lock file and corruption marker of the current format.
  A missing store needs no action. The writer and recovery lock files
  remain in place to coordinate future opens. A header-corrupt store can
  lack a writer lock; maintenance still takes its recovery lease.
- Workspace maintenance resolves the workspace store directory via
  `workspace_store_dir`, `workspace_store_dir_in`, or
  `workspace_store_dir_for_toolchain` in `vlie-declaration-index`, and
  library maintenance resolves `default_cache_dir(None)` in
  `vlie-library-index`. Both delegate directly to
  `vlie_store::{inspect, compact, clear}`.

### Atomicity, checksums, and concurrency

- **Crash atomicity (REQ-9898)**: Every `Store::write` runs inside an
  LMDB `RwTxn` and commits atomically; a process killed mid-write leaves
  the last committed state intact.
- **Integrity checks** cover each payload with a little-endian
  xxHash3-64 checksum before structural validation. A checksum,
  structural validation, or deserialization failure sets the process
  corruption flag and writes `format-4/corrupt` without entering LMDB.
  Reads then miss and writes fail. Each process holds a shared lock on
  `recovery.lock`. The next open takes an exclusive lock to discard the
  marked data and lock files before reopening. If a peer still holds a
  shared lock, analysis proceeds without the store.
- **Opening damaged files** (`REQ-8628`, `REQ-8632`). If LMDB rejects
  the header with `Invalid` or `Corrupted`, the opener writes the same
  marker and returns the error. It checks the mapping before retaining
  the environment in the registry. A failed extent check marks the store
  and releases the environment, so the same process can retry recovery.
- **Unix mapping faults** (REQ-8632). The store checks the latest
  committed extent against the length of `data.mdb` before transactions,
  after opening a read transaction, after read callbacks, before commit
  and before resizing. LMDB counts pages that one transaction takes and
  frees again and never writes them. The writer reserves the possible
  extent up to the map size before committing under `writer.lock`, then
  trims the unused tail to the committed extent before releasing the
  lock. A process killed between reservation, commit and trimming can
  leave unused bytes beyond the last committed page. All committed pages
  remain in the file. Tail cleanup is advisory after a commit and a
  later publication can trim it. Windows uses a positional write for
  reservation with a sparse file when supported. A live Windows mapping
  may prevent trimming, so compaction trims its exclusive temporary file
  after closing the temporary environment. Readers sample the committed
  extent before checking the file length; the extent never exceeds the
  reserved physical length during a valid publication, even while the
  writer is suspended or the reader has a zero wait. A file short of its
  committed extent is corrupt. A C probe touches each value page before
  checksum validation, and a C `sigsetjmp` trampoline guards every
  read-transaction LMDB lookup (`Database::get`), read-only iterator
  step (`iter` and `prefix_iter`), table-record load before a cursor
  opens, metadata extent check (`Env::info`), and mapped-slice copy.
  Within the thread's active mapping, a hardware `SIGBUS` or an address
  or protection fault (`SIGSEGV`) aborts the guarded read immediately
  without substituting a zero page. `Store::get_with`,
  `Store::get_each_with`, `Store::access`, and reclaim claim retirement
  copy mapped payloads into a heap buffer inside the trampoline and
  verify their checksums on the copy after the trampoline returns,
  before invoking caller callbacks, so callbacks never fault on mapped
  pages or trigger process-wide zero-page substitution over live B-tree
  pages. A cursor's creation and drop allocate, so they stay outside the
  jump. A read transaction reads a table's record from the B-tree at its
  first use of the table, so every read-side cursor opens through a
  helper that loads the record with `Database::stat` inside the
  trampoline first, and the opening itself reads nothing from the map.
  Linux and macOS identify the LMDB mapping by device, inode and size at
  open and after resizing. For a `SIGBUS` inside that range outside a
  `sigsetjmp` frame (such as opening a read transaction or a write
  transaction), the handler substitutes a zero page and records the
  fault so locks and destructors run to completion; `Store::read`
  re-checks the file extent immediately after opening a read transaction
  so a zeroed meta page never reaches a lookup. Write transactions
  cannot jump across LMDB's writer mutex, so a truncation racing an
  active write mutation can still abort inside LMDB. Other faults,
  including `SIGSEGV` outside a jump frame and software-raised signals,
  pass to the preceding handler for that signal. Without a known mapping
  range, only the C probe catches faults. Non-Unix builds use extent,
  checksum and archive checks.
- **Map growth**: An `RwLock` (`gate`) coordinates transactions within a
  process (shared lock for `read`/`try_write`, exclusive lock for `grow`
  and `adopt_map_size`). On `MdbError::MapFull`, `Store::write` doubles
  `map_size` via `env.resize` and retries the transaction.
- **Adopting another process's map size (REQ-9899)**: A process that
  grows the map persists the new size in the data file. When committed
  pages extend beyond a peer's mapped range, LMDB returns
  `MdbError::MapResized` when that peer starts a transaction.
  `Store::read` and `Store::write` catch it, release their shared
  `gate`, take the exclusive `gate` so no transaction of the process is
  active, call `env.resize(0)` (which adopts the size in the latest meta
  page), and retry the transaction. The initial write transaction of
  `Store::open_new` that creates the tables retries on `MapResized` and
  `MapFull` the same way, because a peer may grow the map while this
  process opens it. A read that still fails reports a miss and a write
  returns the error.
- **Write lock and read-only mode (REQ-8634, REQ-8635)**: Every write
  transaction takes an exclusive file lock on `<store>/writer.lock`
  before it begins, and holds it until the transaction ends (`lock.rs`).
  A mutex serializes this process's threads, and a thread waits on it
  without a limit, so only a peer instance puts the store read-only. A
  write waits at most `StoreOptions::writer_wait`, 2 seconds unless the
  caller says otherwise, for a peer's lock. The wait is fair:
  `<store>/turnstile.lock` guards a FIFO queue of waiting writers under
  a short-lived exclusive lock, and each queued writer holds a shared
  lock on `<store>/waiters.lock` while polling until its ticket reaches
  the head and `writer.lock` is free. A returning writer sees the queued
  peer and appends itself behind it rather than jumping ahead while the
  peer sleeps under scheduler load. Orphaned entries from killed waiters
  are cleared immediately when no process holds `waiters.lock`, or
  pruned via process-liveness checks and queue heartbeats when other
  waiters remain. The queue is the content of `turnstile.lock`, in
  little-endian numbers: the next ticket (`u64`), then for each waiter
  its ticket (`u64`), its process id (`u32`) and the time of its last
  sign of life in milliseconds since the Unix epoch (`u64`). A waiter
  renews the time every 200 milliseconds, and a record not renewed for
  1.5 seconds holds up nobody. A record cut short or with ticket zero
  counts as none. A lock file the file system refuses fails the write
  with `StoreError::Io` and leaves the mode of the instance as it is. A
  write that waits the full time fails with `StoreError::ReadOnly`,
  naming the process id the holder recorded in the file, and the
  instance runs in cache-read-only mode (`Store::is_read_only`): reads
  work as usual, and every later write tries the lock once and fails at
  once until one finds it free, which ends the mode. The operating
  system releases the file lock of a process that exits however it
  exits, so a lock whose recorded process is dead is free at once, and
  the next writer takes it, records its own process id, and runs.
  `Store::open_new` clears the reader slots of dead processes
  (`Env::clear_stale_readers`) before it opens the tables, and opens
  existing tables from a read transaction, so a peer's transaction never
  delays it. It creates missing tables only under the same bounded lock,
  and fails with `StoreError::ReadOnly` when a peer holds it for the
  whole wait. Opening the store and declaring a table version while a
  peer holds the lock leave the store read-only when the tables already
  exist in the format directory, regardless of the recorded format
  metadata.
- **Reader lifetime (REQ-9899)**. Shared and maintenance environments
  use `MDB_NOTLS`. Each read transaction releases its slot in `lock.mdb`
  when it ends, while the environment is still open. Worker threads can
  finish their thread-local cleanup after the last lease closes without
  touching the unmapped reader table.
- **Cross-process concurrency (REQ-9899)**: `Store::shared` enforces one
  open LMDB `Env` per canonical directory per process. `record_format`
  runs once under a per-directory guard, recording the store format and
  writer in advisory metadata. The same guard serializes explicit
  maintenance and transient opens for that directory. The registry mutex
  covers only access to initialized handles, so opening or inspecting
  one directory cannot hold up an unrelated directory. The format
  directory identifies the layout, and missing or differing format
  metadata never clears tables or other metadata. If a peer holds the
  write lock, the metadata update waits for a later opening. Corruption
  recovery uses the filesystem marker before LMDB opens. The
  process-local registry holds environments weakly through active leases
  (`StoreLease`, `ReaderLease`, `PublisherLease`) and retires an
  environment as soon as its last lease drops, closing LMDB before
  releasing its `RecoveryLease`. Across processes, LMDB allows
  non-blocking concurrent readers and serializes writers automatically,
  and each process adopts a map size another process set. A map that
  cannot double within the address space reports `MapFull`. `vlie lsp`
  and `vlie check` safely share the same store as either one grows it.

## Failure paths

| Condition                                      | Current behavior                                                                                                                                          |
| ---------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Store directory unavailable or LMDB open fails | `open_workspace_store_for_model_in` logs a warning and returns `None`; analysis runs cold without persistence.                                            |
| Bad checksum or invalid archive in a read      | Quarantines the store and returns a miss.                                                                                                                 |
| Bad checksum or invalid archive in a merge     | Quarantines the store, keeps the stored value and fails the write with `StoreError::Corrupt`.                                                             |
| A value can't be encoded or merged             | The transaction ends without a change, and the write returns the error.                                                                                   |
| Unix read guard catches a mapping fault        | Aborts the read via `sigsetjmp`, discards the result, and marks the environment corrupt without issuing a write into the damaged map.                     |
| Another build's table version                  | Treated as a miss; other build's entries remain untouched (up to 4 retained versions per table, REQ-1162).                                                |
| Different `STORE_FORMAT_VERSION`               | Opens a separate `format-<N>` directory beside the existing one.                                                                                          |
| LMDB `MapFull`                                 | Acquires exclusive `gate`, doubles `map_size`, and retries the write transaction.                                                                         |
| LMDB `MapResized`                              | Releases the shared `gate`, acquires the exclusive `gate`, adopts the persisted map size with `env.resize(0)`, and retries the read or write transaction. |
| Process killed mid-write                       | LMDB rolls back an uncommitted transaction; the reserved extent preserves the last committed state (REQ-9898).                                            |
| Data file short of its latest commit           | Immediately quarantines the store, including while a writer holds its lock; the next opening rebuilds it.                                                 |
| LMDB finds a page invalid                      | Quarantines the store and fails the opening, the read or the write that met it; the next opening rebuilds it.                                             |
| Peer holds the write lock past 2 seconds       | The write returns `StoreError::ReadOnly`; the instance runs read-only until a write finds the lock free (REQ-8634).                                       |
| Process holding the write lock died            | The operating system released its file lock, so the next write takes it at once (REQ-8635).                                                               |
