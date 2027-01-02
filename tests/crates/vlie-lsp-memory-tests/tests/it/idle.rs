// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which reclamation a quiet period and the resident memory call for.

use std::time::{Duration, Instant};

use vlie_core::MemoBudget;
use vlie_lsp_memory::Action::{self, Flush, Measure, Sweep};
use vlie_lsp_memory::{Idle, is_activity, oversized};

const MIB: u64 = 1 << 20;
const MOMENT: Duration = Duration::from_nanos(1);
const FLUSH_AFTER: Duration = Duration::from_secs(2);
const SWEEP_AFTER: Duration = Duration::from_secs(30);
const MEASURE_AFTER: Duration = Duration::from_secs(300);

/// A session whose client last acted at the returned instant.
fn quiet() -> (Idle, Instant) {
    let mut idle = Idle::default();
    let since = Instant::now();
    idle.active(since);
    (idle, since)
}

fn limited(memory_limit: usize) -> Idle {
    let mut idle = Idle::default();
    idle.configure(None, memory_limit, None);
    idle
}

/// SPC-0260: two seconds without an open document flush, thirty with one
/// sweep, and five minutes measure, each at its limit and not before.
#[test]
fn each_action_comes_due_at_its_limit() {
    for (open, done, elapsed, due) in [
        (false, None, Duration::ZERO, None),
        (false, None, FLUSH_AFTER - MOMENT, None),
        (false, None, FLUSH_AFTER, Some(Flush)),
        (false, None, FLUSH_AFTER + MOMENT, Some(Flush)),
        (true, None, FLUSH_AFTER, None),
        (true, None, SWEEP_AFTER - MOMENT, None),
        (true, None, SWEEP_AFTER, Some(Sweep)),
        (false, Some(Flush), SWEEP_AFTER, None),
        (false, Some(Flush), MEASURE_AFTER - MOMENT, None),
        (false, Some(Flush), MEASURE_AFTER, Some(Measure)),
        (true, Some(Sweep), MEASURE_AFTER - MOMENT, None),
        (true, Some(Sweep), MEASURE_AFTER, Some(Measure)),
    ] {
        let (mut idle, since) = quiet();
        if let Some(done) = done {
            idle.complete(done);
        }
        assert_eq!(
            idle.due(since + elapsed, open),
            due,
            "open: {open}, {done:?} ran, after {elapsed:?}"
        );
    }
}

/// A quiet period whose first free tick comes after five minutes still
/// flushes or sweeps before it measures, and then nothing is left to do.
#[test]
fn a_late_first_tick_runs_the_lower_tier_first() {
    for (open, lower) in [(false, Flush), (true, Sweep)] {
        let (mut idle, since) = quiet();
        let late = since + 2 * MEASURE_AFTER;
        for expected in [lower, Measure] {
            assert_eq!(idle.due(late, open), Some(expected), "open: {open}");
            idle.complete(expected);
        }
        assert_eq!(idle.due(late, open), None, "open: {open}");
    }
}

/// The last document can close within a quiet period, and the sweep that ran
/// while it was open doesn't stand for the flush.
#[test]
fn a_document_that_closes_after_the_sweep_leaves_the_flush_due() {
    let (mut idle, since) = quiet();
    idle.complete(Sweep);
    let now = since + SWEEP_AFTER;
    assert_eq!(idle.due(now, true), None);
    assert_eq!(idle.due(now, false), Some(Flush));
}

#[test]
fn activity_starts_a_new_quiet_period() {
    let (mut idle, since) = quiet();
    idle.complete(Flush);
    idle.complete(Measure);
    let again = since + MEASURE_AFTER;
    idle.active(again);
    assert_eq!(idle.due(again + FLUSH_AFTER - MOMENT, false), None);
    let mut due = Vec::new();
    while let Some(action) = idle.due(again + MEASURE_AFTER, false) {
        idle.complete(action);
        due.push(action);
    }
    assert_eq!(due, [Flush, Measure], "both run again");
}

/// A tick reads the clock before it waits for the writer, so the client can
/// act at a later instant than the tick's.
#[test]
fn a_tick_from_before_the_last_activity_runs_nothing() {
    let (mut idle, since) = quiet();
    idle.active(since + MEASURE_AFTER);
    assert_eq!(idle.due(since, false), None);
    assert_eq!(idle.due(since + FLUSH_AFTER, false), None);
}

/// REQ-4014: every 64th edit sweeps and leaves one allocator purge due.
#[test]
fn every_sixty_fourth_edit_sweeps_and_asks_for_a_purge() {
    let mut idle = Idle::default();
    for edit in 1..=200 {
        let sweeps = idle.edited();
        assert_eq!(sweeps, [64, 128, 192].contains(&edit), "edit {edit}");
        assert_eq!(idle.take_purge(), sweeps, "edit {edit}");
        assert!(!idle.take_purge(), "one purge for one sweep");
    }
}

/// A tick that comes late finds one purge for all the edits since.
#[test]
fn a_purge_stays_due_until_it_is_taken() {
    let mut idle = Idle::default();
    let sweeps = (0..130).filter(|_| idle.edited()).count();
    assert_eq!(sweeps, 2);
    idle.active(Instant::now());
    idle.complete(Action::Flush);
    assert!(idle.take_purge());
    assert!(!idle.take_purge());
}

/// Edits are counted across the quiet periods between them.
#[test]
fn activity_does_not_restart_the_edit_count() {
    let mut idle = Idle::default();
    for _ in 0..63 {
        assert!(!idle.edited());
    }
    idle.active(Instant::now());
    assert!(idle.edited());
}

