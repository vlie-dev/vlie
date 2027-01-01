// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Canonical file interning, editor overlays, encoding decode,
//! TextLoader / DiskReader, native watcher, and ChangePipeline
//! (SPC-0140).
//!
//! Provides a unified abstraction over file contents (disk, editor buffers, generated sources)
//! with snapshot-consistent views, content hashing, and a dual-channel change pipeline.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Sparse snapshot storage keeps O(file_count) entries and deterministic ascending order in `all_files` and `snapshot_for_scanner`. | a pure data structure or algorithm | REQ-8253 | `vfs::tests/crates/vlie-vfs-tests/tests/it/vfs_identity_namespace_contract.rs::sparse_validated_snapshot_keeps_sparse_entry_storage_and_ascending_order` |
//! | Unreserved, invalid, and reserved preferred IDs never advance the VFS allocator. | an error path that no source file can reach | REQ-8253 | `vfs::tests/crates/vlie-vfs-tests/tests/it/vfs_identity_namespace_contract.rs::unreserved_and_reserved_preferred_ids_never_advance_allocator` |
//! | The VFS allocator issues `FileId::MAX` once and refuses allocation at the reserved boundary without wrapping. | an error path that no source file can reach | REQ-8253 | `vfs::tests/crates/vlie-vfs-tests/tests/it/vfs_identity_namespace_contract.rs::allocator_issues_max_once_and_panics_at_reserved_boundary` |
//! | The VFS allocator skips occupied primary and compilation-view candidates. | a pure data structure or algorithm | REQ-8253 | `vfs::tests/crates/vlie-vfs-tests/tests/it/vfs_identity_namespace_contract.rs::allocator_skips_occupied_primary_and_view_candidates` |
//! | Preferred IDs never collide with existing compilation views. | a pure data structure or algorithm | REQ-8253 | `tests/it/vfs.rs::preferred_id_never_collides_with_an_existing_compilation_view` |
//! | Temporary VFS clones allocate disjoint valid IDs concurrently and reuse prior clone IDs safely. | concurrency or cancellation | REQ-8253 | `tests/it/vfs.rs::concurrent_clones_allocate_disjoint_valid_file_ids` |
//! | Sparse overlay edits reject unregistered, reserved, and gap IDs and suppress disk events on overlaid views. | an error path that no source file can reach | REQ-1085 | `tests/it/vfs.rs::sparse_overlay_rejects_unregistered_ids_and_ignores_disk_events` |

/// Channel operations.
pub mod channel;
mod debouncer;
/// Encoding operations.
pub mod encoding;
mod exclusion;
mod pipeline;
/// Reader operations.
pub mod reader;
mod registry;
/// Scanner operations.
pub mod scanner;
mod text_source;
mod types;
/// Validate operations.
pub mod validate;
mod vfs;
/// Watcher operations.
pub mod watcher;

pub use channel::{DiskReceiver, DiskSender, OverlaySender, disk_channel};
pub use debouncer::{CoalescedEvents, Debouncer, DiskBatch, coalesce, spawn_disk_batcher};
pub use encoding::{Decoded, EditableSource, SourceEncoding};
pub use exclusion::{ExclusionSet, walk_unignored_sources};
pub use pipeline::{ChangePipeline, DISK_EVENT_CHANNEL_CAPACITY, PipelineMetrics, PipelineSenders};
pub use reader::{DiskRead, DiskReader, is_confirmed_absent, read_bytes};
pub use registry::{FileDurability, SourceRootId, SourceRootRegistry};
pub use scanner::{
    BackgroundScanner, Discover, KnownFile, KnownFileScan, ScanSnapshot, ScanTrigger,
    ScannerHandle, SnapshotRequest, scan_known_files_with_errors, scan_source_names,
};
pub use text_source::{DiskTextSource, LazyTextError, TextLoad};
pub use types::{ChangeEvent, ChangeKind, FileLanguage, OverlayEdit, RawFileEvent};
pub use validate::{DiskStage, DiskStagePlan, DiskValidation, ValidatedChange};
pub use vfs::{OverlayRemoval, Vfs};
pub use vlie_core::{ContentHash, FileId, SnapshotIdentityError, SnapshotIdentityNamespace};
pub use watcher::NativeWatcher;
