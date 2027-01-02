---
id: SPC-0140
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-8875,
    REQ-1085,
    REQ-1086,
    REQ-1087,
    REQ-1088,
    REQ-1089,
    REQ-1090,
    REQ-1091,
    REQ-1092,
    REQ-1093,
    REQ-1094,
    REQ-1095,
    REQ-1096,
    REQ-1097,
    REQ-6223,
    REQ-8253,
    REQ-8254,
    REQ-8255,
    REQ-8256,
    REQ-8259,
    REQ-8265,
    REQ-8266,
    REQ-8268,
    REQ-8269,
    REQ-8270,
    REQ-8271,
  ]
---

# VFS and change pipeline (`vlie-vfs`)

## Status

| Dimension            | Current state                                                                                                                                                                                                                                                                                                                                                         |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented** — `Vfs`, encoding decoder, exclusions, `NativeWatcher`, `Debouncer`, `ChangePipeline`, `BackgroundScanner`, `vlie check --watch`, and LSP watched-file handling are live                                                                                                                                                                              |
| Owning crates        | `crates/workspace/vlie-vfs` (`src/{vfs,vfs/identity,reader,text_source,validate,types,encoding,exclusion,registry,channel,debouncer,watcher,scanner,pipeline}.rs`), bridged by `vlie-salsa/src/{text_source,vfs_bridge}.rs` and `vlie-workspace/src/{changes,placement,interner,text_source}.rs` and `vlie-workspace-git/src/{delta,attach,ref_overlay,git_scope}.rs` |

## Scope

This specification owns Vlie's single source of file content: canonical
`FileId` identity and multi-compilation views, disk reads and editor
overlays, Java source-root encoding and undecodable-byte tracking, path
exclusions, and the event pipeline that translates watcher, scanner, and
LSP changes into Salsa input mutations. Workspace bootstrap and initial
root discovery live in `SPC-0150`; Salsa input storage lives in
`SPC-0110`.

## Scan tracing

The formatting walker, bootstrap source walker, and background scanner
emit debug-level `tracing` spans with `stage="vfs_scan"` (REQ-8875).
`root` identifies the walked directory or the list of workspace roots
covered by a background pass. `file_count` records the number of source
paths found by the walk or discovery. These spans contain no source
text, classpaths, or environments and add no Salsa reads.

## Boundary

| Type                        | Purpose                                                                                                                                                                                                                                                       |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `FileId`                    | Opaque `u32` in `0..=FileId::MAX_INDEX` (`0..=2^31 - 1`), with `FileId::RESERVED_BIT` (`0x8000_0000`) reserved (including `FileId::INVALID = u32::MAX`), stable within a session (`REQ-8253`)                                                                 |
| `SnapshotIdentityNamespace` | Checked snapshot preferred-`FileId` namespace defined in `vlie-core` and re-exported by `vlie-store` and `vlie-vfs`, validating uniqueness, non-reserved status, supported ceiling, and density relative to `file_count` before any VFS allocator advancement |
| `ContentHash`               | xxHash3-128 of decoded UTF-8 content                                                                                                                                                                                                                          |
| `FileLanguage`              | `Java`, `Kotlin`, `KotlinScript`, `Groovy`, or `Unknown`                                                                                                                                                                                                      |
| `Vfs`                       | Maps canonical paths to `FileId`s (plus multi-compilation views via `add_view`), content, overlays, and per-root encodings                                                                                                                                    |
| `SourceRootRegistry`        | Longest-prefix mapping from paths to `(SourceRootId, FileDurability)`                                                                                                                                                                                         |
| `ChangePipeline`            | Dual-channel event router: immediate overlays, debounced/deduplicated/hash-validated disk batches                                                                                                                                                             |
| `DiskSender`                | Bounded disk-event sender shared by the watcher and scanner; counts every event a full channel drops                                                                                                                                                          |
| `OverlaySender`             | Unbounded overlay sender that wakes a pipeline waiting on disk events                                                                                                                                                                                         |
| `ScanSnapshot`              | What the scanner checks the disk against: each known file's path, mtime, hash, undecodable record and overlay state                                                                                                                                           |
| `KnownFileScan`             | Known-file verification: disk events and unread source paths                                                                                                                                                                                                  |
| `DiskReader`                | Reads and decodes a file off the VFS writer (or decodes raw blob bytes with `decode_bytes`), and says which paths the size limit, exclusions and trusted roots admit                                                                                          |
| `DiskTextSource`            | Reads and decodes a lazy file on first use through `DiskReader`, verifies its hash against an expected `ContentHash`, and reports mismatches or failures through `DiskSender`                                                                                 |
| `TextLoad`                  | Outcome of a lazy load: `Loaded`, `HashMismatch`, `Deleted`, `TooLarge`, or `Unreadable`                                                                                                                                                                      |
| `read_bytes`                | A file's bytes, undecoded and unlimited, for code above the VFS that compares files or reads settings and diagnostic baseline reports                                                                                                                         |
| `DiskValidation`            | What `Vfs::validate_disk_events` makes of a batch of raw disk events: the `ValidatedChange`s, the deduplicated count, and unread paths                                                                                                                        |
| `DiskStage`                 | What the disk held for a batch of raw disk events, read with a `DiskReader` off the VFS writer and applied without a read                                                                                                                                     |
| `OverlayEdit`               | An editor's overlay change, `Set` or `Clear`, which `OverlaySender` carries to the pipeline that owns the `Vfs`                                                                                                                                               |

`vlie-vfs` depends only on `vlie-core` (never `vlie-salsa`). The Salsa
bridge in `crates/base/vlie-salsa/src/vfs_bridge.rs` applies batches
via:

```rust
pub enum VfsChange {
    Create { file_id, content, language, path, durability, undecodable },
    CreateLazy { file_id, content_hash, loader, language, path, durability },
    Modify { file_id, content, new_language, durability, undecodable },
    Delete { file_id },
}
pub fn apply_vfs_changes<D: Db>(db: &mut D, changes: &[VfsChange]);
```

## Behaviour

A confined daemon worker receives only daemon-side paths (`SPC-0755`).
The common filesystem scope holds open directory handles for the
daemon-validated canonical workspace and read-only library grants.
`DiskReader`, `read_bytes`, and `Vfs::read_for_edit` consume regular
file handles opened relative to these grants. A read may use the
workspace or a granted library directory; an edit read must use the
workspace. The common boundary walks each path component without
following symbolic links or Windows reparse points, rejects parent
traversal, and checks the requested type on the opened handle. Grant and
intermediate directory handles require search or traverse permission. A
directory is opened with read rights when its entries are listed or its
metadata is flushed; a pinned grant can be reopened for that access
without resolving its name again. Unix opens use nonblocking mode so a
substituted FIFO cannot stall the reader. Windows file opens also verify
that the handle names a disk file, excluding named pipes and devices. A
successful handle identifies the opened object even if the name is
removed and recreated. A Windows filesystem can retain a delete-pending
name until the last handle closes, in which case recreation fails until
that handle closes. File creation uses an authorized parent handle.
Opening for writing preserves existing contents, and exclusive creation
refuses an existing target. Standalone opens use ordinary path
resolution and still check the opened type. The watcher operates on the
native filesystem paths. The VFS stores native canonical paths, while
`SourceFile::path` uses slash-separated logical paths from
`vlie_core::logical_path`. Whether one is below a root is decided on
that text (`vlie_core::below_logical_root`), as a native path reads `/`
after a Windows verbatim prefix as part of a name. Transaction
boundaries use `vlie_core::path_from_logical` to recover native paths
before filesystem resolution or VFS interning; on Windows, this restores
the backslashes required by verbatim paths.

### Content sources and multi-compilation views

| Source              | Durability | Changed by                                         |
| ------------------- | ---------- | -------------------------------------------------- |
| Editor overlay      | `LOW`      | LSP `didOpen` / `didChange`, every keystroke       |
| Saved disk file     | `MEDIUM`   | File watcher, LSP `didChangeWatchedFiles`, scanner |
| JDK or library stub | `HIGH`     | Once per session                                   |

- **Overlay priority**: While a file has an active editor overlay, disk
  change events for that file are ignored (`REQ-1085`). Removing an
  overlay (`Vfs::remove_overlay`) returns
  `std::io::Result<OverlayRemoval>` and reloads the file from disk
  through `Vfs::load_file` (`DiskReader`) using its deepest source-root
  encoding so edits saved or externally written while open are
  preserved; confirmed absence (`NotFound` or `NotADirectory`) marks the
  entry deleted (`Vfs::mark_deleted`) and returns
  `Ok(OverlayRemoval::Deleted)`; a file over the size limit returns
  `Ok(OverlayRemoval::TooLarge)` with empty content and an unknown hash
  (in `ChangePipeline::apply_overlay`, `OverlayRemoval::TooLarge` also
  calls `Vfs::mark_deleted` alongside emitting `ChangeKind::Deleted` so
  VFS and Salsa stay synchronized until the file shrinks back under the
  limit); a successful read returns `Ok(OverlayRemoval::Reloaded)`; and
  any other I/O error (such as a directory or file permission failure)
  leaves the entry live and unloaded (`FileContent::Lazy`, with hash,
  mtime, and undecodable metadata cleared, whatever state the entry held
  before the overlay) and propagates `Err` to the caller.
  `Vfs::content_hash` always returns the hash from the last disk read
  (ignoring any active editor overlay), and `Vfs::overlay_files`
  iterates physical files that currently hold an overlay.
