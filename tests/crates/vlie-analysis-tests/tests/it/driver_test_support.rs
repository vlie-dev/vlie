// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;
use vlie_analysis::driver::{CostKey, CostLedger};

/// A ledger that keeps its costs in memory, for tests that look at what a
/// batch recalls and records.
#[derive(Default)]
pub(super) struct MemoryCosts(
    pub(super) parking_lot::Mutex<rustc_hash::FxHashMap<CostKey, Duration>>,
);

impl CostLedger for MemoryCosts {
    fn recall(&self, keys: &[CostKey]) -> Vec<Option<Duration>> {
        let costs = self.0.lock();
        keys.iter().map(|key| costs.get(key).copied()).collect()
    }

    fn record(&self, measured: &[(CostKey, Duration)]) {
        self.0.lock().extend(measured.iter().copied());
    }
}

