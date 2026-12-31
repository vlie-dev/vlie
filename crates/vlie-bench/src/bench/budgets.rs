// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Requirements-backed thresholds for the LSP benchmarks and nightly gate.

use super::record::Bound;

/// One row of the budget table. Latencies are milliseconds; growth is percent.
#[derive(Copy, Clone)]
pub(super) enum Budget {
    Syntax,
    Semantics,
    WarmHover,
    Typing,
    PrivateReferences,
    PackageReferences,
    PublicReferences,
    ColdPublicReferences,
    SemanticTokens,
    ColdFullTokens,
    CachedDeltaTokens,
    Hover,
    Formatting,
    ColdStart,
    Keystroke,
    MemoryGrowth,
}

impl Budget {
    /// Requirement threshold in the unit of its table row.
    pub(super) const fn limit(self) -> u64 {
        match self {
            Self::Syntax => 20,                 // REQ-9881
            Self::Semantics => 50,              // REQ-9882
            Self::WarmHover => 50,              // REQ-1478
            Self::Typing => 50,                 // REQ-1345, REQ-1366
            Self::PrivateReferences => 20,      // REQ-3900
            Self::PackageReferences => 50,      // REQ-1339
            Self::PublicReferences => 200,      // REQ-1340
            Self::ColdPublicReferences => 5000, // REQ-1338
            Self::ColdFullTokens => 30,         // REQ-1380
            Self::CachedDeltaTokens => 5,       // REQ-1381
            Self::SemanticTokens => 20,         // REQ-8385
            Self::Formatting => 100,            // REQ-3902
            Self::Hover => 100,                 // REQ-1365
            Self::ColdStart => 1000,            // REQ-9894
            Self::Keystroke => 5,               // REQ-9883
            Self::MemoryGrowth => 10,           // REQ-4014
        }
    }

    /// A latency threshold in seconds, the benchmark's record unit.
    pub(super) const fn seconds(self) -> f64 {
        self.limit() as f64 / 1000.0
    }

    /// The threshold in the unit a record keeps the figure in, with whether
    /// the requirement lets the figure reach it.
    pub(super) const fn bound(self) -> Bound {
        match self {
            Self::MemoryGrowth => Bound::at_most(self.limit() as f64),
            Self::Syntax
            | Self::Semantics
            | Self::Typing
            | Self::ColdFullTokens
            | Self::CachedDeltaTokens
            | Self::Hover
            | Self::ColdStart
            | Self::Keystroke => Bound::at_most(self.seconds()),
            Self::WarmHover
            | Self::PrivateReferences
            | Self::PackageReferences
            | Self::PublicReferences
            | Self::ColdPublicReferences
            | Self::SemanticTokens
            | Self::Formatting => Bound::below(self.seconds()),
        }
    }
}
