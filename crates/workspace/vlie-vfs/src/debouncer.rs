// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Debouncer: the windows that gather raw disk events into one batch, and the
//! rule that coalesces a batch to one event per path.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use rustc_hash::FxHashMap;

use crate::channel::{DiskItem, DiskReceiver};
use crate::types::{ChangeKind, RawFileEvent};

/// Default quiet window after the first event for single-file saves.
const DEFAULT_WINDOW: Duration = Duration::from_millis(50);

/// Default event count that switches batching from single-file saves to bulk
/// operations such as a branch checkout.
const DEFAULT_BULK_THRESHOLD: usize = 50;

/// Default extended collection window once [`DEFAULT_BULK_THRESHOLD`] events
/// arrive in one batch.
const DEFAULT_BULK_WINDOW: Duration = Duration::from_millis(500);

/// Default hard cap on total batch collection time so continuous bursts cannot
/// delay processing indefinitely.
const DEFAULT_MAX_DEADLINE: Duration = Duration::from_secs(2);

/// The windows that gather disk events into batches, extending the window on
/// bulk activity.
///
/// Default timings: 50 ms normal window (single file saves), 50-event bulk
/// threshold triggering an extended 500 ms window (git checkout), and a 2 s
/// hard deadline capping total batch collection time.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Debouncer {
    /// Normal debounce window.
    window: Duration,
    /// Number of events that triggers the extended bulk window.
    bulk_threshold: usize,
    /// Extended window used when bulk threshold is exceeded.
    bulk_window: Duration,
    /// Hard cap on total collection time regardless of activity.
    max_deadline: Duration,
}

impl Default for Debouncer {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl Debouncer {
    /// Create a debouncer with explicit timing parameters.
    pub fn new(
        window: Duration,
        bulk_threshold: usize,
        bulk_window: Duration,
        max_deadline: Duration,
    ) -> Self {
        Self {
            window,
            bulk_threshold,
            bulk_window,
            max_deadline,
        }
    }

    /// Default configuration from the spec.
    pub fn with_defaults() -> Self {
        Self::new(
            DEFAULT_WINDOW,
            DEFAULT_BULK_THRESHOLD,
            DEFAULT_BULK_WINDOW,
            DEFAULT_MAX_DEADLINE,
        )
    }

    /// Normal debounce window applied after the first event arrives.
    pub fn window(&self) -> Duration {
        self.window
    }

    /// Number of events in one batch that triggers [`Self::bulk_window`].
    pub fn bulk_threshold(&self) -> usize {
        self.bulk_threshold
    }

    /// Extended debounce window applied once [`Self::bulk_threshold`] is hit.
    pub fn bulk_window(&self) -> Duration {
        self.bulk_window
    }

    /// Hard upper bound on total batch collection time from the first event.
    pub fn max_deadline(&self) -> Duration {
        self.max_deadline
    }

    /// An empty batch collected under these windows.
    pub fn batch(self) -> DiskBatch {
        DiskBatch {
            window: BatchWindow::new(self),
            events: Vec::new(),
        }
    }
}

#[derive(Debug)]
struct BatchWindow {
    debouncer: Debouncer,
    count: usize,
    started: Option<Instant>,
    soft_deadline: Option<Instant>,
    bulk: bool,
}

impl BatchWindow {
    fn new(debouncer: Debouncer) -> Self {
        Self {
            debouncer,
            count: 0,
            started: None,
            soft_deadline: None,
            bulk: false,
        }
    }

    fn record(&mut self, now: Instant) {
        if self.started.is_none() {
            self.started = Some(now);
            self.soft_deadline = now.checked_add(self.debouncer.window);
        }
        self.count += 1;
        let threshold = self.debouncer.bulk_threshold;
        if !self.bulk && threshold > 0 && self.count >= threshold {
            self.bulk = true;
            self.soft_deadline = now.checked_add(self.debouncer.bulk_window);
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let hard = self.started?.checked_add(self.debouncer.max_deadline);
        match (self.soft_deadline, hard) {
            (Some(soft), Some(hard)) => Some(soft.min(hard)),
            (soft, hard) => soft.or(hard),
        }
    }

    fn is_due(&self, now: Instant) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }

    fn reset(&mut self) {
        self.count = 0;
        self.started = None;
        self.soft_deadline = None;
        self.bulk = false;
    }
}

/// One batch of disk events being collected under a [`Debouncer`]'s windows.
///
/// The batch takes the time with each event, so its deadlines follow from
/// the events alone: the first event opens a [`Debouncer::window`], reaching
/// [`Debouncer::bulk_threshold`] events moves the soft deadline to
/// [`Debouncer::bulk_window`] past that event, and no batch stays open past
/// [`Debouncer::max_deadline`] after its first event.
#[derive(Debug)]
pub struct DiskBatch {
    window: BatchWindow,
    events: Vec<RawFileEvent>,
}

impl DiskBatch {
    /// Add `event`, which arrived at `now`.
    ///
    /// A window too long to add to `now`, such as [`Duration::MAX`], never
    /// closes.
    pub fn push(&mut self, event: RawFileEvent, now: Instant) {
        self.events.push(event);
        self.window.record(now);
    }

