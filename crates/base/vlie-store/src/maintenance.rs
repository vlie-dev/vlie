// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit cache maintenance, without opening a missing store.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use heed::types::{Bytes, DecodeIgnore};
use heed::{CommitOrAbort, CompactionOption, EnvFlags, RoTxn};

use crate::lease::{RecoveryLease, remove_environment};
use crate::lock::{WRITE_LOCK_FILE, record_holder, refused};
use crate::open::{META_WRITER, environment_options, fit_map};
use crate::registry::{self, BusyGuard, InspectAccess};
use crate::{Db, Env, META_USED, StoreError, Table, format_path, sys};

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

fn lock(path: &Path, mode: LockMode) -> Result<File, StoreError> {
    let file = File::options()
        .read(true)
        .write(matches!(mode, LockMode::Exclusive))
        .open(path)?;
    let taken = match mode {
        LockMode::Exclusive => file.try_lock(),
        LockMode::Shared => file.try_lock_shared(),
    };
    taken.map_err(|error| refused(error, path))?;
    Ok(file)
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

/// Run `f` on an environment this process opened for one maintenance
/// operation. It fails as corrupt when the data file is shorter than its
/// latest commit, before or after `f`, or when `f` reads a lost page.
fn guarded<R>(
    path: &Path,
    env: &Env,
    f: impl FnOnce() -> Result<R, StoreError>,
) -> Result<R, StoreError> {
    let guard = sys::Guard::new(path, env, false)?;
    let intact = || {
        guard
            .extent_intact(env)
            .then_some(())
            .ok_or_else(corrupt_map)
    };
    sys::guarded(guard.mapping(env), || {
        intact()?;
        let result = f()?;
        intact()?;
        Ok(result)
    })
    .unwrap_or_else(|sys::Faulted| Err(corrupt_map()))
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

fn counts(env: &Env, status: &mut StoreStatus) -> Result<(), StoreError> {
    env.open_databases_and_commit(env.read_txn()?, |opener, txn| {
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
        Err(error) if error.is_corruption() => {
            status.corrupt = true;
            status.tables.clear();
            status.writer_version = None;
            status.last_compaction = None;
            Ok(())
        }
        other => other,
    }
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
    let data = path.join("data.mdb");
    if !data.try_exists()? {
        status.missing = true;
        return Ok(status);
    }
    let access = registry::enter_inspect(path.canonicalize()?);
    let _lease = RecoveryLease::lock_existing_shared(&path)?;
    // Another caller may have cleared the store before this took the lease.
    if !data.try_exists()? {
        status.missing = true;
        return Ok(status);
    }
    drop(writer_lock(&path, LockMode::Shared)?);
    collect_file_totals(&path, &mut status)?;
    status.corrupt = path.join("corrupt").try_exists()? || data.metadata()?.len() == 0;
    match &access {
        InspectAccess::Live(store) => {
            status.read_only = store.is_read_only();
            if status.corrupt {
                store.mark_corrupt("data.mdb");
            }
            status.corrupt |= store.is_corrupt();
            if !status.corrupt {
                let result = live_counts(store, &mut status);
                if result.as_ref().is_err_and(StoreError::is_corruption) {
                    store.mark_corrupt("data.mdb");
                }
                report_corruption(result, &mut status)?;
            }
        }
        // Holding the path's entry keeps `Store::shared` from opening it too.
        InspectAccess::Transient(_opening) => {
            if !status.corrupt {
                let result = environment(&path, OpenMode::ReadOnly).and_then(|env| {
                    fit_map(&env, usize::MAX, || {
                        guarded(&path, &env, || counts(&env, &mut status))
                    })
                });
                report_corruption(result, &mut status)?;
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
        let mut file = File::create(&copy)?;
        environment(&path, OpenMode::ReadOnly)
            .and_then(|env| {
                guarded(&path, &env, || {
                    Ok(env.copy_to_file(&mut file, CompactionOption::Enabled)?)
                })
            })
            .map_err(|error| {
                if error.is_corruption() {
                    corrupt_map()
                } else {
                    error
                }
            })?;
        file.sync_all()?;
    }
    {
        let env = environment(temporary.path(), OpenMode::ReadWrite)?;
        let guard = sys::Guard::new(temporary.path(), &env, true)?;
        fit_map(&env, usize::MAX, || {
            sys::guarded(guard.mapping(&env), || {
                guard.publish(&env, || record_compaction(&env))
            })
            .unwrap_or_else(|sys::Faulted| Err(corrupt_map()))
        })?;
        env.force_sync()?;
        let end = sys::guarded(guard.mapping(&env), || guard.committed_extent(&env))
            .ok()
            .flatten()
            .ok_or_else(corrupt_map)?;
        drop(env);
        // The temporary environment is exclusive and no mapping remains.
        // Windows may refuse to trim while its mapped view is live.
        let data = File::options().write(true).open(&copy)?;
        data.set_len(end)?;
        data.sync_all()?;
    }
    report.size_after = copy.metadata()?.len();
    std::fs::set_permissions(&copy, original.permissions())?;
    std::fs::rename(copy, data)?;
    #[cfg(unix)]
    File::open(&path)?.sync_all()?;
    Ok(report)
}

fn record_compaction(env: &Env) -> Result<(), StoreError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64);
    env.create_databases_and_commit(env.write_txn()?, |opener, txn| {
        let meta = opener
            .database_options()
            .types::<Bytes, Bytes>()
            .name("meta")
            .create(txn)?;
        meta.put(txn, LAST_COMPACTION, &now.to_le_bytes())?;
        Ok::<_, StoreError>(CommitOrAbort::<_, ()>::Commit(()))
    })?;
    Ok(())
}

fn writer_lock(path: &Path, mode: LockMode) -> Result<Option<File>, StoreError> {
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
) -> Result<(BusyGuard, Option<File>, RecoveryLease), StoreError> {
    let busy = registry::enter_exclusive(key)?;
    let writer = writer_lock(path, LockMode::Exclusive)?;
    let lease = RecoveryLease::lock_existing_exclusive(path)?;
    if let Some(writer) = &writer {
        record_holder(writer)?;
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
    remove_environment(&path)?;
    Ok(())
}
