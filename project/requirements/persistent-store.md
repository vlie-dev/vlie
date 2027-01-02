---
artifact: requirements
topic: persistent-store
revised: 2026-12-30
---

# Persistent Store requirements

## REQ-1155

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-library-index/src/cache_writer.rs,
  crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_cache_coverage.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/classpath.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_classpath_cache.rs]

When a JAR's content hash changes, the cache MUST remove the old hash's
class stubs and archive indexes unless another registered path still
uses that content.

## REQ-1156

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the stub cache format version changes, the stub cache MUST treat
every entry written under an older version as invalid.

## REQ-1157

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an edit crosses a declaration or block boundary, changes delimiter
balance outside the candidate node, yields different boundary tokens, or
changes the error count around the splice boundary, incremental reparse
MUST fall back to a full reparse.

## REQ-1158

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/invalidation.rs,
  tests/diagnostics/java/08-type-compatibility/TypeMismatch_thrown_value_on_the_next_line_shifted_body.java,
  tests/diagnostics/kotlin/08-type-compatibility/TypeMismatch_incompatible-initializer_shifted-body.kt]

An edit that changes only trivia, whitespace or comments, MUST NOT
invalidate the reparsed tree's downstream queries. Whitespace, comment,
and code edits confined to an earlier body MUST preserve the inference
and hint memos of a later unchanged body when the declaration model is
unchanged and the edit only moves that body's source positions. Its
relative HIR and sites MUST backdate, and its file diagnostics, hints,
and navigation ranges MUST reflect its current position.

## REQ-1160

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: static
- tests: [tests/crates/vlie-workspace-tests/tests/it/lazy_text.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/text_source.rs,
  tests/crates/vlie-salsa-tests/tests/it/text_source.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs]

The warm-start VFS snapshot MUST NOT store Salsa query results; it
stores file identity and content hashes, and source text is re-read and
verified by hash.

## REQ-1162

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: SPC-0175
- tests:
  [tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs,
  tests/crates/vlie-store-tests/tests/it/processes.rs]

When two Vlie builds whose value formats differ open the same store,
such as the shared stub cache or a project's index store, neither build
MUST clear, overwrite or read the other's entries. A malformed version
declaration MUST fail integrity validation before it can erase entries.

## REQ-8620

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: SPC-0175
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/workspace_store_identity.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/workspace_store.rs,
  tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs]

The CLI SHOULD offer `cache status` (location, size, file count, last
compaction, staleness), `cache clear`, `cache rebuild`, and
`cache compact` subcommands, each with parseable `--json` output.

## REQ-8621

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

`cache clear` MUST ask the user to confirm before deleting cache files
unless `--force` is given.

## REQ-8622

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: SPC-0175
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/workspace_store_identity.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/workspace_store.rs,
  tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs]

When the cache directory does not exist or is locked, a cache subcommand
MUST print a clear message rather than fail with an internal error.

## REQ-8623

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/frontend/vlie-binary-archives/src/jdk.rs,
  tests/crates/vlie-binary-library-tests/tests/it/binary_archives_coverage.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jdk_discovery.rs,
  tests/crates/vlie-binary-library-tests/tests/it/macos_jdk_discovery.rs]

The stub layer MUST find the active JDK without manual configuration,
from `JAVA_HOME`, common install paths, or the `java` launcher on
`PATH`, without starting a JVM.

## REQ-8624

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/frontend/vlie-library-index/src/disk_cache.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_directory_indexes.rs,
  crates/frontend/vlie-library-index/src/queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/library_index_queries.rs,
  tests/crates/vlie-binary-library-tests/tests/it/jar_integration.rs]

The parsed stub of each class that a lookup requests MUST persist in a
disk cache keyed by content hash that survives process restarts. A stub
parsed only to build an archive's symbol index MUST NOT be written to
that cache until a lookup requests its class.

## REQ-8627

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/fs.rs,
  tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs,
  tests/crates/vlie-project-tests/tests/it/project_trust_canonicalization.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/trust.rs,
  tests/crates/vlie-project-tests/tests/it/maven_public/contracts/unpacked.rs,
  tests/crates/vlie-project-tests/tests/it/gradle_public/contracts/generation_tests.rs]

Cache files MUST be written atomically on every platform, through
write-to-temp, fsync, and rename, with a parent-directory fsync on
Linux.

## REQ-8628

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  tests/crates/vlie-store-tests/tests/it/archived_coordinates.rs,
  tests/crates/vlie-store-tests/tests/it/processes.rs]

A cache file with a bad checksum, truncated content, or a structurally
invalid or undecodable archive MUST be detected and not used.

## REQ-8629

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

On warm start, a file whose modification time and size match the VFS
snapshot SHOULD be treated as unchanged, with its content hash verified
only on a mismatch.

## REQ-8632

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-store-tests/tests/it/processes.rs,
  crates/base/vlie-store/src/sys.rs]

