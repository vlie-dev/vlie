---
artifact: requirements
topic: vfs
revised: 2026-12-31
---

# VFS requirements

## REQ-1085

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/filesystem.rs,
  tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-disk-changes-tests/tests/it/replay.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_rescan.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace_replay.rs,
  tests/crates/vlie-runtime-tests/tests/it/windows_filesystem.rs,
  tests/crates/vlie-vfs-tests/tests/confined_reader.rs,
  tests/crates/vlie-vfs-tests/tests/it/pipeline_ordering.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlied-tests/tests/confined_commands.rs]

While a file has an editor overlay, the VFS MUST ignore disk events for
the overlaid file. An overlay edit for an unregistered identity MUST
leave the VFS unchanged.

## REQ-1086

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/file_identity.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_identity_namespace_contract.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs]

Every byte of an interned source file MUST appear in exactly one VFS
entry.

## REQ-1087

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-vfs-tests/tests/it/public_api/canonical_path.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs]

Two paths that canonicalize to the same file, including two symlinks to
one file, MUST map to one `FileId`.

## REQ-1088

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/pipeline_ordering.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/channel.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/pipeline.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_channel_contract.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs]

The change pipeline MUST apply editor overlay events immediately,
without debouncing.

## REQ-1089

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace_replay.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/exclusion.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/reader.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/overlay.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_reader_limits.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_source_walk.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs]

The VFS MUST NOT intern files under VCS directories, build outputs,
dependency caches, or `.vlie/cache`, or files above the configured size
limit, including when a file grows during its read. Directory exclusions
MUST match complete path components.

## REQ-1090

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-session-tests/tests/it/workspace_replay.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/exclusion.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs]

The VFS MUST NOT intern a file excluded by `.gitignore`, `.vlieignore`,
or a configured exclusion glob.

## REQ-1091

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/public_api/encoding.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_encoding_contract.rs,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_iso_8859_1_maps_every_byte.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_iso_8859_3_unmapped_byte.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_shift_jis_invalid_lead_trail.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_utf16_odd_trailing_byte.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_utf16_bom_clean.java,
  tests/diagnostics/java/00-lexical/IllegalCharForEncoding_utf16_no_bom_clean.java]

When converting a Latin-1, UTF-16, or Shift-JIS file to UTF-8 needs
replacement characters, the VFS MUST emit a diagnostic.

## REQ-1092

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/public_api/encoding.rs]

The VFS MUST skip a file whose first 8 KiB contain a NUL byte.

## REQ-1093

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/public_api/encoding.rs]

The VFS MUST strip a UTF-8 byte order mark before the content reaches
the lexer.

## REQ-1094

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/disk_sync.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs,
  tests/crates/vlie-vfs-tests/tests/it/pipeline_ordering.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs]

A disk event whose content hash and authoritative undecodable-byte
record equal the stored content MUST NOT bump a Salsa revision. The
application of a staged batch MUST use its staged reads.

## REQ-1095

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/public_api/scanner.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_scanner_contract.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_watcher_event_contract.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/native.rs,
  tests/crates/vlie-lsp-watch-tests/tests/it/scanner.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs]

The VFS MUST detect file changes that the editor client does not report,
including when the client lacks watched-file support.

## REQ-1096

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-workspace-tests/tests/it/changes.rs]

Applying validated changes MUST update the existing `Workspace` input's
file list in place rather than create a new `Workspace` input.

## REQ-1097

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-salsa-tests/tests/it/vfs_bridge.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs]

When a file is deleted, its `SourceFile` content MUST become empty
before its `FileId` leaves the lookup map, so in-flight queries read
empty content. The deleted input MUST release its reparse base and
persisted reader before removal.

## REQ-1631

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/line_positions.rs]

`LineIndex` MUST count `\n`, a lone `\r`, and `\r\n` each as exactly one
line break.

## REQ-8250

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-store-tests/tests/it/processes.rs]

