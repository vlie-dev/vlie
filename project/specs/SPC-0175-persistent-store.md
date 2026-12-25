---
id: SPC-0175
artifact: spec
status: live
revised: 2026-12-25
states:
  [
    REQ-1162,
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

| Field                | Value                                                                                                                                                                                                                                                                                                   |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | Implemented                                                                                                                                                                                                                                                                                             |
| Owning crate         | `vlie-store` (`lib.rs`, `lock.rs`, `retention.rs`, `writer.rs`, `table.rs`, `rkyv_with.rs`, `sys.rs`, `fault.c`)                                                                                                                                                                                        |
| Related crates       | `vlie-def` (`persist.rs`, `persist/workspace.rs`), `vlie-project` (`cache_identity.rs`), `vlie-service` (`lib.rs`, `word_filter.rs`, `text_search.rs`, `workspace_symbols.rs`, `declarations.rs`, `subtype_edges.rs`, `usages.rs`), `vlie-stubs` (`disk_cache.rs`), `vlie-analysis` (`driver/costs.rs`) |

## Scope

This specification defines Vlie's persistent LMDB store (`vlie-store`)
and the per-file index persistence layer (`vlie-def::persist`): database
layout, framing and checksums, multi-version key prefixing, crash
atomicity, cross-process concurrency, and validated in-place reads of
archived values. The Salsa dependency graph, CSTs, HIR bodies, and
inference results are never persisted. Library stub cache eviction and
archive prefetching are specified in SPC-0170.

## Boundary

### Environments

Vlie opens two LMDB environments through `vlie_store::Store::shared`
(`heed` 0.23.1, `INITIAL_MAP_SIZE = 1 GiB`, dynamically doubled on
`MapFull`), each placed in a `format-1` (`STORE_FORMAT_VERSION = 1`)
subdirectory. LMDB (`heed`) is selected over `redb` (which copies values
onto the heap on read) and SQLite (page-cache overhead), providing
memory-mapped reads and non-blocking cross-process readers.

| Environment          | Directory                                                                                             | Purpose                                                                                                                                          |
| -------------------- | ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Workspace store      | `$XDG_CACHE_HOME/vlie/index/<project-key>-<salt>/format-1` (`vlie_def::persist::workspace_store_dir`) | Per-file workspace indexes shared by `vlie check` and `vlie lsp`.                                                                                |
| Shared library store | `$XDG_CACHE_HOME/vlie/stubs/format-1` (`vlie_stubs::disk_cache::default_cache_dir(None)`)             | Library `ClassStub`s, archive `JarClassIndex`es, archive `LibrarySymbolIndex`es, and JDK module descriptors shared across workspaces (SPC-0170). |

Each store format has its own environment and its own recovery and
writer locks. Two builds using different formats can retain and update
their workspace indexes concurrently (REQ-0772).

The workspace key is the xxHash3-64 digest of the canonical project
root. The salt is an xxHash3-64 digest of the project-model fingerprint,
selected JDK feature and release-file digests (including explicit
compilation JDKs), Kotlin standard-library content digest, and
configured target versions. Both hashes use 16 hexadecimal digits. The
model fingerprint includes the synced model when present, as well as
convention detection with normalized module paths and order. It excludes
the sync timestamp, build-file freshness digests, and failed-build
reports. Source discovery captures this fingerprint and passes it to the
CLI, benchmark, and LSP store open. Both environments use the platform
user cache directory fallback when `XDG_CACHE_HOME` is unset.

Each project retains four salted workspace stores, ordered by the last
successful opening, recorded by a monotonically increasing sequence.
Opening and retention serialize through a project lock in the cache
directory. A peer waits at most two seconds to acquire the lock, then
proceeds without the store. Pruning skips any directory whose format has
an open recovery lease, allowing temporary excess while stores are held
open. The process-local shared-store registry keeps opened environments
live for the process lifetime. The project-local `.vlie/cache/index` is
ignored. A successful open removes recognized unused LMDB format
directories and the empty index directory. Redirected paths, open
formats and unrelated files are preserved. No entries are copied.

`vlie doctor` reports both environment directories and the sum of
regular-file sizes without opening LMDB. It skips nested symbolic links
and reports zero bytes for an environment directory that does not exist.

### Tables (`vlie_store::Table`)

Every environment opens `meta` plus eleven named LMDB databases
(`Table::ALL`). Values are prefixed with an 8-byte `xxHash3-64` checksum
and, except the `body_cost` table's raw integers, serialized with
`rkyv`:

| Table (`Table` variant)                | Key format                                                                                                                                                                                                                                                    | Value                                                                                                                                                                                                                                                                                                                                              | Populated by                                                                        |
| -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `meta`                                 | `format`, `writer`, `used:<table>:<ver>`, archive registry                                                                                                                                                                                                    | Format, writer, version timestamps and archive ownership and retirement                                                                                                                                                                                                                                                                            | `vlie-store`                                                                        |
| `item_tree` (`ItemTree`)               | `<ver:4><path>\0<content_hash:16>` (`file_key`)                                                                                                                                                                                                               | `ItemTree` (`FORMAT_VERSION = 21`)                                                                                                                                                                                                                                                                                                                 | `vlie-def::persist::ItemTreeIndex` (`content_indexes`)                              |
| `word_index` (`WordIndex`)             | `file_key`                                                                                                                                                                                                                                                    | Per-file identifier `WordFilter`                                                                                                                                                                                                                                                                                                                   | `vlie-service::word_filter::WordFilterIndex` (`content_indexes`)                    |
| `trigrams` (`Trigrams`)                | `file_key`                                                                                                                                                                                                                                                    | Per-file trigram set for text search                                                                                                                                                                                                                                                                                                               | `vlie-service::text_search::TrigramIndex` (`content_indexes`)                       |
| `symbols` (`Symbols`)                  | `file_key`                                                                                                                                                                                                                                                    | Per-file outline `FileSymbols`                                                                                                                                                                                                                                                                                                                     | `vlie-service::workspace_symbols::OutlineIndex` (`content_indexes`)                 |
| `declaration_hash` (`DeclarationHash`) | `file_key`                                                                                                                                                                                                                                                    | Per-file `DeclarationHash` for the declaration fingerprints                                                                                                                                                                                                                                                                                        | `vlie-service::declarations::DeclarationHashIndex` (`content_indexes`)              |
| `subtype_edges` (`SubtypeEdges`)       | `file_key`                                                                                                                                                                                                                                                    | Per-file `SubtypeEdges`: each declared type's stable binary name with the supertypes it spells, Kotlin type aliases included, and the hashed names that link the file to other files (`SPC-0270`), version 1                                                                                                                                       | `vlie-service::subtype_edges::SubtypeEdgesIndex` (`content_indexes`)                |
| `usage` (`Usage`)                      | `file_key`                                                                                                                                                                                                                                                    | Per-file `FileUsages` (`stamp` + resolved symbol usages with receiver/expected context; `NEEDS_CURRENT_CHECK = true`, checked against the closure or workspace fingerprint the stamp names, `SPC-0270`)                                                                                                                                            | `vlie-service::usages::UsageIndex` (`workspace_indexes`, LSP background collection) |
| `stubs` (`Stubs`)                      | `<ver:4><jar_hash:16><class_path>` (`archive_key`)                                                                                                                                                                                                            | `ClassStub` (`CACHE_FORMAT_VERSION = 64`)                                                                                                                                                                                                                                                                                                          | `vlie-stubs::disk_cache`                                                            |
| `decl_index` (`DeclIndex`)             | `<ver:4><jar_hash:16>[release:2]<schema:4><stub_format:4>`; symbol index `<ver:4><jar_hash:16>symbols\0<symbol_schema:4><schema:4><stub_format:4><release flag and 2>[<source_set flag>source_set]`; Kotlin class flag `<ver:4><jar_hash:16>kotlin classes\0` | `JarClassIndex` including embedded Kotlin stubs, version 58; `LibrarySymbolIndex` (`LIBRARY_SYMBOL_SCHEMA_VERSION = 3`) under the symbol key (`SPC-0270`); `ClassReferences` (`CLASS_REFERENCES_SCHEMA_VERSION = 1`) under the same key with the marker `classref` (`SPC-0740`); whether the archive has a class with Kotlin metadata (`SPC-0740`) | `vlie-stubs::disk_cache`                                                            |
| `type_index` (`TypeIndex`)             | `file_key`                                                                                                                                                                                                                                                    | `FileTypes` with package, top-level class names and optional Kotlin facade, version 1                                                                                                                                                                                                                                                              | `vlie-def::persist::TypeIndexPersist`                                               |
| `body_cost` (`BodyCost`)               | `<ver:4><kind:1><content_hash:16>`                                                                                                                                                                                                                            | Little-endian `u64` nanoseconds of measured inference wall time: a body's, or a file's bodies plus its collection (`COST_FORMAT_VERSION = 1`), written by `vlie_analysis::StoreCosts`                                                                                                                                                              | `vlie-analysis::StoreCosts`                                                         |

## Behaviour

### Lazy loading and persistence lifecycle (`vlie-def::persist`)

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
  which opens `Store::shared_retained` and registers each index's
  version via `Store::use_table_version`. If the store cannot be opened,
  the warning is logged and analysis proceeds cold.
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
  path, compilation and hash before assigning each matching file a
  `Persisted { content_hash, tables_mask, reader }` handle on its
  `SourceFile` Salsa input. Persisted per-file payloads enter Salsa
  exclusively as an input (`SourceFile::persisted`, REQ-1041), never as
  query results; library archive inputs use `Durability::HIGH` while
  workspace files use lower durability so workspace edits never
  revalidate library-only queries.
- **Mapped reads** use unaligned `rkyv` archives because LMDB places
  values after variable-length keys. `with_archived` reads both the
  persisted handle and current content hash as Salsa dependencies. It
  requires a known matching hash and the table bit. `Store::access` and
  `with_archived` validate the mapped bytes with `bytecheck`, including
  range ordering. Their callbacks finish before the read transaction
  ends. Only owned names and coordinates cross into Salsa constructors.
  `stored` and `Store::get` deserialize on demand for callers that
  require owned values, and `stored` adopts the current file ID.
- **Batched atomic write-back (`persist`)**: After probing the current
  keys with `present_masks`, `persist` encodes only missing or
  non-current entries (checking `I::is_current` when
  `NEEDS_CURRENT_CHECK` is true) in batches of `BATCH_FILES = 512`. Each
  batch commits in one atomic LMDB write transaction, removing prior
  versions of each written file via `Writer::delete_prefix` before
  inserting the new `(path, content_hash)` key (REQ-9909).
- **Table coverage** differs by caller. `vlie check` reads and writes
  item trees and type names. The benchmark writes all seven content
  indexes. The language server loads all eight indexes and refreshes
  changed or invalid persisted handles after background usage
  collection. Collection and shutdown both write missing content indexes
  for saved files and missing or stale usage lists for saved open
  document views. They skip overlays whose content differs from disk.
  Word filters use version 3. Trigram and outline entries use version 2.
  Declaration hash entries use version 4. Subtype edges use version 1.
  Usage lists use version 16. When a compilation is present, a leading
  NUL, the decimal byte lengths of the module and compilation names
  separated and terminated by colons, and the two names precede the
  path. This separates compilation views of a shared source and prevents
  aliases with plain path keys. A list is reusable while its stamp
  holds: the fingerprint of the declarations its file reaches, or for a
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
indexes and records `retired:<digest>`. Writers check that marker inside
the transaction that publishes a stub or index. Registering the digest
again clears its marker. This lets standalone archive lookups cache
unregistered content while preventing delayed writes from undoing
eviction.

- **Database rebuilds between waves (REQ-9897).** Before the first
  rebuild, `collect_with_timings_sweeping` calls `carry_item_trees` for
  every indexed file. With a workspace store, it persists missing trees
  and reloads the handles. Without a store, after a write failure or
  when the reload is incomplete, a shared `MemoryReader` supplies the
  remaining serialized item trees by path and content hash through the
  same `Persisted` input. It serves only `ItemTreeIndex`. The batch has
  fixed file contents, so `rebuild_into` can copy these handles on every
  rebuild without extracting declarations again.

### Format versioning and multi-build sharing

- **Store-level format (`STORE_FORMAT_VERSION`)**: Every environment
  lives under `<dir>/format-<N>`, so an incompatible store-layout change
  opens a parallel directory without disturbing older builds.
- **Table-level format (`Store::use_table_version`)**: Each process must
  call `Store::use_table_version(table, version)` once per table before
  any read or write on that table, registering a `u32` format version.
  For workspace tables,
  `vlie-def::persist::build_version(I::FORMAT_VERSION)` hashes
  `I::FORMAT_VERSION` together with the running binary's size and
  modification time so any rebuild automatically gets a distinct key
  namespace.
- **Online compaction**: daemon GC clears stale reader slots, applies
  the version-retention policy to every table of each open store, and
  synchronizes the environments. LMDB reuses the released pages in the
  existing mapping, preserving the file identity for concurrent
  processes. Maintenance attempts every open store and reports all
  failures.
- **Version prefixing and retention**: Every read, write, `delete`,
  `delete_prefix`, `retain`, and `clear` prefixes keys with the table's
  4-byte big-endian version (`Writer::retain` strips the 4-byte version
  prefix before passing keys to the caller predicate). Entries written
  by another version are invisible (treated as misses) and left
  untouched, so multiple Vlie builds safely share one store (REQ-1162).
  `use_table_version` timestamps each declared version in `meta`
  (`used:<table>:<ver>`) and retains the 4 most recently declared
  versions (`RETAINED_VERSIONS = 4`), pruning entries of older versions.
  A shared store therefore holds up to four versions of each table, plus
  4 bytes per key.

### Atomicity, checksums, and concurrency

- **Crash atomicity (REQ-9898)**: Every `Store::write` runs inside an
  LMDB `RwTxn` and commits atomically; a process killed mid-write leaves
  the last committed state intact.
- **Integrity checks** cover each payload with a little-endian
  xxHash3-64 checksum before structural validation. Failure sets the
  process corruption flag and writes `format-1/corrupt` without entering
  LMDB. Reads then miss and writes fail. Each process holds a shared
  lock on `recovery.lock`. The next open takes an exclusive lock to
  discard the marked data and lock files before reopening. If a peer
  still holds a shared lock, analysis proceeds without the store.
- **Opening damaged files** (`REQ-8628`, `REQ-8632`). If LMDB rejects
  the header with `Invalid` or `Corrupted`, the opener writes the same
  marker and returns the error. It checks the mapping before retaining
  the environment for the process lifetime. A failed extent check marks
  the store and releases the environment, so the same process can retry
  recovery.
- **Unix mapping faults** (REQ-8632). The store checks the latest
  committed extent against the length of `data.mdb` before transactions,
  after read callbacks, before commit and before resizing. A C probe
  touches each value page before checksum validation. Its thread-local
  `sigsetjmp` target covers only the probed bytes. Linux and macOS also
  identify the LMDB mapping by device, inode and size at open and after
  resizing. For a fault inside that range during a transaction, the
  handler substitutes a zero page and records the fault. The transaction
  discards the result and marks the store corrupt. Neither path jumps
  across Rust destructors or LMDB locks. Other faults pass to the
  preceding handler. Without a known mapping range, only the C probe
  catches faults. Non-Unix builds use extent, checksum and archive
  checks.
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
  write waits at most 2 seconds (`WRITE_LOCK_TIMEOUT`) for a peer's
  lock. The wait is fair: a writer first takes `<store>/turnstile.lock`,
  polls for the write lock while it holds it, and releases it once it
  has the write lock, so a peer that just released the write lock queues
  behind the writers already waiting. A write that waits the full time
  fails with `StoreError::ReadOnly`, naming the process id the holder
  recorded in the file, and the instance runs in cache-read-only mode
  (`Store::is_read_only`): reads work as usual, and every later write
  tries the lock once and fails at once until one finds it free, which
  ends the mode. The operating system releases the file lock of a
  process that exits however it exits, so a lock whose recorded process
  is dead is free at once, and the next writer takes it, records its own
  process id, and runs. `Store::open_new` clears the reader slots of
  dead processes (`Env::clear_stale_readers`) before it opens the
  tables, and opens existing tables from a read transaction, so a peer's
  transaction never delays it. It creates missing tables only under the
  same bounded lock, and fails with `StoreError::ReadOnly` when a peer
  holds it for the whole wait. Opening the store and declaring a table
  version while a peer holds the lock leave the store read-only instead
  of failing, when the store is already in the current format.
- **Cross-process concurrency (REQ-9899)**: `Store::shared` enforces one
  open LMDB `Env` per canonical directory per process. `validate_format`
  runs once under the registry mutex. It clears the tables only if the
  stored format is missing or differs from the expected format.
  Corruption recovery uses the filesystem marker before LMDB opens. A
  long-lived process keeps its environment and declared table versions
  until restart. Across processes, LMDB allows non-blocking concurrent
  readers and serializes writers automatically, and each process adopts
  a map size another process set, so `vlie lsp` and `vlie check` safely
  share the same store however either one grows it.

## Failure paths

| Condition                                      | Current behavior                                                                                                                                          |
| ---------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Store directory unavailable or LMDB open fails | `open_workspace_store_for_model_in` logs a warning and returns `None`; analysis runs cold without persistence.                                            |
| Bad checksum or invalid archive                | Quarantines the store and returns a miss.                                                                                                                 |
| Unix guard encounters `SIGBUS`                 | Marks the environment corrupt without issuing a write into the damaged map.                                                                               |
| Another build's table version                  | Treated as a miss; other build's entries remain untouched (up to 4 retained versions per table, REQ-1162).                                                |
| Different `STORE_FORMAT_VERSION`               | Opens a separate `format-<N>` directory beside the existing one.                                                                                          |
| LMDB `MapFull`                                 | Acquires exclusive `gate`, doubles `map_size`, and retries the write transaction.                                                                         |
| LMDB `MapResized`                              | Releases the shared `gate`, acquires the exclusive `gate`, adopts the persisted map size with `env.resize(0)`, and retries the read or write transaction. |
| Process killed mid-write                       | LMDB rolls back uncommitted transaction; last committed state survives (REQ-9898).                                                                        |
| Peer holds the write lock past 2 seconds       | The write returns `StoreError::ReadOnly`; the instance runs read-only until a write finds the lock free (REQ-8634).                                       |
| Process holding the write lock died            | The operating system released its file lock, so the next write takes it at once (REQ-8635).                                                               |
