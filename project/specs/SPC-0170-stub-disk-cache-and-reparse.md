---
id: SPC-0170
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1155,
    REQ-1156,
    REQ-1157,
    REQ-1158,
    REQ-1160,
    REQ-1162,
    REQ-8250,
    REQ-8251,
    REQ-8252,
    REQ-8263,
    REQ-8624,
    REQ-8627,
    REQ-8628,
    REQ-8629,
    REQ-8632,
    REQ-8633,
    REQ-8634,
    REQ-8635,
  ]
---

# Library stub disk cache and incremental reparse

## Status

| Field                | Value                                                                                                                                                                                                                                                             |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | Implemented                                                                                                                                                                                                                                                       |
| Owning crates        | `vlie-runtime` (`fs.rs`), `vlie-library-index` (`disk_cache.rs`, `queries.rs`, `prefetch.rs`, `cache_writer.rs`, `symbol_cache.rs`), `vlie-store` (`lib.rs`, `lease.rs`, `registry.rs`), `vlie-syntax` (`parser/reparse.rs`), `vlie-parse-queries` (`queries.rs`) |

## Scope

This specification defines two startup and edit-latency optimizations:
persistent disk caching and background prefetching of library
`ClassStub`s and archive indexes in `vlie-library-index`/`vlie-store`,
and body-level incremental subtree reparsing in `vlie-parse-queries`.
General persistent workspace storage is specified in SPC-0175
(persistent store), parse query semantics are specified in SPC-0470, and
workspace warm-start benchmarking and CI gates are specified in
SPC-0830. Standalone file publication for project sync and cache files
is owned by `vlie-runtime::fs`.

## Boundary

### Library cache API (`vlie-library-index::disk_cache` and `vlie-library-index::prefetch`)

`default_cache_dir(Some(root))` places the LMDB stub cache under
`<root>/.vlie/cache/stubs`. Without a project root,
`vlie_core::user_cache_dir` uses an absolute `XDG_CACHE_HOME` when
supplied. Windows falls back to `LOCALAPPDATA`, then
`USERPROFILE/.cache`. Other platforms use `HOME/.cache`. Empty and
relative environment paths are ignored. The final fallback is
`std::env::temp_dir()`. Vlie appends `vlie/stubs` to the chosen user
cache base. `vlie_store::Store::shared` opens `<cache_dir>/format-3`
(`STORE_FORMAT_VERSION = 3`).

| Surface                                                                   | Owning module                    | Role                                                                                                                                                                                                                                                 |
| ------------------------------------------------------------------------- | -------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `read_class_stub_from_cache` / `write_class_stubs_with_leases`            | `vlie-library-index::disk_cache` | Reads and writes rkyv-archived `ClassStub` entries in `Table::Stubs` (`CACHE_FORMAT_VERSION = 96`). Reading a missing directory returns `Ok(None)` without creating it.                                                                              |
| `read_archive_index` / `write_archive_indexes_with_leases`                | `vlie-library-index::disk_cache` | Reads and writes rkyv-encoded `JarClassIndex` entries in `Table::DeclIndex` (`DECL_INDEX_FORMAT_VERSION = 59`).                                                                                                                                      |
| `read_jdk_module_descriptors` / `write_jdk_module_descriptors_with_lease` | `vlie-library-index::disk_cache` | Reads and writes rkyv-archived `Vec<ModuleDescriptor>` entries for one JDK archive in `Table::DeclIndex` (`DECL_INDEX_FORMAT_VERSION = 59`).                                                                                                         |
| `invalidate_stale_cache` / `clear_library_cache`                          | `vlie-library-index::disk_cache` | Drops stubs and archive indexes whose hash is absent from `valid_hashes` while keeping `jdk_modules:*` descriptors (REQ-1155), or clears the current store format under exclusive maintenance locks (SPC-0175).                                      |
| `prefetch_archives` / `Prefetch::replace`                                 | `vlie-library-index::prefetch`   | Warms archive class indexes in classpath order with up to four workers capped by `analysis_jobs`. Uses background admission on the shared scheduler or a dedicated I/O pool for standalone calls. Cancelable; replacements reuse workers (SPC-0740). |

Host-owned binary archive views bypass the filesystem content-keyed
process and persistent index/stub caches. Their immutable reader handle
is a Salsa input dependency and all decoding uses the shared archive and
class-file readers (`SPC-0740`).

### Incremental reparse API (`vlie-parse-queries::parser::reparse` and `vlie-parse-queries::queries`)

