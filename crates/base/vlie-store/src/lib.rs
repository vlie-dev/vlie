// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace and shared library LMDB environments (heed) with versioned
//! rkyv tables and PersistedReader (SPC-0175).
//!
//! The persistent store: one LMDB environment holding Vlie's indexes and
//! caches across restarts.
//!
//! The store holds inputs to the in-memory Salsa graph and never the graph
//! itself (REQ-1041): item trees and index entries keyed by a file's content
//! hash, some with its path in the worktree, and library stubs and indexes
//! keyed by archive content hash. A caller uses a value only when the key's
//! content hash matches, so a result never depends on whether the store was
//! warm (REQ-8304).
//!
//! The worktrees of one repository share one store (REQ-6223). No key names
//! the worktree that wrote an entry, each checkout records the content its
//! files hold, and [`Store::reclaim`] removes what none of them needs.
//!
//! LMDB gives the crash and concurrency behavior directly. A write
//! transaction commits atomically, so a killed writer leaves the last
//! committed state (REQ-9898). Readers never block, and one writer at a time
//! is serialized across processes, so the server and a `vlie check` run share
//! one store (REQ-9899). An instance waits at most two seconds for the write
//! lock a peer holds, and runs read-only past that (REQ-8634); the operating
//! system releases the lock of a process that died, so a dead holder never
//! leaves it stale (REQ-8635).
//!
//! Every value carries an xxHash3 checksum of its payload. LMDB trusts the
//! bytes it maps, so a value whose checksum fails marks the store corrupt: the
//! read reports a miss, every later read in the process misses, and the next
//! open clears the store and rebuilds it (REQ-8628).
//!
//! Builds of different value formats share one store: each process
//! declares the version it reads and writes a table in, and the store keeps
//! that version's entries under their own key prefix, so no build clears or
//! reads another's (REQ-1162).
//!
//! Explicit maintenance inspects retained versions without creating a
//! missing store. Physical compaction and clearing hold exclusive writer
//! and recovery locks; a process with a live mapping prevents replacement.
//!
//! # Testing
//!
//! | Invariant | Category (REQ-9420) | Requirement | Test |
//! | :-- | :-- | :-- | :-- |
//! | An entry comes back under its own key alone, whatever keys the table's. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/table.rs::entries_of_every_keying_come_back_under_their_own_keys` |
//! | The keys of two files are never equal, and none starts another's. | a property over generated input | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/table.rs::keys_of_two_files_never_collide_or_start_each_other` |
//! | Every table name resolves to its table alone. | a pure data structure or algorithm | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/table.rs::every_table_name_resolves_to_its_table_alone` |
//! | Stored ranges are ordered and stored file IDs are neither reserved nor invalid, or the store is set aside. | an error path that no source file can reach | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/archived_coordinates.rs::a_stored_coordinate_that_cannot_be_sets_the_store_aside_until_it_is_reopened` |
//! | The store equals a map after any sequence of writes, removals, failed writes and reopenings. | a property over generated input | REQ-9898 | `tests/crates/vlie-store-tests/tests/it/values.rs::random_writes_leave_the_store_equal_to_a_map` |
//! | A value whose checksum, structure or meaning is wrong sets the store aside and answers no key of the read. | an error path that no source file can reach | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/values.rs::a_damaged_value_empties_the_answer_for_every_key` |
//! | A failed update keeps the stored value. | an error path that no source file can reach | REQ-9898 | `tests/crates/vlie-store-tests/tests/it/values.rs::a_failed_update_keeps_the_stored_value` |
//! | A callback that panics leaves no transaction and no lock behind. | an error path that no source file can reach | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/values.rs::a_panicking_caller_leaves_no_transaction_behind` |
//! | Builds of two value formats never read, remove or replace each other's entries. | a pure data structure or algorithm | REQ-0772, REQ-1162 | `tests/crates/vlie-store-tests/tests/it/versions.rs::builds_that_take_turns_keep_each_others_entries` |
//! | A table keeps its four versions declared last, in the order of their declarations. | a pure data structure or algorithm | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/versions.rs::a_table_keeps_its_four_latest_versions` |
//! | The version declared last is the latest one, also after the clock went back. | a pure data structure or algorithm | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/versions.rs::a_version_declared_after_the_clock_went_back_is_the_latest` |
//! | A malformed version declaration sets the store aside before anything is removed. | an error path that no source file can reach | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/versions.rs::a_malformed_declaration_sets_the_store_aside_before_anything_is_removed` |
//! | A removal by prefix or by predicate keeps the keys beside it and every other version. | a pure data structure or algorithm | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/versions.rs::a_removal_keeps_adjacent_keys_and_other_versions` |
//! | A write larger than the map runs again from its start in a larger one. | a pure data structure or algorithm | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/map_growth.rs::a_write_that_grows_the_map_runs_again_from_the_start` |
//! | A write larger than the largest map fails and leaves the store in use. | an error path that no source file can reach | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/map_growth.rs::a_write_larger_than_the_largest_map_fails_alone` |
//! | Reads beside a growing map see whole values. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/map_growth.rs::reads_beside_a_growing_map_see_whole_values` |
//! | One process has one handle on a directory, by any of its names. | a pure data structure or algorithm | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/opening.rs::a_link_to_the_directory_opens_the_same_store` |
//! | A slow opening holds up its own directory alone. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/opening.rs::a_slow_opening_holds_up_its_own_directory_alone` |
//! | Closing, reopening and inspecting at once neither deadlock nor open a store twice. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/opening.rs::concurrent_last_drop_reopen_and_inspect_never_deadlock_or_duplicate` |
//! | A format-3 writer paused with a short commit cannot quarantine or alter the current store. | concurrency or cancellation | REQ-1162, REQ-9899 | `tests/crates/vlie-store-tests/tests/it/processes/crashes.rs::an_unreserved_format_three_writer_cannot_quarantine_the_current_store` |
//! | A store with its tables opens read-only beside a writing peer, and never waits past the limit. | concurrency or cancellation | REQ-8634 | `tests/crates/vlie-store-tests/tests/it/opening.rs::a_store_with_its_tables_opens_read_only_beside_a_peers_write` |
//! | A store is rebuilt only when no peer has it open. | concurrency or cancellation | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/opening.rs::a_store_in_use_by_a_peer_is_not_rebuilt_under_it` |
//! | A data file without a valid header is rebuilt by the next opening. | an error path that no source file can reach | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/opening.rs::a_damaged_data_file_is_rebuilt_by_the_next_opening` |
//! | A store with an overwritten page is read right or rebuilt, and never stays damaged. | a property over generated input | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/opening.rs::a_store_with_an_overwritten_page_is_read_right_or_rebuilt` |
//! | An environment is open for as long as a lease of any kind is held. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/leases.rs::every_kind_of_lease_and_its_copies_keep_the_store_open` |
//! | The open environments are those with live leases, however many a session went through. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/leases.rs::worktree_and_configuration_churn_keeps_open_environments_bounded_by_live_leases` |
//! | A finished read releases its reader slot while its thread lives. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/leases.rs::sequential_reads_on_different_threads_reuse_one_reader_slot` |
//! | A failed opening or write leaves no lease and no handle. | an error path that no source file can reach | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/leases.rs::failed_open_and_failed_write_leave_no_lease_behind` |
//! | An archive's entries stay exactly as long as some location holds its content. | a property over generated input | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/archives.rs::random_updates_leave_the_entries_of_held_contents` |
//! | A location accepts entries of the content it holds alone. | a pure data structure or algorithm | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/archives.rs::a_location_accepts_the_content_it_holds_alone` |
//! | A publisher that began before a retirement can't publish the retired content. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::a_delayed_publisher_keeps_retired_content_rejected_until_it_ends` |
//! | A publisher that registers during a retirement finds its marker. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::a_publisher_that_registers_during_a_retirement_finds_its_marker` |
//! | The oldest live publisher of any process decides which markers stay. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::the_oldest_of_several_peers_decides` |
//! | A publisher that can't be read keeps every marker. | an error path that no source file can reach | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::an_unreadable_publisher_keeps_every_marker` |
//! | The markers stay bounded however many contents retire. | a pure data structure or algorithm | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::markers_stay_bounded_across_repeated_retirement_and_publication` |
//! | A publisher's file is locked from the moment a peer can see it. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::an_opening_store_never_shows_an_unlocked_publisher_file` |
//! | A malformed retirement sequence or marker fails the write as corrupt. | an error path that no source file can reach | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/publishers.rs::malformed_retirement_metadata_fails_as_corrupt` |
//! | Invalid store limits are rejected before creating directories. | an error path that no source file can reach | REQ-8634 | `tests/crates/vlie-store-tests/tests/it/opening.rs::invalid_limits_never_touch_the_store_directory` |
//! | A writer that waited for its limit runs read-only until a write finds the lock free. | concurrency or cancellation | REQ-8634 | `tests/crates/vlie-store-tests/tests/it/writer_lock.rs::a_writer_that_gives_up_runs_read_only_until_the_lock_is_free` |
//! | A lock file the file system refuses fails the write and is no peer's lock. | an error path that no source file can reach | REQ-8634 | `tests/crates/vlie-store-tests/tests/it/writer_lock.rs::a_lock_file_that_cannot_be_read_fails_the_write_as_an_io_error` |
//! | Waiting writers take turns in the order they arrived. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/writer_lock.rs::waiting_writers_take_turns_in_the_order_they_arrived` |
//! | A waiter that died or fell silent holds up nobody. | concurrency or cancellation | REQ-8635 | `tests/crates/vlie-store-tests/tests/it/writer_lock.rs::a_record_of_a_dead_or_silent_waiter_holds_up_nobody` |
//! | Pages a commit counts and never wrote are no damage. | a pure data structure or algorithm | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/extent.rs::pages_freed_by_the_transaction_that_took_them_are_no_loss` |
//! | The mapped backing file reserves its extent and trims the unused tail after unmap. | concurrency or cancellation | REQ-9898 | `tests/crates/vlie-store-tests/tests/it/extent.rs::mapped_publication_reserves_and_trims_after_close` |
//! | A file short of its commit is rebuilt. | an error path that no source file can reach | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/extent.rs::a_closed_file_cut_between_two_pages_is_rebuilt` |
//! | A file short of its commit is corrupt even while a writer holds its lock. | concurrency or cancellation | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/extent.rs::a_short_file_is_corrupt_even_while_a_writer_holds_the_lock` |
//! | A file cut off at any place sets the store aside at its next use. | an error path that no source file can reach | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/extent.rs::a_file_cut_off_under_a_live_store_sets_it_aside` |
//! | A read beside the cut hands out none of its values. | an error path that no source file can reach | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/extent.rs::a_file_cut_off_during_a_read_discards_every_value_of_it` |
//! | The loss of any one page ends the lookup that meets it, and never the process. | a property over generated input | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/lost_pages.rs::lookups_of_values_survive_the_loss_of_any_page` |
//! | A cut beside scans and lookups on many threads ends no process. | concurrency or cancellation | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/truncation_races.rs::a_cut_beside_scans_for_presence_ends_no_process` |
//! | The records of references and of their holders equal a map after any changes. | a property over generated input | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/references.rs::random_changes_leave_the_references_of_a_map` |
//! | Of two replacements at once, one decides the whole set. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/references.rs::concurrent_replacements_leave_one_requested_set` |
//! | An unchanged set writes nothing but a stale time. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/references.rs::an_unchanged_replacement_writes_only_to_keep_its_time_current` |
//! | Reclaim removes the entries that no checkout references and that are older than the limit, and no other. | a property over generated input | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim.rs::random_mixes_leave_the_entries_in_use` |
//! | A checkout whose directory is gone gives up its references. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim.rs::a_deleted_checkout_gives_up_its_references` |
//! | A malformed record fails the pass instead of holding it up forever. | an error path that no source file can reach | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim.rs::malformed_records_fail_the_pass_as_corrupt` |
//! | Every step of a pass is bounded, however much the store holds. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps.rs::every_step_is_bounded_however_much_the_store_holds` |
//! | What a checkout took up between the scan and the write of a step stays. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps.rs::an_entry_taken_up_after_the_scan_stays` |
//! | A failed step changes nothing, and the next pass finishes the work. | an error path that no source file can reach | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps.rs::a_failed_step_leaves_the_store_consistent_and_the_next_pass_finishes` |
//! | An abandoned scheduled pass leaves a lease that expires without blocking drop. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_schedule.rs::dropping_a_scheduled_pass_leaves_lease_recovery_to_the_next_caller` |
//! | Explicit cancellation releases the scheduling claim and a failed cancellation leaves it recoverable. | an error path that no source file can reach | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_schedule.rs::cancel_releases_only_the_claim_it_can_finish` |
//! | One of many callers runs the scheduled pass. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_schedule.rs::one_of_many_callers_runs_the_scheduled_pass` |
//! | A group keeps the four stores each live checkout opened last. | a pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/retention.rs::overlapping_histories_keep_each_live_checkouts_latest_stores` |
//! | A store in use is never pruned. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/retention.rs::a_store_in_use_stays_until_it_is_closed` |
//! | Only an unused store that holds nothing of someone else's is removed from a former location. | a pure data structure or algorithm | REQ-0772 | `tests/crates/vlie-store-tests/tests/it/old_locations.rs::a_store_with_a_file_of_someone_else_stays_whole` |
//! | A store named by a project stays for a week after its last use. | a pure data structure or algorithm | REQ-0772 | `tests/crates/vlie-store-tests/tests/it/old_locations.rs::a_store_used_within_the_limit_stays` |
//! | An inspection counts what a store holds, by table and version. | a pure data structure or algorithm | REQ-8620 | `tests/crates/vlie-store-tests/tests/it/maintenance.rs::an_inspection_counts_what_an_open_and_a_closed_store_hold` |
//! | A compaction shrinks the file and keeps every entry of every version. | a pure data structure or algorithm | REQ-8620 | `tests/crates/vlie-store-tests/tests/it/maintenance.rs::a_compaction_shrinks_the_file_and_keeps_every_version` |
//! | No operation creates a store that isn't there. | an error path that no source file can reach | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/maintenance.rs::a_missing_store_is_reported_and_not_created` |
//! | A store that a peer has open is neither replaced nor removed. | concurrency or cancellation | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/maintenance.rs::a_store_a_peer_has_open_is_neither_compacted_nor_cleared` |
//! | A damaged store is reported as corrupt, and only a clearing changes it. | an error path that no source file can reach | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/maintenance.rs::a_damaged_closed_store_is_corrupt_and_stays_as_it_is` |
//! | Compaction trims bytes reserved by an interrupted publication. | a pure data structure or algorithm | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/maintenance.rs::a_compaction_trims_a_reserved_tail` |
//! | An explicit reclaim pass keeps another pass's scheduling claim. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_schedule.rs::an_explicit_pass_keeps_another_pass_scheduling_claim` |
//! | A writer killed at any moment preserves every completed write. | concurrency or cancellation | REQ-9898 | `tests/crates/vlie-store-tests/tests/it/processes/crashes.rs::a_killed_writer_never_corrupts_the_store` |
//! | A reader without a writer wait sees committed data while a writer is suspended, before or after publication. | concurrency or cancellation | REQ-9898 | `tests/crates/vlie-store-tests/tests/it/processes/crashes.rs::publication_is_readable_and_crash_safe_on_both_sides_of_commit` |
//! | The backing file reserves its possible extent before publication and trims only after commit. | a pure data structure or algorithm | REQ-9898 | `tests/crates/vlie-test-mocks-tests/tests/it/ports.rs::extent_publication_contract_holds_for_memory_and_file` |
//! | The write lock of a dead process is free at once. | concurrency or cancellation | REQ-8635 | `tests/crates/vlie-store-tests/tests/it/processes/crashes.rs::the_lock_of_a_dead_process_is_taken_at_once` |
//! | A process adopts the map of a peer killed right after its commit. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/processes/crashes.rs::a_process_adopts_the_map_of_a_peer_killed_after_its_commit` |
//! | Two processes that write at once both commit everything. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/processes/sharing.rs::two_writers_at_once_both_commit` |
//! | A process adopts the map another one grew. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/processes/sharing.rs::a_process_adopts_the_map_size_another_process_grew` |
//! | A fault outside the store reaches the handler that was there before. | an error path that no source file can reach | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/processes/faults.rs::a_fault_in_an_unrelated_mapping_reaches_the_previous_handler` |
//! | A confined worker is refused before a path is touched. | an error path that no source file can reach | REQ-6222 | `tests/crates/vlie-store-tests/tests/confined_store.rs::confined_worker_refuses_store_access_before_touching_paths` |
//!
//! The tests run through the public interface, and write damaged or older
//! records with LMDB itself while the store is closed. Left out is what only a
//! failing operating system shows: a file lock that can't be released, a
//! signal handler that can't be installed, and a disk that refuses a write
//! after the lock of the store was taken. `build.rs` compiles the fault
//! handler for Unix, so elsewhere the tests of lost pages don't exist.

