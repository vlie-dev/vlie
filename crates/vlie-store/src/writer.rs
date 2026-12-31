// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The writes of one store transaction, and the registry of classpath
//! archives that decides which library entries may exist.

use heed::RwTxn;
use heed::types::DecodeIgnore;
use rkyv::Serialize;
use rkyv::api::high::HighSerializer;
use rkyv::rancor::Error;
use rkyv::ser::allocator::ArenaHandle;
use rkyv::util::AlignedVec;
use rustc_hash::FxHashSet;

use crate::read::unframe_copy;
use crate::{Db, Store, StoreError, Table, frame};

/// The meta key prefix of a classpath location's content: the location's
/// 16-byte identity, then the content hash it held when last scanned.
const META_LOCATION: &[u8] = b"archive:";
/// The meta key prefix listing the locations that hold one content: the
/// content hash, then the location, with an empty value.
const META_CONTENT: &[u8] = b"content:";
/// Content removed after its last path changed. Standalone archive reads
/// can populate the cache without a classpath scan, so absence alone
/// cannot distinguish them from late writes for a replaced archive.
const META_RETIRED: &[u8] = b"retired:";

/// The writes of one transaction.
pub struct Writer<'s, 't> {
    pub(crate) store: &'s Store,
    pub(crate) txn: &'s mut RwTxn<'t>,
}

fn location_key(location: &[u8; 16]) -> Vec<u8> {
    [META_LOCATION, location].concat()
}

fn content_key(content: &[u8; 16], location: &[u8; 16]) -> Vec<u8> {
    [META_CONTENT, content, location].concat()
}

fn retired_key(content: &[u8; 16]) -> Vec<u8> {
    [META_RETIRED, content].concat()
}