- **Single canonical entry and deletion lifecycle**: Every source file
  maps to one canonical `VfsEntry` and one session-stable `FileId`
  (`REQ-1086`, `REQ-8253`). `Vfs` delegates physical and view identity
  storage to `vlie_core::FileTable<StoredFile>`, whose physical entries
  are a sparse `BTreeMap` keyed by `FileId`. The map retains one slot
  per physical source regardless of identity gaps from compilation
  views, deletions, temporary clones, or validated snapshots. It
  preserves deterministic ascending `FileId` order for `all_files` and
  `snapshot_for_scanner`. When a physical file is compiled by multiple
  compilations (for example KMP `commonMain` or shared source roots,
  `SPC-0160`), `Vfs::add_view` allocates secondary view `FileId`s that
  share the primary file's path, content, and overlay (`file_of` /
  `ids_of`) without duplicating path strings or allocating entry slots.
  File table clones share a `vlie_core::FileIdAllocator` for fresh file
  and view IDs. Clones retain independent physical values and view
  mappings. Allocation advances monotonically over the live 31-bit
  namespace. Reserving a validated snapshot advances the allocator
  without rewinding it; the file table checks preferred identities
  against its physical and view indexes. Exhaustion past
  `FileId::MAX_INDEX` is refused.
- **Validated snapshot identity namespace**: `vlie-core` owns the
  `FileId` range (`0..=FileId::MAX_INDEX`, high bit
  `FileId::RESERVED_BIT = 0x8000_0000` reserved,
  `FileId::INVALID = u32::MAX`) and `SnapshotIdentityNamespace`
  (re-exported by `vlie-store` and `vlie-vfs`). Before any snapshot
  reservation or allocation, `SnapshotIdentityNamespace::validate`
  verifies that: (1) `file_count <= MAX_FILE_COUNT` (`2^26`), (2) every
  preferred ID satisfies `FileId::is_valid()` (neither `INVALID` nor
  high-bit reserved), (3) every preferred ID is at most
  `MAX_FILE_ID = (1 << 26) - 1` (`67_108_863`, preserving over two
  billion fresh IDs below `FileId::MAX_INDEX`), (4) every preferred ID
  is strictly below `max_id_exclusive(file_count)` (`0` when
  `file_count == 0`, else `min(file_count * 16 + 1024, MAX_FILE_ID + 1)`
  with `SPAN_FACTOR = 16` and `SLACK = 1024`), (5) preferred IDs are
  unique, and (6) the preferred ID count does not exceed `file_count`.
  `Vfs::reserve_snapshot_namespace` is the only entry point that
  advances `next_id` for preferred snapshot IDs.
  `Vfs::intern_known_canonical` and `Vfs::intern_file_with_id` reuse a
  preferred ID only when it is valid, strictly below `next_id` (from a
  validated snapshot reservation or a shared temporary clone), and
  unoccupied by any physical file or compilation view; unvalidated or
  out-of-range preferred IDs never advance `next_id` and fall back to
  fresh allocation.
- **Deletion lifecycle and live-path index**: `Vfs::mark_deleted` marks
  an entry `FileContent::Deleted` and clears its `hash`
  (`ContentHash::UNKNOWN`), `disk_mtime`, and `undecodable` record while
  keeping its `path_interner` and sparse `entries` slots intact.
  Non-overlaid deleted entries (`Vfs::is_deleted`) are excluded from
  `all_files`, `file_count`, and `snapshot_for_scanner`. The ordered
  live-path index in `Vfs` supports exact and component subtree
  selection via `files_at_or_under`, yielding each physical file once
  without walking unrelated members. Directory-event validation uses
  this index, and `file_count` takes its length in constant time. It
  excludes tombstones without overlays and includes files restored by an
  overlay or disk reload. `Vfs::notify_disk_change` emits a
  `ChangeEvent::Disk` without mutating VFS deletion state; deletion
  state transitions and duplicate-deletion deduplication occur at a
  single boundary (`Vfs::validate_disk_events` /
  `Vfs::apply_disk_stage`, shared by `ChangePipeline`, LSP disk reports,
  and post-index rereads). Recreating a deleted file with identical
  bytes reuses its `FileId` without false content-hash deduplication
  (with a `Modified` event on a deleted entry upgraded to
  `ChangeKind::Created`).
- **Max file size**: `Vfs` defaults to `DEFAULT_MAX_FILE_SIZE = 16 MiB`
  (`FileContent::TooLarge`). The reader checks the opened file and
  limits the read to the configured size plus one byte, so a file that
  grows during the read cannot bypass the limit. An oversized installed
  file has an unknown hash and no recorded modification time.

### Lazy text loading

A `SourceFile` can exist behind a known `ContentHash` without reading
source bytes at creation time (`REQ-8304`, `REQ-1160`). Queries served
from persisted per-file indexes (`SPC-0175`) inspect `path`,
`compilation`, and `content_hash` without reading the file from disk.

- **Registration**: `Vfs::intern_lazy` interns a canonical path in
  `FileContent::Lazy` with its known `ContentHash` and optional mtime
  without reading disk, returning `Err(LazyTextError::UnknownHash)` if
  the hash is `ContentHash::UNKNOWN`. `Vfs::has_loaded_text` reports
  whether a file currently holds concrete text (overlay or loaded disk
  text), so callers such as `place_arrivals`, `reconcile_membership`,
  and `bootstrap` never install empty `""` for an unloaded lazy entry.
  `Vfs::is_unread` returns `true` only when `FileContent::Lazy` has
  `ContentHash::UNKNOWN` (such as after a failed overlay-removal
  reload), so lazy files with a known hash participate normally in
  scanning and reconciliation. `Vfs::text_source` requires a live
  `DiskSender` and returns `Result<DiskTextSource, LazyTextError>`,
  rejecting missing files (`MissingFile`), `ContentHash::UNKNOWN`
  (`UnknownHash`), and already-disconnected senders
  (`DisconnectedPipeline`, tracked via `DiskSender::is_disconnected`).
  `vlie_workspace::DiskTextLoader` adapts `DiskTextSource` to
  `vlie_salsa::TextLoader`, `vlie_workspace::lazy_text_loader` builds
  one from `Vfs::text_source`, and `vlie_workspace::intern_lazy_into_db`
  validates the sender and installs a file and its secondary compilation
  views through `vlie_salsa::apply_vfs_changes`, sharing one `LazyText`
  slot (or installing overlay text eagerly at `LOW` durability when an
  editor overlay is active).
- **Verified first load**: When a query first reads
  `SourceFile::content` or `SourceFile::undecodable`, `DiskTextSource`
  reads and decodes the file with its deepest source-root encoding and
  compares the decoded hash against `expected_hash`. On a match
  (`TextLoad::Loaded`), `LazyText` caches both the decoded `Arc<str>`
  and its `Option<Arc<Undecodable>>` in a shared `OnceLock` (serialized
  on cold loads by a per-slot `parking_lot::Mutex`) so repeated reads,
  snapshots, compilation views, and rebuilt databases perform no further
  disk reads.
- **Hash mismatch and load failures**: A query never observes text that
  does not match `content_hash`. On any non-matching outcome (including
  a caller-supplied `expected_hash` that diverges from the source's
  hash), `DiskTextSource` serializes check-and-send under a
  `parking_lot::Mutex<bool>` so concurrent readers enqueue at most one
  accepted event to the `DiskSender`, retrying if a full channel drops
  an attempt. `LazyText` leaves the `OnceLock` empty, marks the current
  Salsa revision stale (`Db::mark_stale_load`), and unwinds with
  `salsa::Cancelled::Local`:
  - `TextLoad::HashMismatch` sends `ChangeKind::Modified`; the change
    pipeline validates the file and applies the new text, hash, and
    undecodable record as a normal disk modification.
  - `TextLoad::Deleted` (confirmed absence: `NotFound` or
    `NotADirectory`) sends `ChangeKind::Deleted`; validation marks the
    entry deleted and removes its Salsa input.
  - `TextLoad::TooLarge` sends `ChangeKind::Modified`; validation maps
    `DiskRead::TooLarge` onto the existing deleted/too-large state.
  - `TextLoad::Unreadable` (other I/O errors such as permissions or a
    replaced directory) sends `ChangeKind::Modified`; validation records
    the path in `DiskValidation::unread` without deleting the entry.
