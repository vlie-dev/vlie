// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Workspace and shared library LMDB environments (heed) with versioned
//! rkyv tables and PersistedReader (SPC-0175).
//!
//! The persistent store: one LMDB environment holding Vlie's indexes and
//! caches across restarts (ADR-0434).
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
//! Builds of different value formats share one store (ADR-9996): each process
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
//! | Explicit maintenance preserves retained versions and refuses a live mapping. | concurrency or cancellation | REQ-8620 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_compacts_and_preserves_retained_versions` |
//! | Inspection and compaction do not create a missing store. | error path | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_missing_creates_nothing` |
//! | Inspection and compaction report a held writer and preserve corrupt stores. | concurrency or cancellation | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::maintenance_reports_held_writer_and_corruption` |
//! | Header-corrupt and empty data files report corruption and can be cleared. | error path | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_handles_header_corrupt_and_empty_data_files` |
//! | Inspection quarantines a truncated live mapping. | error path | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_quarantines_truncated_live_mapping` |
//! | Store file totals exclude symbolic links. | error path | REQ-8620 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_skips_symlinks_in_file_totals` |
//! | Clear and compact preserve a peer's mapped environment. | concurrency or cancellation | REQ-8622 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_respects_a_peer_recovery_lease` |
//! | Clearing a closed store removes all retained versions. | pure data structure or algorithm | REQ-8620 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::maintenance_clear_respects_live_mapping_and_removes_all_versions` |
//! | Online compaction keeps recent entries and prunes obsolete versions. | pure data structure or algorithm | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::compaction_prunes_obsolete_versions_without_discarding_current_entries` |
//! | Reclaim removes only entries no checkout references that are older than the limit. | pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps_contract.rs::reclaim_removes_only_old_entries_no_checkout_references` |
//! | Inaccessible B-tree and metadata pages abort the read and mark the store corrupt. | concurrency or error path | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/store_mapping_faults.rs::inaccessible_pages_abort_btree_and_metadata_reads` |
//! | Opening a cursor over lost pages aborts the read and substitutes no zero page. | concurrency or error path | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/store_mapping_faults.rs::a_cursor_opened_over_lost_pages_never_substitutes_a_zero_page` |
//! | A committed free-page tail that LMDB never writes leaves valid stored values readable. | public API | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/store_mapping_faults.rs::unwritten_free_tail_pages_do_not_quarantine_committed_data` |
//! | A page-aligned missing live tail marks the store corrupt. | error path | REQ-8632 | `tests/crates/vlie-store-tests/tests/it/store_mapping_faults.rs::a_page_aligned_missing_live_tail_is_corrupt` |
//! | Malformed version metadata quarantines the store before pruning. | error path | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::review_malformed_version_record_quarantines_store_before_pruning` |
//! | Prefix retention and deletion preserve adjacent keys and other versions. | pure data structure or algorithm | REQ-1162 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::review_prefix_retention_keeps_adjacent_matching_keys_and_other_versions` |
//! | Independent directories can open while another directory is busy. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::review_store_open_is_independent_of_another_directory` |
//! | A finished read releases its slot while its thread is still alive. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::sequential_reads_on_different_threads_reuse_one_reader_slot` |
//! | A semantic decoding failure quarantines the store after byte validation. | error path | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::review_deserialization_failure_after_bytecheck_quarantines_store` |
//! | A map cannot overflow its address space while growing. | error path | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::review_map_growth_fails_when_capacity_cannot_double` |
//! | A persisted reserved or invalid file ID quarantines the store and recovers on reopen. | error path | REQ-8628 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::corrupted_persisted_file_id_quarantines_and_recovers_on_reopen` |
//! | Worktree and configuration churn keeps open environments bounded by live leases. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::worktree_and_configuration_churn_keeps_open_environments_bounded_by_live_leases` |
//! | Concurrent live readers and other format versions survive idle handle retirement. | concurrency or cancellation | REQ-0772, REQ-9899 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::concurrent_live_readers_and_other_format_versions_survive_idle_handle_retirement` |
//! | Concurrent last-drop, reopen, and inspect calls serialize cleanly without deadlock or duplicate opens. | concurrency or cancellation | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/store_behavior.rs::concurrent_last_drop_reopen_and_inspect_never_deadlock_or_duplicate` |
//! | Failed opens and failed writes leave no lease or registry entry behind. | error path | REQ-9899 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::failed_open_and_failed_write_leave_no_lease_behind` |
//! | Confined workers refuse persistent store opens and maintenance before touching request paths. | error path | REQ-6222 | `tests/confined_store.rs::confined_worker_refuses_store_access_before_touching_paths` |
//! | Delayed publishers keep retired content rejected until their leases end and markers prune. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::delayed_publisher_keeps_retired_content_rejected_and_marker_prunes_once_lease_ends` |
//! | A publisher registering between archive-retirement scan and commit sees the retirement both in process and across processes. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::publisher_registering_between_update_archives_scan_and_commit_sees_retirement` |
//! | Staging a new environment's publisher lock prevents concurrent peer scans from unlinking a live opener. | concurrency or cancellation | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::publisher_registry_open_racing_peer_scans_never_loses_liveness_lock` |
//! | Malformed retirement sequence and marker metadata fail as corrupt. | error path | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::malformed_retirement_metadata_fails_as_corrupt` |
//! | Archive retirement markers stay bounded across repeated retirement and publication. | pure data structure or algorithm | REQ-1155 | `tests/crates/vlie-store-tests/tests/it/store_internals_contract.rs::retirement_markers_stay_bounded_across_repeated_retirement_and_publication` |
//! | Reclaim bounds per-step scanned keys, candidates, and write mutations over many live and stale entries. | pure data structure or algorithm | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps_contract.rs::reclaim_bounds_step_batch_and_transaction_size_across_many_candidates` |
//! | Ownership take-up between stale-touch read and write preserves the touch record. | concurrency or cancellation | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps_contract.rs::stale_touch_taken_up_between_read_and_write_stays` |
//! | Malformed reference values in a gone checkout fail cleanly instead of spinning. | error path | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps_contract.rs::malformed_ref_value_in_gone_checkout_fails_instead_of_spinning` |
//! | A failed reclaim step rolls back partial mutations, leaves the store consistent, and lets the next pass finish. | error path | REQ-6223 | `tests/crates/vlie-store-tests/tests/it/reclaim_steps_contract.rs::failed_reclaim_step_leaves_store_consistent_and_next_pass_finishes` |