The disk cache MUST stay usable after a crash, never serving a partially
written entry.

## REQ-8251

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/frontend/vlie-binary-archives/src/automatic_module.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs]

A warm start with a full cache SHOULD complete in under 500 ms for
10,000 files on CI hardware, and in under 200 ms with 10% of the files
invalidated.

## REQ-8252

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/frontend/vlie-binary-archives/src/automatic_module.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs]

When warm-start latency regresses by more than 10% against the baseline,
CI MUST fail.

## REQ-8253

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-core-tests/tests/file_identity.rs,
  tests/crates/vlie-core-tests/tests/snapshot_namespace.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/canonical_path.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_identity_namespace_contract.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_fast_attach_identity.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_publication_limits.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/sibling_snapshot_recovery.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/apply.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/placement.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_layout_claims.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/snapshot_identity.rs]

The VFS MUST give each file a stable `FileId` identity.

## REQ-8254

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/public_api/overlay.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_reader_limits.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/reader.rs]

Each source root MUST carry its own encoding and line-ending setting.

## REQ-8255

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_rescan.rs,
  tests/crates/vlie-vfs-tests/tests/it/pipeline_ordering.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/pipeline.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs]

The VFS change pipeline MUST NOT block an editor-originated change.

## REQ-8256

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-vfs-tests/tests/it/public_api/debouncer.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/pipeline.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_batcher_contract.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_channel_contract.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/channel.rs,
  tests/crates/vlie-vfs-tests/tests/it/pipeline_ordering.rs,
  tests/crates/vlie-vfs-tests/tests/it/change_pipeline.rs]

The VFS change pipeline MUST debounce disk events with a configurable
window and bulk-edit threshold, so bulk operations such as a git
checkout cause no redundant work.

## REQ-8259

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [crates/base/vlie-runtime/src/filesystem.rs,
  tests/crates/vlie-runtime-tests/tests/it/windows_filesystem.rs,
  crates/base/vlie-runtime/src/filesystem/publish.rs,
  tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/disk_sync.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_membership.rs,
  tests/crates/vlie-runtime-tests/tests/it/publication.rs,
  tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs,
  tests/crates/vlie-vfs-tests/tests/confined_reader.rs,
  tests/crates/vlie-vfs-tests/tests/it/pipeline_ordering.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs,
  tests/crates/vlie-workspace-git-tests/tests/it/snapshot_identity.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/crates/vlied-tests/tests/it/watch_engine.rs,
  tests/crates/vlied-tests/tests/it/watch_output_engine.rs,
  tests/crates/vlied-tests/tests/confined_commands.rs]

A change to a file on disk MUST propagate end to end to the
corresponding Salsa input, whether reported by the native watcher, LSP
`didChangeWatchedFiles`, or the background scanner.

## REQ-8260

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

The server SHOULD expose pipeline, cache, and query metrics through a
custom LSP request for an editor status bar.

## REQ-8261

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlied-tests/tests/it/daemon_process_exit_contract.rs]

Metrics collection MUST cost nothing when its feature flag is disabled.

## REQ-8262

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-lsp-tests/tests/it/lifecycle.rs,
  tests/crates/vlie-lsp-tests/tests/it/conformance.rs]

After a file edit, updated diagnostics SHOULD reach the editor within
500 ms.

## REQ-8263

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/frontend/vlie-binary-archives/src/automatic_module.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs]

A warm restart MUST hit the cache instead of reparsing every file.

## REQ-8264

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-lsp-protocol-tests/tests/it/uri_mapper.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/server_indexing.rs,
  tests/crates/vlie-lsp-workspace-indexing-tests/tests/it/scan.rs]

Server startup MUST load the cache, start the watcher, run the
background scan, apply the initial changes, and signal readiness,
answering requests as each capability becomes available.

## REQ-8265

