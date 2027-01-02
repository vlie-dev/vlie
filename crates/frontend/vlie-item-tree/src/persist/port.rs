// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Store operations needed by the per-file persistence algorithm.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use vlie_salsa::{CompilationId, PersistedReader};
use vlie_store::{Checkout, CheckoutId, FileReference, StoreError, Table, Writer};

use super::checkout::{entry_key, reading};
use super::{CheckoutStore, StoreEntry};

type RawUpdate<'a> = &'a mut dyn FnMut(Option<&[u8]>) -> Result<Vec<u8>, StoreError>;

/// The persistence boundary of a checkout. Keys and references follow the
/// same rules for all adapters, while reads and atomic writes belong to the
/// store.
pub trait CheckoutPort {
    /// The checkout that owns the references written through this port.
    fn checkout(&self) -> &Checkout;
    /// Identity of a path under the checkout and its compilation.
    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16];
    /// A reader that remains valid while attached to a source file.
    fn reader(&self) -> Arc<dyn PersistedReader>;
    /// The table mask of each key, in input order.
    fn masks(&self, keys: &[Vec<u8>], tables: &[Table]) -> Vec<u16>;
    /// Whether all the given references are already held by this checkout.
    ///
    /// # Errors
    /// Returns an error if reference records cannot be read.
    fn holds(&self, files: &[FileReference]) -> Result<bool, StoreError>;
    /// Apply every write together, or apply none if the callback fails.
    ///
    /// # Errors
    /// Propagates callback or storage transaction errors.
    fn transaction(
        &self,
        write: &mut dyn FnMut(&mut dyn CheckoutWriter) -> Result<(), StoreError>,
    ) -> Result<(), StoreError>;

    /// The stored reference for a file.
    fn reference(&self, entry: &StoreEntry) -> FileReference {
        FileReference {
            identity: self.identity(&entry.path, entry.compilation.as_ref()),
            content: *entry.content_hash.as_bytes(),
        }
    }

    /// The references for files with known content.
    fn references(&self, entries: &[StoreEntry]) -> Vec<FileReference> {
        entries
            .iter()
            .filter(|entry| !entry.content_hash.is_unknown())
            .map(|entry| self.reference(entry))
            .collect()
    }

    /// The key a table gives a file's content.
    fn key(&self, entry: &StoreEntry, table: Table) -> Vec<u8> {
        entry_key(
            table,
            &entry.content_hash,
            reading(entry.language, &entry.path),
            || self.reference(entry).identity,
        )
    }
}

/// Operations in one atomic checkout write transaction.
pub trait CheckoutWriter {
    /// Add or replace the given references under `checkout`.
    ///
    /// # Errors
    /// Returns an error if references cannot be recorded.
    fn reference(&mut self, checkout: &Checkout, files: &[FileReference])
    -> Result<(), StoreError>;
    /// The checkouts holding this content and file identity in the transaction.
    ///
    /// # Errors
    /// Returns an error if the reference records cannot be read.
    fn holders(&self, file: &FileReference) -> Result<FxHashSet<CheckoutId>, StoreError>;
    /// Write the encoded value.
    ///
    /// # Errors
    /// Returns an error if the store cannot write the value.
    fn put_raw(&mut self, table: Table, key: &[u8], bytes: &[u8]) -> Result<(), StoreError>;
    /// Read and replace a value while the write transaction holds the lock.
    ///
    /// # Errors
    /// Propagates the callback or storage error.
    fn update_raw(
        &mut self,
        table: Table,
        key: &[u8],
        combine: RawUpdate<'_>,
    ) -> Result<(), StoreError>;
}

impl CheckoutWriter for Writer<'_, '_> {
    fn reference(
        &mut self,
        checkout: &Checkout,
        files: &[FileReference],
    ) -> Result<(), StoreError> {
        Writer::reference(self, checkout, files)
    }

    fn holders(&self, file: &FileReference) -> Result<FxHashSet<CheckoutId>, StoreError> {
        Writer::holders(self, file)
    }

    fn put_raw(&mut self, table: Table, key: &[u8], bytes: &[u8]) -> Result<(), StoreError> {
        Writer::put_raw(self, table, key, bytes)
    }

    fn update_raw(
        &mut self,
        table: Table,
        key: &[u8],
        combine: RawUpdate<'_>,
    ) -> Result<(), StoreError> {
        Writer::update_raw(self, table, key, combine)
    }
}

impl CheckoutPort for CheckoutStore {
    fn checkout(&self) -> &Checkout {
        self.checkout()
    }
    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        self.identity_of(path, compilation)
    }
    fn reader(&self) -> Arc<dyn PersistedReader> {
        self.reader()
    }
    fn masks(&self, keys: &[Vec<u8>], tables: &[Table]) -> Vec<u16> {
        self.present_masks(keys, tables)
    }
    fn holds(&self, files: &[FileReference]) -> Result<bool, StoreError> {
        self.holds_all(self.checkout(), files)
    }
    fn transaction(
        &self,
        write: &mut dyn FnMut(&mut dyn CheckoutWriter) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        self.write(|writer| write(writer))
    }
}

impl<T: CheckoutPort + ?Sized> CheckoutPort for Arc<T> {
    fn checkout(&self) -> &Checkout {
        self.as_ref().checkout()
    }
    fn identity(&self, path: &str, compilation: Option<&CompilationId>) -> [u8; 16] {
        self.as_ref().identity(path, compilation)
    }
    fn reader(&self) -> Arc<dyn PersistedReader> {
        self.as_ref().reader()
    }
    fn masks(&self, keys: &[Vec<u8>], tables: &[Table]) -> Vec<u16> {
        self.as_ref().masks(keys, tables)
    }
    fn holds(&self, files: &[FileReference]) -> Result<bool, StoreError> {
        self.as_ref().holds(files)
    }
    fn transaction(
        &self,
        write: &mut dyn FnMut(&mut dyn CheckoutWriter) -> Result<(), StoreError>,
    ) -> Result<(), StoreError> {
        self.as_ref().transaction(write)
    }
}
