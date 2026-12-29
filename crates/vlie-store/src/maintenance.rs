// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit cache maintenance, without opening a missing store.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use heed::types::{Bytes, DecodeIgnore};
use heed::{CommitOrAbort, CompactionOption, Env, EnvFlags, EnvOpenOptions, RoTxn};

use crate::lock::{WRITE_LOCK_FILE, read_holder, record_holder};
use crate::open::META_WRITER;
use crate::{Db, META_USED, OPEN_STORES, StoreError, Table, format_path, sys};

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

fn lock(path: &Path, exclusive: bool) -> Result<File, StoreError> {
    let file = File::options().read(true).write(exclusive).open(path)?;
    let result = if exclusive { file.try_lock() } else { file.try_lock_shared() };
    match result {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(StoreError::ReadOnly {
            holder: read_holder(path),
        }),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

fn environment(path: &Path, read_only: bool) -> Result<Env, StoreError> {
    let mut options = EnvOpenOptions::new();
    options.max_dbs(Table::ALL.len() as u32 + 1);
    if read_only {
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
    let value = unsafe { sys::try_read(|| db.get(txn, key)) }
        .map_err(|_| corrupt_map())??;
    let Some(value) = value else { return Ok(None) };
    let mut copy = vec![0; value.len()];
    // SAFETY: the copy is allocated outside the guarded frame and the
    // operation only reads and writes bytes.
    unsafe { sys::try_read(|| copy.copy_from_slice(value)) }
        .map_err(|_| corrupt_map())?;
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
        }.map_err(|_| corrupt_map())??;
        let Some((version, at)) = entry else { break };
        if let Some(version) = version {
            status.versions.entry(version).or_default().last_used = at;
        }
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
        }.map_err(|_| corrupt_map())??;
        let Some(version) = entry else { break };
        let version = version.ok_or_else(corrupt_map)?;
        status.entries += 1;
        status.versions.entry(version).or_default().entries += 1;
    }
    Ok(())
}

fn counts(env: &Env, status: &mut StoreStatus) -> Result<(), StoreError> {
    env.open_databases_and_commit(env.read_txn()?, |opener, txn| {
        let meta = opener.open_database::<Bytes, Bytes>(txn, Some("meta"))?;
        if let Some(meta) = meta {
            status.writer_version = meta_value(meta, txn, META_WRITER)?
                .map(|v| String::from_utf8_lossy(&v).into_owned());
            status.last_compaction = meta_value(meta, txn, LAST_COMPACTION)?
                .and_then(|v| v.as_slice().try_into().ok())
                .map(u64::from_le_bytes);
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
    matches!(error,
        StoreError::Corrupt { .. }
        | StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::Invalid | heed::MdbError::Corrupted))
    )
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
        counts(env, status)?;
        if !guard.extent_intact(env) {
            return Err(corrupt_map());
        }
        Ok(())
    }).unwrap_or_else(|_| Err(corrupt_map()));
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