- **Cancellation**: `LazyText` checks revision and finite-call
  cancellation before and after invoking the loader (releasing its cold
  load lock on unwind), and `DiskReader::read` checks cooperative
  cancellation checkpoints, leaving the slot uninitialized and
  consistent on unwind.

### Encoding and binary detection

Decoding lives in `vlie-vfs` rather than in individual lexers so byte
offsets across all downstream layers are uniform UTF-8 byte offsets and
no raw-byte decoding leaks past the VFS boundary. A Java file read from
disk decodes with the `SourceEncoding` registered for the deepest source
root above it, and no fallback heuristic is tried (`REQ-8268`). When a
Java file lies under two nested source roots belonging to different
modules, it decodes with the deeper root's encoding even though the
first-walked module owns the file. Workspace bootstrap registers each
source root's `javac` `-encoding` on both its scan `DiskReader` and the
live `Vfs` so subsequent watcher rereads, newly created files, and
closed-document reverts decode identically (`REQ-8254`). A module with
no `-encoding` (or an unknown Java charset name, reported as `J33001`),
a file under no registered root, and every Kotlin file decode as UTF-8
(`REQ-8270`).

| Java encoding name                                                                                                                                                                                                     | Decoder (`crates/workspace/vlie-vfs/src/encoding.rs`)                                                                                      | Undecodable sequences recorded                                                                         |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------ |
| `UTF-8`                                                                                                                                                                                                                | Custom UTF-8 decoder matching Java's malformed-sequence grouping; strips leading UTF-8 BOM (`REQ-1093`)                                    | Every malformed sequence                                                                               |
| `US-ASCII`                                                                                                                                                                                                             | Custom decoder                                                                                                                             | Every byte `> 0x7F`                                                                                    |
| `ISO-8859-1`                                                                                                                                                                                                           | Custom 1:1 byte-to-codepoint decoder                                                                                                       | None                                                                                                   |
| `windows-1252`                                                                                                                                                                                                         | Custom Java mapping (`0x81`, `0x8D`, `0x8F`, `0x90`, `0x9D` unmapped)                                                                      | Those 5 unmapped bytes                                                                                 |
| `UTF-16`, `UTF-16BE`, `UTF-16LE`                                                                                                                                                                                       | Custom UTF-16 decoder matching Java's `UnicodeDecoder` (`UTF-16` reads byte order from BOM, big-endian if absent)                          | Every malformed sequence (unpaired surrogate, 4-byte high-surrogate + non-low pair, odd trailing byte) |
| `windows-1250`/`1251`/`1253`–`1258`, `ISO-8859-2`–`8`/`13`/`15`/`16`, `KOI8-R`/`U`, `IBM866`, `x-MacRoman`, `x-MacCyrillic`, `x-windows-874`, `Shift_JIS`, `EUC-JP`, `ISO-2022-JP`, `EUC-KR`, `GBK`, `GB18030`, `Big5` | `encoding_rs` streaming decoder under the matching WHATWG label (no BOM handling; standalone `0x80` in `Shift_JIS` rejected as unmappable) | Every malformed sequence                                                                               |
| Any other Java charset (e.g. EBCDIC, `UTF-32`) or unknown name                                                                                                                                                         | UTF-8 fallback                                                                                                                             | None                                                                                                   |

- **Why custom decoders remain for UTF-8, US-ASCII, ISO-8859-1,
  windows-1252, and UTF-16**: `UTF-8`, `US-ASCII`, `ISO-8859-1`,
  `windows-1252`, and `UTF-16`/`UTF-16BE`/`UTF-16LE` use custom decoders
  because WHATWG labels diverge from JDK decoders (`iso-8859-1` aliases
  `windows-1252`, `windows-1252` maps the five unmapped C1 bytes,
  `encoding_rs` UTF-8 splits encoded surrogates such as `ED A0 80` into
  three sequences instead of Java's one, and `encoding_rs` UTF-16 splits
  a high surrogate followed by a non-low code unit into two bytes plus
  the following character instead of Java's four-byte sequence). The
  remaining supported Java charsets decode with
  `encoding_rs::Decoder::decode_to_string_without_replacement` (with
  `Shift_JIS` also rejecting standalone `0x80` as unmappable to match
  JDK `SJIS`) and record each malformed sequence at the `U+FFFD` that
  replaces it. Only the UTF-8 fallback for unknown or unsupported
  charsets suppresses undecodable sequences.
- **Undecodable sequence storage and propagation**: Each undecodable
  byte sequence is replaced by `U+FFFD` in the decoded text and recorded
  in `Undecodable { encoding, sequences }` on `VfsEntry` (`REQ-8269`),
  where `Undecodable::encoding` stores the `-encoding` option value
  verbatim as written (for example `us-ascii` or `Cp1252`), or `UTF-8`
  when omitted, matching `javac`'s `BaseFileManager.decode`. Every
  disk-read path (`intern_into_db`, `Create`/`Modify` from disk, and
  closed-overlay revert) forwards it to `SourceFile::undecodable`
  (`REQ-8271`). Undecodable positions are stored on
  `SourceFile::undecodable` rather than storing raw bytes in Salsa,
  because holding raw bytes would double source-file memory and turn
  `content` into a derived query while `-encoding` changes trigger a
  workspace re-sync/re-read. `apply_vfs_changes` compares `undecodable`
  independently of `content_hash` so changing one invalid byte to
  another updates Salsa. Editor overlays carry `undecodable = None`, and
  incremental edits clear it. The Java lexical stage
  (`lexer_diagnostics`) emits `J00033` for each recorded sequence rather
  than emitting diagnostics in VFS or workspace code, because only
  `lexer_diagnostics` can suppress the co-located `J00001` on `U+FFFD`
  in code (`REQ-4076`).
- **Binary detection**: For ASCII-compatible encodings
  (`SourceEncoding::ascii_compatible`), any NUL byte in the first 8 KiB
  causes `decode` to return empty content (`REQ-1092`).
- **UTF-8 BOM**: Stripped per `REQ-1093` (note: `javac 25` treats a
  leading BOM as `U+FEFF` and emits `compiler.err.illegal.char`; Vlie
  deliberately strips a leading UTF-8 BOM).
- For **editable sources**, `Vfs::read_for_edit` applies the registered
  decoder to an explicitly selected file without the indexing size limit
  and requires the decoded text to encode back to the original bytes. It
  rejects non-regular files, binary files, unsupported encodings and
  lossy input. `EditableSource::encode` preserves the byte order and any
  byte order mark, then checks that decoding the new bytes reproduces
  the edited text before `vlie fmt` writes them.

### Change pipeline

```mermaid
flowchart LR
 Watcher["NativeWatcher (notify-rs)"] --> DiskQueue["Disk channel (bounded 10K, counted drops)"]
 Scanner["BackgroundScanner"] --> DiskQueue
 LSP["Overlay events"] --> OverlayQueue["Overlay channel (unbounded, wakes the pipeline)"]
 OverlayQueue --> Pipeline["ChangePipeline"]
 DiskQueue --> Batch["DiskBatch (50ms / 500ms / 2s)"] --> Pipeline
 Pipeline --> Validate["Vfs::validate_disk_events: expand, filter, coalesce, read, dedup"]
 Validate --> Apply["apply_disk_changes + reconcile_membership -> Salsa"]
```

- **Dual channels (`crates/workspace/vlie-vfs/src/channel.rs`)**:
  Overlay edits enter an unbounded `mpsc::channel` through
  `OverlaySender::send(OverlayEdit)`, and are never debounced
  (`REQ-1088`, `REQ-8255`). The pipeline applies each edit to its `Vfs`
  as it drains the channel: `Set` installs the overlay and yields a
  `Modified` change with the editor's text at `FileDurability::Low`. An
  edit for an unregistered identity is rejected without installing an
  overlay or producing a change; `Vfs::load_file` also returns an error
  for an unregistered identity. `Clear` removes it and reads the file
  again, because disk events for it were ignored meanwhile, yielding a
  `Modified` change with the disk's text and the file's source-root
  durability, or a `Deleted` change when the file is gone or over the
  size limit. A disk event for a file whose overlay was set through the
  sender alone is therefore ignored like any other overlaid file's
  (`REQ-1085`). Disk events enter a bounded channel of
  `DISK_EVENT_CHANNEL_CAPACITY` (10 000) through `DiskSender::send`, a
  `try_send` whose every drop on a full channel increments one counter
  shared by all clones of the sender, which
  `PipelineMetrics::events_dropped_backpressure` reads. Overlay sends
  coalesce wake markers on the disk channel through a shared pending
  flag so at most one wake marker occupies the bounded queue at a time
  (never counted as an event or a drop), waking a pipeline waiting on
  disk events without crowding out disk events during overlay bursts.
- **Processing order (`ChangePipeline::process`)**: Each call answers
  queued scanner snapshot requests, drains every queued overlay, and
  moves the disk events already queued into the open `DiskBatch` without
  waiting, at most `DISK_EVENT_CHANNEL_CAPACITY` of them, so a disk
  queue that its senders keep refilling never keeps the call from
  reaching the batch's deadline. That count bounds only this first move.
  A wake marker met while moving disk events drains the overlay channel
  at once, so the overlay it stands for is returned by this call, and
  the overlay channel is drained once more after the move. With nothing
  pending, the call then waits until the open batch's deadline, or
  `PROCESS_IDLE_POLL` (50 ms) when no batch is open or the open one has
  no deadline, and adds every disk event that arrives meanwhile to the
  batch, however many: the deadline bounds the wait, not a count of
  events. The wait is taken in steps of at most `PROCESS_IDLE_POLL`, and
  before each step the call drains the overlay channel, returning early
  when an overlay arrived, and answers snapshot requests, which arrive
  on a channel of their own and wake nothing, so a request sent mid-wait
  is answered within one step however long the batch's window is, far
  inside the scanner's five-second timeout. The call then closes and
  validates the batch if its deadline has passed. The batch is kept
  across calls, so an overlay that ends a wait loses no disk progress,
  and a steady stream of overlays or of disk events never holds back a
  batch whose deadline has passed. `ChangePipeline::drain` closes the
  open batch at once and never waits.
- **Debouncing (`crates/workspace/vlie-vfs/src/debouncer.rs`)**:
  `Debouncer::new` configures the quiet window, bulk-edit threshold,
  bulk window, and hard deadline (`Default` and
  `Debouncer::with_defaults` use a 50 ms soft window, 50-event bulk
  threshold extending to 500 ms, and a 2 s hard deadline, `REQ-8256`). A
  batch has a soft deadline, one window after its first event or one
  bulk window after the event that reached the bulk threshold, and a
  hard deadline, the maximum after its first event, and closes at the
  earlier of the two. Each is computed with checked addition, and one
  too long to add to its instant, such as `Duration::MAX`, is left out,
  so the other, finite one alone closes the batch: an overflowing window
  with a finite hard deadline closes at the hard deadline. Only a batch
  whose soft and hard deadlines both overflow has no deadline, and only
  `drain` closes it. `Debouncer::batch` opens a `DiskBatch`, whose
  `push(event, now)`, `deadline()` and `is_due(now)` take the time from
  the caller, so its windows are tested without sleeping, and whose
  `take()` returns every event as it arrived, repeats of one path
  included, so the pipeline counts a batch before validation coalesces
  it: three writes to one changed path count as three `events_received`,
  two `events_deduplicated` and one `events_applied`. `coalesce` keeps
  one event per path, in first-arrival order, with the last kind
  winning, except that a `Created` followed by a `Modified` stays
  `Created`. `CoalescedEvents` maintains the path index and
  first-arrival order across incoming reports, so buffered insertion
  uses an expected constant-time lookup by path. `spawn_disk_batcher`
  runs the same batching on a `vlie-disk-batcher` thread for a consumer
  without a pipeline, such as the language server, coalescing incoming
  events directly into `CoalescedEvents` while counting raw arrivals for
  the bulk threshold, handing each closed batch on coalesced, and
  returning without emitting a partial batch when every sender is gone.
  `ChangePipeline::with_debouncer` accepts a custom `Debouncer`, and
  `ChangePipeline::new` uses `Debouncer::with_defaults`.
- **Native watcher (`crates/workspace/vlie-vfs/src/watcher.rs`)**: Uses
  the `WatchFactory` and `WatchBackend` ports for native registrations.
  The native factory creates a `notify::RecommendedWatcher` and switches
  to `PollWatcher` (2 s interval) if the platform watcher fails to
  initialize or exhausts OS watches (`MaxFilesWatch`, `StorageFull`, or
  Unix `ENOSPC`), skipping already-vanished registrations during
  fallback. Directory watches are recursive. `NativeWatcher::watch_file`
  watches a specific file's parent non-recursively (mapping an empty
  relative parent to `.`), so replacement or recreation stays
  observable; the forwarding predicate selects the accepted events.
  Duplicate registrations are deduplicated, watching a file inside an
  already-recursive root never downgrades that watch to non-recursive,
  and `unwatch` clears stored registrations even when the backend
  reports an error on a deleted directory. The polling fallback
  preserves registration modes. `NativeWatcher::watch_children` watches
  a directory non-recursively, reporting the directory itself for
  recovery. Rename events (`ModifyKind::Name`) map explicitly:
  `RenameMode::From` emits `Deleted`, `RenameMode::To` emits `Created`,
  `RenameMode::Both` emits `Deleted` for the first path and `Created`
  for the second, and `RenameMode::Any` / `RenameMode::Other` infer
  `Created` or `Deleted` from path existence. On a notify error or a
  notify rescan flag, the watcher sends a `Created` event for each
  watched root, watched parent directory, or explicitly watched file, so
  a receiver rescans that directory or rereads that file.
