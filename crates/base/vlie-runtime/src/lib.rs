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
//! | A file is replaced as a whole, or not at all. | a pure data structure or algorithm | REQ-8627 | `tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs::atomic_replaces_the_whole_file` |
//! | A new file appears under its name only when it is complete. | a pure data structure or algorithm | REQ-8627 | `tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs::a_new_file_appears_when_it_is_complete` |
//! | A write or flush that fails before publication leaves the old file and no temporary one. | an error path that no source file can reach | REQ-8627 | `tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs::a_failure_before_publication_preserves_the_old_file` |
//! | Only a filesystem that cannot flush a directory is excused from it. | an error path that no source file can reach | REQ-8627 | `tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs::only_an_unsupported_directory_sync_is_ignored` |
//! | A temporary file that a killed process left behind is neither used nor removed. | an error path that no source file can reach | REQ-8627 | `tests/crates/vlie-runtime-tests/tests/it/atomic_files.rs::a_leftover_temporary_file_is_neither_used_nor_removed` |
//! | A confined worker reads in the roots it is granted and changes the workspace alone. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/confined/grants.rs::each_operation_stays_in_the_roots_it_is_granted` |
//! | A grant is the directory that was validated, whoever takes its name later. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/confined/grants.rs::a_grant_follows_its_directory_and_not_its_name` |
//! | A path with a step to its parent is refused before anything is opened. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/confined/filesystem_handle_contract.rs::authorized_handles_reject_parent_traversal` |
//! | A confined worker follows no link, at the end of a path or within it. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/confined/links.rs::a_link_is_refused_at_the_end_of_a_path_and_within` |
//! | A name that becomes a link or a FIFO after it was looked at is refused. | concurrency or cancellation | — | `tests/crates/vlie-runtime-tests/tests/confined/links.rs::a_name_that_changes_after_the_look_is_refused` |
//! | A tree is removed without following what it holds. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/confined/filesystem_handle_contract.rs::authorized_cleanup_unlinks_special_entries_without_following_them` |
//! | A move takes no name that is in use, also where it is one exclusive rename. | an error path that no source file can reach | REQ-0677 | `tests/crates/vlie-runtime-tests/tests/confined/filesystem_handle_contract.rs::exclusive_rename_refuses_a_late_destination` |
//! | Of several moves to one name one succeeds, and the other files stay. | concurrency or cancellation | REQ-0677 | `tests/crates/vlie-runtime-tests/tests/confined/filesystem_handle_contract.rs::of_several_moves_to_one_name_one_succeeds` |
//! | A move that cannot be finished is undone, in a standalone process too. | an error path that no source file can reach | REQ-0677 | `tests/crates/vlie-runtime-tests/tests/it/filesystem.rs::a_refused_step_leaves_the_files_of_a_standalone_process` |
//! | A file is moved, replaced and seen without the right to read it. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/confined/changes.rs::a_file_without_permissions_is_moved_replaced_and_seen` |
//! | A report is published in the directory that was opened for it. | concurrency or cancellation | REQ-9501 | `tests/crates/vlie-runtime-tests/tests/confined/publication_handle_contract.rs::publication_stays_in_the_opened_parent_when_its_name_is_replaced` |
//! | A report keeps the permissions of the one it replaces. | a pure data structure or algorithm | REQ-9501 | `tests/crates/vlie-runtime-tests/tests/it/publication.rs::a_report_gets_the_mode_of_the_one_it_replaces_or_of_a_new_file` |
//! | A settled archive is read once by classpath scans and opened readers. | a pure data structure or algorithm | REQ-3108 | `tests/crates/vlie-runtime-tests/tests/it/archive_hash.rs::settled_archive_digest_is_shared_by_the_scan_and_open_readers` |
//! | An archive that changes while it is read has no digest. | concurrency or cancellation | REQ-3108 | `tests/crates/vlie-runtime-tests/tests/it/archive_hash.rs::an_archive_that_changes_while_it_is_read_is_refused` |
//! | A class directory is known by the names and contents of its classes and services. | a pure data structure or algorithm | REQ-3107 | `tests/crates/vlie-runtime-tests/tests/it/archive_hash.rs::a_class_directory_is_known_by_its_names_and_contents` |
//! | A failed read keeps the kind of its error and is not remembered. | an error path that no source file can reach | REQ-3108 | `tests/crates/vlie-runtime-tests/tests/it/archive_hash.rs::a_failed_read_keeps_its_kind_and_is_not_shared` |
//! | The archive memo keeps the keys that were used last, up to its capacity. | a property over generated input | REQ-3115 | `tests/crates/vlie-runtime-tests/tests/it/archive_memo.rs::archive_memo_agrees_with_a_list_of_recent_keys` |
//! | Callers that miss one archive together share one build. | concurrency or cancellation | REQ-3115 | `tests/crates/vlie-runtime-tests/tests/it/archive_memo.rs::archive_memo_shares_concurrent_misses_under_eviction_pressure` |
//! | A transient archive result is given to its builder alone. | concurrency or cancellation | REQ-3115 | `tests/crates/vlie-runtime-tests/tests/it/archive_memo.rs::archive_memo_does_not_share_another_callers_transient_result` |
//! | A caller that waits for a build that unwinds builds in its turn. | concurrency or cancellation | REQ-3117 | `tests/crates/vlie-runtime-tests/tests/it/archive_memo.rs::a_waiting_caller_survives_the_unwind_of_the_builder` |
//! | A checkpoint unwinds a stopped call and no other. | concurrency or cancellation | — | `tests/crates/vlie-runtime-tests/tests/it/cancellation.rs::a_checkpoint_unwinds_only_a_stopped_call` |
//! | Work carried to another thread runs in the call it was handed over in. | concurrency or cancellation | — | `tests/crates/vlie-runtime-tests/tests/it/cancellation.rs::carried_work_runs_in_the_call_it_was_handed_over_in` |
//! | The end of a session cancels its detached tasks on a shared runtime. | concurrency or cancellation | REQ-9959 | `tests/crates/vlie-runtime-tests/tests/it/context.rs::ending_a_session_cancels_only_its_detached_tasks` |
//! | A task works for its caller on every poll. | concurrency or cancellation | REQ-9956 | `tests/crates/vlie-runtime-tests/tests/it/context.rs::a_task_works_in_its_context_on_every_poll` |
//! | A report made once for each caller keeps nothing of a caller that is gone. | a pure data structure or algorithm | — | `tests/crates/vlie-runtime-tests/tests/allocations.rs::ended_contexts_give_their_memory_back` |
//! | Full batch and background lanes leave a worker for interactive work. | concurrency or cancellation | REQ-1300 | `tests/crates/vlie-runtime-tests/tests/it/scheduler.rs::saturated_lanes_leave_an_interactive_worker` |
//! | Every size of pool keeps a worker that no lane with a limit can take. | a pure data structure or algorithm | REQ-1300 | `tests/crates/vlie-runtime-tests/tests/it/scheduler.rs::every_size_of_pool_keeps_a_worker_for_interactive_work` |
//! | Work on the pool keeps the caller, the lane and no stop flag. | concurrency or cancellation | REQ-9956 | `tests/crates/vlie-runtime-tests/tests/it/scheduler.rs::work_on_the_pool_keeps_its_caller` |
//! | Interactive work does not purge the allocator, and other work does. | concurrency or cancellation | REQ-9883 | `tests/crates/vlie-runtime-tests/tests/scheduler.rs::interactive_work_does_not_purge_allocator` |
//! | The panic hook sees whether its own thread recovers from the panic. | concurrency or cancellation | — | `tests/crates/vlie-runtime-tests/tests/it/isolation.rs::the_panic_hook_sees_the_boundary_of_its_own_thread` |
//! | A snapshot difference finds each counter wherever it stood before. | a pure data structure or algorithm | REQ-3912 | `tests/crates/vlie-runtime-tests/tests/it/counters.rs::delta_finds_a_counter_wherever_it_stood_before` |
//! | A stage counts only the checks that no setting turns off. | a pure data structure or algorithm | REQ-3915 | `tests/crates/vlie-runtime-tests/tests/it/counters.rs::a_stage_counts_the_checks_that_no_setting_turns_off` |
//! | Nested time is charged to the innermost phase alone. | a pure data structure or algorithm | REQ-3912 | `tests/crates/vlie-runtime-tests/tests/it/phase_spans.rs::nested_time_goes_to_the_innermost_phase` |
//! | A frame belongs only to its own timeline. | a pure data structure or algorithm | REQ-3912 | `tests/crates/vlie-runtime-tests/tests/it/phase_spans.rs::a_frame_belongs_only_to_its_timeline` |
//! | A span closed late charges no other open span. | a pure data structure or algorithm | REQ-3912 | `tests/crates/vlie-runtime-tests/tests/it/phase_spans.rs::a_guard_dropped_after_its_outer_span_leaves_the_others_open` |
//! | A stage that unwinds reports no completion. | concurrency or cancellation | REQ-8877 | `tests/crates/vlie-runtime-tests/tests/it/stage_spans.rs::unwinding_closes_the_stage_without_a_completion` |
//! | An allocation span is charged for its own thread alone, in a build that counts. | concurrency or cancellation | REQ-3909 | `tests/crates/vlie-runtime-tests/tests/allocations.rs::a_span_is_charged_for_its_own_thread_alone` |
//! | A resized block that is freed is not retained by its span, in a build that counts. | a pure data structure or algorithm | REQ-3909 | `tests/crates/vlie-runtime-tests/tests/allocations.rs::a_resized_and_freed_block_is_not_retained` |
//! | A build without `alloc-stats` counts nothing and says so. | a pure data structure or algorithm | REQ-3909 | `tests/crates/vlie-runtime-tests/tests/allocations.rs::a_build_without_the_feature_counts_nothing` |
//! | A failed allocation records a request and leaves the previous live allocation intact. | a pure data structure or algorithm | REQ-3909 | `tests/crates/vlie-runtime-tests/tests/allocations.rs::a_refused_allocation_is_a_request_and_no_block` |
//! | Windows filesystem reads reject named pipes and devices. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/it/windows_filesystem.rs::authorized_handles_reject_windows_named_pipe_and_device` |
//! | Pages that a file backs are resident and not private. | a pure data structure or algorithm | — | `tests/crates/vlie-runtime-tests/tests/memory.rs::mapped_file_pages_are_not_private` |
//! | A memory figure that the system withholds is absent, not zero. | an error path that no source file can reach | — | `tests/crates/vlie-runtime-tests/tests/memory.rs::a_figure_that_the_system_withholds_is_none` |
//! | The stack size follows its variable, within limits and with a warning. | configuration, project-model or command-line parsing | REQ-9954 | `tests/crates/vlie-runtime-tests/tests/it/depth.rs::the_stack_size_comes_from_its_variable` |
//! | Each thread has a nesting budget of its own. | a pure data structure or algorithm | REQ-9889 | `tests/crates/vlie-runtime-tests/tests/it/depth.rs::each_thread_has_a_budget_of_its_own` |
//! | A word that names no evaluation mode is refused, whatever it resembles. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-runtime-tests/tests/it/evaluation.rs::a_mode_is_named_by_its_words_alone` |
//! | A directory that two Windows variables name is searched once for JDKs. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-runtime-tests/tests/it/jdk.rs::each_program_files_directory_is_searched_once` |
//! | A linked `java` launcher leads to the JDK it lies in. | configuration, project-model or command-line parsing | — | `tests/crates/vlie-runtime-tests/tests/it/jdk.rs::a_linked_launcher_leads_to_its_jdk` |
//! | Every spelling of a classpath entry resolves to one path. | a port contract or isolated crate boundary using `vlie-test-mocks` | — | `tests/crates/vlie-runtime-tests/tests/it/path_probe.rs::the_probe_resolves_every_spelling_to_one_path` |
//!
//! Failures that no file, permission or limit brings about are injected on
//! Linux, where a filter of the kernel answers a system call with an error, so
//! the exclusive rename and the disk errors have no test on macOS. The Windows
//! adapter of [`filesystem`] is tested on Windows by the tests that share their
//! cases with Unix. A directory listing that names no kind for an entry, which
//! some filesystems give, has no test: a filter can't change what a call
//! returns.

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
    class_directory_snapshot, hash_authorized_classpath_entry_cached, hash_classpath_entry_cached,
    hash_file, hash_open_archive_cached,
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
