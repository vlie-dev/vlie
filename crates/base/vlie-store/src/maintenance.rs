// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit cache maintenance, without opening a missing store.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use heed::types::{Bytes, DecodeIgnore};
use heed::{CommitOrAbort, CompactionOption, EnvFlags, RoTxn};
use vlie_core::OwnedFileLock;

use crate::lease::RecoveryLease;
use crate::lock::{WRITE_LOCK_FILE, read_holder, record_holder};
use crate::open::{META_WRITER, environment_options};
use crate::registry::{self, BusyGuard, InspectAccess};
use crate::{Db, Env, META_USED, StoreError, Table, doubled_map_size, format_path, sys};

const LAST_COMPACTION: &[u8] = b"last-compaction";

/// The contents and last use of one retained table version.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct VersionStatus {
    /// Number of entries in this version.
    pub entries: u64,
    /// Last declaration, in nanoseconds since the Unix epoch.
    pub last_used: Option<u64>,
}

/// Entries in one named data table and its retained versions.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TableStatus {
    /// Total entry count across every version of the table.
    pub entries: u64,
    /// Entries and declaration times by table version.
    pub versions: BTreeMap<u32, VersionStatus>,
}

/// A snapshot of a persistent store.
#[derive(Debug, Default)]
pub struct StoreStatus {
    /// Current format directory.
    pub path: PathBuf,
    /// Whether there is no data file.
    pub missing: bool,
    /// Total file lengths in the format directory.
    pub size: u64,
    /// Number of files in the format directory.
    pub file_count: usize,
    /// Entry counts and declaration times by table and version.
    pub tables: BTreeMap<&'static str, TableStatus>,
    /// Last successful physical compaction, in nanoseconds since the epoch.
    pub last_compaction: Option<u64>,
    /// Version of the last writer to open the store.
    pub writer_version: Option<String>,
    /// Whether the store has been marked corrupt.
    pub corrupt: bool,
    /// Whether the local store is in read-only mode.
    pub read_only: bool,
}

/// Physical compaction result.
#[derive(Debug)]
pub struct CompactReport {
    /// Store directory.
    pub path: PathBuf,
    /// Bytes in the data file before compaction.
    pub size_before: u64,
    /// Bytes in the data file after compaction.
    pub size_after: u64,
    /// Whether the store was missing.
    pub missing: bool,
}

#[derive(Clone, Copy)]
enum LockMode {
    Shared,
    Exclusive,
}