mod format_version;
mod lease;
mod lock;
mod maintenance;
mod open;
mod publication;
mod read;
mod reclaim;
mod references;
mod registry;
mod retention;
pub mod rkyv_with;
mod sys;
mod table;
mod writer;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use self::lease::{PublisherRegistry, RecoveryLease};
use self::lock::{LockError, WriteLocks, WriterLock};

use heed::Database;
use heed::types::Bytes;
use parking_lot::RwLock;
use rkyv::api::high::{HighDeserializer, HighValidator};
use rkyv::rancor::Error;
use rkyv::{Archive, Archived, Deserialize};

pub use self::lease::{LeaseKind, PublisherLease, ReaderLease, StoreLease};
pub use self::maintenance::{
    CompactReport, StoreStatus, TableStatus, VersionStatus, clear, compact, inspect,
};
pub use self::open::StoreOptions;
pub use self::publication::{ExtentFile, publish_extent};
pub use self::reclaim::{
    ReclaimPass, ReclaimPhase, ReclaimStep, RetireClaims, UNREFERENCED_RETENTION, scan_bounded,
};
pub use self::references::{Checkout, CheckoutId, FileReference};
pub use self::table::{Keying, Table, archive_key, content_key, path_identity, path_key};
pub use self::writer::Writer;

