// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What each checkout sharing a store still needs.
//!
//! The worktrees of one repository write to one store, so a file that changes
//! in one of them can't discard the entries of its old content: another
//! worktree may hold that content still. Each checkout records the content of
//! every file it holds instead, and the reclaim pass removes what no checkout
//! references.
//!
//! A decision that depends on the recorded references is made in the write
//! transaction that acts on it, because a peer can change them between a read
//! and a write.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use heed::RoTxn;
use rustc_hash::FxHashSet;

use crate::{Store, StoreError, Writer};

/// How stale a checkout's last-seen time may get before a load rewrites it,
/// so a warm start of an unchanged workspace writes nothing for it.
const SEEN_PRECISION: Duration = Duration::from_secs(60 * 60);

/// The meta key prefix of a checkout: its id, then as the value the time it
/// last loaded and its root directory.
pub(crate) const META_CHECKOUT: &[u8] = b"checkout:";
/// The meta key prefix of a reference: the checkout's id and the file's
/// identity, then as the value the content hash the file holds there.
pub(crate) const META_REFERENCE: &[u8] = b"ref:";
/// The meta key prefix of the time a content hash was last taken up or given
/// up by a checkout.
pub(crate) const META_TOUCH: &[u8] = b"touch:";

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
fn reference_key(checkout: &CheckoutId, identity: &[u8; 16]) -> Vec<u8> {
    [META_REFERENCE, checkout, identity].concat()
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
        let mut iter = self.meta.prefix_iter(txn, &prefix)?;
        while let Some((key, content)) = self.step_iter(&mut iter)? {
            let (Some(identity), Some(content)) = self.read_mapped(|| {
                (
                    key.last_chunk::<16>().copied(),
                    content.first_chunk::<16>().copied(),
                )
            })?
            else {
                continue;
            };
            match wanted.get(&identity) {
                Some(held) if *held == content => {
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
                if !self.db_get_eq(self.meta, txn, &key, &file.content)? {
                    return Ok(false);
                }
            }
            Ok(true)
        })
    }

    /// The id of every checkout the store records.
    pub(crate) fn checkouts(&self, txn: &RoTxn<'_>) -> Result<Vec<CheckoutId>, StoreError> {
        let mut checkouts = Vec::new();
        let mut iter = self.meta.prefix_iter(txn, META_CHECKOUT)?;
        while let Some((key, _)) = self.step_iter(&mut iter)? {
            checkouts.extend(self.read_mapped(|| key.last_chunk::<16>().copied())?);
        }
        Ok(checkouts)
    }

    /// Those of `checkouts` that hold `file`.
    pub(crate) fn holders_among(
        &self,
        txn: &RoTxn<'_>,
        checkouts: &[CheckoutId],
        file: &FileReference,
    ) -> Result<FxHashSet<CheckoutId>, StoreError> {
        let mut holders = FxHashSet::default();
        for checkout in checkouts {
            let key = reference_key(checkout, &file.identity);
            if self.db_get_eq(self.meta, txn, &key, &file.content)? {
                holders.insert(*checkout);
            }
        }
        Ok(holders)
    }

    fn checkout_seen(
        &self,
        txn: &RoTxn<'_>,
        checkout: &Checkout,
    ) -> Result<Option<u64>, StoreError> {
        self.db_get_u64_le(self.meta, txn, &checkout_key(&checkout.id))
    }
}

impl Writer<'_, '_> {
    /// Record that `checkout` holds each of `files`, giving up what each held
    /// before, and that the checkout is in use now.
    ///
    /// # Errors
    ///
    /// Returns `Err` when LMDB refuses a write.
    pub fn reference(
        &mut self,
        checkout: &Checkout,
        files: &[FileReference],
    ) -> Result<(), StoreError> {
        let meta = self.store.meta;
        let at = now();
        let mut record = at.to_le_bytes().to_vec();
        record.extend_from_slice(checkout.root.as_os_str().as_encoded_bytes());
        meta.put(self.txn, &checkout_key(&checkout.id), &record)?;
        for file in files {
            let key = reference_key(&checkout.id, &file.identity);
            if meta.get(self.txn, &key)? == Some(&file.content[..]) {
                continue;
            }
            self.give_up(&key, at)?;
            meta.put(self.txn, &key, &file.content)?;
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
        let checkouts = self.store.checkouts(self.txn)?;
        self.store.holders_among(self.txn, &checkouts, file)
    }

    /// Delete the reference under `key`, if any, and touch its content.
    pub(crate) fn give_up(&mut self, key: &[u8], at: u64) -> Result<(), StoreError> {
        let meta = self.store.meta;
        let held: Option<[u8; 16]> = meta
            .get(self.txn, key)?
            .and_then(|content| content.try_into().ok());
        if let Some(content) = held {
            meta.delete(self.txn, key)?;
            self.touch(&content, at)?;
        }
        Ok(())
    }

    /// Record that `content` was in use at `at`, unless it was later.
    pub(crate) fn touch(&mut self, content: &[u8; 16], at: u64) -> Result<(), StoreError> {
        if self.touched(content)?.is_none_or(|last| last < at) {
            let meta = self.store.meta;
            meta.put(self.txn, &touch_key(content), &at.to_le_bytes())?;
        }
        Ok(())
    }

    pub(crate) fn touched(&self, content: &[u8; 16]) -> Result<Option<u64>, StoreError> {
        let at = self.store.meta.get(self.txn, &touch_key(content))?;
        Ok(at.and_then(time))
    }
}

#[cfg(test)]
mod tests;