impl Store {
    /// Whether every one of `archives`, each a classpath location's identity
    /// and the content hash it holds, is registered as given, so
    /// [`Writer::update_archives`] would change nothing.
    pub fn archives_registered(&self, archives: &[([u8; 16], [u8; 16])]) -> bool {
        if self.is_corrupt() {
            return false;
        }
        self.read(|txn| {
            for (location, content) in archives {
                if !self.db_get_eq(self.meta(), txn, &location_key(location), content)?
                    || !self.db_get_exists(self.meta(), txn, &content_key(content, location))?
                {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .unwrap_or(false)
    }
}

impl Writer<'_, '_> {
    /// Record the content each classpath location holds now, and discard the
    /// stubs and class indexes of each replaced content no location still
    /// holds (REQ-1155).
    ///
    /// `archives` pairs a location's identity with its content hash.
    ///
    /// # Errors
    ///
    /// Returns the LMDB error if any part of the update fails.
    pub fn update_archives(&mut self, archives: &[([u8; 16], [u8; 16])]) -> Result<(), StoreError> {
        let meta = self.store.meta();
        let mut replaced = FxHashSet::<[u8; 16]>::default();
        for (location, content) in archives {
            let key = location_key(location);
            let old: Option<[u8; 16]> = meta.get(self.txn, &key)?.and_then(|h| h.try_into().ok());
            if let Some(old) = old.filter(|old| old != content) {
                meta.delete(self.txn, &content_key(&old, location))?;
                replaced.insert(old);
            }
            meta.put(self.txn, &key, content)?;
            meta.put(self.txn, &content_key(content, location), &[])?;
            meta.delete(self.txn, &retired_key(content))?;
        }
        for content in replaced {
            if !self.holds_archive(&content)? {
                self.delete_prefix(Table::Stubs, &content)?;
                self.delete_prefix(Table::DeclIndex, &content)?;
                meta.put(self.txn, &retired_key(&content), &[])?;
            }
        }
        Ok(())
    }

    fn holds_archive(&self, content: &[u8; 16]) -> Result<bool, StoreError> {
        let prefix = [META_CONTENT, content].concat();
        let mut holders = self.store.meta().prefix_iter(self.txn, &prefix)?;
        Ok(holders.next().transpose()?.is_some())
    }

    /// Check for replacement in the same transaction that publishes a
    /// class stub or archive index, including queued writes (REQ-1155).
    ///
    /// # Errors
    ///
    /// Returns the LMDB error if reading the registry fails.
    pub fn archive_retired(&self, content: &[u8; 16]) -> Result<bool, StoreError> {
        Ok(self
            .store
            .meta()
            .get(self.txn, &retired_key(content))?
            .is_some())
    }

    /// Store `value` under `key`, encoded and checksummed.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the value can't be encoded or LMDB refuses the put.
    pub fn put<T: for<'a> Serialize<HighSerializer<AlignedVec, ArenaHandle<'a>, Error>>>(
        &mut self,
        table: Table,
        key: &[u8],
        value: &T,
    ) -> Result<(), StoreError> {
        let payload =
            rkyv::to_bytes::<Error>(value).map_err(|e| StoreError::Encoding(e.to_string()))?;
        self.put_raw(table, key, &payload)
    }

    /// Store `payload` under `key`, checksummed.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses the put.
    pub fn put_raw(&mut self, table: Table, key: &[u8], payload: &[u8]) -> Result<(), StoreError> {
        let framed = frame(payload);
        let key = self.store.versioned(table, key);
        self.store.tables()[table.index()].put(self.txn, &key, &framed)?;
        Ok(())
    }

    /// Store what `combine` makes of the payload under `key`, or of `None`
    /// where there is none. The transaction holds the write lock, so no
    /// peer's write falls between the read and the write.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the stored payload fails its checksum, which marks
    /// the store corrupt, when `combine` fails, or when LMDB refuses the read
    /// or the put. The transaction then commits nothing, so the stored value
    /// stays as it was.
    pub fn update_raw(
        &mut self,
        table: Table,
        key: &[u8],
        combine: impl FnOnce(Option<&[u8]>) -> Result<Vec<u8>, StoreError>,
    ) -> Result<(), StoreError> {
        let versioned = self.store.versioned(table, key);
        let stored = self.store.tables()[table.index()].get(self.txn, &versioned)?;
        let stored = stored
            .map(|framed| {
                unframe_copy(framed).ok_or(StoreError::Corrupt {
                    table: table.name(),
                })
            })
            .transpose()?;
        let payload = combine(stored.as_deref())?;
        self.put_raw(table, key, &payload)
    }

    /// Remove the value under `key`, if any.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses the delete.
    pub fn delete(&mut self, table: Table, key: &[u8]) -> Result<(), StoreError> {
        let key = self.store.versioned(table, key);
        self.store.tables()[table.index()].delete(self.txn, &key)?;
        Ok(())
    }

    /// Remove every value whose key starts with `prefix`.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses the deletes.
    pub fn delete_prefix(&mut self, table: Table, prefix: &[u8]) -> Result<(), StoreError> {
        let db = self.store.tables()[table.index()];
        let prefix = self.store.versioned(table, prefix);
        retain_prefix(db, self.txn, &prefix, |_| false)?;
        Ok(())
    }

    /// Remove every value of `table`, in this process's version of it, whose
    /// key `keep` rejects.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses the deletes.
    pub fn retain(
        &mut self,
        table: Table,
        mut keep: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), StoreError> {
        let db = self.store.tables()[table.index()];
        let version = self.store.versioned(table, &[]);
        retain_prefix(db, self.txn, &version, |key| keep(&key[version.len()..]))?;
        Ok(())
    }

    /// Remove every value of `table` in this process's version of it.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses the deletes.
    pub fn clear(&mut self, table: Table) -> Result<(), StoreError> {
        self.delete_prefix(table, &[])
    }

    /// Store `payload` under `key` with no checksum, so a test can plant a
    /// value that fails verification.
    #[doc(hidden)]
    pub fn put_unframed_for_test(
        &mut self,
        table: Table,
        key: &[u8],
        payload: &[u8],
    ) -> Result<(), StoreError> {
        let key = self.store.versioned(table, key);
        self.store.tables()[table.index()].put(self.txn, &key, payload)?;
        Ok(())
    }
}

/// Filter a raw key prefix in one cursor traversal. Only unmodified key
/// bytes are borrowed by the predicate; payloads are never decoded.
pub(crate) fn retain_prefix(
    db: Db<'_>,
    txn: &mut RwTxn<'_>,
    prefix: &[u8],
    mut keep: impl FnMut(&[u8]) -> bool,
) -> Result<(), StoreError> {
    let mut keys = db
        .remap_data_type::<DecodeIgnore>()
        .prefix_iter_mut(txn, prefix)?;
    while let Some(entry) = keys.next() {
        let (key, ()) = entry?;
        if !keep(key) {
            // SAFETY: the predicate's borrow and this iteration's key are
            // finished before mutation; the cursor exclusively borrows the
            // write transaction, so no mapped references survive deletion.
            unsafe { keys.del_current()? };
        }
    }
    Ok(())
}