fn lock(path: &Path, mode: LockMode) -> Result<OwnedFileLock, StoreError> {
    let file = File::options()
        .read(true)
        .write(matches!(mode, LockMode::Exclusive))
        .open(path)?;
    let result = match mode {
        LockMode::Exclusive => OwnedFileLock::try_lock(file),
        LockMode::Shared => OwnedFileLock::try_lock_shared(file),
    };
    match result {
        Ok(lock) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(StoreError::ReadOnly {
            holder: read_holder(path),
        }),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

#[derive(Clone, Copy)]
enum OpenMode {
    ReadOnly,
    ReadWrite,
}

fn environment(path: &Path, mode: OpenMode) -> Result<Env, StoreError> {
    let mut options = environment_options();
    if matches!(mode, OpenMode::ReadOnly) {
        if path.join("data.mdb").metadata()?.len() == 0 {
            return Err(corrupt_map());
        }
        // SAFETY: LMDB's read-only flag permits no data-file mutation.
        unsafe { options.flags(EnvFlags::READ_ONLY) };
    }
    // SAFETY: the recovery lease prevents replacement during this open.
    Ok(unsafe { options.open(path)? })
}

fn corrupt_map() -> StoreError {
    StoreError::Corrupt { table: "data.mdb" }
}

fn meta_value(db: Db<'_>, txn: &RoTxn<'_>, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
    // SAFETY: LMDB's lookup uses a stack cursor with no heap allocation or
    // lock held across a mapping fault.
    let value = unsafe { sys::try_read(|| db.get(txn, key)) }.map_err(|_| corrupt_map())??;
    let Some(value) = value else { return Ok(None) };
    let mut copy = vec![0; value.len()];
    // SAFETY: the copy is allocated outside the guarded frame and the
    // operation only reads and writes bytes.
    unsafe { sys::try_read(|| copy.copy_from_slice(value)) }.map_err(|_| corrupt_map())?;
    Ok(Some(copy))
}

fn version_times(
    meta: Db<'_>,
    txn: &RoTxn<'_>,
    table: Table,
    status: &mut TableStatus,
) -> Result<(), StoreError> {
    let prefix = format!("{META_USED}{}:", table.name());
    // SAFETY: stat loads the table record with a stack cursor, so opening
    // the iterator afterward reads no mapped page.
    unsafe { sys::try_read(|| meta.stat(txn)) }.map_err(|_| corrupt_map())??;
    let mut entries = meta.prefix_iter(txn, prefix.as_bytes())?;
    loop {
        // SAFETY: advancing the cursor and copying fixed-size arrays uses
        // no heap allocation or lock. The iterator is owned outside the
        // guard and drops even when this operation faults.
        let entry = unsafe {
            sys::try_read(|| {
                entries.next().transpose().map(|entry| {
                    entry.map(|(key, value)| {
                        let version = key[prefix.len()..].try_into().ok().map(u32::from_be_bytes);
                        let at = value.try_into().ok().map(u64::from_le_bytes);
                        (version, at)
                    })
                })
            })
        }
        .map_err(|_| corrupt_map())??;
        let Some((version, at)) = entry else { break };
        let (Some(version), Some(at)) = (version, at) else {
            return Err(StoreError::Corrupt { table: "meta" });
        };
        status.versions.entry(version).or_default().last_used = Some(at);
    }
    Ok(())
}

fn table_counts(db: Db<'_>, txn: &RoTxn<'_>, status: &mut TableStatus) -> Result<(), StoreError> {
    // SAFETY: as for version_times, this loads the table record without
    // allocating a cursor before the first iteration.
    unsafe { sys::try_read(|| db.stat(txn)) }.map_err(|_| corrupt_map())??;
    let mut entries = db.remap_data_type::<DecodeIgnore>().iter(txn)?;
    loop {
        // SAFETY: advancing the cursor and copying the version prefix use
        // no allocation or lock. The cursor is owned outside the guard.
        let entry = unsafe {
            sys::try_read(|| {
                entries.next().transpose().map(|entry| {
                    entry.map(|(key, ())| key.first_chunk().copied().map(u32::from_be_bytes))
                })
            })
        }
        .map_err(|_| corrupt_map())??;
        let Some(version) = entry else { break };
        let version = version.ok_or_else(corrupt_map)?;
        status.entries += 1;
        status.versions.entry(version).or_default().entries += 1;
    }
    Ok(())
}

fn read_metadata(
    meta: Db<'_>,
    txn: &RoTxn<'_>,
    status: &mut StoreStatus,
) -> Result<(), StoreError> {
    status.writer_version = meta_value(meta, txn, META_WRITER)?
        .map(|value| String::from_utf8_lossy(&value).into_owned());
    status.last_compaction = meta_value(meta, txn, LAST_COMPACTION)?
        .and_then(|value| value.as_slice().try_into().ok())
        .map(u64::from_le_bytes);
    Ok(())
}

fn counts(env: &Env, guard: &sys::Guard, status: &mut StoreStatus) -> Result<(), StoreError> {
    let txn = env.read_txn()?;
    if !guard.extent_intact(env) {
        return Err(corrupt_map());
    }
    env.open_databases_and_commit(txn, |opener, txn| {
        let meta = opener.open_database::<Bytes, Bytes>(txn, Some("meta"))?;
        if let Some(meta) = meta {
            read_metadata(meta, txn, status)?;
        }
        for table in Table::ALL {
            let table_status = status.tables.entry(table.name()).or_default();
            if let Some(meta) = meta {
                version_times(meta, txn, table, table_status)?;
            }
            if let Some(db) = opener.open_database::<Bytes, Bytes>(txn, Some(table.name()))? {
                table_counts(db, txn, table_status)?;
            }
        }
        Ok::<_, StoreError>(CommitOrAbort::<_, ()>::Commit(()))
    })?;
    Ok(())
}

fn is_corruption(error: &StoreError) -> bool {
    matches!(
        error,
        StoreError::Corrupt { .. }
            | StoreError::Lmdb(heed::Error::Mdb(
                heed::MdbError::Invalid | heed::MdbError::Corrupted
            ))
    )
}

fn live_counts(store: &crate::Store, status: &mut StoreStatus) -> Result<(), StoreError> {
    store.read(|txn| {
        let meta = store.meta();
        read_metadata(meta, txn, status)?;
        for table in Table::ALL {
            let table_status = status.tables.entry(table.name()).or_default();
            version_times(meta, txn, table, table_status)?;
            table_counts(store.tables()[table.index()], txn, table_status)?;
        }
        Ok(())
    })
}

fn report_corruption(
    result: Result<(), StoreError>,
    status: &mut StoreStatus,
) -> Result<(), StoreError> {
    match result {
        Err(error) if is_corruption(&error) => {
            status.corrupt = true;
            status.tables.clear();
            status.writer_version = None;
            status.last_compaction = None;
            Ok(())
        }
        other => other,
    }
}

fn snapshot(
    env: &Env,
    guard: &sys::Guard,
    mapping: sys::Mapping,
    status: &mut StoreStatus,
) -> Result<(), StoreError> {
    let result = sys::guarded(mapping, || {
        if !guard.extent_intact(env) {
            return Err(corrupt_map());
        }
        counts(env, guard, status)?;
        if !guard.extent_intact(env) {
            return Err(corrupt_map());
        }
        Ok(())
    })
    .unwrap_or_else(|_| Err(corrupt_map()));
    report_corruption(result, status)
}

fn collect_file_totals(path: &Path, status: &mut StoreStatus) -> Result<(), StoreError> {
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            let metadata = std::fs::symlink_metadata(entry.path())?;
            if metadata.is_file() {
                status.size += metadata.len();
                status.file_count += 1;
            }
        }
    }
    Ok(())
}