/// Inspect the current format without creating a missing cache.
///
/// # Errors
/// Returns a read-only error if a writer holds the lock, or an I/O error
/// if the store cannot be inspected.
pub fn inspect(dir: &Path) -> Result<StoreStatus, StoreError> {
    let path = format_path(dir);
    let mut status = StoreStatus { path: path.clone(), ..StoreStatus::default() };
    if !path.join("data.mdb").try_exists()? {
        status.missing = true;
        return Ok(status);
    }
    let registry = OPEN_STORES.lock();
    let writer_path = path.join(WRITE_LOCK_FILE);
    let _writer = match lock(&writer_path, false) {
        Ok(writer) => Some(writer),
        Err(StoreError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound
            && path.join("corrupt").try_exists()? => None,
        Err(error) => return Err(error),
    };
    let _lease = lock(&path.join("recovery.lock"), false)?;
    if !path.join("data.mdb").try_exists()? {
        status.missing = true;
        return Ok(status);
    }
    for entry in std::fs::read_dir(&path)? {
        let metadata = entry?.metadata()?;
        if metadata.is_file() {
            status.size += metadata.len();
            status.file_count += 1;
        }
    }
    status.corrupt = path.join("corrupt").try_exists()?;
    if let Some(store) = registry.get(&path.canonicalize()?) {
        status.read_only = store.is_read_only();
        status.corrupt |= store.is_corrupt();
        if !status.corrupt {
            let gate = store.gate.read();
            let result = snapshot(store.env(), &store.guard, *gate, &mut status);
            drop(gate);
            if matches!(result, Err(StoreError::Lmdb(heed::Error::Mdb(heed::MdbError::MapResized)))) {
                store.adopt_map_size()?;
                let gate = store.gate.read();
                snapshot(store.env(), &store.guard, *gate, &mut status)?;
            } else {
                result?;
            }
        }
    } else if !status.corrupt {
        match environment(&path, true) {
            Ok(env) => {
                let guard = sys::Guard::new(&path, &env)?;
                let mapping = guard.mapping(&env);
                snapshot(&env, &guard, mapping, &mut status)?;
            }
            Err(error) if is_corruption(&error) => status.corrupt = true,
            Err(error) => return Err(error),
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
    let path = format_path(dir);
    let data = path.join("data.mdb");
    let mut report = CompactReport { path: path.clone(), size_before: 0, size_after: 0, missing: false };
    if !data.try_exists()? {
        report.missing = true;
        return Ok(report);
    }
    let mut registry = OPEN_STORES.lock();
    let (_writer, _lease) = exclusive_maintenance(&path, &mut registry)?;
    drop(registry);
    if !data.try_exists()? {
        report.missing = true;
        return Ok(report);
    }
    if path.join("corrupt").try_exists()? {
        return Err(StoreError::Corrupt { table: "data.mdb" });
    }
    let original = data.metadata()?;
    report.size_before = original.len();
    let temporary = tempfile::tempdir_in(dir)?;
    let copy = temporary.path().join("data.mdb");
    {
        let env = environment(&path, true)?;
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
        let env = environment(temporary.path(), false)?;
        let txn = env.write_txn()?;
        env.create_databases_and_commit(txn, |opener, txn| {
            let meta = opener.database_options().types::<Bytes, Bytes>().name("meta").create(txn)?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
            meta.put(txn, LAST_COMPACTION, &now.to_le_bytes())?;
            Ok::<_, heed::Error>(CommitOrAbort::<_, ()>::Commit(()))
        })?;
        env.force_sync()?;
    }
    report.size_after = copy.metadata()?.len();
    std::fs::set_permissions(&copy, original.permissions())?;
    std::fs::rename(copy, data)?;
    #[cfg(unix)]
    File::open(&path)?.sync_all()?;
    Ok(report)
}

fn exclusive_maintenance(
    path: &Path,
    registry: &mut rustc_hash::FxHashMap<PathBuf, Arc<crate::Store>>,
) -> Result<(File, File), StoreError> {
    let writer = lock(&path.join(WRITE_LOCK_FILE), true)?;
    let key = path.canonicalize()?;
    if let Some(store) = registry.get(&key) {
        if Arc::strong_count(store) != 1 {
            return Err(StoreError::ReadOnly { holder: std::process::id().to_string() });
        }
        registry.remove(&key);
    }
    let lease = lock(&path.join("recovery.lock"), true)?;
    record_holder(&writer)?;
    Ok((writer, lease))
}

/// Clear the current format of a closed store, leaving its lock files.
///
/// # Errors
/// Returns a read-only error if the store is in use, or an I/O error if
/// its files cannot be removed.
pub fn clear(dir: &Path) -> Result<(), StoreError> {
    let path = format_path(dir);
    if !path.join("data.mdb").try_exists()? {
        return Ok(());
    }
    let mut registry = OPEN_STORES.lock();
    let (_writer, _lease) = exclusive_maintenance(&path, &mut registry)?;
    drop(registry);
    for name in ["data.mdb", "lock.mdb", "corrupt"] {
        match std::fs::remove_file(path.join(name)) {
            Ok(()) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}