    /// When the batch closes, or `None` while it holds no event or when
    /// none of its windows ever closes.
    pub fn deadline(&self) -> Option<Instant> {
        self.window.deadline()
    }

    /// Whether the batch holds events and has closed by `now`.
    pub fn is_due(&self, now: Instant) -> bool {
        self.window.is_due(now)
    }

    /// Whether the batch holds no event.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// Every event collected, in arrival order with repeats of one path
    /// kept, leaving the batch empty and its windows closed. The consumer
    /// counts the events before it collapses them with [`coalesce`].
    pub fn take(&mut self) -> Vec<RawFileEvent> {
        self.window.reset();
        std::mem::take(&mut self.events)
    }
}

/// Events coalesced incrementally, with constant-time expected lookup by
/// path and first-arrival ordering.
#[derive(Debug, Default)]
pub struct CoalescedEvents {
    by_path: FxHashMap<PathBuf, usize>,
    events: Vec<RawFileEvent>,
}

impl CoalescedEvents {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            by_path: FxHashMap::with_capacity_and_hasher(capacity, Default::default()),
            events: Vec::with_capacity(capacity),
        }
    }

    /// Keep a single event per path, updating its kind in arrival order.
    /// The last kind wins, except that a `Modified` after a `Created`
    /// keeps `Created`, so a file created and then written is interned.
    pub fn push(&mut self, event: RawFileEvent) {
        if let Some(&idx) = self.by_path.get(&event.path) {
            let existing = &mut self.events[idx];
            if !(existing.kind == ChangeKind::Created && event.kind == ChangeKind::Modified) {
                existing.kind = event.kind;
            }
        } else {
            self.by_path.insert(event.path.clone(), self.events.len());
            self.events.push(event);
        }
    }

    /// Number of distinct paths.
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Whether there are any retained events.
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The retained events in first-arrival order.
    pub fn events(&self) -> &[RawFileEvent] {
        &self.events
    }

    /// Empty the buffer and return the events in first-arrival order.
    pub fn take(&mut self) -> Vec<RawFileEvent> {
        self.by_path.clear();
        std::mem::take(&mut self.events)
    }

    /// Discard all retained events.
    pub fn clear(&mut self) {
        self.by_path.clear();
        self.events.clear();
    }
}

/// Collapse `events` to one event per path, in the order each path first
/// arrived. A path deleted and created again in one batch ends `Created`;
/// the consumer tells a replacement from an addition by whether the file
/// was in the workspace before the batch.
pub fn coalesce(events: Vec<RawFileEvent>) -> Vec<RawFileEvent> {
    let mut coalesced = CoalescedEvents::with_capacity(events.len());
    for event in events {
        coalesced.push(event);
    }
    coalesced.take()
}

/// Spawn a thread that gathers the events of `rx` into batches under
/// `debouncer` and hands each closed, coalesced batch to `emit`.
///
/// The thread ends when `emit` returns `false` or every sender of the
/// channel is gone; a batch still open then is dropped, because its
/// producers were stopped.
///
/// # Errors
///
/// Returns the operating system's error when it can't start the thread.
pub fn spawn_disk_batcher(
    rx: DiskReceiver,
    debouncer: Debouncer,
    mut emit: impl FnMut(Vec<RawFileEvent>) -> bool + Send + 'static,
) -> io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("vlie-disk-batcher".to_owned())
        .spawn(vlie_runtime::context::carry(move || {
            let mut window = BatchWindow::new(debouncer);
            let mut coalesced = CoalescedEvents::default();
            loop {
                let item = match window.deadline() {
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                    Some(deadline) => {
                        rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    }
                };
                let now = match item {
                    Ok(DiskItem::Event(event)) => {
                        let now = Instant::now();
                        window.record(now);
                        coalesced.push(event);
                        now
                    }
                    Ok(DiskItem::Wake) => {
                        if window.deadline().is_none() {
                            continue;
                        }
                        Instant::now()
                    }
                    Err(RecvTimeoutError::Timeout) => Instant::now(),
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                if window.is_due(now) {
                    window.reset();
                    if !emit(coalesced.take()) {
                        return;
                    }
                }
            }
        }))
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;
    use crate::channel::disk_channel;

    fn event(name: &str, kind: ChangeKind) -> RawFileEvent {
        RawFileEvent {
            path: PathBuf::from(name),
            kind,
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// The batcher thread hands over each coalesced batch, ignores wake
    /// markers, and ends once every sender is gone.
    #[test]
    fn the_batcher_emits_coalesced_batches_and_ends_with_its_senders() {
        let (tx, rx) = disk_channel(16);
        let (out_tx, out_rx) = mpsc::channel();
        let handle = spawn_disk_batcher(rx, Debouncer::new(ms(1), 50, ms(1), ms(1)), move |b| {
            out_tx.send(b).is_ok()
        })
        .unwrap();
        tx.wake();
        tx.send(event("/w/A.java", ChangeKind::Created));
        tx.send(event("/w/A.java", ChangeKind::Modified));
        let batch = out_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].kind, ChangeKind::Created);
        drop(tx);
        handle.join().unwrap();
    }
}