/// One database per [`Table`], indexed by the table.
type Tables<'env> = [Db<'env>; Table::ALL.len()];

pub use format_version::STORE_FORMAT_VERSION;

/// The current physical format directory beneath a store root.
pub(crate) fn format_path(dir: &Path) -> PathBuf {
    dir.join(format!("format-{STORE_FORMAT_VERSION}"))
}

/// LMDB opens its environment and lock files by pathname. A confined
/// worker cannot authorize those opens through the filesystem handles.
fn require_unconfined() -> Result<(), StoreError> {
    if vlie_runtime::filesystem::is_confined() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "persistent stores are unavailable inside a confined worker",
        )
        .into());
    }
    Ok(())
}

/// How many versions of one table a store keeps: the most recently declared
/// ones, so a version no build uses any more is removed and a shared cache
/// holds at most this many builds' entries.
const RETAINED_VERSIONS: usize = 4;

/// Bytes of checksum in front of every value.
const CHECKSUM_LEN: usize = 8;

/// The meta key prefix recording when each version of a table was last
/// declared: `used:<table>:` then the version's four big-endian bytes.
pub(crate) const META_USED: &str = "used:";

/// Why a store operation failed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// LMDB or the file system refused the operation.
    #[error("store error: {0}")]
    Lmdb(#[from] heed::Error),
    /// The store directory couldn't be created.
    #[error("store directory error: {0}")]
    Io(#[from] std::io::Error),
    /// A value couldn't be encoded or decoded.
    #[error("store encoding error: {0}")]
    Encoding(String),
    /// A peer held the write lock, or a live mapping prevents maintenance.
    /// A normal writer runs in cache-read-only mode until a write finds the
    /// lock free (REQ-8634).
    #[error("store is read-only: process {holder} holds a store lock or live mapping")]
    ReadOnly {
        /// The process that recorded itself in the lock file, or `unknown`.
        holder: String,
    },
    /// A mapping or value failed validation. The next open rebuilds the store.
    #[error("store integrity check failed for {table}")]
    Corrupt {
        /// The table the value was read from.
        table: &'static str,
    },
}

impl StoreError {
    /// Whether the store itself is damaged, and not only the operation failed.
    fn is_corruption(&self) -> bool {
        matches!(
            self,
            StoreError::Corrupt { .. }
                | StoreError::Lmdb(heed::Error::Mdb(
                    heed::MdbError::Invalid
                        | heed::MdbError::Corrupted
                        | heed::MdbError::PageNotFound
                ))
        )
    }
}

type Env = heed::Env<heed::WithoutTls>;
type Db<'env> = Database<'env, Bytes, Bytes>;

/// The data handles borrow the environment for its entire life.
#[derive(yoke::Yokeable)]
struct StoreHandles<'env> {
    tables: Tables<'env>,
    meta: Db<'env>,
}