- **Disk validation (`crates/workspace/vlie-vfs/src/validate.rs`)**: The
  pipeline and the language server validate disk events by one rule.
  `Vfs::prepare_disk_stage(events)` captures each canonical event path,
  whether the VFS holds it, and the `DiskReader`. The returned
  `DiskStagePlan::read()` uses the native `DiskReader` implementation of
  `DiskStageSource`. `DiskStagePlan::read_from` accepts the same
  observation port. The plan retains admission policy and walks unheld
  created directories (reusing one walk per distinct directory within a
  batch and skipping directories `DiskReader::prunes`) and reads each
  admitted source candidate or held file once.
  `DiskReader::read_contents` applies the size limit to a supplied
  stream even if its length grows beyond the metadata hint. Staging
  includes a non-source file the VFS holds because an editor opened it.
  It skips unheld excluded and non-source files before reading content.
  The plan owns this information, so reading can run on a worker without
  borrowing the VFS. A directory replacing a held file produces a staged
  non-regular-file error for both `Created` and `Modified` events.
  `Vfs::apply_disk_stage(stage, durability)` then reads nothing: it
  expands each staged event to the files it names, coalesces the result
  to one event per file, drops every event for a file an editor overlay
  holds when the stage is applied, whatever it held when the stage was
  read (`REQ-1085`), and for a path `DiskStage::leave` named, which a
  caller uses for a path it validated after the stage was read, compares
  what was read with what the VFS holds, and deduplicates
  `DiskValidation::unread`. A nonadmitted path that wasn't held when
  planning began cannot be treated as an unread held file merely because
  it was interned later. `Vfs::validate_disk_events(events, durability)`
  runs these steps in one call for a caller that may read the disk on
  the thread that owns the VFS, as the pipeline does:
  - A `Created` event for an unheld directory rescans it: if
    `DiskReader::prunes` is true for the directory itself, the walk
    returns empty and complete without reading top-level entries;
    otherwise the walk skips each pruned subdirectory, checks source
    extension before canonicalizing file paths, and marks a held file
    `Modified`, an unheld admitted file `Created`, and, when the walk
    read every admitted directory without an error, each admitted source
    file the VFS knows under the directory that the walk didn't find
    `Deleted`. Excluded and non-source held files are not inferred
    absent by a source walk that skips them. An explicit deletion of
    those files or their directory still retires them. A rescan of a
    root after a watcher error or a burst of directory creation brings
    the admitted sources into line with the disk, missed deletions
    included.
  - A `Modified` event for an unheld directory changes no file's text
    and is ignored; when a held source file has been replaced by a
    directory, `DiskStagePlan::read` stages a non-regular-file read for
    both `Created` and `Modified` events so `Vfs::validate` records the
    path in `DiskValidation::unread` without deleting the entry. A
    `Deleted` event for a path the VFS doesn't know as a file deletes
    every known file under it.
  - A `Created` or `Modified` event for a file the VFS doesn't hold is
    taken only when its language is known,
    `DiskReader::admits_file_path` admits it (applying built-in
    exclusions and the trusted roots' exception without rechecking the
    filesystem path type), and its read found it within the size limit,
    all before the file is interned, so neither an excluded path nor an
    oversized file ever gets a `FileId`, whether a direct event or a
    rescan reports it (`REQ-1089`, `REQ-1090`).
  - `DiskValidation::unread` identifies deduplicated source or directory
    paths whose read failed for a reason other than absence. Existing
    content is preserved on such a failure.
  - Coalescing runs after the expansion, so a rename chain, such as `B`
    to `C` then `A` to `B` in one report, reads each path once and
    reports `B` modified and `C` created.
