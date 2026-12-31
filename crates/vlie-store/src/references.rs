// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each checkout sharing a store still needs.
//!
//! The worktrees of one repository write to one store, so a file that changes
//! in one of them can't discard the entries of its old content: another
//! worktree may hold that content still. Each checkout records the content of
//! every file it holds instead, along with a reverse content-reference index
//! (`cref:`) so reclaim checks ownership in O(log N) time and O(1) memory
//! without scanning the whole reference table.
//!
//! A decision that depends on the recorded references is made in the write
//! transaction that acts on it, because a peer can change them between a read
//! and a write.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heed::RoTxn;
use rustc_hash::FxHashSet;

use crate::table::Keying;
use crate::{Store, StoreError, Table, Writer};

/// How stale a checkout's last-seen time may get before a load rewrites it,
/// so a warm start of an unchanged workspace writes nothing for it.
const SEEN_PRECISION: Duration = Duration::from_secs(60 * 60);

/// The meta key prefix of a checkout: its id, then as the value the time it
/// last loaded and its root directory.
pub(crate) const META_CHECKOUT: &[u8] = b"checkout:";
/// The meta key prefix of a reference: the checkout's id and the file's
/// identity, then as the value the content hash the file holds there.
pub(crate) const META_REFERENCE: &[u8] = b"ref:";
/// The meta key prefix of the reverse reference index: the content hash, then
/// the file's identity, then the checkout's id, with an empty value.
pub(crate) const META_CONTENT_REF: &[u8] = b"cref:";
/// The meta key prefix of the time a content hash was last taken up or given
/// up by a checkout.
pub(crate) const META_TOUCH: &[u8] = b"touch:";

/// Exact length of a `ref:<checkout:16><identity:16>` key.
const REFERENCE_KEY_LEN: usize = META_REFERENCE.len() + 32;
/// Exact length of a `cref:<content:16><identity:16><checkout:16>` key.
const CONTENT_REF_KEY_LEN: usize = META_CONTENT_REF.len() + 48;

/// The 16 bytes that name a checkout in a store's records.
pub type CheckoutId = [u8; 16];

/// One workspace directory that shares the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkout {
    id: CheckoutId,
    root: PathBuf,
}

impl Checkout {
    /// The checkout whose canonical directory is `root`. It counts as gone
    /// once that directory is.
    pub fn new(root: &Path) -> Self {
        Self {
            id: xxhash_rust::xxh3::xxh3_128(root.as_os_str().as_encoded_bytes()).to_be_bytes(),
            root: root.to_path_buf(),
        }
    }

    /// The bytes that name this checkout in the store.
    pub fn id(&self) -> CheckoutId {
        self.id
    }

    /// The directory this checkout stands in.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

/// The content one file holds in a checkout.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct FileReference {
    /// The file, as [`path_identity`](crate::path_identity) names it.
    pub identity: [u8; 16],
    /// The hash of its content.
    pub content: [u8; 16],
}

/// Milliseconds since the epoch, which every time in `meta` is stored as.
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, millis)
}

pub(crate) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The time `value` starts with.
pub(crate) fn time(value: &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(*value.first_chunk()?))
}

pub(crate) fn touch_key(content: &[u8; 16]) -> Vec<u8> {
    [META_TOUCH, content].concat()
}

/// The meta key of the record of `checkout`.
pub(crate) fn checkout_key(checkout: &CheckoutId) -> Vec<u8> {
    [META_CHECKOUT, checkout].concat()
}

/// The meta key of the reference `checkout` has for the file `identity`.
pub(crate) fn reference_key(checkout: &CheckoutId, identity: &[u8; 16]) -> Vec<u8> {
    [META_REFERENCE, checkout, identity].concat()
}

/// The meta key of the reverse reference index entry for `(content, identity, checkout)`.
fn content_ref_key(content: &[u8; 16], identity: &[u8; 16], checkout: &CheckoutId) -> Vec<u8> {
    let mut key = Vec::with_capacity(CONTENT_REF_KEY_LEN);
    key.extend_from_slice(META_CONTENT_REF);
    key.extend_from_slice(content);
    key.extend_from_slice(identity);
    key.extend_from_slice(checkout);
    key
}

fn parse_reference_key(key: &[u8]) -> Option<(CheckoutId, [u8; 16])> {
    if key.len() != REFERENCE_KEY_LEN {
        return None;
    }
    let rest = key.strip_prefix(META_REFERENCE)?;
    let checkout: CheckoutId = rest[..16].try_into().ok()?;
    let identity: [u8; 16] = rest[16..].try_into().ok()?;
    Some((checkout, identity))
}

/// The file an entry of a path-keyed table is of, from its key without the
/// version.
pub(crate) fn path_reference(key: &[u8]) -> Option<FileReference> {
    Some(FileReference {
        identity: *key.first_chunk()?,
        content: *key.last_chunk()?,
    })
}

