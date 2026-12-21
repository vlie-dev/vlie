// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic counts of each analysis phase's work, and one execution
//! counter per diagnostic descriptor (ADR-0406).
//!
//! A count has no noise, so CI compares project totals exactly against an
//! expect file, the way a gold file is compared, and a cost lands in review the
//! day it is added. Totals repeat between runs while per-file attribution
//! doesn't: Salsa bills memoized work to whichever file reaches it first, and on
//! a thread pool that file changes from run to run. So every reader takes a
//! snapshot of the whole process, never a window around one file.
//!
//! Each layer crate declares its own counters with [`crate::work_counters!`], tagged
//! with the [`AnalysisPhase`] they belong to; `vlie-analysis` gathers them into
//! one report. A counter is a relaxed atomic add, so it costs the same with or
//! without a reader and never feeds back into a query's result.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::DiagnosticKind;

/// A monotonically increasing count of work done.
///
/// Relaxed ordering: a count publishes no other memory, and a reader only
/// needs the total once the work it counts has finished.
pub struct Counter(AtomicU64);

impl Counter {
    /// A counter at zero.
    pub const fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Count one unit of work.
    #[inline]
    pub fn incr(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// Count `n` units of work.
    #[inline]
    pub fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    /// The count so far.
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for Counter {
    fn default() -> Self {
        Self::new()
    }
}

/// The eight analysis phases `vlie check` reports (REQ-3912).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AnalysisPhase {
    /// Turning source text into tokens.
    Lexing,
    /// Building the concrete syntax tree.
    Parsing,
    /// Collecting each file's declarations and lowering bodies to HIR.
    ItemTree,
    /// Resolving imports and names.
    Resolution,
    /// Inferring each body's types.
    Inference,
    /// Building control flow and running the flow passes.
    Flow,
    /// Running the syntax and semantic validators' checks.
    SemanticChecks,
    /// Merging, filtering and sorting each file's diagnostics.
    Collection,
}

impl AnalysisPhase {
    /// Every phase, in pipeline order.
    pub const ALL: [AnalysisPhase; 8] = [
        AnalysisPhase::Lexing,
        AnalysisPhase::Parsing,
        AnalysisPhase::ItemTree,
        AnalysisPhase::Resolution,
        AnalysisPhase::Inference,
        AnalysisPhase::Flow,
        AnalysisPhase::SemanticChecks,
        AnalysisPhase::Collection,
    ];

    /// The phase's position in [`Self::ALL`].
    pub fn index(self) -> usize {
        self as usize
    }

    /// The phase's name in reports, one word so a report line splits on
    /// whitespace.
    pub fn name(self) -> &'static str {
        match self {
            AnalysisPhase::Lexing => "lexing",
            AnalysisPhase::Parsing => "parsing",
            AnalysisPhase::ItemTree => "item-tree",
            AnalysisPhase::Resolution => "resolution",
            AnalysisPhase::Inference => "inference",
            AnalysisPhase::Flow => "flow",
            AnalysisPhase::SemanticChecks => "semantic-checks",
            AnalysisPhase::Collection => "collection",
        }
    }

    /// The phase named `name`, as [`Self::name`] spells it.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|phase| phase.name() == name)
    }
}

/// One named count of a phase's work, read from a [`Counter`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct WorkCount {
    /// The phase the work belongs to.
    pub phase: AnalysisPhase,
    /// The counter's name, unique within the workspace.
    pub name: &'static str,
    /// The count when the snapshot was taken.
    pub value: u64,
}

/// The work done between two snapshots taken from the same counters.
///
/// Counts only grow, so the difference is what ran in between; saturating
/// because a counter missing from `before` counts from zero.
pub fn delta(before: &[WorkCount], after: &[WorkCount]) -> Vec<WorkCount> {
    after
        .iter()
        .map(|a| {
            let base = before
                .iter()
                .find(|b| b.name == a.name)
                .map_or(0, |b| b.value);
            WorkCount {
                value: a.value.saturating_sub(base),
                ..*a
            }
        })
        .collect()
}

