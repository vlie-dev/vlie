// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Change pipeline: routes, deduplicates, validates, and applies file change events.
//!
//! Architecture:
//!   - Overlay events (LSP didOpen/didChange) → unbounded channel → immediate processing
//!   - Disk events (watcher, scanner) → bounded channel (10K) → debounced processing
//!
//! The pipeline processes events on the VFS writer thread (LSP main loop in LSP mode).
//! Watcher and scanner threads only push to channels; the main loop drains them.

use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicU64, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
};
use std::time::{Duration, Instant, SystemTime};

use vlie_common::ContentHash;

use crate::channel::{DiskItem, DiskReceiver, DiskSender, OverlaySender, disk_channel};
use crate::debouncer::{Debouncer, DiskBatch};
use crate::registry::{FileDurability, SourceRootRegistry};
use crate::scanner::SnapshotRequest;
use crate::types::{ChangeEvent, ChangeKind, OverlayEdit, RawFileEvent};
use crate::validate::ValidatedChange;
use crate::vfs::Vfs;

/// Capacity of the bounded disk event channel.
pub const DISK_EVENT_CHANNEL_CAPACITY: usize = 10_000;

/// The longest [`ChangePipeline::process`] waits on the disk channel in one
/// step, with or without an open batch. A background scanner's snapshot
/// request arrives on a channel of its own and wakes nothing, so the wait
/// is cut into steps this long and the request is answered between two of
/// them, far inside the scanner's timeout, however long the batch's window
/// is. A longer step delays the scanner's pass; a shorter one wakes an idle
/// pipeline more often.
const PROCESS_IDLE_POLL: Duration = Duration::from_millis(50);

/// Counters for pipeline observability, readable from any thread.
pub struct PipelineMetrics {
    pub events_received: AtomicU64,
    pub events_deduplicated: AtomicU64,
    /// Events a full disk channel dropped, counted by every
    /// [`DiskSender`] of the pipeline's channel.
    pub events_dropped_backpressure: Arc<AtomicU64>,
    pub events_applied: AtomicU64,
    pub protocol_violations: AtomicU64,
    pub watcher_restarts: AtomicU64,
    pub last_batch_duration_ms: AtomicU64,
    pub active_overlays: AtomicU32,
    pub total_files: AtomicU32,
}

impl PipelineMetrics {
    fn new(events_dropped_backpressure: Arc<AtomicU64>) -> Self {
        Self {
            events_received: AtomicU64::new(0),
            events_deduplicated: AtomicU64::new(0),
            events_dropped_backpressure,
            events_applied: AtomicU64::new(0),
            protocol_violations: AtomicU64::new(0),
            watcher_restarts: AtomicU64::new(0),
            last_batch_duration_ms: AtomicU64::new(0),
            active_overlays: AtomicU32::new(0),
            total_files: AtomicU32::new(0),
        }
    }
}

impl Default for PipelineMetrics {
    fn default() -> Self {
        Self::new(Arc::default())
    }
}

/// Dual-channel change pipeline. Owns the VFS and coordinates event processing.
///
/// `submit()` takes `&self` and is safe to call from any thread that holds a cloned sender.
/// All event processing via `process()` requires `&mut self` and runs on the VFS writer thread.
pub struct ChangePipeline {
    vfs: Vfs,
    pending: Vec<ValidatedChange>,
    disk_rx: DiskReceiver,
    disk_tx: DiskSender,
    overlay_rx: Receiver<OverlayEdit>,
    overlay_tx: OverlaySender,
    metrics: Arc<PipelineMetrics>,
    source_roots: SourceRootRegistry,
    debouncer: Debouncer,
    /// The disk batch being collected, kept across calls so a call that
    /// returns early for an overlay loses no disk progress.
    batch: DiskBatch,
    /// Drains snapshot requests from the background scanner.
    snapshot_rx: Receiver<SnapshotRequest>,
}

/// Senders that external threads (watcher, scanner, editor handlers) use to
/// feed the pipeline.
pub struct PipelineSenders {
    /// Bounded, counted disk-event sender for the watcher and scanner threads.
    pub disk: DiskSender,
    /// Unbounded overlay sender, which wakes the pipeline.
    pub overlay: OverlaySender,
    /// Sender for requesting VFS snapshots (used by `BackgroundScanner`).
    pub snapshot_request_tx: SyncSender<SnapshotRequest>,
}