// Yoke checks covariance and drops its borrowing handles before the
// boxed environment. Accessors reborrow the handles for the store lifetime.
type StoreEnv = yoke::Yoke<StoreHandles<'static>, Box<Env>>;

/// One open LMDB environment and its tables.
pub struct Store {
    // Dropped first in `Drop::drop` so the LMDB mapping closes before
    // releasing the recovery lease.
    environment: Option<StoreEnv>,
    /// Held shared by every transaction and exclusively by a map resize,
    /// because LMDB resizes the map only with no transaction active.
    gate: RwLock<sys::Mapping>,
    corrupt: AtomicBool,
    guard: sys::Guard,
    // Prevent recovery from replacing files underneath a live peer.
    recovery_lease: Option<RecoveryLease>,
    /// The write lock file, locked by the one writer of every process at a
    /// time; the mutex serializes this process's threads, because one file
    /// handle can't tell them apart.
    write_lock: WriteLocks,
    /// Whether the last write waited the full timeout for a peer's write
    /// lock, so writes fail at once until one finds the lock free.
    read_only: AtomicBool,
    /// The value format version this process declared for each table; every
    /// key of the table is read and written under it.
    versions: [AtomicU32; Table::ALL.len()],
    /// How the reclaim pass drops claims from each table that records them.
    retire: [OnceLock<RetireClaims>; Table::ALL.len()],
    /// Active archive publisher leases and retirement sequence tracking.
    /// Dropping it removes this environment's publisher files.
    publishers: Option<PublisherRegistry>,
    /// Whether this environment is tracked in the process-local registry.
    registered: AtomicBool,
    options: StoreOptions,
    path: PathBuf,
}