/// Declares a crate's work counters and its `snapshot()` reader.
///
/// Each entry is `SLOT (Phase) => "name", "doc";`, and expands to a
/// `pub(crate) static SLOT: Counter`. `snapshot()` returns every counter in
/// declaration order, tagged with its phase.
#[macro_export]
macro_rules! work_counters {
    ($($slot:ident ($phase:ident) => $name:literal, $doc:literal;)+) => {
        $(
            #[doc = $doc]
            pub(crate) static $slot: $crate::counters::Counter = $crate::counters::Counter::new();
        )+

        /// Every counter this crate declares, with its current value.
        pub fn snapshot() -> ::std::vec::Vec<$crate::counters::WorkCount> {
            ::std::vec![$(
                $crate::counters::WorkCount {
                    phase: $crate::counters::AnalysisPhase::$phase,
                    name: $name,
                    value: $slot.get(),
                },
            )+]
        }
    };
}

/// One execution counter per diagnostic descriptor, indexed by the kind's
/// position in [`DiagnosticKind::ALL`].
static CHECK_EXECUTIONS: [AtomicU64; DiagnosticKind::ALL.len()] =
    [const { AtomicU64::new(0) }; DiagnosticKind::ALL.len()];

/// Count one execution of the check that reports `kind`, on one construct of
/// the kind it inspects (REQ-3916).
///
/// The stage that runs the check raises this after asking whether
/// configuration lets the check run, so a check that is off counts zero
/// (REQ-3915).
#[inline]
pub fn record_check(kind: DiagnosticKind) {
    CHECK_EXECUTIONS[kind as usize].fetch_add(1, Ordering::Relaxed);
}

/// Count `count` executions of the check that reports `kind` at once, for a
/// stage that tallies a walk locally and adds the total when it ends.
#[inline]
pub fn record_checks(kind: DiagnosticKind, count: u64) {
    if count > 0 {
        CHECK_EXECUTIONS[kind as usize].fetch_add(count, Ordering::Relaxed);
    }
}

/// Count `constructs` executions of every check in `codes`, for a stage whose
/// checks all inspect the same constructs: tokens for a lexer, parse events
/// for a parser, bodies for inference and flow (REQ-3916). A configurable code
/// is left out, because its check raises its own counter after configuration
/// lets it run, so a check that is off counts zero (REQ-3915).
pub fn record_stage(codes: &[DiagnosticKind], constructs: u64) {
    for &kind in codes {
        if !kind.configurable() {
            record_checks(kind, constructs);
        }
    }
}

/// How many times the check that reports `kind` has run.
pub fn check_executions(kind: DiagnosticKind) -> u64 {
    CHECK_EXECUTIONS[kind as usize].load(Ordering::Relaxed)
}

/// Every descriptor whose check has run, with its execution count, in
/// descriptor order.
pub fn check_counts() -> Vec<(DiagnosticKind, u64)> {
    DiagnosticKind::ALL
        .iter()
        .map(|&kind| (kind, check_executions(kind)))
        .filter(|&(_, count)| count > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `record_check` indexes by discriminant, which is only sound while the
    /// enum and `ALL` list the kinds in the same order.
    #[test]
    fn every_kind_indexes_its_own_slot() {
        for (index, &kind) in DiagnosticKind::ALL.iter().enumerate() {
            assert_eq!(kind as usize, index, "{} is out of order", kind.name());
        }
    }

    #[test]
    fn phase_names_round_trip() {
        for phase in AnalysisPhase::ALL {
            assert_eq!(AnalysisPhase::from_name(phase.name()), Some(phase));
            assert_eq!(AnalysisPhase::ALL[phase.index()], phase);
        }
    }

    #[test]
    fn delta_subtracts_by_name() {
        let count = |name, value| WorkCount {
            phase: AnalysisPhase::Parsing,
            name,
            value,
        };
        let before = [count("a", 3), count("b", 1)];
        let after = [count("a", 5), count("b", 1), count("c", 2)];

        let values: Vec<u64> = delta(&before, &after).iter().map(|c| c.value).collect();

        assert_eq!(values, [2, 0, 2]);
    }
}