| Surface                 | Role                                                                                                                                                                                                                                                                      |
| ----------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `edit_open_document`    | Updates the token snapshot via `TokenCache::edit` and records `ReparseBase` (previous full and diet green trees, diagnostics, language, old text, edit range, inserted text, and updated `tokens` snapshot) on `SourceFile` before updating `content` and `content_hash`. |
| `incremental_reparse`   | Attempts body-scoped reparse and green-tree splicing for `ParseMode::Full` or `ParseMode::Diet`, returning `None` whenever equivalence to a fresh parse is not guaranteed (REQ-1157).                                                                                     |
| `full_cst` / `diet_cst` | Consult `file.reparse_base(db)` via `reparse_from_base`, over the tokens of `lexed`; fall back to whole-file parsing over `lexed` (`SPC-0470`, `SPC-0420`) on decline or mismatch.                                                                                        |

## Standalone file publication

The standalone project and sync files `.vlie/project.json`,
`.vlie/sync-run.json`, `.vlie/captured.json`,
`.vlie/sync-generation.json`, and the filtered Maven JARs under
`.vlie/unpacked/` are written through `vlie_core::fs::write_atomic`
(REQ-8627). The repository model template cache, its checkout-dependent
marker, the bundled Bazel aspect repository files, and the per-user
trust list use the same path.

The helper creates a unique temporary file in the target directory using
exclusive creation, writes the complete content through a buffered,
seekable writer, flushes it, synchronizes the file, and renames it over
the target. On Unix it attempts to synchronize the parent directory
after rename. A directory that cannot be opened for reading due to
permissions, or an operation rejected with `EINVAL` or `ENOTSUP`, is an
exception to directory synchronization. Other I/O errors are reported.
Concurrent writers publish whole files. An error before rename leaves
the target intact and removes the temporary file. A directory
synchronization error is reported after publication, when the
replacement is visible but its durability is uncertain.

## Behaviour

### Library stub cache

- **Storage tables and keys**:
- `Table::Stubs`: Stores one rkyv-encoded `ClassStub` per entry, keyed
  by `vlie_store::archive_key(&jar_hash, class_path)` — the archive's
  16-byte hash followed by its internal class entry path (such as
  `java/lang/String.class` or `/java.base/java/lang/String.class`). In
  `vlie-sync-dispatch::resolve::compute_jar_hash`, ZIP archives hash
  their central directory and other files hash their full bytes with
  `xxh3_128`. A JImage header identifies a whole-file digest even when
  its ending bytes resemble a ZIP footer. A ZIP64 locator identifies an
  archive whose entire file is hashed even when the legacy end record
  contains small sizes. Class directories hash each `.class` and direct
  `META-INF/services/<service>` descriptor's relative path and content
  hash, in sorted order.
- `Table::DeclIndex`: Stores one rkyv-encoded `JarClassIndex` per
  archive and release. A class entry stores its selected path. The
  lookup reads that entry through the archive reader's byte limit. The
  index is keyed by the archive's 16-byte content hash, the big-endian
  `--release` when set, `INDEX_SCHEMA_VERSION = 32` and the stub table's
  `CACHE_FORMAT_VERSION`.
- `Table::DeclIndex` also stores one rkyv-encoded `LibrarySymbolIndex`
  per archive, release and source set, under a key that follows the
  archive's hash with a symbol marker, the symbol layout version,
  `INDEX_SCHEMA_VERSION`, `CACHE_FORMAT_VERSION`, the release and the
  source set (`SPC-0270`). The cache writer queues it and commits every
  queued symbol index in one transaction, as it does the class indexes.
- `Table::DeclIndex` also stores one rkyv-encoded `ClassReferences` per
  archive, release and source set: the sorted hashes of the outside
  classes its class files name (`SPC-0740`). Its key is the symbol
  index's with a marker and a layout version of its own, and the cache
  writer commits it in the same transactions. A Kotlin class-presence
  `bool` is stored under its own marker and schema with the same
  content, release and source-set key components, and joins the same
  archive-value transaction.
- **Cold archives**: the memo records when a stub of each archive was
  last read or decoded. The daemon drops every stub of the archives that
  nothing has read for a given time to reclaim memory (`SPC-0755`). It
  locks every shard from the choice of the cold archives to their
  removal, so a read can't fall between the two. A read time lasts no
  longer than the archive's entries.
- **Daemon GC**: the process-wide decoded stub memo reports its entry
  count across both generations. Explicit daemon GC clears both
  generations under their shard locks, preserving in-flight decoder
  synchronization, and flushes pending persistent stub writes.
