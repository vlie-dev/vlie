// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Virtual file system layer for the Vlie platform.
//!
//! Provides a unified abstraction over file contents (disk, editor buffers, generated sources)
//! with snapshot-consistent views, content hashing, and a dual-channel change pipeline.

#[cfg(test)]
use vlie_test_support as _;

mod channel;
mod debouncer;
mod encoding;
mod exclusion;
mod pipeline;
mod reader;
mod registry;
mod scanner;
mod text_source;
mod types;
mod validate;
mod vfs;
mod watcher;

pub use channel::{DiskReceiver, DiskSender, OverlaySender, disk_channel};
pub use debouncer::{CoalescedEvents, Debouncer, DiskBatch, coalesce, spawn_disk_batcher};
pub use encoding::{Decoded, EditableSource, SourceEncoding};
pub use exclusion::{ExclusionSet, walk_unignored_sources};
pub use pipeline::{
    ChangePipeline, DISK_EVENT_CHANNEL_CAPACITY, PipelineMetrics, PipelineSenders, SentinelChecker,
};
pub use reader::{DiskRead, DiskReader, is_confirmed_absent, read_bytes};
pub use registry::{FileDurability, SourceRootId, SourceRootRegistry};
pub use scanner::{
    BackgroundScanner, Discover, KnownFile, KnownFileScan, ScanSnapshot, ScanTrigger,
    ScannerHandle, SnapshotRequest, scan_known_files, scan_known_files_with_errors,
    scan_source_names,
};
pub use text_source::{DiskTextSource, LazyTextError, TextLoad};
pub use types::{
    ChangeEvent, ChangeKind, FileContent, FileLanguage, FileSource, OverlayEdit, RawFileEvent,
    VfsEntry,
};
pub use validate::{DiskStage, DiskValidation, ValidatedChange};
pub use vfs::{OverlayRemoval, Vfs};
pub use vlie_common::{ContentHash, FileId};
pub use watcher::NativeWatcher;
