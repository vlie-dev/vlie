// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;
use std::time::{Duration, Instant};
use vlie_vfs::{ChangeKind, Debouncer, RawFileEvent, coalesce};

fn event(name: &str, kind: ChangeKind) -> RawFileEvent {
    RawFileEvent {
        path: PathBuf::from(name),
        kind,
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[test]
fn default_matches_with_defaults_and_exposes_accessors() {
    let debouncer = Debouncer::default();
    assert_eq!(debouncer, Debouncer::with_defaults());
    assert_eq!(debouncer.window(), ms(50));
    assert_eq!(debouncer.bulk_threshold(), 50);
    assert_eq!(debouncer.bulk_window(), ms(500));
    assert_eq!(debouncer.max_deadline(), Duration::from_secs(2));
}

/// An empty batch has no deadline and is never due.
#[test]
fn an_empty_batch_never_closes() {
    let batch = Debouncer::with_defaults().batch();
    assert!(batch.is_empty());
    assert_eq!(batch.deadline(), None);
    assert!(!batch.is_due(Instant::now() + Duration::from_secs(3600)));
}

/// REQ-8256: below the bulk threshold, the batch closes one window after
/// its first event, however many events follow.
#[test]
fn a_batch_closes_one_window_after_its_first_event() {
    let t0 = Instant::now();
    let mut batch = Debouncer::new(ms(30), 10, ms(300), ms(1000)).batch();
    batch.push(event("a.java", ChangeKind::Modified), t0);
    batch.push(event("b.java", ChangeKind::Modified), t0 + ms(20));
    assert_eq!(batch.deadline(), Some(t0 + ms(30)));
    assert!(!batch.is_due(t0 + ms(29)));
    assert!(batch.is_due(t0 + ms(30)));
    assert_eq!(batch.take().len(), 2);
    assert!(batch.is_empty());
    assert_eq!(batch.deadline(), None);
}

/// REQ-8256: reaching the bulk threshold moves the soft deadline to the
/// bulk window past the event that reached it.
#[test]
fn the_bulk_threshold_extends_the_window() {
    let t0 = Instant::now();
    let mut batch = Debouncer::new(ms(30), 3, ms(300), ms(1000)).batch();
    batch.push(event("a.java", ChangeKind::Modified), t0);
    batch.push(event("b.java", ChangeKind::Modified), t0 + ms(5));
    assert_eq!(batch.deadline(), Some(t0 + ms(30)));
    batch.push(event("c.java", ChangeKind::Modified), t0 + ms(10));
    assert_eq!(batch.deadline(), Some(t0 + ms(310)));
    assert!(!batch.is_due(t0 + ms(90)));
    batch.push(event("d.java", ChangeKind::Modified), t0 + ms(90));
    assert_eq!(batch.take().len(), 4);
}

/// REQ-8256: the hard deadline caps a bulk window that would run past it.
#[test]
fn the_hard_deadline_caps_the_bulk_window() {
    let t0 = Instant::now();
    let mut batch = Debouncer::new(ms(20), 2, Duration::from_secs(5), ms(100)).batch();
    batch.push(event("a.java", ChangeKind::Modified), t0);
    batch.push(event("b.java", ChangeKind::Modified), t0 + ms(15));
    assert_eq!(batch.deadline(), Some(t0 + ms(100)));
    assert!(batch.is_due(t0 + ms(100)));
}

/// REQ-8256: windows too long to add to an instant never close, and
/// pushing an event under them doesn't panic.
#[test]
fn windows_too_long_to_add_never_close() {
    let t0 = Instant::now();
    let mut never = Debouncer::new(Duration::MAX, 1, Duration::MAX, Duration::MAX).batch();
    never.push(event("a.java", ChangeKind::Modified), t0);
    never.push(event("b.java", ChangeKind::Modified), t0);
    assert_eq!(never.deadline(), None);
    assert!(!never.is_due(t0 + Duration::from_secs(3600)));
    assert!(!never.is_empty());

    // A finite hard deadline still closes a batch whose soft window is
    // endless, and the reverse.
    let mut capped = Debouncer::new(Duration::MAX, 0, Duration::MAX, ms(100)).batch();
    capped.push(event("a.java", ChangeKind::Modified), t0);
    assert_eq!(capped.deadline(), Some(t0 + ms(100)));
    let mut soft = Debouncer::new(ms(10), 0, ms(10), Duration::MAX).batch();
    soft.push(event("a.java", ChangeKind::Modified), t0);
    assert_eq!(soft.deadline(), Some(t0 + ms(10)));
}

/// The coalescing rule keeps one event per path in first-arrival order,
/// keeps `Created` ahead of a following `Modified`, and lets any other
/// later kind win.
#[test]
fn coalesce_keeps_one_event_per_path() {
    let events = coalesce(vec![
        event("/w/A.java", ChangeKind::Created),
        event("/w/B.java", ChangeKind::Modified),
        event("/w/A.java", ChangeKind::Modified),
        event("/w/B.java", ChangeKind::Deleted),
        event("/w/C.java", ChangeKind::Deleted),
        event("/w/C.java", ChangeKind::Created),
        event("/w/C.java", ChangeKind::Modified),
    ]);
    let kinds: Vec<(&str, ChangeKind)> = events
        .iter()
        .map(|e| (e.path.to_str().unwrap(), e.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("/w/A.java", ChangeKind::Created),
            ("/w/B.java", ChangeKind::Deleted),
            ("/w/C.java", ChangeKind::Created),
        ]
    );
}

#[test]
fn coalesced_events_cover_every_transition_and_reset_between_batches() {
    use ChangeKind::{Created, Deleted, Modified};
    use vlie_vfs::CoalescedEvents;
    for (previous, next, expected) in [
        (Created, Created, Created),
        (Created, Modified, Created),
        (Created, Deleted, Deleted),
        (Modified, Created, Created),
        (Modified, Modified, Modified),
        (Modified, Deleted, Deleted),
        (Deleted, Created, Created),
        (Deleted, Modified, Modified),
        (Deleted, Deleted, Deleted),
    ] {
        let mut events = CoalescedEvents::default();
        assert!(events.is_empty());
        events.push(event("A.kt", previous));
        events.push(event("B.java", Created));
        events.push(event("A.kt", next));
        assert_eq!(events.len(), 2, "{previous:?} then {next:?}");
        let retained = events.events();
        assert_eq!(retained[0].kind, expected, "{previous:?} then {next:?}");
        assert_eq!(retained[1].path, std::path::Path::new("B.java"));
        let taken = events.take();
        assert_eq!(taken[0].path, std::path::Path::new("A.kt"));
        assert_eq!(taken[0].kind, expected);
        assert!(events.is_empty());
        events.push(event("A.kt", Deleted));
        assert_eq!(events.events()[0].kind, Deleted);
        events.clear();
        assert!(events.events().is_empty());
        events.push(event("A.kt", Modified));
        assert_eq!(events.events()[0].kind, Modified);
    }
}

#[test]
fn zero_window_and_first_event_bulk_threshold_close_at_exact_boundary() {
    let now = Instant::now();
    let mut immediate = Debouncer::new(Duration::ZERO, 0, ms(100), ms(1000)).batch();
    immediate.push(event("A.java", ChangeKind::Modified), now);
    assert_eq!(immediate.deadline(), Some(now));
    assert!(immediate.is_due(now));
    let mut bulk = Debouncer::new(Duration::ZERO, 1, ms(100), ms(1000)).batch();
    bulk.push(event("A.java", ChangeKind::Modified), now);
    assert_eq!(bulk.deadline(), Some(now + ms(100)));
    assert!(!bulk.is_due(now + ms(99)));
    assert!(bulk.is_due(now + ms(100)));
}
