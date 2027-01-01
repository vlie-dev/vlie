// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! LMDB-backed [`CostLedger`](vlie_analysis::CostLedger) adapter keeping measured file and body analysis
//! costs in the workspace store outside `vlie-analysis`.

use std::sync::Arc;
use std::time::Duration;

use vlie_analysis::{COST_FORMAT_VERSION, CostKey, CostLedger};
use vlie_store::{Store, StoreError, Table};

/// A [`CostLedger`] persisted in the workspace store's cost table.
pub struct StoreCosts {
    store: Arc<Store>,
}

impl StoreCosts {
    /// Opens the ledger of `store`, declaring the expected cost table format version.
    ///
    /// # Errors
    ///
    /// Returns an error when the store cannot declare the table version.
    pub fn new(store: Arc<Store>) -> Result<Self, StoreError> {
        store.use_table_version(Table::BodyCost, COST_FORMAT_VERSION)?;
        Ok(Self { store })
    }
}

impl CostLedger for StoreCosts {
    fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>> {
        let keys: Vec<[u8; 17]> = keys.iter().map(CostKey::to_bytes).collect();
        self.store
            .get_each_with(Table::BodyCost, &keys, |bytes| {
                let nanos = u64::from_le_bytes(bytes.try_into().ok()?);
                Some(Duration::from_nanos(nanos))
            })
            .into_iter()
            .map(Option::flatten)
            .collect()
    }

    fn record(&self, measured: &[(CostKey, Duration)]) {
        if measured.is_empty() {
            return;
        }
        let written = self.store.write(|writer| {
            for (key, cost) in measured {
                let nanos = u64::try_from(cost.as_nanos()).unwrap_or(u64::MAX);
                writer.put_raw(Table::BodyCost, &key.to_bytes(), &nanos.to_le_bytes())?;
            }
            Ok(())
        });
        match written {
            Ok(()) => {}
            Err(e @ StoreError::ReadOnly { .. }) => {
                tracing::debug!("measured costs not recorded: {e}");
            }
            Err(e) => tracing::warn!("could not record measured costs: {e}"),
        }
    }
}
