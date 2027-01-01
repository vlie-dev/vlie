// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Guarded read-transaction accessors.
//!
//! Every helper here wraps a concrete, pure read-only LMDB or slice operation
//! in [`sys::try_read`] so a `SIGBUS` during B-tree traversal or payload copy
//! aborts immediately without substituting a zero page under LMDB.

use std::ops::Bound;

use heed::types::{Bytes, DecodeIgnore};

use crate::{CHECKSUM_LEN, Db, Store, StoreError, Table, sys};

/// A raw `(key, value)` pair borrowed from an open read transaction.
pub(crate) type RawEntry<'txn> = (&'txn [u8], &'txn [u8]);

impl Store {
    /// Look up `key` in `db` inside a `sigsetjmp`-guarded frame so a `SIGBUS`
    /// during LMDB's B-tree traversal aborts immediately instead of resuming
    /// LMDB on a zeroed page.
    pub(crate) fn db_get<'txn>(
        &self,
        db: Db<'_>,
        txn: &'txn heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<&'txn [u8]>, StoreError> {
        // SAFETY: `Database::<Bytes, Bytes>::get` borrows `key` without
        // allocation and calls `mdb_get`, which uses a stack cursor and holds
        // no locks or heap resources across a `SIGBUS` jump.
        let result = unsafe { sys::try_read(|| db.get(txn, key)) };
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Look up `key` in `db` and copy its bytes out of the mapped pages inside
    /// `try_read`.
    pub(crate) fn db_get_copied(
        &self,
        db: Db<'_>,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(bytes) = self.db_get(db, txn, key)? else {
            return Ok(None);
        };
        self.copy_mapped(bytes).map(Some)
    }

    /// Check whether `key` exists in `db` inside a `sigsetjmp`-guarded frame.
    pub(crate) fn db_get_exists(
        &self,
        db: Db<'_>,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<bool, StoreError> {
        // SAFETY: same as `db_get`.
        let result = unsafe { sys::try_read(|| db.get(txn, key).map(|value| value.is_some())) };
        match result {
            Ok(Ok(exists)) => Ok(exists),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Check whether `key` in `db` equals `expected`, running both the lookup
    /// and byte comparison inside a `sigsetjmp`-guarded frame.
    pub(crate) fn db_get_eq(
        &self,
        db: Db<'_>,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
        expected: &[u8],
    ) -> Result<bool, StoreError> {
        // SAFETY: `db.get` and slice equality hold no locks, allocations, or
        // destructors across a `SIGBUS` jump.
        let result =
            unsafe { sys::try_read(|| db.get(txn, key).map(|value| value == Some(expected))) };
        match result {
            Ok(Ok(matches)) => Ok(matches),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Read a leading little-endian `u64` stored under `key` in `db`, running
    /// both the lookup and decode inside a `sigsetjmp`-guarded frame.
    pub(crate) fn db_get_u64_le(
        &self,
        db: Db<'_>,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<u64>, StoreError> {
        // SAFETY: `db.get` and reading 8 bytes hold no locks, allocations, or
        // destructors across a `SIGBUS` jump.
        let result = unsafe {
            sys::try_read(|| {
                db.get(txn, key).map(|value| {
                    value.and_then(|bytes| Some(u64::from_le_bytes(*bytes.first_chunk()?)))
                })
            })
        };
        match result {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(error)) => Err(error.into()),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Look up `key` in `table`, copy its payload out of the map inside
    /// `try_read`, and verify its checksum so callers never touch mapped pages.
    pub(crate) fn db_get_verified(
        &self,
        table: Table,
        txn: &heed::RoTxn<'_>,
        key: &[u8],
    ) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(framed) = self.db_get(self.tables()[table.index()], txn, key)? else {
            return Ok(None);
        };
        let payload = unframe_copy(framed).ok_or(StoreError::Corrupt {
            table: table.name(),
        })?;
        Ok(Some(payload))
    }

    /// A cursor over the entries of `db` whose keys start with `prefix`.
    /// Every read transaction opens its cursors here or through the range
    /// cursor helpers below.
    pub(crate) fn prefix_cursor<'txn>(
        &self,
        db: Db<'_>,
        txn: &'txn heed::RoTxn<'_>,
        prefix: &[u8],
    ) -> Result<heed::RoPrefix<'txn, Bytes, Bytes>, StoreError> {
        self.load_table(db, txn)?;
        Ok(db.prefix_iter(txn, prefix)?)
    }

    /// A range cursor over keys of `db` strictly greater than `after` (or from
    /// the start when `after` is `None`), decoding no value.
    pub(crate) fn key_range_cursor<'txn>(
        &self,
        db: Db<'_>,
        txn: &'txn heed::RoTxn<'_>,
        after: Option<&[u8]>,
    ) -> Result<heed::RoRange<'txn, Bytes, DecodeIgnore>, StoreError> {
        self.load_table(db, txn)?;
        let start = match after {
            Some(key) => Bound::Excluded(key),
            None => Bound::Unbounded,
        };
        Ok(db
            .remap_data_type::<DecodeIgnore>()
            .range(txn, &(start, Bound::Unbounded))?)
    }