- **Background scanner (`crates/workspace/vlie-vfs/src/scanner.rs`)**:
  Runs on a `vlie-scanner` thread, by default one pass every 30 s
  (`with_interval`), or one pass per non-blocking
  `ScanTrigger::scan_now` when built `with_trigger`, so a test runs each
  pass explicitly. Each pass asks the VFS writer for a `ScanSnapshot`
  (`Vfs::snapshot_for_scanner`, polling its stop flag in short intervals
  while awaiting the reply and incrementing the discovery cycle counter
  only after a snapshot arrives) and verifies every known file that has
  no overlay through `vlie_runtime::filesystem::open_read`: confirmed
  absence (`NotFound` or `NotADirectory`) is reported `Deleted`, a
  non-regular replacement or permission failure is an error rather than
  `Modified` even if mtime changed, a changed mtime on a regular file is
  reported `Modified`, and a regular file whose mtime is unchanged is
  read from that already-open handle through the snapshot's `DiskReader`
  and reported `Modified` when its decoded content hash or undecodable
  record differs, so an edit that kept its timestamp is still found
  (`REQ-1095`, `REQ-8259`). Synchronous verification with
  `scan_known_files_with_errors` returns a `KnownFileScan` with events
  and paths whose regular file handle or decoded content could not be
  read, so a finite command can report an incomplete snapshot. Confirmed
  absence (`NotFound` or `NotADirectory`) produces deletion and is never
  an unread path. Every `walk_every_n_cycles` passes (default 2,
  `with_walk_every_n_cycles`), the pass calls its discovery closure and
  reports `Created` for each discovered source the snapshot doesn't
  hold; the CLI and the language server pass
  `vlie_workspace::discover_sources`, which discovers each root as
  bootstrap does (`SPC-0150`), so a pass never reports a file bootstrap
  would skip, such as one under a resources directory or a copy that
  decodes to the same text of an indexed file. Every report goes through
  the pipeline's `DiskSender`, so a dropped scanner event is counted
  too. `BackgroundScanner::spawn` returns `io::Result<ScannerHandle>`;
  the handle's non-blocking `Drop` wakes the thread so it exits at once,
  `ScannerHandle::stop` also joins it, and a disconnected snapshot
  request channel ends the loop.
- **Content-hash deduplication and deletion lifecycle**: A `Modify` or
  duplicate `Created` whose decoded content hash and `undecodable`
  record are unchanged performs no Salsa write (`REQ-1094`) once the VFS
  holds loaded disk text for that file. For a lazy VFS entry whose disk
  text and `undecodable` metadata have not been authoritatively read
  yet, the first authoritative disk read always forwards a
  `ValidatedChange::Modified` (and `BackgroundScanner`'s `KnownFile`
  carries `decoded_known` so lazy files with undecodable bytes also
  report `Modified`) so same-hash encoding-only edits reach Salsa.
  `Vfs::notify_disk_change` only reports the event a watcher saw; the
  pipeline's validation marks the entry deleted (`Vfs::mark_deleted`,
  clearing hash, mtime, and undecodable record while preserving its
  stable `FileId` and path) when it accepts a `Deleted` event, so the
  first report of a deletion reaches Salsa exactly once, a repeated one
  is ignored, and later scanner passes neither re-emit the deletion nor
  miss a recreation at the same path.

### Exclusions and path canonicalization

Filtering lives in `vlie-vfs` rather than being duplicated in each
walker so bootstrap, scanner, and watcher paths share one boundary and
excluded files do not leak into Salsa as false diagnostics:

- **Built-in and generated-source exclusions
  (`crates/workspace/vlie-vfs/src/exclusion.rs`)**:
- `vlie_core::GENERATED_SOURCE_DIRS` (`target/generated-sources/`,
  `target/generated-test-sources/`, `build/generated/`,
  `build/generated-src/`) explicitly win over build-output exclusions so
  generated Java/Kotlin sources (and the generated-source root
  directories themselves) are indexed even without a synced model.
  `vlie_core::is_generated_source_path` is the shared Salsa provenance
  predicate (`SPC-0150`), and `ExclusionSet` matches the same whole path
  components, so `mytarget/generated-sources/` is not a generated-source
  directory.
- Built-in exclusions cover `build/`, `target/`, `.gradle/`,
  `node_modules/`, `.idea/`, `.git/`, `out/`, `bin/`, `.vlie/`,
  `*.class`, `*.jar`, and `*.war` (`REQ-1089`). Directory exclusions
  match complete path components, including the directory itself when
  deciding whether to prune it. A directory such as `mybin` or
  `checkout` remains eligible for discovery.
- `is_build_config` excludes `*.gradle`, `*.gradle.kts`, `pom.xml`, and
  `gradle.properties` from ordinary source walks.
- Bootstrap registers synced source roots from `.vlie/project.json`,
  together with every module's source-path entries, on the `Vfs` as
  trusted roots (`Vfs::set_trusted_roots`). `DiskReader::admits` and
  `DiskReader::admits_file_path` bypass `ExclusionSet` for paths under
  trusted roots and never prune a directory that holds or lies under
  one, so bootstrap, disk events, and directory rescans apply one
  admission policy. Trusted roots use ordered path lookups for
  descendants and ancestor probes for containment. Root durability and
  Java encoding registers use ancestor-keyed lookups, starting with the
  deepest matching root. Cloned readers keep the root registrations they
  captured.
- `ExclusionSet::prunes_dir` answers whether a walk may skip a whole
  directory: an excluded directory that can't hold a generated-source
  directory. Both exclusion entry points give build configuration
  precedence over the generated-source exception. Directory status is
  read from the filesystem or supplied by the caller.
- **Ignore-file and config exclusions (`REQ-1090`)**: Indexing,
  watching, and validation use built-in exclusions and trusted roots.
  Formatting walks use `walk_unignored_sources` to respect `.gitignore`.
- **Canonicalization and symlinks**: `Vfs::intern_file` canonicalizes
  paths on entry (`Vfs::canonical_path` canonicalizes the longest
  existing ancestor and lexically normalizes nonexistent `.`/`..`
  suffixes). Directory walks in `validate.rs` and workspace bootstrap
  use `WalkDir::follow_links(false)`:

| Case                             | Behavior                                                                          |
| -------------------------------- | --------------------------------------------------------------------------------- |
| Two explicit symlinks to a file  | Canonicalize to the same target and share one `FileId` (`REQ-1087`)               |
| Symlinked directory during walks | Not followed (`follow_links(false)`), preventing directory cycles                 |
| Broken symlink                   | Ignored by file walks (`is_file()` is false) and rejected by confined `open_read` |
| Explicit path via symlinked dir  | Resolves longest existing ancestor, including across nonexistent `..` segments    |

### Applying changes in CLI and LSP

- **Salsa bridge (`crates/base/vlie-salsa/src/vfs_bridge.rs`,
  `crates/workspace/vlie-workspace/src/changes.rs`)**: `Create`
  registers a new `SourceFile` or updates the registered input in place
  (`REQ-1032`). `Modify` updates the existing input for the file and
  each affected compilation view. Both operations apply the change's
  durability to each field they write and track the conservative minimum
  durability across the file's fields: writing `raw_undecodable` at a
  lower durability lowers the recorded tier, and a `Create` (for a held
  file) or `Modify` that raises the recorded tier rewrites every field
  at that durability (`REQ-1033`, `SPC-0110`). `Delete` empties the
  content, resets its hash, and clears the undecodable record, reparse
  base, persisted reader, and shared artifact handle before removing the
  `FileId` from the lookup map (`REQ-1097`).
- **Classification by membership
  (`apply_disk_changes(db, vfs, changes)`)**: Each change is classified
  by whether the file is a member of the workspace, listed in
  `Workspace::files`, before the batch, not by the kind of event that
  reported it or by whether the file has a Salsa input, which a document
  an editor opened has without being a member. A `Deleted` change
  deletes every input of the file and its views, and lists each member
  among `ChangeSummary::removed`. A `Created` or `Modified` change of a
  member modifies each of its member views, so a delete, create and
  write of an indexed file within one batch is a modification. Any other
  change is an arrival, listed in `ChangeSummary::arrived` for
  reconciliation. `ChangeSummary` lists the `added`, `removed`,
  `modified` and `rejected` ids, views included. It also sets
  `regrouped` when a member's new text may form or break a group of
  copies that decode to the same text, of which discovery keeps the
  first (`REQ-7029`): the member is one `Workspace::copy_keepers`
  records as having kept a copy out, which its new text may bring back,
  or another member holds the text it took, so discovery may now leave
  one of the two out. The comparison uses the VFS's content hashes, of
  decoded text, so it may ask for a reconciliation that changes nothing,
  never miss one between files decoded alike.