- **Lazy persistence and cross-process sharing**: `lookup_class_stub`
  checks the shared in-memory parsed stub memo, then `Table::Stubs` on
  miss of the per-database Salsa memo, parses raw `.class` bytes on
  cache miss, zeroes `read_notes.major`/`minor` for synthetic `ct.sym`
  entries, and queues the stub it parsed for the cache writer
  (REQ-8624). A symbol index build visits the archive's nameable classes
  (`library_class_name`) and takes each stub from the memo, then from
  `Table::Stubs`, and parses the class only when both miss. It puts the
  stubs it parses in the memo and queues none of them. The memo marks
  each stub it holds as stored or not, so the first lookup of a class
  whose unstored stub is still in the memo attempts to queue that stub
  without another parse. A refused write leaves the stub marked
  unstored, so a later lookup can enqueue it; after the memo evicts it,
  a lookup parses the class again. `.kotlin_builtins` classes are served
  directly from `JarClassIndex::builtin_stub`.
- **Archive-index two-layer cache and prefetch**: `jar_class_index` uses
  a process-global single-flight LRU memo of class index slots layered
  over `Table::DeclIndex`. The memo retains up to 1,024 slots and
  excludes active slots from eviction. Concurrent misses for the same
  archive block only on that archive's slot, while `prefetch_archives`
  warms high-priority archives (JDK, Kotlin stdlib) ahead of analysis
  workers and stops claiming archives once its handle is canceled or
  dropped. Class and index reads verify the scanned content identity
  before admitting a newly decoded result to these shared caches. A
  transient result for replacement bytes cannot be persisted under the
  old identity (SPC-0740).
- **Explicit maintenance and store leases**: `open_stub_cache` and
  `open_stub_cache_at` return an explicit `LibraryCacheLease` (wrapping
  a `vlie_store::StoreLease` with `LeaseKind::Session`) managed in
  `vlie-library-index::cache_lifecycle`. Query-time reads in
  `disk_cache` and `symbol_cache` upgrade the readiness registry into a
  short-lived `ReaderLease` without creating directories or writing to
  disk; once every session, prefetch, reader, and publisher lease drops,
  the environment closes and retires from the store registry and the
  readiness registry discards expired weak handles. `Prefetch::replace`
  upgrades an already-open library store in memory without synchronous
  disk I/O on the caller's thread (opening on a background worker thread
  when no lease is open yet) and drops the `LibraryCacheLease` once the
  last worker exits, unwinds, or the pool becomes idle or cancelled.
  `library_cache_status`, `clear_library_cache`, and
  `compact_library_cache` resolve the shared library directory and
  delegate to the persistent store (SPC-0175), running disk operations
  outside the readiness mutex and refusing replacement whenever any live
  lease or peer recovery lease remains.
- **Format versioning**: Each process registers `CACHE_FORMAT_VERSION`
  and `DECL_INDEX_FORMAT_VERSION` through `Store::use_table_version`.
  Keys are prefixed by their declared table version, so entries from
  older or newer builds read as misses without clearing each other
  (REQ-1156, REQ-1162). `Store` retains up to 4 recently used versions
  per table.
- **Checksums and crash safety**: Every `vlie-store` value is prefixed
  with an 8-byte `xxHash3-64` checksum. `vlie-store`'s checksum-verified
  copy path (`unframe_copy`) explicitly rejects truncated values shorter
  than the 8-byte checksum via `split_at_checked(8)` as well as checksum
  mismatches; either failure returns a miss, marks the store corrupt so
  subsequent reads in the process miss, and causes the next
  `Store::open_new` to clear and rebuild the store (REQ-8628). A read
  that loses mapped pages, at a cursor open as at a lookup, is discarded
  and marks the store corrupt the same way (REQ-8632; SPC-0175). LMDB
  commits write transactions atomically and serializes cross-process
  writers with its own lock (REQ-8250). A writer waits at most 2 seconds
  for the `writer.lock` file lock a peer holds before the store runs
  read-only, and the operating system frees the lock of a dead process,
  so it is never stale (REQ-8634, REQ-8635; SPC-0175). The language
  server starts watching the workspace folders before indexing walks
  them and replays the changes buffered during the walk once the scan is
  applied. When the buffer overflows, the server recovers all covered
  sources, configurations, and build inputs (REQ-8633; SPC-0266).
- **Persistence boundary**: Workspace item trees and search/declaration
  indexes persist in the workspace `vlie-store` environment (SPC-0175,
  REQ-8263 for `vlie check`). Parse trees (CSTs), HIR bodies,
  type-inference results, and the Salsa dependency graph are never
  written to disk.