/// SPC-0260: what the client sends without a person waiting on an answer
/// leaves the quiet period running.
#[test]
fn background_messages_are_no_activity() {
    for (method, active) in [
        ("$/cancelRequest", false),
        ("$/setTrace", false),
        ("$/progress", false),
        ("window/workDoneProgress/cancel", false),
        ("workspace/didChangeWatchedFiles", false),
        ("textDocument/hover", true),
        ("textDocument/didChange", true),
        ("textDocument/didClose", true),
        ("window/workDoneProgress/create", true),
        ("workspace/diagnostic", true),
        ("workspace/didChangeConfiguration", true),
        ("workspace/didChangeWorkspaceFolders", true),
        ("vlie/command", true),
    ] {
        assert_eq!(is_activity(method), active, "{method}");
    }
}

/// SPC-0260: more than 250,000 structs or more than 100,000 memos.
#[test]
fn a_database_is_oversized_past_either_ceiling() {
    for (structs, memos, expected) in [
        (0, 0, false),
        (250_000, 100_000, false),
        (250_001, 0, true),
        (0, 100_001, true),
        (250_001, 100_001, true),
    ] {
        assert_eq!(oversized(structs, memos), expected, "{structs}, {memos}");
    }
}

#[test]
fn a_configuration_sets_the_budget_the_limit_and_the_diet_cap() {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let restore = |scale| MemoBudget::Restore { threads, scale };
    let mut idle = Idle::default();
    assert_eq!(idle.memo_budget(), restore(1));
    assert_eq!(idle.limit_bytes(), Some(1_999_634_432), "1907 MiB");
    assert_eq!(idle.diet_trees(), None);
    idle.configure(Some(3), 2, Some(5));
    assert_eq!(idle.memo_budget(), restore(3));
    assert_eq!(idle.limit_bytes(), Some(2_097_152));
    assert_eq!(idle.diet_trees(), Some(5));
    // A setting that was removed from the file is the default again.
    idle.configure(None, 0, None);
    assert_eq!(idle.memo_budget(), restore(1));
    assert_eq!(idle.limit_bytes(), None);
    assert_eq!(idle.diet_trees(), None);
}

/// A limit too large to count in bytes is one no process reaches.
#[test]
fn a_huge_limit_does_not_wrap() {
    let mut idle = limited(usize::MAX);
    assert_eq!(idle.limit_bytes(), Some(u64::MAX));
    assert!(!idle.memory_pressure(u64::MAX));
    idle.rebuilt(Some(u64::MAX));
    assert!(!idle.memory_pressure(u64::MAX));
}

#[test]
fn memory_past_the_limit_calls_for_a_rebuild() {
    for (limit, rss, pressure) in [
        (0, u64::MAX, false),
        (100, 0, false),
        (100, 100 * MIB, false),
        (100, 100 * MIB + 1, true),
        (1, MIB, false),
        (1, MIB + 1, true),
    ] {
        assert_eq!(
            limited(limit).memory_pressure(rss),
            pressure,
            "{rss} bytes under {limit} MiB"
        );
    }
}

/// REQ-9897: the budget is 2 GB, which the default limit acts before.
#[test]
fn the_default_limit_acts_before_the_server_memory_budget() {
    let mut idle = Idle::default();
    assert!(!idle.memory_pressure(1907 * MIB));
    assert!(idle.memory_pressure(1_999_999_999));
}

/// A rebuild that left the server over its limit isn't repeated until an
/// eighth of the limit has grown on top, here 12.5 MiB.
#[test]
fn a_rebuild_that_cannot_reach_the_limit_waits_for_growth() {
    let mut idle = limited(100);
    assert!(idle.memory_pressure(120 * MIB));
    idle.rebuilt(Some(110 * MIB));
    idle.active(Instant::now());
    let due = 110 * MIB + 100 * MIB / 8;
    assert!(!idle.memory_pressure(110 * MIB));
    assert!(!idle.memory_pressure(due - 1), "also in a later period");
    assert!(idle.memory_pressure(due));
}

#[test]
fn a_rebuild_that_reached_the_limit_holds_nothing_back() {
    for left in [Some(80 * MIB), Some(100 * MIB), None] {
        let mut idle = limited(100);
        idle.rebuilt(Some(200 * MIB));
        assert!(!idle.memory_pressure(101 * MIB));
        idle.rebuilt(left);
        assert!(idle.memory_pressure(101 * MIB), "{left:?} left");
    }
}

/// Memory that fell under the limit by itself ends the wait for growth.
#[test]
fn a_reading_at_the_limit_ends_the_wait_for_growth() {
    for (reading, pressure) in [(100 * MIB, true), (100 * MIB + 1, false)] {
        let mut idle = limited(100);
        idle.rebuilt(Some(120 * MIB));
        assert!(!idle.memory_pressure(reading));
        assert_eq!(idle.memory_pressure(101 * MIB), pressure, "{reading}");
    }
}

#[test]
fn a_new_limit_forgets_the_last_rebuild_and_the_same_limit_keeps_it() {
    let mut idle = limited(100);
    idle.rebuilt(Some(120 * MIB));
    idle.configure(Some(2), 100, Some(7));
    assert!(!idle.memory_pressure(121 * MIB), "the same limit");
    idle.configure(Some(2), 99, Some(7));
    assert!(idle.memory_pressure(121 * MIB), "a new limit");
}

/// With the limit off, a rebuild past a ceiling leaves no mark that a later
/// limit would read.
#[test]
fn a_rebuild_without_a_limit_leaves_no_wait_for_growth() {
    let mut idle = limited(0);
    idle.rebuilt(Some(120 * MIB));
    idle.configure(None, 100, None);
    assert!(idle.memory_pressure(101 * MIB));
}