/// What changes for a checkout to hold exactly a set of files.
struct Replacement {
    /// The files it holds under no or under another content.
    taken: Vec<FileReference>,
    /// The identities of the files it holds no more.
    gone: Vec<[u8; 16]>,
}

impl Store {
    /// Record that `checkout` holds exactly `files`, giving up what it held
    /// before. A workspace that is loaded unchanged writes nothing.
    ///
    /// Of two calls at once for one checkout, the later to commit decides the
    /// whole set.
    ///
    /// # Errors
    ///
    /// Returns `Err` when a transaction fails.
    pub fn reference_exactly(
        &self,
        checkout: &Checkout,
        files: &[FileReference],
    ) -> Result<(), StoreError> {
        // Sorted keys fill the pages in order.
        let wanted: BTreeMap<[u8; 16], [u8; 16]> = files
            .iter()
            .map(|file| (file.identity, file.content))
            .collect();
        let unchanged = self.read(|txn| {
            let recent = self.checkout_seen(txn, checkout)?.is_some_and(|seen| {
                now()
                    .checked_sub(seen)
                    .is_some_and(|age| age < millis(SEEN_PRECISION))
            });
            if !recent {
                return Ok(false);
            }
            let change = self.replacement(txn, checkout, &wanted)?;
            Ok(change.taken.is_empty() && change.gone.is_empty())
        })?;
        if unchanged {
            return Ok(());
        }
        self.write(|writer| {
            let change = self.replacement(writer.txn, checkout, &wanted)?;
            writer.reference(checkout, &change.taken)?;
            for identity in &change.gone {
                writer.give_up(&reference_key(&checkout.id, identity), now())?;
            }
            Ok(())
        })
    }

    /// What `txn` sees `checkout` lack of `wanted`, contents by identity, and
    /// hold beside it.
    fn replacement(
        &self,
        txn: &RoTxn<'_>,
        checkout: &Checkout,
        wanted: &BTreeMap<[u8; 16], [u8; 16]>,
    ) -> Result<Replacement, StoreError> {
        let prefix = [META_REFERENCE, &checkout.id].concat();
        let mut taken = wanted.clone();
        let mut gone = Vec::new();
        let mut iter = self.prefix_cursor(self.meta(), txn, &prefix)?;
        while let Some((key, content)) = self.step_prefix(&mut iter)? {
            let Some(identity) = self.last_chunk_16(key)? else {
                continue;
            };
            match wanted.get(&identity) {
                Some(held) if self.mapped_eq(content, held)? => {
                    taken.remove(&identity);
                }
                Some(_) => {}
                None => gone.push(identity),
            }
        }
        let taken = taken
            .into_iter()
            .map(|(identity, content)| FileReference { identity, content })
            .collect();
        Ok(Replacement { taken, gone })
    }

