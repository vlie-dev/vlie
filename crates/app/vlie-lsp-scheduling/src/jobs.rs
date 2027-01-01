// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background job generations.

/// Each kind of background job's latest generation, so the main loop drops
/// a result a later job of the same kind superseded (REQ-9923).
#[derive(Default)]
pub struct Jobs {
    generations: rustc_hash::FxHashMap<&'static str, u64>,
}

impl Jobs {
    /// Start a new generation of a job kind.
    pub fn start(&mut self, kind: &'static str) -> u64 {
        let generation = self.generations.entry(kind).or_default();
        *generation += 1;
        *generation
    }

    /// Whether the generation still owns the job result.
    pub fn is_latest(&self, kind: &'static str, generation: u64) -> bool {
        self.generations.get(kind) == Some(&generation)
    }

    /// How many jobs of `kind` have started.
    #[cfg(any(test, feature = "test-utils"))]
    pub fn started(&self, kind: &'static str) -> u64 {
        self.generations.get(kind).copied().unwrap_or_default()
    }
}