### Subtree incremental reparse

```mermaid
flowchart LR
 E["edit_open_document (stores ReparseBase + tokens)"] --> Q["full_cst / diet_cst"]
 Q --> R{"reparse_from_base -> incremental_reparse"}
 R -->|"inside valid body & balanced"| S["Splice GreenNode + shift diagnostics (reuses cached tokens)"]
 R -->|"declined (None)"| F["Whole-file parse over lexed (full lex only if snapshot absent/invalid)"]
```

Every spliced tree and diagnostic list must be byte-for-byte and
error-for-error identical to a fresh parse of the same text (REQ-8081).
Subtree splicing exists because keystroke profiling measures it faster
than a full reparse. Nightly CI checks the 5 ms budget for the full and
diet trees on fixed 5,000-line Java and Kotlin files, using the minimum
of 200 timed edits per file and mode (SPC-0830).

1. **Base capture**: When an editor applies a single edit to an open
   document, `edit_open_document` snapshots the current `full_cst` and
   `diet_cst` trees and diagnostics, updates the `lexed` token snapshot
   via `TokenCache::edit` (`SPC-0420`), and stores the trees, language,
   edit span, and `tokens` (`TokenCacheSnapshot`) into
   `SourceFile::reparse_base` (with `Durability::LOW`) before updating
   `content`. Disk reloads and multi-edit batches clear `reparse_base`
   so the next lex and parse start fresh.
2. **Boundary selection (`find_reparse_boundary`)**: Walks upward from
   the token at `edit.range.start` to find the innermost reparse
   boundary whose `brace_interior` (strictly between its matched outer
   `{` and `}` tokens, excluding the braces themselves) contains
   `edit.range`. In a flat stub, a nested closing brace cannot serve as
   the outer closer.

- `ParseMode::Full`: `BLOCK` whose parent is `METHOD_DECL` or
  `CONSTRUCTOR_DECL` (Java); `KT_BLOCK` whose parent is `KT_FUN_DECL` or
  `KT_SECONDARY_CONSTRUCTOR` (Kotlin).
- `ParseMode::Diet`: `BLOCK_STUB` (elided bodies) or `KT_BLOCK` under
  `KT_FUN_DECL` that is, or is in, the body of an `inline` function (its
  block or the expression after its `=`), which the diet tree keeps in
  full, local functions included. The signature is not part of the body.
  The block of a named function expression outside every `inline` body
  is no boundary, because what is inside it is stubbed.

A declaration's body is parsed from the context of a new parser
(`Parser::enter_body_context`): a Java method, constructor or
initializer body, and a Kotlin function (anonymous ones included),
accessor, constructor or `init` block body. Recovery codes, the
enclosing class or interface body and the lambda restrictions of the
surroundings don't reach into it, so the body parses alone as it does in
place (REQ-9883).

1. **Delimiter balance and isolated parse (`parse_body`)**: Slices the
   edited body's tokens and body-relative Java lexer diagnostics from
   the edited text's `TokenSnapshot`, which every caller passes, and
   never lexes the body on its own: a comment, a text block or a string
   that runs into the body or out of it is seen as the token it is.
   Checks `delimiters_pair_within_body` on the old body's tokens and on
   the new ones (the first significant token is `{`, every `{`, `(`, `[`
   pairs cleanly, and the opening `{` closes only at the very last
   token), parses with the matching grammar entry (Java
   `statements::parse_body` in either mode, Kotlin `parse_block` or
   `diet_skip_block`), and verifies `p.at_end`, expected root
   `SyntaxKind`, exact byte length, and that the body node is still
   closed by its own `}` rather than recovery having skipped it. A Java
   member-body parse that stops at the following member’s access
   modifier or its annotation and modifier prefix leaves input
   unconsumed and triggers a whole-file parse.
2. **Splice and diagnostic merge**: Declines, so the whole file is
   parsed, when the height of the body tree and the nodes around the
   boundary come to more than `MAX_NATIVE_DEPTH`, because the nesting
   around a body takes the budgets that an isolated parse starts with
   unused. Otherwise calls `boundary.replace_with(body_green)` so
   unchanged subtrees share their `Arc` allocations, verifies total tree
   byte length matches the edited text length, keeps prior diagnostics
   before the body, shifts prior diagnostics after the body by `delta`,
   and inserts the body's new diagnostics shifted by `body_start`. A
   shift moves every position a diagnostic holds (`rebase_diagnostic`,
   shared with `SPC-0420`): its range, `reported_at`, `suppression_at`,
   and its replacement's range. An old error that starts on the body's
   `{` or before it inside the body node is the surrounding parser's, so
   it declines the splice.