    /// A range cursor over entries of `db` with keys starting with `prefix`
    /// and strictly greater than `after` (when given).
    pub(crate) fn prefix_range_cursor<'txn>(
        &self,
        db: Db<'_>,
        txn: &'txn heed::RoTxn<'_>,
        prefix: &[u8],
        after: Option<&[u8]>,
    ) -> Result<heed::RoRange<'txn, Bytes, Bytes>, StoreError> {
        self.load_table(db, txn)?;
        let start = match after {
            Some(key) => Bound::Excluded(key),
            None => Bound::Included(prefix),
        };
        let end_buf = prefix_exclusive_end(prefix);
        let end = match end_buf.as_deref() {
            Some(upper) => Bound::Excluded(upper),
            None => Bound::Unbounded,
        };
        Ok(db.range(txn, &(start, end))?)
    }

    /// Read the record of `db` from the B-tree inside `try_read`. LMDB does
    /// so at a transaction's first use of a table, and opening a cursor after
    /// that reads nothing from the map.
    fn load_table(&self, db: Db<'_>, txn: &heed::RoTxn<'_>) -> Result<(), StoreError> {
        // SAFETY: `Database::stat` calls `mdb_stat`, which searches with a
        // stack cursor and holds no locks or heap resources across a `SIGBUS`
        // jump, and it returns plain numbers.
        match unsafe { sys::try_read(|| db.stat(txn).map(|_| ())) } {
            Ok(loaded) => Ok(loaded?),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Advance an open `RoPrefix<Bytes, Bytes>` iterator one step inside
    /// `try_read`. Cursor creation and drop happen outside `try_read` so the
    /// heap-allocated cursor is never leaked on `SIGBUS`.
    pub(crate) fn step_prefix<'txn>(
        &self,
        iter: &mut heed::RoPrefix<'txn, Bytes, Bytes>,
    ) -> Result<Option<RawEntry<'txn>>, StoreError> {
        // SAFETY: `RoPrefix::<Bytes, Bytes>::next` only calls `mdb_cursor_get`
        // and `slice::starts_with` with no locks, allocations, or destructors
        // across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| iter.next()) } {
            Ok(Some(Ok(item))) => Ok(Some(item)),
            Ok(Some(Err(error))) => Err(error.into()),
            Ok(None) => Ok(None),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Advance an open `RoRange<Bytes, DecodeIgnore>` iterator one step inside
    /// `try_read`.
    pub(crate) fn step_key_range<'txn>(
        &self,
        iter: &mut heed::RoRange<'txn, Bytes, DecodeIgnore>,
    ) -> Result<Option<&'txn [u8]>, StoreError> {
        // SAFETY: `RoRange::<Bytes, DecodeIgnore>::next` only calls
        // `mdb_cursor_get` and slice comparisons with no locks, allocations,
        // or destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| iter.next()) } {
            Ok(Some(Ok((key, ())))) => Ok(Some(key)),
            Ok(Some(Err(error))) => Err(error.into()),
            Ok(None) => Ok(None),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Advance an open `RoRange<Bytes, Bytes>` iterator one step inside
    /// `try_read`.
    pub(crate) fn step_prefix_range<'txn>(
        &self,
        iter: &mut heed::RoRange<'txn, Bytes, Bytes>,
    ) -> Result<Option<RawEntry<'txn>>, StoreError> {
        // SAFETY: `RoRange::<Bytes, Bytes>::next` only calls `mdb_cursor_get`
        // and slice comparisons with no locks, allocations, or destructors
        // across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| iter.next()) } {
            Ok(Some(Ok(item))) => Ok(Some(item)),
            Ok(Some(Err(error))) => Err(error.into()),
            Ok(None) => Ok(None),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Copy a mapped byte slice into a heap buffer inside `try_read` so later
    /// code never faults on mapped pages.
    pub(crate) fn copy_mapped(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
        let mut copy = vec![0u8; bytes.len()];
        // SAFETY: `copy_from_slice` performs only memory reads/writes with no
        // locks, allocations, or destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| copy.copy_from_slice(bytes)) } {
            Ok(()) => Ok(copy),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Compare a mapped byte slice against `expected` inside `try_read`.
    pub(crate) fn mapped_eq(&self, bytes: &[u8], expected: &[u8]) -> Result<bool, StoreError> {
        // SAFETY: slice equality performs only memory reads with no locks,
        // allocations, or destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| bytes == expected) } {
            Ok(matches) => Ok(matches),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Copy the trailing 16 bytes of a mapped slice inside `try_read`.
    pub(crate) fn last_chunk_16(&self, bytes: &[u8]) -> Result<Option<[u8; 16]>, StoreError> {
        // SAFETY: reading 16 bytes performs only memory reads with no locks,
        // allocations, or destructors across a `SIGBUS` jump.
        match unsafe { sys::try_read(|| bytes.last_chunk::<16>().copied()) } {
            Ok(chunk) => Ok(chunk),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }

    /// Read a leading little-endian `u64` from a mapped slice inside `try_read`.
    pub(crate) fn read_u64_le(&self, bytes: &[u8]) -> Result<Option<u64>, StoreError> {
        // SAFETY: reading 8 bytes performs only memory reads with no locks,
        // allocations, or destructors across a `SIGBUS` jump.
        match unsafe {
            sys::try_read(|| {
                bytes
                    .first_chunk::<8>()
                    .map(|chunk| u64::from_le_bytes(*chunk))
            })
        } {
            Ok(value) => Ok(value),
            Err(sys::Faulted) => Err(self.corrupt_map()),
        }
    }
}

/// Smallest key lexicographically greater than every key starting with
/// `prefix`, or `None` when `prefix` consists solely of `0xff` bytes.
fn prefix_exclusive_end(prefix: &[u8]) -> Option<Vec<u8>> {
    let mut end = prefix.to_vec();
    while let Some(last) = end.pop() {
        if last < u8::MAX {
            end.push(last + 1);
            return Some(end);
        }
    }
    None
}

pub(crate) fn unframe_copy(framed: &[u8]) -> Option<Vec<u8>> {
    if !sys::readable(framed) {
        return None;
    }
    let (checksum, payload) = framed.split_at_checked(CHECKSUM_LEN)?;
    let mut copy = vec![0u8; payload.len()];
    // SAFETY: reading the 8-byte checksum and copying `payload` into a
    // pre-allocated buffer hold no locks, allocations, or destructors.
    let expected = unsafe {
        sys::try_read(|| {
            let expected = u64::from_le_bytes(checksum.try_into().ok()?);
            copy.copy_from_slice(payload);
            Some(expected)
        })
    }
    .ok()
    .flatten()?;
    (xxhash_rust::xxh3::xxh3_64(&copy) == expected).then_some(copy)
}
