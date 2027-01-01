// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public virtual filesystem, editor overlays, change pipeline, and
//! watcher tests.
//!
//! The file system integration tests, built as one test binary so a change
//! relinks one executable instead of one per file. `confined_reader` stays its
//! own binary, because it confines its whole process to a few directories.

use vlie_test_support as _;

mod change_pipeline;
mod pipeline_ordering;
mod public_api;
mod vfs;
mod vfs_reader_limits;
mod vfs_disk_channel_contract;
mod vfs_disk_batcher_contract;
mod vfs_encoding_contract;
mod vfs_disk_stage_admission;
mod vfs_watcher_event_contract;
mod vfs_scanner_contract;
mod vfs_identity_namespace_contract;
