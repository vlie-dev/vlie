// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cancellation markers for temporary semantic write turns.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Why a script took a write turn that left every input as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnCause {
    /// The semantic gate of a script's edits.
    Gate,
    /// A read of the edits a script has staged.
    StagedRead,
}

impl TurnCause {
    /// The turn as an error names it.
    pub fn describe(self) -> &'static str {
        match self {
            Self::Gate => "semantic gate",
            Self::StagedRead => "staged read",
        }
    }
}

/// The gate turns a workspace has had, and the [`GateMark`] of the snapshots
/// it hands out now.
#[derive(Default)]
pub struct GateTurns {
    count: u64,
    mark: GateMark,
}

impl GateTurns {
    /// A turn starts. Call it before the turn's first write, so work that
    /// write cancels finds its cause.
    pub fn begin(&mut self, cause: TurnCause) {
        self.count += 1;
        let settled = match cause {
            TurnCause::Gate => GATE,
            TurnCause::StagedRead => STAGED_READ,
        };
        std::mem::take(&mut self.mark)
            .0
            .store(settled, Ordering::Release);
    }

    /// A write other than a gate's cancels the snapshots handed out so far,
    /// so no later gate is what cancelled them.
    pub fn before_write(&mut self) {
        self.mark = GateMark::default();
    }

    pub fn count(&self) -> u64 {
        self.count
    }

    /// The mark of a snapshot taken in this turn of the writer.
    pub fn mark(&self) -> GateMark {
        self.mark.clone()
    }
}

const GATE: u8 = 1;
const STAGED_READ: u8 = 2;

/// Tells the work that reads a snapshot whether a gate or a staged read
/// cancelled it.
///
/// The snapshots taken between two writes share one mark. The write that
/// cancels them settles it, so what comes later doesn't change the answer.
/// Take it in the turn that takes the snapshot: a gate can start right after.
#[derive(Clone, Debug, Default)]
pub struct GateMark(Arc<AtomicU8>);

impl GateMark {
    /// The turn that cancelled the snapshot, if one did.
    pub fn cause(&self) -> Option<TurnCause> {
        match self.0.load(Ordering::Acquire) {
            GATE => Some(TurnCause::Gate),
            STAGED_READ => Some(TurnCause::StagedRead),
            _ => None,
        }
    }
}