impl ChangePipeline {
    /// Construct the pipeline with default debounce settings.
    ///
    /// Returns the pipeline and senders for external watcher and scanner threads.
    pub fn new(vfs: Vfs, source_roots: SourceRootRegistry) -> (Self, PipelineSenders) {
        Self::with_debouncer(vfs, source_roots, Debouncer::with_defaults())
    }

    /// Construct the pipeline with explicit [`Debouncer`] settings.
    ///
    /// Returns the pipeline and senders for external watcher and scanner threads.
    pub fn with_debouncer(
        vfs: Vfs,
        source_roots: SourceRootRegistry,
        debouncer: Debouncer,
    ) -> (Self, PipelineSenders) {
        Self::with_channel(
            vfs,
            source_roots,
            debouncer,
            disk_channel(DISK_EVENT_CHANNEL_CAPACITY),
        )
    }

    /// Construct the pipeline over an existing disk channel, such as a
    /// smaller one a test fills.
    pub fn with_disk_channel(
        vfs: Vfs,
        source_roots: SourceRootRegistry,
        debouncer: Debouncer,
        channel: (DiskSender, DiskReceiver),
    ) -> (Self, PipelineSenders) {
        Self::with_channel(vfs, source_roots, debouncer, channel)
    }

    fn with_channel(
        vfs: Vfs,
        source_roots: SourceRootRegistry,
        debouncer: Debouncer,
        (disk_tx, disk_rx): (DiskSender, DiskReceiver),
    ) -> (Self, PipelineSenders) {
        let (overlay_tx, overlay_rx) = mpsc::channel();
        let overlay_tx = OverlaySender::new(overlay_tx, disk_tx.clone());
        let (snapshot_request_tx, snapshot_rx) = mpsc::sync_channel::<SnapshotRequest>(16);

        let senders = PipelineSenders {
            disk: disk_tx.clone(),
            overlay: overlay_tx.clone(),
            snapshot_request_tx,
        };

        let pipeline = Self {
            vfs,
            pending: Vec::new(),
            metrics: Arc::new(PipelineMetrics::new(disk_rx.drop_counter())),
            disk_rx,
            disk_tx,
            overlay_rx,
            overlay_tx,
            source_roots,
            debouncer,
            batch: debouncer.batch(),
            snapshot_rx,
        };

        (pipeline, senders)
    }

    /// Returns the [`Debouncer`] configuration used for disk event batching.
    pub fn debouncer(&self) -> Debouncer {
        self.debouncer
    }

    /// Returns a bounded, counted sender for disk events (watcher/scanner threads).
    pub fn disk_sender(&self) -> DiskSender {
        self.disk_tx.clone()
    }

    /// Returns an unbounded sender for overlay events (LSP handlers on other threads).
    pub fn overlay_sender(&self) -> OverlaySender {
        self.overlay_tx.clone()
    }

    /// Returns a shared reference to the pipeline metrics.
    pub fn metrics(&self) -> &Arc<PipelineMetrics> {
        &self.metrics
    }

    /// Read-only access to the VFS.
    pub fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// Mutable access to the VFS (for notification handlers on the writer thread).
    pub fn vfs_mut(&mut self) -> &mut Vfs {
        &mut self.vfs
    }

    /// Submit an event for processing. Routes by variant:
    /// - `Overlay` → unbounded overlay channel (never blocks), waking a
    ///   pipeline waiting on disk events
    /// - `Disk` → bounded disk channel (drops and counts on backpressure)
    pub fn submit(&self, event: ChangeEvent) {
        match event {
            ChangeEvent::Overlay(edit) => self.overlay_tx.send(edit),
            ChangeEvent::Disk(raw) => {
                self.disk_tx.send(raw);
            }
        }
    }

