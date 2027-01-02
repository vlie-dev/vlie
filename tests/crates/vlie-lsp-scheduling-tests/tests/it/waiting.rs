// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;

use vlie_lsp_scheduling::waiting::Waiting;

/// Entries come out in the order they went in, so runs that waited for one
/// scan take their turns in the order they asked.
#[test]
fn entries_leave_in_the_order_they_came() {
    let mut waiting = Waiting::new(2);
    for entry in 0..10 {
        waiting.push(entry, |_| true);
    }
    assert_eq!(waiting.take(), (0..10).collect::<Vec<_>>());
    assert!(waiting.take().is_empty(), "each entry leaves once");
}

/// A purge drops only the given-up entries and keeps the order of the rest.
#[test]
fn a_purge_keeps_every_wanted_entry_in_order() {
    let mut waiting = Waiting::new(4);
    for entry in 0..4 {
        waiting.push(entry, |_| true);
    }
    waiting.push(4, |entry| entry % 2 == 1);
    assert_eq!(waiting.take(), [1, 3, 4]);
}

/// The list looks for given-up entries at its floor and not one entry
/// before.
#[test]
fn no_purge_runs_below_the_floor() {
    for (held, purged) in [(3, false), (4, true)] {
        let mut waiting = Waiting::new(4);
        for entry in 0..held {
            waiting.push(entry, |_| panic!("{held}: an early look at {entry}"));
        }
        let asked = Cell::new(false);
        waiting.push(held, |_| {
            asked.set(true);
            true
        });
        assert_eq!(asked.get(), purged, "{held} entries held");
    }
}

/// REQ-8796: a burst of live entries is looked at a constant number of
/// times each: 256 entries meet purges at 16, 32, 64 and 128, which look at
/// 240 in all. Looking at each push would take 32,640.
#[test]
fn a_burst_looks_at_each_entry_a_constant_number_of_times() {
    let looks = Cell::new(0);
    let mut waiting = Waiting::new(16);
    for entry in 0..256 {
        waiting.push(entry, |_| {
            looks.set(looks.get() + 1);
            true
        });
    }
    assert_eq!(looks.get(), 16 + 32 + 64 + 128);
}

/// Entries given up one after the other never pile up past the floor.
#[test]
fn given_up_entries_never_pile_up() {
    let mut waiting = Waiting::new(8);
    for entry in 0..1000 {
        waiting.push(entry, |_| false);
    }
    let left = waiting.take();
    assert!(left.len() <= 8, "{} entries left", left.len());
    assert_eq!(left.last(), Some(&999));
}

/// What a purge kept sets when the next one runs: after six entries stay,
/// the list may reach twelve before it is looked at.
#[test]
fn the_next_purge_waits_until_the_kept_entries_double() {
    let mut waiting = Waiting::new(4);
    for entry in 0..8 {
        waiting.push(entry, |_| true);
    }
    // Eight entries: the purge keeps six, and the seventh comes behind.
    waiting.push(8, |entry| *entry >= 2);
    for entry in 9..14 {
        waiting.push(entry, |_| panic!("a look before twelve at {entry}"));
    }
    let asked = Cell::new(0);
    waiting.push(14, |_| {
        asked.set(asked.get() + 1);
        true
    });
    assert_eq!(asked.get(), 12);
}

/// A burst's allocation goes back once its entries are given up.
#[test]
fn a_purge_gives_back_a_large_allocation_it_leaves_empty() {
    let mut waiting = Waiting::new(16);
    for entry in 0..256 {
        waiting.push(entry, |_| true);
    }
    waiting.push(256, |_| false);
    let left = waiting.take();
    assert_eq!(left, [256]);
    assert!(left.capacity() <= 64, "capacity {}", left.capacity());
}

/// The allocation stays when enough of it is in use, and a small one stays
/// whatever is left in it, so sequential entries don't allocate again.
#[test]
fn a_purge_keeps_an_allocation_that_is_small_or_in_use() {
    let mut waiting = Waiting::new(16);
    for entry in 0..256 {
        waiting.push(entry, |_| true);
    }
    waiting.push(256, |entry| *entry < 64);
    let used = waiting.take();
    assert_eq!(used.len(), 65);
    assert!(used.capacity() >= 256, "capacity {}", used.capacity());

    let mut waiting = Waiting::new(16);
    for entry in 0..16 {
        waiting.push(entry, |_| true);
    }
    waiting.push(16, |_| false);
    let small = waiting.take();
    assert_eq!(small, [16]);
    assert!(small.capacity() >= 16, "capacity {}", small.capacity());
}

/// Taking the entries starts the list over: the next purge runs at the
/// floor again, not at twice what an earlier burst kept.
#[test]
fn taking_the_entries_restores_the_floor() {
    let mut waiting = Waiting::new(4);
    for entry in 0..64 {
        waiting.push(entry, |_| true);
    }
    assert_eq!(waiting.take().len(), 64);
    for entry in 0..4 {
        waiting.push(entry, |_| panic!("an early look at {entry}"));
    }
    waiting.push(4, |_| false);
    assert_eq!(waiting.take(), [4]);
}