mod format_version;
mod lease;
pub mod lock;
mod maintenance;
mod open;
mod read;
pub mod reclaim;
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
use self::lock::{LockError, WRITE_LOCK_TIMEOUT, WriteLocks, WriterLock};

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
pub use self::reclaim::{RetireClaims, UNREFERENCED_RETENTION};
pub use self::references::{Checkout, CheckoutId, FileReference};
pub use self::table::{Keying, Table, archive_key, content_key, path_identity, path_key};
pub use self::writer::Writer;
pub use vlie_core::{SnapshotIdentityError, SnapshotIdentityNamespace};

/// One database per [`Table`], indexed by the table.
type Tables<'env> = [Db<'env>; Table::ALL.len()];

pub use format_version::STORE_FORMAT_VERSION;

/// The current physical format directory beneath a store root.
pub fn format_path(dir: &Path) -> PathBuf {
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
/// holds at most this many builds' entries (ADR-9996).
const RETAINED_VERSIONS: usize = 4;

/// Bytes of checksum in front of every value.
const CHECKSUM_LEN: usize = 8;

/// The meta key prefix recording when each version of a table was last
/// declared: `used:<table>:` then the version's four big-endian bytes.
pub const META_USED: &str = "used:";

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
    /// The reader slots of dead processes this open cleared.
    stale_readers: usize,
    /// The value format version this process declared for each table; every
    /// key of the table is read and written under it.
    versions: [AtomicU32; Table::ALL.len()],
    /// How the reclaim pass drops claims from each table that records them.
    retire: [OnceLock<RetireClaims>; Table::ALL.len()],
    /// Active archive publisher leases and retirement sequence tracking.
    publishers: PublisherRegistry,
    /// Whether this environment is tracked in the process-local registry.
    registered: AtomicBool,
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
        self.publishers.release_files();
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

    fn tables(&self) -> &Tables<'_> {
        &self.environment().get().tables
    }

    fn meta(&self) -> Db<'_> {
        self.environment().get().meta
    }

    /// The directory the environment lives in.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether this instance runs in cache-read-only mode, because a peer
    /// held the write lock past the time a write waits for it (REQ-8634).
    /// Reads work as usual, writes fail with [`StoreError::ReadOnly`], and a
    /// write that finds the lock free ends the mode.
    pub fn is_read_only(&self) -> bool {
        self.read_only.load(Ordering::Relaxed)
    }

    /// How many reader slots of dead processes opening this store cleared.
    #[doc(hidden)]
    pub fn stale_readers_cleared(&self) -> usize {
        self.stale_readers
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
    /// most recently and deletes the entries of the rest.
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
            self.meta().put(w.txn, &used_key, &now.to_le_bytes())?;
            self.prune_versions(w, table, &prefix)?;
            Ok(())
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

    fn prune_versions(
        &self,
        w: &mut Writer<'_, '_>,
        table: Table,
        prefix: &str,
    ) -> Result<(), StoreError> {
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
    pub fn access<T: Archive, R>(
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

    /// [`Store::get_with`] for every key of `keys`, in one read transaction:
    /// one result per key, in order, `None` for a miss.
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
        match result {
            Ok(()) => {}
            Err(e) => {
                tracing::debug!("store read failed: {e}");
                found.iter_mut().for_each(|slot| *slot = None);
            }
        }
        found
    }

    /// Call `f` with the verified payload stored under `key`, or return `None`
    /// on a miss.
    pub fn get_with<R>(&self, table: Table, key: &[u8], f: impl FnOnce(&[u8]) -> R) -> Option<R> {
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
    /// write that fills the map grows it and runs `f` again.
    ///
    /// # Errors
    ///
    /// Returns `Err` when `f` fails or the transaction can't commit.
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
            txn.commit()?;
            Ok(result)
        })
    }

    /// Take the write lock every writer of the store shares, waiting up to
    /// [`WRITE_LOCK_TIMEOUT`] for a peer to release it (REQ-8634).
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
            WRITE_LOCK_TIMEOUT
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
            let size = doubled_map_size(self.env().info().map_size)?;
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
    pub fn read<R>(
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
    /// does a value `f` finds invalid.
    fn guarded<R>(
        &self,
        mapping: sys::Mapping,
        f: impl FnOnce() -> Result<R, StoreError>,
    ) -> Result<R, StoreError> {
        let result =
            sys::guarded(mapping, f).unwrap_or_else(|sys::Faulted| Err(self.corrupt_map()));
        if let Err(StoreError::Corrupt { table }) = &result {
            self.mark_corrupt(table);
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

/// A map that cannot double reports the same capacity error as LMDB.
pub fn doubled_map_size(size: usize) -> Result<usize, StoreError> {
    size.checked_mul(2)
        .ok_or(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapFull)))
}

fn frame(payload: &[u8]) -> Vec<u8> {
    let mut framed = Vec::with_capacity(CHECKSUM_LEN + payload.len());
    framed.extend_from_slice(&xxhash_rust::xxh3::xxh3_64(payload).to_le_bytes());
    framed.extend_from_slice(payload);
    framed
}

#[cfg(feature = "test-utils")]
pub mod test_utils;