- class: functional
- status: approved
- revised: 2026-12-25
- verification: behavioural
- tests: [tests/crates/vlied-tests/tests/it/watch_lifecycle_contract.rs,
  tests/crates/vlied-tests/tests/it/watch_start_contract.rs,
  tests/crates/vlied-tests/tests/it/interrupt_handler_contract.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs,
  tests/crates/vlie-tests/tests/it/windows_engine.rs,
  tests/crates/vlie-tests/tests/it/daemon/ends.rs]

`vlie check --watch` MUST re-run on every file change and exit on
Ctrl+C. Ctrl+C MUST end a command with the same exit status with and
without the daemon, including while it waits for standard input.

## REQ-8266

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-disk-changes-tests/tests/it/membership.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/disk_sync.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/disk_sync_membership.rs,
  tests/crates/vlied-tests/tests/it/watch_session_engine.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_disk_stage_admission.rs,
  tests/crates/vlie-workspace-tests/tests/it/changes.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_source_walk.rs,
  tests/crates/vlie-tests/tests/it/smoke.rs]

In watch mode, external file changes, additions, and deletions MUST
update the workspace without a restart, indexing new files and removing
deleted ones.

## REQ-8268

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-8254]
- tests: [tests/crates/vlie-lsp-disk-changes-tests/tests/it/events.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace.rs,
  tests/crates/vlie-lsp-session-tests/tests/it/workspace_replay.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/reader.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_reader_limits.rs]

Whenever the VFS reads a Java source file from disk, for the workspace
scan, a watcher event, a created file or a closed editor buffer, it MUST
decode the file with the encoding registered for the deepest source root
above it, which the workspace bootstrap registers from the build
module's javac `-encoding`, and with UTF-8 where no root is registered,
where the module states no encoding, or where it names one the Java
platform doesn't know, trying no other encoding in its place.

javac 25's `BaseFileManager.decode` decodes every source file of a
compilation with the one charset `-encoding` names,
`Charset.defaultCharset()`, UTF-8 on JDK 18 and later, where none is
given, and nothing else.

## REQ-8269

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-1091]
- tests: [tests/crates/vlie-core-tests/tests/undecodable.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/encoding.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_detected_versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/versions.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_copy_identity.rs,
  tests/crates/vlie-workspace-tests/tests/it/workspace_api/dedup.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_reader_limits.rs,
  tests/crates/vlie-vfs-tests/tests/it/vfs_encoding_contract.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/reader.rs]

The VFS MUST record, for a file it decodes from disk, the encoding's
name and each byte sequence the encoding can't map, by the byte offset
of the replacement character in the decoded text and the sequence's
bytes.

A replacement character in the text can't say which bytes it replaced,
and javac's report names them, so the bytes are kept where decoding
finds them.

## REQ-8270

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- elaborates: [REQ-8254]
- tests: [tests/crates/vlie-vfs-tests/tests/it/vfs_reader_limits.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/reader.rs]

The VFS MUST decode a Kotlin source file as UTF-8, whatever javac
`-encoding` its build module passes.

kotlinc reads source files as UTF-8 and reads no javac option, so a
module's `-encoding` decides only how its Java files read.

## REQ-8271

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-8269]
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/overlay.rs,
  tests/crates/vlie-vfs-tests/tests/it/public_api/validation.rs,
  tests/crates/vlie-core-tests/tests/undecodable.rs,
  tests/crates/vlie-lsp-editor-state-tests/tests/it/document_text.rs,
  tests/crates/vlie-lsp-editor-state-tests/tests/it/read_selection.rs,
  tests/crates/vlie-parser-tests/tests/it/edit_durability.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs]

A source file's Salsa input MUST hold the undecodable byte sequences the
VFS recorded for its text from disk, set on every path that sets the
text from disk, changed when only those sequences change, and empty
while an editor's text replaces the file's.

A byte changed from `FF` to `FE` decodes to the same text, so sequences
compared through the text alone would keep reporting the old byte, and
an editor's text arrives as characters, with no bytes to record.