    /// Process pending events. Returns validated changes ready for Salsa.
    ///
    /// Call from the VFS writer loop on each iteration. Overlay edits queued
    /// when the call starts, or arriving while it waits on disk events, are
    /// applied to the VFS and returned at once, never debounced. Disk
    /// events gather into a batch under the [`Debouncer`]'s windows, kept
    /// across calls, and the batch is validated as soon as it closes,
    /// whether or not overlays arrive too, so neither source starves the
    /// other. The call first takes at most [`DISK_EVENT_CHANNEL_CAPACITY`]
    /// queued disk events without waiting, and then, with nothing to
    /// return, every event that arrives until the batch's deadline, so the
    /// deadline bounds the call, not a count of events, and a producer that
    /// keeps the channel full can't hold a closed batch back. Snapshot
    /// requests from the background scanner are answered at least every
    /// 50 ms while the call waits.
    pub fn process(&mut self) -> Vec<ValidatedChange> {
        let start = Instant::now();

        self.handle_snapshot_requests();
        self.drain_overlays();
        self.gather_ready_disk_events();
        if self.pending.is_empty() {
            self.wait_for_events();
        }
        if self.batch.is_due(Instant::now()) {
            let batch = self.batch.take();
            self.process_disk_batch(&batch);
        }
        self.handle_snapshot_requests();

        self.metrics
            .last_batch_duration_ms
            .store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
        self.metrics
            .total_files
            .store(self.vfs.file_count() as u32, Ordering::Relaxed);

        std::mem::take(&mut self.pending)
    }

    /// Non-blocking drain: processes all currently available events without waiting.
    ///
    /// Unlike `process()`, this closes the open disk batch at once instead of
    /// waiting out its window, and returns immediately if no events are
    /// queued. Useful where the caller drives the event loop tightly (tests,
    /// or a non-blocking iteration).
    pub fn drain(&mut self) -> Vec<ValidatedChange> {
        self.handle_snapshot_requests();
        self.drain_overlays();
        self.gather_ready_disk_events();
        if !self.batch.is_empty() {
            let batch = self.batch.take();
            self.process_disk_batch(&batch);
        }

        self.metrics
            .total_files
            .store(self.vfs.file_count() as u32, Ordering::Relaxed);

        std::mem::take(&mut self.pending)
    }