impl Drop for Store {
    fn drop(&mut self) {
        let registered = self.registered.load(Ordering::Acquire);
        if registered {
            registry::begin_close(&self.path);
        }
        struct FinishClose<'a> {
            path: &'a Path,
            registered: bool,
        }
        impl Drop for FinishClose<'_> {
            fn drop(&mut self) {
                if self.registered {
                    registry::finish_close(self.path);
                }
            }
        }
        let _finish = FinishClose {
            path: &self.path,
            registered,
        };
        drop(self.environment.take());
        drop(self.publishers.take());
        drop(self.recovery_lease.take());
    }
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store").field("path", &self.path).finish()
    }
}

impl Store {
    fn environment(&self) -> &StoreEnv {
        self.environment
            .as_ref()
            .expect("invariant: Store environment stays live until Drop")
    }

    fn env(&self) -> &Env {
        self.environment().backing_cart()
    }

    fn publishers(&self) -> &PublisherRegistry {
        self.publishers
            .as_ref()
            .expect("invariant: Store publishers stay registered until Drop")
    }

    fn tables(&self) -> &Tables<'_> {
        &self.environment().get().tables
    }

    fn meta(&self) -> Db<'_> {
        self.environment().get().meta
    }

    /// Whether this instance runs in cache-read-only mode, because a peer
    /// held the write lock past the time a write waits for it (REQ-8634).
    /// Reads work as usual, writes fail with [`StoreError::ReadOnly`], and a
    /// write that finds the lock free ends the mode.
    pub fn is_read_only(&self) -> bool {
        self.read_only.load(Ordering::Relaxed)
    }

    /// Whether a read in this process found a value failing its checksum.
    pub fn is_corrupt(&self) -> bool {
        self.corrupt.load(Ordering::Relaxed)
    }

    /// Read and write `table` in value format `version` from now on, and
    /// remove the versions of it no build declared recently.
    ///
    /// The crate that writes a table owns its value format, and a process
    /// declares it once before any read. Entries of other versions stay, for
    /// the builds that use them, and are invisible here, so a build of
    /// another format sharing the store neither clears nor reads this one's
    /// (REQ-1162). The store keeps the four versions of the table declared
    /// most recently and deletes the entries of the rest. This declaration
    /// counts as the latest one even after the clock was set back.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the write transaction fails.
    pub fn use_table_version(&self, table: Table, version: u32) -> Result<(), StoreError> {
        self.versions[table.index()].store(version, Ordering::Relaxed);
        let prefix = format!("{META_USED}{}:", table.name());
        let mut used_key = prefix.clone().into_bytes();
        used_key.extend_from_slice(&version.to_be_bytes());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        let recorded = self.write(|w| {
            let latest = self.declared_versions(w, &prefix)?.first().copied();
            let at = latest.map_or(now, |(at, _)| now.max(at.saturating_add(1)));
            self.meta().put(w.txn, &used_key, &at.to_le_bytes())?;
            self.prune_versions(w, table, &prefix)
        });
        match recorded {
            // The declaration holds in this process; the record of it and
            // the removal of old versions wait for a writer.
            Err(StoreError::ReadOnly { .. }) => Ok(()),
            other => other,
        }
    }

    /// Reclaim obsolete version records and long unreferenced entries in each
    /// opened store and release dead reader slots so LMDB can reuse their
    /// pages. The live mapping retains its identity for other processes.
    ///
    /// Returns every maintenance failure after attempting all open stores.
    pub fn compact_open_stores() -> Vec<StoreError> {
        let stores = registry::live_stores();
        stores
            .into_iter()
            .filter_map(|store| store.compact().err())
            .collect()
    }

    /// Reclaim obsolete entries in this live store.
    pub fn compact(&self) -> Result<(), StoreError> {
        self.env().clear_stale_readers()?;
        self.write(|writer| {
            for table in Table::ALL {
                let prefix = format!("{META_USED}{}:", table.name());
                self.prune_versions(writer, table, &prefix)?;
            }
            writer.prune_retired_archives()?;
            Ok(())
        })?;
        self.reclaim(UNREFERENCED_RETENTION)?;
        let _gate = self.gate.read();
        self.env().force_sync()?;
        Ok(())
    }

    /// The versions declared under `prefix` with the time of each
    /// declaration, the latest one first.
    fn declared_versions(
        &self,
        w: &Writer<'_, '_>,
        prefix: &str,
    ) -> Result<Vec<(u64, [u8; 4])>, StoreError> {
        let mut declared: Vec<(u64, [u8; 4])> = self
            .meta()
            .prefix_iter(w.txn, prefix.as_bytes())?
            .map(|entry| {
                let (key, at) = entry?;
                let version = key[prefix.len()..]
                    .try_into()
                    .map_err(|_| StoreError::Corrupt { table: "meta" })?;
                let at = at
                    .try_into()
                    .map(u64::from_le_bytes)
                    .map_err(|_| StoreError::Corrupt { table: "meta" })?;
                Ok((at, version))
            })
            .collect::<Result<_, StoreError>>()?;
        declared.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        Ok(declared)
    }

    fn prune_versions(
        &self,
        w: &mut Writer<'_, '_>,
        table: Table,
        prefix: &str,
    ) -> Result<(), StoreError> {
        let declared = self.declared_versions(w, prefix)?;
        for (_, version) in declared.into_iter().skip(RETAINED_VERSIONS) {
            let db = self.tables()[table.index()];
            writer::retain_prefix(db, w.txn, &version, |_| false)?;
            let key = [prefix.as_bytes(), &version].concat();
            self.meta().delete(w.txn, &key)?;
        }
        Ok(())
    }

    /// `key` under the version this process declared for `table`.
    fn versioned(&self, table: Table, key: &[u8]) -> Vec<u8> {
        let version = self.versions[table.index()].load(Ordering::Relaxed);
        let mut out = Vec::with_capacity(4 + key.len());
        out.extend_from_slice(&version.to_be_bytes());
        out.extend_from_slice(key);
        out
    }

    /// The value stored under `key`, decoded, or `None` on a miss.
    ///
    /// A value that fails its checksum or doesn't decode is a miss, and the
    /// first marks the store corrupt.
    pub fn get<T>(&self, table: Table, key: &[u8]) -> Option<T>
    where
        T: Archive,
        Archived<T>: for<'a> rkyv::bytecheck::CheckBytes<HighValidator<'a, Error>>
            + Deserialize<T, HighDeserializer<Error>>,
    {
        self.access::<T, _>(table, key, |v| match rkyv::deserialize::<T, Error>(v) {
            Ok(value) => Some(value),
            Err(_) => {
                self.mark_corrupt(table.name());
                None
            }
        })
        .flatten()
    }

    /// Validate a type-erased index. A failed structural check invalidates the store.
    pub fn get_checked(&self, table: Table, key: &[u8], check: impl FnOnce(&[u8]) -> bool) -> bool {
        match self.get_with(table, key, check) {
            Some(false) => {
                self.mark_corrupt(table.name());
                false
            }
            result => result.unwrap_or(false),
        }
    }

    /// Borrow a checked archive only for the lifetime of the read transaction.
    fn access<T: Archive, R>(
        &self,
        table: Table,
        key: &[u8],
        f: impl FnOnce(&Archived<T>) -> R,
    ) -> Option<R>
    where
        Archived<T>: for<'a> rkyv::bytecheck::CheckBytes<HighValidator<'a, Error>>,
    {
        self.get_with(table, key, |bytes| {
            match rkyv::access::<Archived<T>, Error>(bytes) {
                Ok(value) => Some(f(value)),
                Err(_) => {
                    self.mark_corrupt(table.name());
                    None
                }
            }
        })
        .flatten()
    }

    /// Probe which of `tables` hold an entry for each key in `keys`, in a
    /// single LMDB read transaction without copying or decoding any payload.
    ///
    /// Returns one [`Table::bit`] bitmask per key in `keys`. Returns all zeroes
    /// if the store is marked corrupt or a read transaction cannot open.
    pub fn present_masks(&self, keys: &[Vec<u8>], tables: &[Table]) -> Vec<u16> {
        let mut masks = vec![0u16; keys.len()];
        if self.is_corrupt() || keys.is_empty() || tables.is_empty() {
            return masks;
        }
        let table_info: Vec<(Table, u16, [u8; 4])> = tables
            .iter()
            .map(|&t| {
                let version = self.versions[t.index()].load(Ordering::Relaxed);
                (t, t.bit(), version.to_be_bytes())
            })
            .collect();
        let result = self.read(|txn| {
            let mut buf = Vec::new();
            for (slot, key) in keys.iter().enumerate() {
                let mut mask = 0u16;
                for &(table, bit, version_bytes) in &table_info {
                    buf.clear();
                    buf.extend_from_slice(&version_bytes);
                    buf.extend_from_slice(key);
                    if self.db_get_exists(self.tables()[table.index()], txn, &buf)? {
                        mask |= bit;
                    }
                }
                masks[slot] = mask;
            }
            Ok(())
        });
        if let Err(e) = result {
            tracing::debug!("store presence scan failed: {e}");
            masks.fill(0);
        }
        masks
    }

    /// Call `f` with the verified payload stored under each key of `keys`, in
    /// one read transaction: one result per key, in order, `None` for a miss.
    ///
    /// A key that fails its checksum marks the store corrupt and reads as a
    /// miss, as does every key once the store is corrupt.
    pub fn get_each_with<K: AsRef<[u8]>, R>(
        &self,
        table: Table,
        keys: &[K],
        mut f: impl FnMut(&[u8]) -> R,
    ) -> Vec<Option<R>> {
        let mut found: Vec<Option<R>> = keys.iter().map(|_| None).collect();
        if self.is_corrupt() || keys.is_empty() {
            return found;
        }
        let result = self.read(|txn| {
            for (slot, key) in found.iter_mut().zip(keys) {
                let key = self.versioned(table, key.as_ref());
                if let Some(payload) = self.db_get_verified(table, txn, &key)? {
                    *slot = Some(f(&payload));
                }
            }
            Ok(())
        });
        if let Err(e) = result {
            tracing::debug!("store read failed: {e}");
            found.iter_mut().for_each(|slot| *slot = None);
        }
        found
    }

    /// Call `f` with the verified payload stored under `key`, or return `None`
    /// on a miss.
    fn get_with<R>(&self, table: Table, key: &[u8], f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        if self.is_corrupt() {
            return None;
        }
        let key = self.versioned(table, key);
        let result = self.read(|txn| {
            Ok(self
                .db_get_verified(table, txn, &key)?
                .map(|payload| f(&payload)))
        });
        match result {
            Ok(value) => value,
            Err(e) => {
                tracing::debug!("store read failed: {e}");
                None
            }
        }
    }

    /// Run `f` in one write transaction and commit it.
    ///
    /// Every write `f` makes commits together or not at all, so a process
    /// killed in the middle leaves the store as it was before (REQ-9898). A
    /// write that fills the map grows it, up to the largest map of the
    /// [`StoreOptions`] the store was opened with, and runs `f` again.
    ///
    /// # Errors
    ///
    /// Returns `Err` when `f` fails, when the transaction can't commit, or when
    /// it needs a map larger than the largest one.
    pub fn write<R>(
        &self,
        mut f: impl FnMut(&mut Writer<'_, '_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        loop {
            let attempt = {
                let gate = self.gate.read();
                self.try_write(*gate, &mut f)
            };
            match attempt {
                Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull))) => self.grow()?,
                Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapResized))) => {
                    self.adopt_map_size()?;
                }
                other => return other,
            }
        }
    }

    fn try_write<R>(
        &self,
        mapping: sys::Mapping,
        f: &mut impl FnMut(&mut Writer<'_, '_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        self.guarded(mapping, || {
            self.check_extent()?;
            // Held until the transaction ends, so the wait for LMDB's own
            // writer mutex is never the one that stalls.
            let _writer = self.lock_writer()?;
            let mut txn = self.env().write_txn()?;
            let result = f(&mut Writer {
                store: self,
                txn: &mut txn,
            });
            // Pages read as zeros after a fault must never reach the file.
            if sys::faulted() {
                return Err(self.corrupt_map());
            }
            self.check_extent()?;
            let result = result?;
            self.guard.publish(self.env(), || {
                txn.commit()?;
                Ok(result)
            })
        })
    }

    /// Take the write lock every writer of the store shares, waiting up to
    /// the store's `writer_wait` for a peer to release it (REQ-8634).
    ///
    /// The wait ends at the first writer of a peer's turn, so none starves.
    /// The operating system releases the lock of a process that died, so a
    /// dead holder's lock is free at once and never stale (REQ-8635). The
    /// holder records its process id in the file, for the message of a writer
    /// that gives up. An instance that gave up tries the lock once per write,
    /// instead of waiting again, until it finds it free.
    fn lock_writer(&self) -> Result<WriterLock<'_>, StoreError> {
        let wait = if self.is_read_only() {
            Duration::ZERO
        } else {
            self.options.writer_wait
        };
        tracing::trace!(target: "vlie_store::writer", wait_ms = wait.as_millis() as u64, "acquiring store writer lock");
        match self.write_lock.acquire(wait) {
            Ok(held) => {
                self.read_only.store(false, Ordering::Relaxed);
                Ok(held)
            }
            Err(LockError::Contended) => {
                if !self.read_only.swap(true, Ordering::Relaxed) {
                    tracing::warn!(
                        path = %self.path.display(),
                        "another instance holds the store's write lock, so this one runs read-only"
                    );
                }
                Err(StoreError::ReadOnly {
                    holder: self.write_lock.holder(),
                })
            }
            Err(LockError::Io(error)) => Err(error.into()),
        }
    }

    /// Double the map, with no transaction of this process active.
    fn grow(&self) -> Result<(), StoreError> {
        let mut gate = self.gate.write();
        self.guarded(*gate, || {
            self.check_extent()?;
            let size = open::doubled(self.env().info().map_size, self.options.max_map_size)?;
            // SAFETY: the exclusive gate waits for every transaction this
            // process opened through the store to end, and no other code
            // opens one.
            unsafe { self.env().resize(size)? };
            *gate = self.guard.mapping(self.env());
            tracing::trace!(target: "vlie_store::mapping", map_size = size, "grew store mapping");
            Ok(())
        })
    }

    /// Adopt the map size another process set, with no transaction of this
    /// process active.
    ///
    /// A process that grew the map persists the new size in the data file,
    /// and LMDB refuses every transaction of a process still mapping less of
    /// it. A map size of zero tells LMDB to read the persisted size.
    fn adopt_map_size(&self) -> Result<(), StoreError> {
        let mut gate = self.gate.write();
        self.guarded(*gate, || {
            self.check_extent()?;
            // SAFETY: the exclusive gate waits for every transaction this
            // process opened through the store to end, and no other code
            // opens one. A size of zero makes LMDB adopt the size in the
            // latest meta page.
            unsafe { self.env().resize(0)? };
            *gate = self.guard.mapping(self.env());
            Ok(())
        })
    }

    /// Run work within a guarded read transaction.
    fn read<R>(
        &self,
        f: impl FnOnce(&heed::RoTxn<'_>) -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let (gate, txn) = loop {
            let gate = self.gate.read();
            let begun = self.guarded(*gate, || {
                self.check_extent()?;
                let txn = self.env().read_txn()?;
                // Re-check after `read_txn` so a peer's meta-page fault cannot
                // hand back a transaction whose root page number is zero.
                self.check_extent()?;
                Ok(txn)
            });
            match begun {
                Ok(txn) => break (gate, txn),
                Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapResized))) => {
                    // The exclusive gate can't be taken while this thread
                    // holds the shared one.
                    drop(gate);
                    self.adopt_map_size()?;
                }
                Err(e) => return Err(e),
            }
        };
        let result = self.guarded(*gate, || {
            let result = f(&txn);
            drop(txn);
            // A truncation that lost no page this read touched still
            // invalidates the store.
            self.check_extent()?;
            tracing::trace!(target: "vlie_store::reader", reader_slots = self.env().info().number_of_readers, "released store reader transaction");
            result
        });
        drop(gate);
        result
    }

    /// Run `f` inside a fault-absorbing region; a fault anywhere in it marks
    /// the store corrupt and discards what `f` returned (REQ-8632), and so
    /// does a value or a page that `f` or LMDB finds invalid.
    fn guarded<R>(
        &self,
        mapping: sys::Mapping,
        f: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let result =
            sys::guarded(mapping, f).unwrap_or_else(|sys::Faulted| Err(self.corrupt_map()));
        match &result {
            Err(StoreError::Corrupt { table }) => self.mark_corrupt(table),
            Err(error) if error.is_corruption() => self.mark_corrupt("data.mdb"),
            _ => {}
        }
        result
    }

    /// Check, inside a guarded region, that the data file still holds the
    /// latest commit.
    fn check_extent(&self) -> Result<(), StoreError> {
        if self.is_corrupt() || !self.guard.extent_intact(self.env()) {
            return Err(self.corrupt_map());
        }
        Ok(())
    }

    /// Mark the mapping itself corrupt and name it in the error.
    fn corrupt_map(&self) -> StoreError {
        self.mark_corrupt("data.mdb");
        StoreError::Corrupt { table: "data.mdb" }
    }

    fn mark_corrupt(&self, table: &'static str) {
        if self.corrupt.swap(true, Ordering::Relaxed) {
            return;
        }
        tracing::warn!(path = %self.path.display(), table, "store failed integrity validation");
        if let Err(error) = std::fs::write(self.path.join("corrupt"), b"1") {
            tracing::warn!(%error, "could not mark store corrupt");
        }
    }
}

fn frame(payload: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(CHECKSUM_LEN + payload.len());
    framed.extend_from_slice(&xxhash_rust::xxh3::xxh3_64(payload).to_le_bytes());
    framed.extend_from_slice(payload);
    framed
}