    /// Whether `checkout` is recorded as holding every one of `files`.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the read transaction fails.
    pub fn holds_all(
        &self,
        checkout: &Checkout,
        files: &[FileReference],
    ) -> Result<bool, StoreError> {
        self.read(|txn| {
            for file in files {
                let key = reference_key(&checkout.id, &file.identity);
                if !self.db_get_eq(self.meta(), txn, &key, &file.content)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    /// Whether any checkout holds `content`, checked in O(log N) via `cref:`.
    pub(crate) fn content_is_held(
        &self,
        txn: &RoTxn<'_>,
        content: &[u8; 16],
    ) -> Result<bool, StoreError> {
        let prefix = [META_CONTENT_REF, content].concat();
        let mut iter = self.prefix_cursor(self.meta(), txn, &prefix)?;
        Ok(self.step_prefix(&mut iter)?.is_some())
    }

    /// Whether any checkout holds `file`, checked in O(log N) via `cref:`.
    pub(crate) fn file_is_held(
        &self,
        txn: &RoTxn<'_>,
        file: &FileReference,
    ) -> Result<bool, StoreError> {
        let mut prefix = Vec::with_capacity(META_CONTENT_REF.len() + 32);
        prefix.extend_from_slice(META_CONTENT_REF);
        prefix.extend_from_slice(&file.content);
        prefix.extend_from_slice(&file.identity);
        let mut iter = self.prefix_cursor(self.meta(), txn, &prefix)?;
        Ok(self.step_prefix(&mut iter)?.is_some())
    }

    /// Whether any checkout holds the entry of `table` under `unversioned_key`,
    /// together with the entry's content hash. `None` for non-file-keyed tables.
    pub(crate) fn holds_entry(
        &self,
        txn: &RoTxn<'_>,
        table: Table,
        unversioned_key: &[u8],
    ) -> Result<Option<(bool, [u8; 16])>, StoreError> {
        match table.keying() {
            Keying::Content => {
                let Some(content) = unversioned_key.first_chunk().copied() else {
                    return Ok(None);
                };
                Ok(Some((self.content_is_held(txn, &content)?, content)))
            }
            Keying::Path => {
                let Some(file) = path_reference(unversioned_key) else {
                    return Ok(None);
                };
                Ok(Some((self.file_is_held(txn, &file)?, file.content)))
            }
            Keying::Other => Ok(None),
        }
    }

    /// The checkouts that currently hold `file`, read directly from the `cref:`
    /// reverse index without scanning all checkouts.
    pub(crate) fn holders_of(
        &self,
        txn: &RoTxn<'_>,
        file: &FileReference,
    ) -> Result<FxHashSet<CheckoutId>, StoreError> {
        let mut prefix = Vec::with_capacity(META_CONTENT_REF.len() + 32);
        prefix.extend_from_slice(META_CONTENT_REF);
        prefix.extend_from_slice(&file.content);
        prefix.extend_from_slice(&file.identity);
        let mut holders = FxHashSet::default();
        let mut iter = self.prefix_cursor(self.meta(), txn, &prefix)?;
        while let Some((key, _)) = self.step_prefix(&mut iter)? {
            if key.len() != CONTENT_REF_KEY_LEN {
                return Err(StoreError::Corrupt { table: "meta" });
            }
            if let Some(checkout) = self.last_chunk_16(key)? {
                holders.insert(checkout);
            }
        }
        Ok(holders)
    }

    fn checkout_seen(
        &self,
        txn: &RoTxn<'_>,
        checkout: &Checkout,
    ) -> Result<Option<u64>, StoreError> {
        self.db_get_u64_le(self.meta(), txn, &checkout_key(&checkout.id))
    }
}

impl Writer<'_, '_> {
    /// Record that `checkout` holds each of `files`, giving up what each held
    /// before, and that the checkout is in use now.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses a write or existing reference metadata
    /// is malformed.
    pub fn reference(
        &mut self,
        checkout: &Checkout,
        files: &[FileReference],
    ) -> Result<(), StoreError> {
        let meta = self.store.meta();
        let at = now();
        let mut record = at.to_le_bytes().to_vec();
        record.extend_from_slice(checkout.root.as_os_str().as_encoded_bytes());
        meta.put(self.txn, &checkout_key(&checkout.id), &record)?;
        for file in files {
            let key = reference_key(&checkout.id, &file.identity);
            if meta.get(self.txn, &key)? == Some(&file.content[..]) {
                // Ensure the reverse index entry exists alongside the forward ref.
                meta.put(
                    self.txn,
                    &content_ref_key(&file.content, &file.identity, &checkout.id),
                    &[],
                )?;
                continue;
            }
            self.give_up(&key, at)?;
            meta.put(self.txn, &key, &file.content)?;
            meta.put(
                self.txn,
                &content_ref_key(&file.content, &file.identity, &checkout.id),
                &[],
            )?;
            self.touch(&file.content, at)?;
        }
        Ok(())
    }

    /// The checkouts that hold `file`, as this transaction sees them.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the read fails.
    pub fn holders(&self, file: &FileReference) -> Result<FxHashSet<CheckoutId>, StoreError> {
        self.store.holders_of(self.txn, file)
    }

    /// Delete the reference under `key`, if any, its reverse `cref:` entry,
    /// and touch its content. Fails with `StoreError::Corrupt` on malformed
    /// `ref:` keys or values so callers never spin on unremovable metadata.
    pub(crate) fn give_up(&mut self, key: &[u8], at: u64) -> Result<(), StoreError> {
        let meta = self.store.meta();
        let Some(bytes) = meta.get(self.txn, key)? else {
            return Ok(());
        };
        let (Some((checkout, identity)), Ok(content)) =
            (parse_reference_key(key), <[u8; 16]>::try_from(bytes))
        else {
            return Err(StoreError::Corrupt { table: "meta" });
        };
        meta.delete(self.txn, key)?;
        meta.delete(self.txn, &content_ref_key(&content, &identity, &checkout))?;
        self.touch(&content, at)?;
        Ok(())
    }

    /// Record that `content` was in use at `at`, unless it was later.
    pub(crate) fn touch(&mut self, content: &[u8; 16], at: u64) -> Result<(), StoreError> {
        if self.touched(content)?.is_none_or(|last| last < at) {
            let meta = self.store.meta();
            meta.put(self.txn, &touch_key(content), &at.to_le_bytes())?;
        }
        Ok(())
    }

    pub(crate) fn touched(&self, content: &[u8; 16]) -> Result<Option<u64>, StoreError> {
        let at = self.store.meta().get(self.txn, &touch_key(content))?;
        Ok(at.and_then(time))
    }
}

#[cfg(test)]
mod tests;
