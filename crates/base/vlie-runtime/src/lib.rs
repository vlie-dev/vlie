// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Process scheduler, async context, cancellation handles, confined
//! filesystem, telemetry counters, and OsPathProbe.
//!
//! Process runtime primitives: bounded analysis scheduler, async context and
//! cancellation, confined atomic filesystem publication, disk-backed archive
//! hashing, OS memory and telemetry counters, and stack-size policy.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | Buffered atomic publication supports seeking and replaces the entire file. | a pure data structure or algorithm | REQ-8627 | `tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs::atomic_replaces_the_whole_file` |
//! | Exclusive renames refuse a destination created before the final move. | an error path that no source file can reach | REQ-0677 | `tests/crates/vlie-runtime-tests/tests/it/filesystem_handle_contract.rs::exclusive_rename_refuses_a_late_destination` |
//! | Batch and background saturation leaves an interactive worker free. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-runtime-tests/tests/it/scheduler.rs::saturated_lanes_leave_an_interactive_worker` |
//! | The end of a session cancels its detached tasks on a shared runtime. | concurrency or cancellation | REQ-9959 | `tests/crates/vlie-runtime-tests/tests/it/context.rs::ending_a_session_cancels_only_its_detached_tasks` |
//! | A transient archive result is never shared with another caller holding the same requested key. | concurrency or cancellation | REQ-3115 | `tests/crates/vlie-runtime-tests/tests/it/archive_memo_contract.rs::archive_memo_does_not_share_another_callers_transient_result` |
//! | A settled archive digest is read once across classpath scans and opened readers. | pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-runtime-tests/tests/it/archive_hash_work_contract.rs::settled_archive_digest_is_shared_by_the_scan_and_open_readers` |
//! | A resized block that is freed is not retained by its span. | a pure data structure or algorithm | REQ-3909 | `tests/crates/vlie-runtime-tests/tests/it/alloc_span_contract.rs::a_resized_and_freed_block_is_not_retained` |
//! | A stack size that is not Unicode warns like any other malformed one. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-runtime-tests/tests/it/depth.rs::a_stack_size_that_is_not_unicode_warns` |
//! | A directory that two Windows variables name is searched once for JDKs. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-runtime-tests/tests/it/jdk_system_roots_contract.rs::each_program_files_directory_is_searched_once` |

pub mod alloc_stats;
pub mod archive_hash;
pub mod archive_memo;
pub mod cancellation;
pub mod context;
pub mod counters;
pub mod depth;
pub mod evaluation;
pub mod filesystem;
pub mod fs;
pub mod isolation;
pub mod jdk;
pub mod memory;
pub mod path_probe;
pub mod phase_spans;
pub mod scheduler;
pub mod stage_spans;

pub use archive_hash::{
    class_directory_snapshot, hash_archive, hash_authorized_classpath_entry_cached,
    hash_classpath_entry, hash_classpath_entry_cached, hash_file, hash_open_archive_cached,
};
pub use path_probe::OsPathProbe;

/// The feature version of the JDK installed at `home`, read from the
/// `JAVA_VERSION` entry of its `release` file.
pub fn jdk_feature_version(home: &std::path::Path) -> Option<u32> {
    use std::io::Read as _;
    let mut release = String::new();
    filesystem::open_read(&home.join("release"))
        .ok()?
        .read_to_string(&mut release)
        .ok()?;
    vlie_core::parse_jdk_release_feature_version(&release)
}