/// Inspect the current format without creating a missing cache.
///
/// # Errors
/// Returns a read-only error if a writer holds the lock, or an I/O error
/// if the store cannot be inspected.
pub fn inspect(dir: &Path) -> Result<StoreStatus, StoreError> {
    crate::require_unconfined()?;
    let path = format_path(dir);
    let mut status = StoreStatus {
        path: path.clone(),
        ..StoreStatus::default()
    };
    if !path.join("data.mdb").try_exists()? {
        status.missing = true;
        return Ok(status);
    }
    let key = path.canonicalize()?;
    match registry::enter_inspect(key) {
        InspectAccess::Live(store) => {
            let reader = store.reader_lease();
            drop(store);
            let _lease = RecoveryLease::lock_existing_shared(&path)?;
            if !path.join("data.mdb").try_exists()? {
                status.missing = true;
                return Ok(status);
            }
            drop(writer_lock(&path, LockMode::Shared)?);
            collect_file_totals(&path, &mut status)?;
            status.corrupt =
                path.join("corrupt").try_exists()? || path.join("data.mdb").metadata()?.len() == 0;
            status.read_only = reader.store().is_read_only();
            if status.corrupt {
                reader.store().mark_corrupt("data.mdb");
            }
            status.corrupt |= reader.store().is_corrupt();
            if !status.corrupt {
                let result = live_counts(reader.store(), &mut status);
                if result.as_ref().is_err_and(is_corruption) {
                    reader.store().mark_corrupt("data.mdb");
                }
                report_corruption(result, &mut status)?;
            }
        }
        InspectAccess::Transient(_opening) => {
            let _lease = RecoveryLease::lock_existing_shared(&path)?;
            if !path.join("data.mdb").try_exists()? {
                status.missing = true;
                return Ok(status);
            }
            drop(writer_lock(&path, LockMode::Shared)?);
            collect_file_totals(&path, &mut status)?;
            status.corrupt =
                path.join("corrupt").try_exists()? || path.join("data.mdb").metadata()?.len() == 0;
            if !status.corrupt {
                // Serialize a transient environment against Store::shared for this path.
                match environment(&path, OpenMode::ReadOnly) {
                    Ok(env) => {
                        let guard = sys::Guard::new(&path, &env)?;
                        loop {
                            let mapping = guard.mapping(&env);
                            match snapshot(&env, &guard, mapping, &mut status) {
                                Err(StoreError::Lmdb(heed::Error::Mdb(
                                    heed::MdbError::MapResized,
                                ))) => {
                                    // SAFETY: this transient environment is not registered, and its failed transaction has ended.
                                    unsafe { env.resize(0)? };
                                }
                                result => {
                                    result?;
                                    break;
                                }
                            }
                        }
                    }
                    Err(error) if is_corruption(&error) => status.corrupt = true,
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(status)
}

/// Copy-compact a closed store, preserving all retained versions.
///
/// # Errors
/// Returns a read-only error when a writer or live mapping holds a lock,
/// and returns an error if copying or replacing the data fails.
pub fn compact(dir: &Path) -> Result<CompactReport, StoreError> {
    crate::require_unconfined()?;
    let path = format_path(dir);
    let data = path.join("data.mdb");
    let mut report = CompactReport {
        path: path.clone(),
        size_before: 0,
        size_after: 0,
        missing: false,
    };
    if !data.try_exists()? {
        report.missing = true;
        return Ok(report);
    }
    let key = path.canonicalize()?;
    let (_opening, _writer, _lease) = exclusive_maintenance(&path, key)?;
    if !data.try_exists()? {
        report.missing = true;
        return Ok(report);
    }
    if path.join("corrupt").try_exists()? || data.metadata()?.len() == 0 {
        return Err(corrupt_map());
    }
    let original = data.metadata()?;
    report.size_before = original.len();
    let temporary = tempfile::tempdir_in(dir)?;
    let copy = temporary.path().join("data.mdb");
    {
        let env = environment(&path, OpenMode::ReadOnly).map_err(|error| {
            if is_corruption(&error) {
                corrupt_map()
            } else {
                error
            }
        })?;
        let guard = sys::Guard::new(&path, &env)?;
        let mapping = guard.mapping(&env);
        let mut file = File::create(&copy)?;
        let copied = sys::guarded(mapping, || {
            if !guard.extent_intact(&env) {
                return Err(StoreError::Corrupt { table: "data.mdb" });
            }
            env.copy_to_file(&mut file, CompactionOption::Enabled)?;
            if !guard.extent_intact(&env) {
                return Err(StoreError::Corrupt { table: "data.mdb" });
            }
            Ok(())
        });
        copied.unwrap_or(Err(StoreError::Corrupt { table: "data.mdb" }))?;
        file.sync_all()?;
    }
    {
        let env = environment(temporary.path(), OpenMode::ReadWrite)?;
        loop {
            let result = env.write_txn().and_then(|txn| {
                env.create_databases_and_commit(txn, |opener, txn| {
                    let meta = opener
                        .database_options()
                        .types::<Bytes, Bytes>()
                        .name("meta")
                        .create(txn)?;
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos() as u64);
                    meta.put(txn, LAST_COMPACTION, &now.to_le_bytes())?;
                    Ok::<_, heed::Error>(CommitOrAbort::<_, ()>::Commit(()))
                })
            });
            match result {
                Err(heed::Error::Mdb(heed::MdbError::MapFull)) => {
                    let size = doubled_map_size(env.info().map_size)?;
                    // SAFETY: the failed transaction has ended and the temporary
                    // environment has no other users.
                    unsafe { env.resize(size)? };
                }
                other => {
                    other?;
                    break;
                }
            }
        }
        env.force_sync()?;
    }
    report.size_after = copy.metadata()?.len();
    std::fs::set_permissions(&copy, original.permissions())?;
    std::fs::rename(copy, data)?;
    #[cfg(unix)]
    File::open(&path)?.sync_all()?;
    Ok(report)
}

fn writer_lock(path: &Path, mode: LockMode) -> Result<Option<OwnedFileLock>, StoreError> {
    match lock(&path.join(WRITE_LOCK_FILE), mode) {
        Ok(file) => Ok(Some(file)),
        Err(StoreError::Io(error))
            if error.kind() == std::io::ErrorKind::NotFound
                && (path.join("corrupt").try_exists()?
                    || path.join("data.mdb").metadata()?.len() == 0) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

fn exclusive_maintenance(
    path: &Path,
    key: PathBuf,
) -> Result<(BusyGuard, Option<OwnedFileLock>, RecoveryLease), StoreError> {
    let busy = registry::enter_exclusive(key)?;
    let writer = writer_lock(path, LockMode::Exclusive)?;
    let lease = RecoveryLease::lock_existing_exclusive(path)?;
    if let Some(writer) = &writer {
        record_holder(writer.file())?;
    }
    Ok((busy, writer, lease))
}

/// Clear the current format of a closed store, leaving its lock files.
///
/// # Errors
/// Returns a read-only error if the store is in use, or an I/O error if
/// its files cannot be removed.
pub fn clear(dir: &Path) -> Result<(), StoreError> {
    crate::require_unconfined()?;
    let path = format_path(dir);
    if !path.join("data.mdb").try_exists()? {
        return Ok(());
    }
    let key = path.canonicalize()?;
    let (_opening, _writer, _lease) = exclusive_maintenance(&path, key)?;
    for name in ["data.mdb", "lock.mdb", "corrupt"] {
        match std::fs::remove_file(path.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
