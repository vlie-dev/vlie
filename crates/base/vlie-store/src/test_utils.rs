// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Fault injection and observations for storage contract tests.

use std::sync::atomic::Ordering;

use heed::RoTxn;

use crate::{Db, Store, StoreError, Table};

pub use crate::lease::{PublisherRegistry, encode_seq_record, is_publisher_lease_file};
pub use crate::reclaim::{META_RECLAIMED, META_RECLAIMING};
pub use crate::references::{
    META_CHECKOUT, META_REFERENCE, META_TOUCH, checkout_key, millis, now, time,
};

impl Store {
    /// Set a table's version without running version-retention maintenance.
    pub fn test_select_version(&self, table: Table, version: u32) {
        self.versions[table.index()].store(version, Ordering::Relaxed);
    }

    /// Raw metadata database for corruption and recovery fixtures.
    pub fn test_meta(&self) -> Db<'_> {
        self.meta()
    }

    /// Check a timestamp through the guarded metadata reader.
    pub fn test_meta_u64(&self, txn: &RoTxn<'_>, key: &[u8]) -> Result<Option<u64>, StoreError> {
        self.db_get_u64_le(self.meta(), txn, key)
    }

    /// Count records through the guarded prefix cursor.
    pub fn test_meta_count(&self, txn: &RoTxn<'_>, prefix: &[u8]) -> Result<usize, StoreError> {
        let mut iter = self.prefix_cursor(self.meta(), txn, prefix)?;
        let mut count = 0;
        while self.step_prefix(&mut iter)?.is_some() {
            count += 1;
        }
        Ok(count)
    }

    /// Test the guarded metadata lookup.
    pub fn test_meta_exists(&self, txn: &RoTxn<'_>, key: &[u8]) -> Result<bool, StoreError> {
        self.db_get_exists(self.meta(), txn, key)
    }

    /// Test the guarded table lookup.
    pub fn test_table_exists(
        &self,
        txn: &RoTxn<'_>,
        table: Table,
        key: &[u8],
    ) -> Result<bool, StoreError> {
        self.db_get_exists(self.tables()[table.index()], txn, key)
    }

    /// Test the guarded extent check.
    pub fn test_check_extent(&self) -> Result<(), StoreError> {
        self.check_extent()
    }

    /// Open a guarded metadata cursor and drop it before returning.
    pub fn test_open_meta_cursor(&self, txn: &RoTxn<'_>, prefix: &[u8]) -> Result<(), StoreError> {
        self.prefix_cursor(self.meta(), txn, prefix).map(drop)
    }

    /// Open a guarded table cursor and drop it before returning.
    pub fn test_open_table_cursor(&self, txn: &RoTxn<'_>, table: Table) -> Result<(), StoreError> {
        self.key_range_cursor(self.tables()[table.index()], txn, None)
            .map(drop)
    }
}
