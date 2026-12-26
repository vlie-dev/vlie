// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What bounds one run.

use std::time::Duration;

use vlie_common::config_defaults;

/// The longest result, in characters. A larger one would flood the context
/// of the agent that asked for it.
pub const MAX_RESULT_CHARS: usize = 60_000;

/// The longest log a run keeps, in bytes. `print` past it is dropped.
pub(crate) const MAX_LOG_BYTES: usize = 1024 * 1024;

/// What a host call costs before its items: one native call ticks once
/// however much work it does, so the host charges for it.
pub(crate) const CALL_TICKS: u64 = 100;

/// What rebuilding a per-call staged overlay snapshot costs against the tick
/// budget. Re-snapshotting re-analyzes touched files and their dependents, so
/// charging 100 times a plain host call stops a stage-and-read loop cleanly
/// within the default 10,000,000-tick budget while leaving room for ordinary
/// multi-step scripts.
pub(crate) const RESNAPSHOT_TICKS: u64 = 10_000;

/// What one read of staged state costs on top of its host call. In a daemon
/// or a language server it takes a write turn of the workspace. Every host
/// charges it, so a script costs the same with and without a daemon.
pub(crate) const STAGED_READ_TICKS: u64 = 1_000;

/// The bounds of one run.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The most ticks, host charges included.
    pub ticks: u64,
    /// The most bytes the evaluator's heap may allocate.
    pub heap_bytes: usize,
    /// The most wall-clock time.
    pub deadline: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            ticks: config_defaults::SCRIPT_TICKS,
            heap_bytes: heap_bytes(config_defaults::SCRIPT_HEAP_MIB),
            deadline: Duration::from_secs(config_defaults::SCRIPT_DEADLINE_SECONDS),
        }
    }
}

impl Limits {
    /// The limits a `[starlark]` table sets, each missing one at its default.
    pub fn configured(
        ticks: Option<u64>,
        heap_mib: Option<u64>,
        deadline_seconds: Option<u64>,
    ) -> Limits {
        let default = Limits::default();
        Limits {
            ticks: ticks.unwrap_or(default.ticks),
            heap_bytes: heap_mib.map_or(default.heap_bytes, heap_bytes),
            deadline: deadline_seconds.map_or(default.deadline, Duration::from_secs),
        }
    }
}

fn heap_bytes(mib: u64) -> usize {
    usize::try_from(mib.saturating_mul(1024 * 1024)).unwrap_or(usize::MAX)
}