3. **Backdating and trivia-edit invalidation**: `ParseResult` implements
   structural `PartialEq`/`Eq` over `GreenNode` and `errors`, so Salsa
   backdates whenever a reparse produces an identical tree and error
   list. Because the CST is lossless, a whitespace-only or comment-only
   edit inside a method or function body changes `full_cst` and
   `diet_cst`. `unversioned_item_tree` re-extracts the file's
   declarations and backdates `item_tree`, so declaration readers
   (`file_import_map`, `type_decl`, `resolution_diagnostics`,
   supertypes, override tables, `module_graph`) and all queries keyed by
   other workspace files stay memoized (`REQ-1158`). Body-level queries
   that directly read the current tree (`function_body`, `body_sites`)
   can re-execute, but their declaration-relative results backdate for
   unchanged bodies whose absolute offsets shifted. This also applies to
   a length-changing code edit confined to an earlier body when the
   declarations remain equal. The acyclic, cyclic, and completing
   inference queries and `body_hints` remain memoized for the unchanged
   bodies. `type_diagnostics` and `inlay_hints` add the current body
   base to relative diagnostic ranges and hint offsets. Navigation
   projects the source map against the same current base. Related
   diagnostic locations retain their own file anchors. Flow diagnostics
   and body uses can re-execute as those still carry file positions.

### Asynchronous stub cache writer

The background cache writer admits at most 4,096 pending writes and
commits batches of at most 1,024 messages: class stubs, archive indexes,
symbol indexes, class references, Kotlin class-presence facts, and JDK
module descriptors. A full queue refuses further cache writes without
waiting for the store; their decoded values remain usable.

Every queued message carries a mandatory `PublisherLease` acquired from
the open library store before the artifact is decoded. Every message for
an archive also carries the archive's location identity. When no open
store or tracked publisher lease is available, the producer skips
queueing rather than admitting an unleased write. The writer groups the
stubs, the archive indexes, and the archive values of a batch by open
store instance and commits each group in its own transaction through
`publish_with_leases`. The transaction checks
`Writer::archive_publishable`, which rejects both retired hashes and
stale snapshots whose `archive:<location>` entry has moved on to other
content, and prunes eligible retirement markers. The writer drops all
leases on completion or error. It serializes the shared JDK module
descriptor slice directly in the vector layout used by the reader.

A flush waits until the accepted write count it captured has been
processed, without adding a message to the queue. `flush_stub_cache`
waits up to two seconds and `drain_stub_cache` waits without a deadline.
The checker calls the former after analysis and the server calls it at
exit.

## Failure paths

`incremental_reparse` returns `None` and falls back to a full file parse
whenever equivalence to a fresh parse is uncertain (REQ-1157):

| Case                                                                                   | Mechanism                                                                                                                                                                         |
| -------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Edit touches `{` / `}` or sits outside any method/constructor/function body            | `find_reparse_boundary` / `brace_interior` returns `None` (signature edits, imports, and class-body member edits always fall back to a full parse).                               |
| Unbalanced `{`, `(`, or `[` in the old or edited body, or a premature `}`              | `delimiters_pair_within_body` returns `false`.                                                                                                                                    |
| Subtree parser leaves trailing tokens or wrong root `SyntaxKind` / byte length         | `parse_body` returns `None`.                                                                                                                                                      |
| Recovery in the new body skips the body's own `}`                                      | `brace_interior` of the parsed body is `None`, so `parse_body` returns `None`.                                                                                                    |
| A token crosses an end of the edited body                                              | `body_tokens` returns `None`.                                                                                                                                                     |
| The body reaches the recursion budget with the enclosing nodes counted in              | `parse_body` reports `JInternalLimit` or `KInternalLimit`, or the budget is spent before it starts.                                                                               |
| As many errors as the parser reports, before or after the edit                         | `incremental_reparse` compares both counts with `MAX_ERRORS_PER_FILE`.                                                                                                            |
| An error stands on both sides of the body’s end, on its `{`, or javac reports it there | `place_of` returns `None`.                                                                                                                                                        |
| `ReparseBase` does not match the current `SourceFile` content or language              | `reparse_from_base` language or prefix/infix/suffix check returns `None`.                                                                                                         |
| Stub cache I/O, encoding, or checksum error                                            | Logged at `debug` level; `lookup_class_stub` falls through to parsing `.class` bytes from the archive and `Store` marks corrupt environments for rebuild on next open (REQ-8628). |