- **Membership reconciliation
  (`reconcile_membership(db, vfs, discovery, arrived)`,
  `crates/workspace/vlie-workspace/src/placement.rs`)**: A batch with an
  arrival, a removal or a regrouping edit
  (`ChangeSummary::needs_reconcile`) brings the membership into line
  with a `Discovery` of the roots, which discovers each root as
  bootstrap does (`SPC-0150`), so an indexed file edited to match an
  earlier one byte for byte leaves, and the copy a kept file displaced
  comes back once an edit ends the match, each as a fresh load places
  them (`REQ-7029`, `REQ-8266`). Every member discovery no longer
  selects, and no overlay holds, leaves with its views, such as an
  indexed file that a copy that decodes to the same text earlier in
  discovery order now displaces (`REQ-9760`). A member discovery no
  longer selects that an overlay holds stays while the editor has it
  open and is returned in `ChangeSummary::arrived`, waiting for the
  reconciliation that follows the close, which retires it. A discovery
  records each directory its walk couldn't read, for a reason other than
  the directory's absence, and a file under one is never retired or
  rejected, because an unreadable directory is no evidence that its
  files are gone: a member there stays, and an arrival there waits in
  `ChangeSummary::arrived`. The same holds for a file whose own reload
  failed when its editor closed it (`Vfs::is_unread`), until a later
  disk change reads or deletes it (`REQ-8799`). Every file discovery
  selects that isn't a member, and no overlay holds, is read from disk
  if the VFS holds no current text for it, before it is interned, so one
  over the size limit gets no `FileId`, and placed as a fresh bootstrap
  places it: discovery gives its module, compilation, language versions,
  module placement, build membership and source-path membership, and a
  view is created, or a spare view of the file reused, for each further
  compilation that compiles it, so a file restored after a deletion, or
  a copy brought back once the file that displaced it left, gets its
  views back. An arrival discovery leaves out, such as a file under a
  resources directory or a copy that decodes to the same text that an
  indexed file displaces, is marked deleted in the VFS, loses any input
  of its own, and is listed in `ChangeSummary::rejected`. A
  reconciliation writes the placement inputs only when a placement
  changed one, records the files discovery kept a copy out for in
  `Workspace::copy_keepers`, and sets `ChangeSummary::rearranged` when
  it changed the order of the file list or a file's metadata, which
  changes results though no file joined or left;
  `ChangeSummary::changed_membership` is true for an addition, a removal
  or a rearrangement. `apply_watch_changes(db, vfs, roots, changes)`
  runs both steps in one call for a caller with no main loop to keep
  responsive.
- **Placement ahead of discovery (`place_arrivals(db, vfs, arrived)`,
  `crates/workspace/vlie-workspace/src/placement.rs`)**: For a caller
  that discovers off its main loop but must reflect a new file in every
  result it computes next, each arrival no overlay holds joins the end
  of the workspace's list at once, with the text the VFS holds and the
  module, compilation, language versions, module placement, build
  membership and source-path membership of the first member in the
  nearest directory that holds one, its own or an enclosing one, and
  with no views. `reconcile_membership`, given the same files as
  arrivals, then places each one discovery selects again, under the
  metadata and with the views discovery gives it, and retires and
  rejects each one it leaves out. An arrival an overlay holds that
  discovery doesn't place or reject is returned in
  `ChangeSummary::arrived`, still waiting. A reconciliation that only
  corrects such provisional metadata, or moves a file from the end of
  the list to its place in bootstrap's order, reports
  `ChangeSummary::rearranged`.
- **In-place `Workspace` synchronization**: Applying changes mutates the
  existing `Workspace` input in place via `Workspace::set_files` rather
  than recreating `Workspace` (`REQ-1096`), preserving its Salsa input
  identity (leaving `Handles.workspace` unchanged) so queries keyed on
  unchanged files stay memoized. Content-only batches skip
  `Workspace::set_files` entirely so edits do not invalidate
  `Workspace::files` readers. A removal drops the file and its views
  from the list, and a reconciliation lists the members in bootstrap's
  order: each root's files in discovery order, then their views in the
  order the scan gives them, then any member no root holds, setting the
  list only when that order differs, so which of two declarations of one
  type wins is the same as after a fresh bootstrap (`REQ-8540`).
- **Daemon workspace freshness (`vlied::WorkspaceSession`)**: Before a
  warm check or service request, `scan_known_files_with_errors` uses the
  background scanner's comparison against the VFS snapshot
  synchronously. The session validates its reports with
  `Vfs::validate_disk_events` and applies disk changes through
  `vlie_workspace::apply_disk_changes`. The scanner lists source names
  under the recorded roots and filters. Each omitted source copy has a
  recorded decoded-content fingerprint, so an edit to a copy outside the
  VFS also triggers discovery. Membership or content changes run
  `Discovery::from_snapshot` and `reconcile_membership`, reusing the
  validated VFS hashes for copy detection. This covers dropped watcher
  events, creations, deletions, and changes that preserve modification
  time (`REQ-0766`).
