// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public runtime scheduler, cancellation, confined filesystem, and
//! telemetry tests.

use vlie_test_support as _;

mod archive_hash;
mod archive_memo;
mod atomic_files;
mod context;
mod counters;
mod depth;
mod isolation;
mod phase_spans;
mod publication;
mod scheduler;
mod stage_spans;
mod windows_filesystem;
#[cfg(feature = "alloc-stats")]
mod alloc_span_contract;
#[cfg(unix)]
mod archive_hash_work_contract;
mod archive_memo_contract;
mod once_per_context_contract;
mod stack_config_contract;
#[cfg(unix)]
mod directory_sync_contract;
mod jdk_system_roots_contract;
mod scheduler_workers_contract;
mod filesystem_handle_contract;
mod publication_handle_contract;