When reading the memory-mapped cache faults, the server MUST mark the
cache corrupt rather than crash.

## REQ-8633

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-lsp-disk-changes-tests/tests/it/replay.rs,
  tests/crates/vlie-lsp-disk-changes-tests/tests/it/rescan.rs,
  tests/crates/vlie-lsp-protocol-tests/tests/it/uri_mapper.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/watch.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/session_watch.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/registration.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/native.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs]

Warm start MUST start the file system watcher before walking for new
files, and process the events accumulated during the walk. When events
are lost, it MUST recover source membership and reread covered build and
configuration inputs, including inputs outside workspace roots.

## REQ-8634

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/base/vlie-store/src/lock.rs,
  tests/crates/vlie-store-tests/tests/it/processes.rs]

When an instance cannot acquire the cache lock within 2 seconds, it MUST
run in cache-read-only mode.

## REQ-8635

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-store-tests/tests/it/processes.rs]

When the process recorded in the cache lock file is no longer alive, the
lock MUST be treated as stale.

## REQ-9895

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-lsp-execution-tests/tests/it/reruns.rs,
  tests/crates/vlie-lsp-scheduling-tests/tests/it/revisions.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/executor_reruns.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server_teardown.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs,
  crates/frontend/vlie-declaration-resolution/src/import_map.rs,
  tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs]

When the server or `vlie check` starts on a workspace it has indexed
before, it MUST NOT parse or lower again any source file whose content
hash matches the persisted state.

Parsing and lowering every file again is the whole of the index cost, so
a hot start has to pay it only for the files that changed.

## REQ-9896

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs]

The item tree, the declaration index, the word index and the workspace
type index of every workspace file MUST persist across restarts.

This includes sources created or renamed during the session. Opening a
workspace through a symbolic link and reopening it through its canonical
path identify the same files.

## REQ-9897

- class: non-functional
- status: approved
- revised: 2026-12-30
- verification: evaluation
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs,
  tests/crates/vlie-inference-tests/tests/restored/supertypes.rs,
  tests/crates/vlie-lsp-execution-tests/tests/it/resuming.rs,
  tests/crates/vlie-lsp-execution-tests/tests/it/start.rs,
  tests/crates/vlie-lsp-memory-tests/tests/it/capacities.rs,
  tests/crates/vlie-lsp-memory-tests/tests/it/idle.rs,
  tests/crates/vlie-lsp-memory-tests/tests/it/mapped_pages.rs,
  tests/crates/vlie-lsp-scheduling-tests/tests/it/priority.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/executor.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/idle.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/delivery_batch_tests.rs,
  tests/crates/vlie-lsp-usage-collection-tests/tests/it/turns.rs,
  tests/crates/vlied-tests/tests/it/check_core_contract.rs,
  tests/crates/vlied-tests/tests/it/check_rebuild_contract.rs,
  tests/crates/vlied-tests/tests/it/check_engine.rs,
  tests/crates/vlied-tests/tests/it/check_fix_rebuild_contract.rs,
  tests/crates/vlied-tests/tests/it/check_fix_engine.rs,
  tests/crates/vlied-tests/tests/it/load_scope_contract.rs,
  tests/crates/vlied-tests/tests/it/waves_engine.rs,
  tests/crates/vlied-tests/tests/it/waves_worker_contract.rs]

The memory the server holds for files that aren't open MUST stay within
a configured limit whatever the workspace size, with persisted data read
from disk when needed.

Batch checks MUST release transient syntax trees between waves during
both initial declaration indexing and file analysis. They MUST bound
retained analysis state without re-extracting declarations or changing
diagnostics. Every read MUST use an input handle from the active
database, including reporting after a rebuild. Compilations with
equivalent library hierarchies MUST share supertype walks while
preserving release-specific and workspace-dependent results.

A shared supertype walk MUST preserve nested class-file references when
compilations select the same hierarchy copies but differ in their other
dependencies.

## REQ-9898

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-store-tests/tests/it/processes.rs]

When the process is killed at any point while it writes persisted state,
the next start MUST read the state as it stood after the last completed
write.

A half-written index read as valid gives wrong answers for the rest of
the session, and the user can't see the cause.

## REQ-9899

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs,
  tests/crates/vlie-store-tests/tests/it/store_behavior.rs,
  tests/crates/vlie-store-tests/tests/it/processes.rs,
  tests/crates/vlie-tests/tests/it/lsp_process.rs]

Two processes that use the persisted state of one workspace at the same
time, such as an editor's server and a `vlie check` run, MUST both get
correct results and leave the state readable. Open and explicit
maintenance operations on unrelated directories MUST be independent.

## REQ-9909

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/usages_contention.rs,
  tests/crates/vlie-lsp-usage-collection-tests/tests/it/write_back.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_index_lifecycle.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/persist.rs]

When a workspace file changes, the process MUST rewrite only the
persisted entries derived from the changed file, before it exits.

Rewriting the whole store on each change would make a save cost in
proportion to the workspace size.