- **`vlie check --watch` (`crates/app/vlied-watch/src/watch.rs`,
  `crates/app/vlied-watch/src/watch/session.rs`,
  `crates/app/vlied-watch/src/watch/interrupt.rs`)**: Catches Ctrl+C
  first, then loads the workspace, LMDB item-tree cache, classpath,
  `.vlie.toml` configuration, and worker pool through `load`, and runs
  an initial check over the selected scope: by default, working-tree
  changes relative to `HEAD` and their workspace dependents intersected
  with the working set (falling back to the whole working set with a
  reason on stderr when Git, the dependent search, or a pre-watch sync
  requires it); with `--all`, the whole working set; with `[PATHS...]`,
  every workspace file under those paths; or with `--file`, the named
  file whatever the working set and whether or not it exists yet
  (`REQ-8265`, `REQ-8266`). It then starts `NativeWatcher` over the
  discovered source roots and `BackgroundScanner` over the project's
  discovery, both feeding `ChangePipeline` (`REQ-1095`, `REQ-8259`). The
  watcher passes on the events of the paths the workspace's own
  `DiskReader` admits (`DiskReader::concerns`: a source file
  `admits_path` admits, or a directory a walk for sources enters), the
  policy validation applies, so an edit under a root the synced model
  names as source, such as `target/gen`, reaches the pipeline through
  the watcher alone, with the scanner or without it. The watcher counts
  as started only when it registers at least one root, and a root it
  can't watch is named on stderr; when one of the two sources fails to
  start, the watch runs on the other alone and says so on stderr, and
  when neither starts, it fails with `WatchError::NoChangeSource`. Each
  batch is applied with `apply_watch_changes`. With no scope option,
  each batch recomputes the working-tree change set and its dependents
  via `vlie_workspace_git::GitScope` and
  `vlie_ide_invalidation::dependent_files`, dropping findings and
  completed class-file records for files that leave the scope and
  emitting a fresh report when all changes are reverted to `HEAD`; on a
  transition from a scoped batch into a whole-workspace fallback, it
  checks the whole working set rather than only modified files. With
  `--all`, `[PATHS...]`, `--file`, or a continuing whole-workspace
  fallback, `vlie_ide_diagnostic_reports::file_cross_file_surface`
  (covering `vlie_ide_invalidation::file_declaration_hash` — every
  significant token outside bodies, Kotlin expression bodies, and each
  Javadoc `@deprecated` tag outside bodies — plus Kotlin
  `contract { ... }` effects declared inside function and property
  getter bodies) is compared before and after for every modified file
  via the shared `vlie_ide_diagnostic_reports::DiagnosticCache`: a batch
  that only modifies files, leaves the membership, its order, the active
  `working_set`, and every file's metadata as they were
  (`ChangeSummary::changed_membership`), and keeps every cross-file
  surface unchanged checks the modified files' scoped views, any cached
  file whose diagnostics hold a `related` location pointing into a
  modified file, and any cached file with a pre-deduplication `J06010`
  source-path miss; any other batch clears the cache and checks the
  whole selected scope, relying on Salsa memoization for unaffected
  files. With `--file`, a batch checks only the named file's views, and
  only when the batch would have checked them, so a change to any other
  file leaves the report alone unless a cross-file surface, related
  location, `J06010` source-path miss, the active `working_set`, or the
  membership requires checking the named file again. The watch refreshes
  the active `working_set` once per pass so source target selection and
  compilation-level reporting always use the same selection lifetime,
  pruning cached reports, findings, and completed class files of files
  that leave the working set (`REQ-9907`). The watch keeps each
  working-set file's reported diagnostics and the class files it
  completes from its last analysis, replacing a file's entries when it
  is analyzed again and dropping them when it leaves, and computes
  module-owned compilation diagnostics (compiler options, class-file
  findings, and `-Werror`'s `J33002`) only for working-set modules while
  keeping workspace-level configuration advisories (`J33061`–`J33062`);
  `--file` does not widen the compilation-diagnostic module set, so a
  batch that analyzes one file of a compilation still weighs the errors
  and warnings of its other working-set files (`REQ-6902`). A watch with
  `--baseline` or a configured `[lint].baseline` uses the recorded
  counts afresh for each report, after collecting the batch diagnostics
  (`SPC-0760`, `SPC-0770`). Each batch's output, a batch that only
  removes files included, is flushed to stdout or atomically replaces
  the `--output` file. Report framing follows `SPC-0760`, and removed
  files are logged on stderr. Ctrl+C ends the watch cleanly at any
  point, during loading and between the initial analysis's waves
  included, before readiness is announced: an async-signal-safe `SIGINT`
  handler on Unix, and a console control handler for Ctrl+C and
  Ctrl+Break on Windows; the watch then stops the scanner and watcher,
  flushes the stub cache once the loop has run, and exits `0`.
- **`vlie-lsp-session`
  (`crates/app/vlie-lsp-session/src/{watch,disk_sync}.rs`,
  `crates/app/vlie-lsp-watch/src/session_watch.rs`,
  `crates/app/vlie-lsp-disk-changes/src/`)**: Handles
  `workspace/didChangeWatchedFiles` and
  `workspace/did{Create,Rename,Delete}Files`, dynamically registers
  client file watchers (with LSP 3.18 relative patterns when supported)
  over sources, the inputs a sync reads (`BuildInputs::name_patterns`,
  `SPC-0160`), `.vlie/project.json`, `.vlie.toml`, and configured
  `[lint].baseline` files. `NativeWatcher::forwarding_with_kind` starts
  through `WatchRuntime` before indexing walks the folders and runs
  until the client acknowledges current coverage. Filtering receives
  each event's `ChangeKind` so `ChangeKind::Deleted` events survive for
  removed dot-named directories and external-import or configuration
  ancestors while `.git` and `.vlie` remain excluded. It watches the
  deepest existing ancestor of a configured baseline whose parent
  directory does not yet exist. It remains active if the client lacks
  registration support, refuses a request, or leaves one unanswered. The
  main loop buffers reports while the source scan is in flight, then
  replays them once the scan is applied (`REQ-8633`). A lost-event
  indication or completed handoff requests complete recovery, including
  rereading external configuration and build inputs alongside source
  rescans (`SPC-0266`). In both modes, once indexing ends,
  `watch::indexed` spawns `BackgroundScanner` over
  `vlie_workspace::discover_sources` of the workspace folders and
  answers its snapshot requests on the main loop (`REQ-1095`,
  `REQ-8259`). Native watcher and scanner events share one `DiskSender`,
  batched by `spawn_disk_batcher` under the server's `Debouncer`
  (configurable via `ServerState::set_disk_debouncer` and
  `vlie_lsp::serve_with`, `REQ-8256`). Every batch and snapshot request
  carries the watch generation its watcher and scanner were started
  under, and `ServerState::reload` stops both and starts a new
  generation, so a batch buffered before a reload, such as one debounced
  across a folder's removal, is dropped and a stale scanner gets no
  snapshot and stops (`REQ-9862`). Each report, from the client or the
  server's own sources, is validated and applied as one batch through
  `apply_disk_changes`: open documents keep their editor text, rereads
  whose decoded `ContentHash` and `Undecodable` record are unchanged are
  skipped (`REQ-1094`), and repeated deletions are ignored. The main
  loop reads only the files a report names, with
  `Vfs::validate_disk_events`. A created directory, as the server's
  watcher reports each root after an error, names a whole tree, so the
  main loop reads none of it (`REQ-6049`): it starts a `"rescan"` disk
  job that makes a `DiskStage` of every directory still waiting, with
  the VFS's `DiskReader`, and applies the latest job's stage with
  `Vfs::apply_disk_stage` when it ends, and only while the watch
  generation it began under is current. An editor notification such as
  `textDocument/didChange` is handled while the walk is in flight; the
  stage then leaves a file an editor opened since with its editor text,
  and leaves each path a later report settled on the main loop as that
  report read it (`DiskStage::leave`). A directory walk records read
  failures other than confirmed absence and does not infer deletions
  from an incomplete walk. Settled paths are indexed by path, and a file
  is left out if it or an ancestor is in that set. When an editor file
  operation needs a directory walk, its whole notification waits for the
  stage, including the deletion half of a rename. Later reports coalesce
  into the pending batch, and requests wait for its application before
  preparing work (`REQ-9868`). A batch that needs reconciliation places
  its arrivals at once with `place_arrivals`, adds them to
  `ServerState::membership` and starts a `"membership"` disk job, which
  makes a `Discovery` of the folders off the main loop; a later batch's
  job supersedes it, and the main loop applies only the latest job's
  result, and only while the watch generation it began under is current,
  through `reconcile_membership` with every waiting arrival. For a
  finite command, the worker verifies known disk files and discovers
  membership or copy identity changes off the main loop. The writer
  validates the resulting report against its current revision and
  reconciles it before analysis. Every applied discovery replaces the
  source layout with the merged layouts in workspace folder order,
  including its unread paths. Read failures other than confirmed absence
  produce a command error naming the path. Open overlays remain
  authoritative for that refresh. The files that reconciliation leaves
  waiting, an arrival or a displaced member an editor holds, stay in
  `ServerState::membership`. A reload forgets the waiting files and
  rescans. Closing a document the workspace doesn't list, such as a new
  file saved while open, or one still waiting, such as an indexed file
  an earlier copy that decodes to the same text displaced while it was
  open, waits on the same discovery, which places it as a member or
  drops it. A reconciliation that adds, removes or rejects a file, or
  only reorders the list or corrects a file's provisional metadata
  (`ChangeSummary::changed_membership`), asks for the client's refreshes
  again, because a discovery that ends after diagnostics were published
  can move a duplicate-class diagnostic from one file to another without
  adding or removing an id (`REQ-9857`, `REQ-9927`).

### Worktree delta

`vlie_workspace_git::worktree_delta(base, target, listed)`
(`vlie-workspace-git/src/delta.rs`) returns the `.java`, `.kt`, `.kts`
and build files that turn the files of one worktree into another's, as
sorted root-relative `added`, `modified` and `deleted` paths; a rename
is a deletion and an addition. It reports the method it used and the
number of files it read to compare content. It starts no `git` process
and takes no lock.

- **Build files**: Gradle scripts, and the inputs whose digests a sync
  records (`SPC-0160`): those known by place and name (`is_build_input`,
  which includes `.vlie.toml` and every file of a `buildSrc` outside its
  output directories) and those that a settings script, build script,
  POM, `maven.config` or `.bazelrc` of either tree names
  (`referenced_build_inputs`: declared version catalogs, applied
  scripts, parent and module POMs, Maven settings files and imported
  Bazel options inside the root, and configured Gradle init scripts).
  Finding them reads those files and workspace settings.
- **Candidates**: the paths the readable Git indexes track, the files a
  parallel walk of each root finds under the ignore rules, the named
  build inputs, and `listed`, the files the caller holds for `base`,
  which covers ignored ones such as generated sources. The ignore rules
  are the `.gitignore` files, `info/exclude`, and the repository's
  `core.excludesFile` or else the user's global one. The walk skips
  `.git` and nested repositories other than submodules, which it knows
  from a readable index or from a `.git` file that names a directory
  under `modules`.
- **Index comparison** (`DeltaMethod::GitIndex`): each worktree's own
  index is read with `gix-index` (versions 2 to 4, split indexes
  included), limited to the entries under the root. Every candidate is
  `lstat`ed, and files of different sizes are modified without a read.
  An entry is trusted when the file's metadata matches it and it is not
  racy; a symlink, a conflicted or intent-to-add entry and a file with
  no entry are not. Two trusted entries are compared by blob id. With
  one trusted entry, only the other file is read and its blob id is
  compared with the trusted one; the trusted file is read too when the
  match holds only after CRLF line endings are removed. With none, both
  are read.
- **Checkout conversions**: blob ids stand for the bytes on disk only
  when both worktrees convert files the same way. The `core.autocrlf`,
  `core.eol`, `core.attributesfile` and `filter` settings of the
  repository and worktree configuration, `info/attributes`, and the
  `.gitattributes` files that either index tracks or that sit at the
  root or above it are compared; when they differ, both files of every
  pair of one size are read. When an attribute file names a `filter`,
  `ident` or `working-tree-encoding`, both files are read for every pair
  with an untrusted entry.
- **Walk fallback** (`DeltaMethod::Walk`): used for both roots when
  either is not in Git or its index is missing, damaged, of an unknown
  version or hash kind (only SHA-1 is read), or names a path outside the
  worktree. A readable index of one root still names candidates.
  Different sizes mean modified, equal size and mtime mean unchanged,
  and equal size with different mtimes compares content.
- **Errors**: a root or directory that cannot be read fails the call. A
  file that cannot be read for comparison counts as modified.

### Sibling worktree delta attach

`vlie_workspace::ContentInterner` (`vlie-workspace/src/interner.rs`)
interns immutable source artifacts across sibling worktrees of one
repository. The interner is partitioned by `(TenantId, RepoGroupId)` and
keyed by `(ContentHash, Language)` to one `InternedFile` holding
`Arc<str>` decoded text and lock-free lazy slots for `Arc<ItemTree>` and
`Arc<WordFilter>` (`REQ-6223`). The Java module descriptor entry point
has its own item-tree slot since a file named `module-info.java` and an
ordinary compilation unit can parse identical text differently. The
table holds `Weak<InternedFile>` values; each loaded session retains one
strong reference per distinct key in a `SessionRetention` and tracks
distinct-session refcounts so dropping a session releases entries
referenced only by it and `ContentInterner::prune` removes dead table
slots.

Each `SourceFile` carries an optional `SharedContent` handle checked
against `(content_hash, language)` on every read.
`unversioned_item_tree`, `file_top_levels`, `indexed_file_types`,
`file_word_filter`, and `may_spell` read and populate matching in-memory
shared slots before consulting the workspace store or parsing. The
item-tree slot and its presence checks use the same Java module path
predicate as the parser. An ordinary interned `ItemTree` with the target
`FileId` is returned without cloning. For Java compact source files both
stores retain the unnamed implicit class. The reader supplies its file
stem and computes the resulting qualified implicit permits without
reparsing. `apply_vfs_changes` clears `SourceFile::shared` on deletions
and content or language edits so an edit in one worktree never reads or
mutates another worktree's artifacts.

`vlie_workspace_git::attach_sibling_workspace` and its split
off-main-loop pair `prepare_sibling_attach` / `apply_prepared_attach`
(`vlie-workspace-git/src/attach.rs`) attach a worktree to a warm
sibling's disk-only `SiblingBase` (which excludes open editor overlays):

- `worktree_delta_detailed` computes added, modified, and deleted paths
  together with the base and target `lstat` metadata already read for
  unchanged paths. Target generated-source directories are scanned
  explicitly so target-only generated files are included even when Git
  ignores them.
- Before delta or fast-rebase attach, `prepare_sibling_attach` validates
  `SiblingBase` (path-table length, relative path uniqueness, and
  `SnapshotIdentityNamespace::validate`). A corrupted snapshot is
  rejected with a warning and falls back to cold `discover_workspace`
  and `read`, rebuilding a valid `SiblingBase` on apply.
- Unchanged files whose base modification time still matches the base
  snapshot and whose target path is not a symbolic link are seeded into
  the target `Vfs` and `SourceFile` inputs from the interner without
  reading them from disk, preserving their `FileId` via
  `Vfs::reserve_snapshot_namespace` and `Vfs::intern_known_canonical`.
  `apply_workspace_scan` validates seeded preferred IDs against
  `discovered.len()` before mutating `Vfs`: a trusted shrunk subset
  covered by a validated base namespace compacts to fresh IDs while
  keeping its interned texts, whereas any corrupted or untrusted seeded
  scan discards all untrusted scan data and rebuilds via cold
  `discover_workspace` and `read`. `build_sibling_base`,
  `apply_fast_attach`, and `refresh_sibling_base` compact exported
  snapshot IDs to `0..files.len()` when `files.len() <= MAX_FILE_COUNT`
  and live IDs exceed the density bound (without mutating the live
  `Vfs`), and publish `Option<Arc<SiblingBase>>` only after full
  validation succeeds, returning `None` for unrepresentable snapshots
  (such as `files.len() > MAX_FILE_COUNT`).
- When the project model fingerprint, source roots, and source encodings
  match and no file was added, deleted, or involved in copy
  deduplication, attach rebases the base scan layout onto the target
  root and reads only the modified files. Otherwise discovery runs with
  the unchanged seeds so unchanged files still skip disk reads while
  delta files are read and interned.

### Read-only Git ref overlay

Git status, reference resolution and batched blob reads use the
`ProcessRunner` port, including the request's inherited Git environment
removals and piped batch input.

`vlie_workspace_git::bootstrap_ref_overlay`
(`vlie-workspace-git/src/ref_overlay.rs`) loads a second, read-only
`Vfs` and Salsa `Db` view representing a trusted workspace at a Git ref
without creating a physical worktree or mutating the working tree
(`REQ-6223`). Script evaluations using this view admit read-only mode;
transaction staging requires the working-tree snapshot (`SPC-0750`).

- `GitScope::ref_delta` (`vlie-workspace-git/src/git_scope.rs`) resolves
  the ref to a commit (`git rev-parse --verify --quiet <ref>^{commit}`),
  compares it against the working tree (`git diff --no-abbrev --raw -z`,
  `git ls-files --others --exclude-standard --full-name -z`, and
  `git ls-files --others --ignored --exclude-standard --full-name -z`),
  refuses any ref whose build or configuration inputs (`.vlie.toml`,
  `.vlie/project.json`, `is_build_delta_path`, inputs named by
  `vlie_sync_dispatch::referenced_build_inputs`, `.vlie/extensions/**`,
  and extension configuration files such as `lombok.config` and their
  imports) differ from the working tree with
  `GitFallback::BuildFilesChanged` naming every differing path in sorted
  order, and reads the ref's raw blobs for differing or
  working-tree-deleted `.java`, `.kt`, and `.kts` files in one
  `git cat-file --batch` call.
- `WorkingTreeSnapshot::from_workspace` captures disk-backed `Arc<str>`
  texts and `SharedContent` handles from an already-loaded working-tree
  workspace while excluding files with active editor overlays, unloaded
  lazy entries, unreadable or non-regular paths, and files whose on-disk
  metadata or content within the racy mtime window diverges from the
  retained VFS state.
- Unchanged files share their decoded `Arc<str>` (and `SharedContent`
  handle when present) with the working tree without re-reading disk;
  files changed at the ref or deleted in the working tree decode the
  ref's raw blob bytes through `DiskReader::decode_bytes` using the
  deepest source root's encoding and VFS size limit and are interned by
  their own path (canonicalizing only the parent directory so a
  working-tree symlink cannot alias a regular file from the ref); files
  absent at the ref (added, untracked, or Git-ignored `.java`, `.kt`,
  and `.kts` files in the working tree) are omitted from discovery and
  indexing.
- Module resolution synthesizes convention source roots
  (`src/main/java`, `src/main/kotlin`, `src/test/java`,
  `src/test/kotlin`) that exist only at the ref and evaluates Gradle
  `module-info.java` presence through the overlay.
- Callers analyzing a ref overlay (`vlie check --base <ref>`,
  `vlie eval --base <ref>`, `vlie run --base <ref>`, and MCP `vlie_eval`
  with `base`) never mutate the working tree, retained session state,
  editor overlays, or the persistent store's path-sensitive tables.

## Failure paths

| Failure                           | Recovery                                                                                                                                                                                                                |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Platform watcher fails / OS limit | Fall back to `PollWatcher` (2 s poll interval)                                                                                                                                                                          |
| Watcher reports an error event    | Send `Created` for each watched root; the pipeline rescans the directory, and the language server rescans it on a disk job                                                                                              |
| Discovery can't read a directory  | The members under it stay and its arrivals wait; only a directory that is gone, or a complete walk, retires a file                                                                                                      |
| Oversized source file             | Never interned; one the VFS holds leaves as a deleted file does and returns as `Created` once it fits                                                                                                                   |
| Watcher can't start at all        | `vlie check --watch` and `vlie-lsp` run on `BackgroundScanner` alone; with neither source, `vlie check --watch` fails to start                                                                                          |
| Client lacks watched-file support | `vlie-lsp` starts `NativeWatcher::forwarding_with_kind` through `WatchRuntime` on workspace roots alongside `BackgroundScanner`, preserving `ChangeKind::Deleted` events for removed directories and external ancestors |
| Bulk change (e.g. git checkout)   | Extend debounce window (500 ms, 2 s hard cap), dedup by path and content hash                                                                                                                                           |
| Bounded disk channel full (10K)   | `DiskSender` drops the event and counts it in `events_dropped_backpressure`; the next `BackgroundScanner` pass repairs the change                                                                                       |
| Reload while a batch is buffered  | The batch carries the previous watch generation and is dropped                                                                                                                                                          |
| Lazy load mismatch or failure     | `DiskTextSource` reports the disk event on `DiskSender` and `LazyText` unwinds with `salsa::Cancelled::Local`; the pipeline applies the change on the next revision                                                     |
| Corrupted snapshot preferred IDs  | `prepare_sibling_attach` and `apply_workspace_scan` reject corrupted snapshots or seeds before mutating `Vfs` and rebuild via cold discovery; unpublishable snapshots return `None`                                     |