    /// Apply every queued overlay edit to the VFS and move the change each
    /// makes into the pending changes.
    fn drain_overlays(&mut self) {
        while let Ok(edit) = self.overlay_rx.try_recv() {
            self.metrics.events_received.fetch_add(1, Ordering::Relaxed);
            if let Some(change) = self.apply_overlay(edit) {
                self.pending.push(change);
            }
            self.metrics.events_applied.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Add the disk events already queued to the open batch, at most
    /// [`DISK_EVENT_CHANNEL_CAPACITY`] of them, without waiting. A wake
    /// marker an overlay left is honored by draining the overlays, so an
    /// overlay sent after the call's first look at them still returns now.
    fn gather_ready_disk_events(&mut self) {
        for _ in 0..DISK_EVENT_CHANNEL_CAPACITY {
            match self.disk_rx.try_recv() {
                Ok(DiskItem::Event(event)) => self.batch.push(event, Instant::now()),
                Ok(DiskItem::Wake) => self.drain_overlays(),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        // An overlay whose marker a full channel refused is queued all the
        // same.
        self.drain_overlays();
    }

    /// Wait until the open disk batch closes, or for [`PROCESS_IDLE_POLL`]
    /// while none is open, returning early when an overlay arrives. The
    /// wait is taken in steps of at most [`PROCESS_IDLE_POLL`], and the
    /// overlays and the scanner's snapshot requests are looked at before
    /// each step, so an overlay queued just before one never waits out the
    /// window behind a consumed marker, and a snapshot request never waits
    /// out a window longer than the scanner's timeout.
    fn wait_for_events(&mut self) {
        let idle_until = Instant::now() + PROCESS_IDLE_POLL;
        loop {
            self.drain_overlays();
            if !self.pending.is_empty() {
                return;
            }
            self.handle_snapshot_requests();
            // No batch is open, or the open one's windows never close.
            let until = self.batch.deadline().unwrap_or(idle_until);
            let now = Instant::now();
            if now >= until {
                return;
            }
            match self
                .disk_rx
                .recv_timeout((until - now).min(PROCESS_IDLE_POLL))
            {
                Ok(DiskItem::Event(event)) => self.batch.push(event, Instant::now()),
                Ok(DiskItem::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Apply `edit` to the VFS, which this pipeline owns, and return the
    /// change it makes: the editor's text, which carries no undecodable
    /// bytes, for a set overlay, and for a cleared one what the disk holds
    /// now, read again because disk events for the file were ignored while
    /// the overlay held it: its text with what decoding it found
    /// (REQ-8271), or a deletion when the file is gone or over the size
    /// limit.
    fn apply_overlay(&mut self, edit: OverlayEdit) -> Option<ValidatedChange> {
        match edit {
            OverlayEdit::Set { file, content } => {
                let file = self.vfs.file_of(file);
                self.vfs.set_overlay(file, Arc::clone(&content));
                Some(ValidatedChange {
                    file,
                    new_hash: ContentHash::of(&content),
                    new_content: content,
                    kind: ChangeKind::Modified,
                    language: self.vfs.language(file),
                    path: vlie_common::logical_path(self.vfs.file_path(file)),
                    durability: FileDurability::Low,
                    undecodable: None,
                })
            }
            OverlayEdit::Clear { file } => {
                let file = self.vfs.file_of(file);
                let kind = match self.vfs.remove_overlay(file) {
                    Ok(crate::OverlayRemoval::Reloaded(_)) => ChangeKind::Modified,
                    Ok(crate::OverlayRemoval::Deleted | crate::OverlayRemoval::TooLarge) => {
                        ChangeKind::Deleted
                    }
                    Ok(crate::OverlayRemoval::NotOpen) => return None,
                    Err(error) => {
                        tracing::warn!(%error, "a closed overlay could not be read from disk");
                        return None;
                    }
                };
                let durability = self.durability(self.vfs.file_path(file));
                Some(ValidatedChange {
                    file,
                    new_content: self.vfs.content(file),
                    new_hash: self.vfs.content_hash(file),
                    kind,
                    language: self.vfs.language(file),
                    path: vlie_common::logical_path(self.vfs.file_path(file)),
                    durability,
                    undecodable: self.vfs.undecodable(file),
                })
            }
        }
    }

    /// The durability of the file at `path`, from its source root.
    fn durability(&self, path: &Path) -> FileDurability {
        self.source_roots
            .classify(path)
            .map(|(_, durability)| durability)
            .unwrap_or(FileDurability::Medium)
    }

    /// Respond to any pending snapshot requests from the background scanner.
    fn handle_snapshot_requests(&self) {
        while let Ok(reply_tx) = self.snapshot_rx.try_recv() {
            let snapshot = self.vfs.snapshot_for_scanner();
            let _ = reply_tx.send(snapshot);
        }
    }

    /// Validate a closed batch of disk events, every event as it arrived,
    /// with [`Vfs::validate_disk_events`], each file's durability from its
    /// source root. The batch is counted before it is coalesced, so the
    /// metrics tell repeats of one path from one event.
    fn process_disk_batch(&mut self, batch: &[RawFileEvent]) {
        self.metrics
            .events_received
            .fetch_add(batch.len() as u64, Ordering::Relaxed);
        let source_roots = &self.source_roots;
        let validation = self.vfs.validate_disk_events(batch, |path| {
            source_roots
                .classify(path)
                .map(|(_, d)| d)
                .unwrap_or(FileDurability::Medium)
        });
        self.metrics
            .events_deduplicated
            .fetch_add(validation.deduplicated, Ordering::Relaxed);
        self.metrics
            .events_applied
            .fetch_add(validation.changes.len() as u64, Ordering::Relaxed);
        self.pending.extend(validation.changes);
    }
}

/// Sentinel file health check: periodically touches `.bonaire/cache/.sentinel`
/// so a dedicated watcher can detect if the main watcher has died.
pub struct SentinelChecker {
    sentinel_path: PathBuf,
}

impl SentinelChecker {
    /// Create a checker that manages `.bonaire/cache/.sentinel` under `workspace_root`.
    pub fn new(workspace_root: &Path) -> Self {
        Self {
            sentinel_path: workspace_root
                .join(".bonaire")
                .join("cache")
                .join(".sentinel"),
        }
    }

    /// Touch the sentinel file. Called from the VFS writer loop every ~30s.
    pub fn touch(&self) {
        if let Some(parent) = self.sentinel_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&self.sentinel_path)
            .and_then(|f| f.set_modified(SystemTime::now()));
    }
}
