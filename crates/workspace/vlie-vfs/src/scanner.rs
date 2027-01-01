// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Background scanner: safety net for changes no watcher or editor reports.
//!
//! Every pass verifies each known file against the disk, by its modification
//! time and, where that still matches, by its decoded content, and every
//! `walk_every_n_cycles` passes asks the workspace's own discovery for the
//! source files it would index, reporting each the VFS doesn't know. A change
//! the native watcher missed (inotify overflow, an FSEvents quirk), one a
//! full disk channel dropped, or one an editor client never reports thus
//! reaches the pipeline within one pass.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError},
};
use std::time::{Duration, SystemTime};

use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use tracing::warn;
use vlie_core::{ContentHash, FileId, Undecodable};

use crate::channel::DiskSender;
use crate::reader::{DiskRead, DiskReader};
use crate::types::{ChangeKind, RawFileEvent};
use crate::vfs::Vfs;

/// Default interval between passes.
const DEFAULT_SCAN_INTERVAL: Duration = Duration::from_secs(30);

/// Default number of passes between discovery walks (30 s × 2 = 60 s).
const DEFAULT_WALK_EVERY_N_CYCLES: u64 = 2;

/// Default timeout while waiting for the VFS writer to reply with a snapshot.
const DEFAULT_SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);

/// How often `request_snapshot` checks the stop flag while waiting for a reply.
const SNAPSHOT_STOP_POLL: Duration = Duration::from_millis(50);

/// Room for control messages, which only wake the scanner.
const CONTROL_CAPACITY: usize = 8;

/// A file the VFS holds, as the scanner verifies it.
#[derive(Clone, Debug)]
pub struct KnownFile {
    /// The file's id.
    pub file: FileId,
    /// Its canonical path.
    pub path: PathBuf,
    /// Its modification time when the VFS last read it.
    pub mtime: Option<SystemTime>,
    /// The hash of the text the VFS last read, `ContentHash::UNKNOWN` when
    /// it read none.
    pub hash: ContentHash,
    /// The byte sequences its encoding couldn't map when last read.
    pub undecodable: Option<Arc<Undecodable>>,
    /// Whether the VFS holds loaded text (and therefore an authoritative
    /// `undecodable` record) rather than a lazy hash-only entry.
    pub decoded_known: bool,
    /// Whether an editor overlay holds the file, whose disk changes the
    /// pipeline ignores.
    pub open: bool,
}

/// What the VFS writer answers a scanner's snapshot request with: every
/// file it holds and a reader that decodes as it does.
#[derive(Clone)]
pub struct ScanSnapshot {
    /// The files the VFS holds, deleted ones left out.
    pub files: Vec<KnownFile>,
    /// A reader with the VFS's size limit and source root encodings.
    pub reader: DiskReader,
}

/// Request from the scanner for a current VFS snapshot.
/// The scanner sends a reply channel; the VFS writer responds with the snapshot.
pub type SnapshotRequest = SyncSender<ScanSnapshot>;

/// The source files a workspace indexes, as its bootstrap discovers them,
/// which the scanner's walk compares with the files the VFS holds.
pub type Discover = Box<dyn FnMut() -> Vec<PathBuf> + Send>;

/// Outcome of requesting a VFS snapshot from the VFS writer loop.
enum SnapshotOutcome {
    Ready(Box<ScanSnapshot>),
    Disconnected,
    TimedOut,
}

/// A message that wakes the scanner thread.
enum Control {
    /// Run a pass now, or look at the stop flag.
    Wake,
}

/// When the scanner runs a pass.
enum Pacing {
    /// Once per interval.
    Every(Duration),
    /// Once per [`ScanTrigger::scan_now`].
    OnTrigger(ScanTrigger),
}

/// Runs a scanner's passes on demand instead of on an interval, so a caller
/// knows exactly how many passes ran.
#[derive(Clone, Default)]
pub struct ScanTrigger {
    control: Arc<Mutex<Option<SyncSender<Control>>>>,
}

impl ScanTrigger {
    /// A trigger that no scanner listens to yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask the scanner spawned with this trigger, the latest one where
    /// several were, for one pass. Returns `false` when no running scanner
    /// listens.
    pub fn scan_now(&self) -> bool {
        let control = self.control.lock().clone();
        control.is_some_and(|tx| match tx.try_send(Control::Wake) {
            Ok(()) | Err(TrySendError::Full(_)) => true,
            Err(TrySendError::Disconnected(_)) => false,
        })
    }

    fn listen(&self, tx: SyncSender<Control>) {
        *self.control.lock() = Some(tx);
    }
}

/// Handle to a running [`BackgroundScanner`] thread.
///
/// Dropping this handle stops the scanner without blocking: the thread wakes
/// from its wait at once and exits. Call [`Self::stop`] to also join it.
pub struct ScannerHandle {
    stopped: Arc<AtomicBool>,
    control: SyncSender<Control>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ScannerHandle {
    /// Signal the scanner thread to stop and wait for it to exit.
    pub fn stop(mut self) {
        self.signal_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    /// Returns whether the scanner thread has already finished.
    pub fn is_finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }

    fn signal_stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        // A full control channel wakes the thread already.
        let _ = self.control.try_send(Control::Wake);
    }
}

impl fmt::Debug for ScannerHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScannerHandle")
            .field("finished", &self.is_finished())
            .finish()
    }
}

impl Drop for ScannerHandle {
    fn drop(&mut self) {
        self.signal_stop();
    }
}

/// Background scanner that runs on a dedicated low-priority thread.
pub struct BackgroundScanner {
    pacing: Pacing,
    /// How often to run the discovery walk (every N passes).
    walk_every_n_cycles: u64,
    discover: Discover,
    roots: Vec<PathBuf>,
    /// Channel for sending discovered change events.
    disk: DiskSender,
    /// Channel for requesting VFS snapshots from the VFS writer.
    snapshot_request_tx: SyncSender<SnapshotRequest>,
    /// Timeout for waiting on a snapshot reply.
    snapshot_timeout: Duration,
}

impl BackgroundScanner {
    /// Create a scanner with default pacing (a pass every 30 s, a discovery
    /// walk every 60 s) that walks with `discover`.
    pub fn new(
        discover: impl FnMut() -> Vec<PathBuf> + Send + 'static,
        disk: DiskSender,
        snapshot_request_tx: SyncSender<SnapshotRequest>,
    ) -> Self {
        Self {
            pacing: Pacing::Every(DEFAULT_SCAN_INTERVAL),
            walk_every_n_cycles: DEFAULT_WALK_EVERY_N_CYCLES,
            discover: Box::new(discover),
            roots: Vec::new(),
            disk,
            snapshot_request_tx,
            snapshot_timeout: DEFAULT_SNAPSHOT_TIMEOUT,
        }
    }

    /// Set the workspace roots covered by the discovery walk for tracing.
    pub fn with_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.roots = roots;
        self
    }

    /// Run a pass every `interval` (default: 30 s).
    pub fn with_interval(mut self, interval: Duration) -> Self {
        self.pacing = Pacing::Every(interval);
        self
    }

    /// Run a pass only when `trigger` asks for one, instead of on an
    /// interval.
    pub fn with_trigger(mut self, trigger: ScanTrigger) -> Self {
        self.pacing = Pacing::OnTrigger(trigger);
        self
    }

    /// Override how many passes occur between discovery walks (default: 2).
    ///
    /// Values below `1` are clamped to `1` so every pass walks for new files.
    pub fn with_walk_every_n_cycles(mut self, n: u64) -> Self {
        self.walk_every_n_cycles = n.max(1);
        self
    }

    /// Spawn the scanner on a background thread and return a stoppable handle.
    ///
    /// # Errors
    ///
    /// Returns the operating system's error when it can't start the thread.
    pub fn spawn(self) -> io::Result<ScannerHandle> {
        let (control, control_rx) = mpsc::sync_channel(CONTROL_CAPACITY);
        let trigger = match &self.pacing {
            Pacing::OnTrigger(trigger) => Some(trigger.clone()),
            Pacing::Every(_) => None,
        };
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stopped);
        let thread = std::thread::Builder::new()
            .name("vlie-scanner".to_string())
            .spawn(vlie_runtime::context::carry(move || {
                self.run_loop(&control_rx, &flag);
            }))?;
        if let Some(trigger) = trigger {
            trigger.listen(control.clone());
        }
        Ok(ScannerHandle {
            stopped,
            control,
            thread: Some(thread),
        })
    }

    fn run_loop(mut self, control: &Receiver<Control>, stopped: &AtomicBool) {
        let mut cycle: u64 = 0;
        loop {
            let woke = match &self.pacing {
                Pacing::Every(interval) => control.recv_timeout(*interval),
                Pacing::OnTrigger(_) => control.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match woke {
                Ok(Control::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if stopped.load(Ordering::SeqCst) {
                break;
            }

            let snapshot = match self.request_snapshot(stopped) {
                SnapshotOutcome::Ready(snapshot) => snapshot,
                SnapshotOutcome::Disconnected => break,
                SnapshotOutcome::TimedOut => continue,
            };
            cycle += 1;

            if !self.verify_known_files(&snapshot, stopped) {
                break;
            }

            if cycle.is_multiple_of(self.walk_every_n_cycles) && !self.walk(&snapshot, stopped) {
                break;
            }
        }
    }

    fn request_snapshot(&self, stopped: &AtomicBool) -> SnapshotOutcome {
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        match self.snapshot_request_tx.try_send(reply_tx) {
            Ok(()) => {}
            Err(TrySendError::Disconnected(_)) => return SnapshotOutcome::Disconnected,
            Err(TrySendError::Full(_)) => {
                warn!("VFS writer snapshot request queue is full; skipping scanner cycle");
                return SnapshotOutcome::TimedOut;
            }
        }
        let deadline = std::time::Instant::now() + self.snapshot_timeout;
        loop {
            if stopped.load(Ordering::SeqCst) {
                return SnapshotOutcome::Disconnected;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                warn!(
                    "VFS writer did not respond to snapshot request in {:?}",
                    self.snapshot_timeout
                );
                return SnapshotOutcome::TimedOut;
            }
            match reply_rx.recv_timeout(left.min(SNAPSHOT_STOP_POLL)) {
                Ok(snapshot) => return SnapshotOutcome::Ready(Box::new(snapshot)),
                Err(RecvTimeoutError::Disconnected) => return SnapshotOutcome::Disconnected,
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// Verify every known file against the disk and report each that is gone
    /// or whose modification time or decoded content differs. Returns
    /// `false` once the scanner was told to stop.
    fn verify_known_files(&self, snapshot: &ScanSnapshot, stopped: &AtomicBool) -> bool {
        for known in &snapshot.files {
            if stopped.load(Ordering::SeqCst) {
                return false;
            }
            if let Ok(Some(event)) = known_change(&snapshot.reader, known) {
                self.disk.send(event);
            }
        }
        true
    }

    /// Report every source file discovery finds that the VFS doesn't hold.
    /// Returns `false` once the scanner was told to stop.
    fn walk(&mut self, snapshot: &ScanSnapshot, stopped: &AtomicBool) -> bool {
        let span = tracing::debug_span!(
            "background_walk",
            stage = "vfs_scan",
            root = ?self.roots,
            file_count = tracing::field::Empty,
        );
        let _entered = span.enter();
        let known: FxHashSet<&std::path::Path> =
            snapshot.files.iter().map(|f| f.path.as_path()).collect();
        let paths = (self.discover)();
        span.record("file_count", paths.len());
        for canonical in scan_source_names(paths) {
            if stopped.load(Ordering::SeqCst) {
                return false;
            }
            if !known.contains(canonical.as_path()) {
                self.disk.send(RawFileEvent {
                    path: canonical,
                    kind: ChangeKind::Created,
                });
            }
        }
        true
    }
}

/// Normalize the source names found by a scanner's discovery walk.
pub fn scan_source_names(
    paths: impl IntoIterator<Item = PathBuf>,
) -> impl Iterator<Item = PathBuf> {
    paths.into_iter().map(|path| Vfs::canonical_path(&path))
}

/// What verifying known files against disk found.
#[derive(Default)]
pub struct KnownFileScan {
    /// Changes to apply through disk validation.
    pub events: Vec<RawFileEvent>,
    /// Paths whose reads failed for a reason other than absence.
    pub unread: Vec<PathBuf>,
}

/// Verify known files, retaining the paths that could not be verified.
/// A finite check uses these paths to report an incomplete disk snapshot.
pub fn scan_known_files_with_errors(snapshot: &ScanSnapshot) -> KnownFileScan {
    let mut scan = KnownFileScan::default();
    for known in &snapshot.files {
        match known_change(&snapshot.reader, known) {
            Ok(Some(event)) => scan.events.push(event),
            Ok(None) => {}
            Err(_) => scan.unread.push(known.path.clone()),
        }
    }
    scan
}

fn known_change(reader: &DiskReader, known: &KnownFile) -> io::Result<Option<RawFileEvent>> {
    vlie_runtime::cancellation::checkpoint();
    if known.open {
        return Ok(None);
    }
    let file = match vlie_runtime::filesystem::open_read(&known.path) {
        Ok(file) => file,
        Err(error) if crate::is_confirmed_absent(error.kind()) => {
            return Ok(Some(RawFileEvent {
                path: known.path.clone(),
                kind: ChangeKind::Deleted,
            }));
        }
        Err(error) => return Err(error),
    };
    let meta = file.metadata()?;
    let kind = if meta.modified().ok() != known.mtime {
        ChangeKind::Modified
    } else {
        match reader.read_opened(&known.path, file, &meta) {
            Ok(DiskRead::Loaded {
                hash, undecodable, ..
            }) if hash == known.hash
                && if known.decoded_known {
                    undecodable == known.undecodable
                } else {
                    undecodable.is_none()
                } =>
            {
                return Ok(None);
            }
            Ok(_) => ChangeKind::Modified,
            Err(error) if crate::is_confirmed_absent(error.kind()) => ChangeKind::Deleted,
            Err(error) => return Err(error),
        }
    };
    Ok(Some(RawFileEvent {
        path: known.path.clone(),
        kind,
    }))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::channel::{DiskItem, disk_channel};

    fn idle_scanner(snap_tx: SyncSender<SnapshotRequest>) -> BackgroundScanner {
        let (disk_tx, _disk_rx) = disk_channel(8);
        BackgroundScanner::new(Vec::new, disk_tx, snap_tx)
    }

    #[cfg(unix)]
    #[test]
    fn known_scan_distinguishes_unreadable_sources_from_absence() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().canonicalize().unwrap();
        let locked = dir.join("Locked.java");
        let missing = dir.join("Missing.kt");
        let parent = dir.join("parent");
        std::fs::create_dir(&parent).unwrap();
        let replaced = parent.join("Replaced.java");
        let mut vfs = Vfs::new();
        for path in [&locked, &missing, &replaced] {
            std::fs::write(path, "class A {}").unwrap();
            let id = vfs.intern_file(path, crate::FileLanguage::from_path(path));
            vfs.load_file(id).unwrap();
        }
        let snapshot = vfs.snapshot_for_scanner();
        std::fs::remove_file(&missing).unwrap();
        std::fs::remove_file(&replaced).unwrap();
        std::fs::remove_dir(&parent).unwrap();
        std::fs::write(&parent, "replacement").unwrap();
        let permissions = locked.metadata().unwrap().permissions();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
        let denied = std::fs::read(&locked).is_err();
        let KnownFileScan { events, unread } = scan_known_files_with_errors(&snapshot);
        std::fs::set_permissions(&locked, permissions).unwrap();
        assert_eq!(events.len(), 2);
        assert!(
            events
                .iter()
                .any(|e| e.path == missing && e.kind == ChangeKind::Deleted)
        );
        assert!(
            events
                .iter()
                .any(|e| e.path == replaced && e.kind == ChangeKind::Deleted)
        );
        if denied {
            assert_eq!(unread, vec![locked]);
        }
        assert!(scan_known_files_with_errors(&snapshot).unread.is_empty());
    }

    #[test]
    fn background_walk_logs_roots_and_discovered_count() {
        let dir = tempfile::tempdir().unwrap();
        let roots = vec![dir.path().join("java"), dir.path().join("kotlin")];
        let paths = vec![roots[0].join("A.java"), roots[1].join("B.kt")];
        for path in &paths {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let mut vfs = Vfs::new();
        let known = vfs.intern_file(paths[0].clone(), crate::FileLanguage::Java);
        vfs.load_file(known).unwrap();
        let snapshot = vfs.snapshot_for_scanner();
        let (disk_tx, _disk_rx) = disk_channel(8);
        let (snap_tx, _snap_rx) = mpsc::sync_channel(1);
        let mut scanner = BackgroundScanner::new(move || paths.clone(), disk_tx, snap_tx)
            .with_roots(roots.clone());
        let log = tempfile::NamedTempFile::new().unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(log.reopen().unwrap())
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_span_events(tracing_subscriber::fmt::format::FmtSpan::CLOSE)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert!(scanner.walk(&snapshot, &AtomicBool::new(false)));
        });
        let stderr = std::fs::read_to_string(log.path()).unwrap();
        let fields = format!("background_walk{{stage=\"vfs_scan\" root={roots:?} file_count=2}}");
        assert!(
            stderr
                .lines()
                .any(|line| line.contains(&fields) && line.contains("close")),
            "{stderr}"
        );
    }

    #[test]
    fn dropping_scanner_handle_terminates_sleeping_thread_promptly() {
        let (snap_tx, snap_rx) = mpsc::sync_channel(8);
        let handle = idle_scanner(snap_tx)
            .with_interval(Duration::from_secs(3600))
            .spawn()
            .unwrap();

        drop(handle);

        // When the scanner thread exits, it drops `snapshot_request_tx`, so
        // `snap_rx` disconnects instead of waiting out the hour.
        let result = snap_rx.recv_timeout(Duration::from_secs(60));
        assert!(
            matches!(result, Err(RecvTimeoutError::Disconnected)),
            "expected scanner thread to drop snapshot channel on handle drop, got {result:?}"
        );
    }

    #[test]
    fn stop_signals_and_joins_sleeping_thread_promptly() {
        let (snap_tx, _snap_rx) = mpsc::sync_channel(8);
        let handle = idle_scanner(snap_tx)
            .with_interval(Duration::from_secs(3600))
            .spawn()
            .unwrap();
        let start = Instant::now();
        handle.stop();
        assert!(start.elapsed() < Duration::from_secs(3600));
    }

    /// A triggered scanner waits for its trigger, and stops when its handle
    /// drops even though the trigger still holds its control channel.
    #[test]
    fn a_triggered_scanner_runs_one_pass_per_trigger_and_stops_with_its_handle() {
        let (snap_tx, snap_rx) = mpsc::sync_channel::<SnapshotRequest>(8);
        let trigger = ScanTrigger::new();
        assert!(!trigger.scan_now(), "no scanner listens yet");
        let handle = idle_scanner(snap_tx)
            .with_trigger(trigger.clone())
            .spawn()
            .unwrap();
        assert!(matches!(snap_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(trigger.scan_now());
        let reply = snap_rx.recv_timeout(Duration::from_secs(60)).unwrap();
        drop(reply);
        drop(handle);
        let result = snap_rx.recv_timeout(Duration::from_secs(60));
        assert!(matches!(result, Err(RecvTimeoutError::Disconnected)));
    }

    #[test]
    fn disconnected_snapshot_channel_terminates_scanner_loop() {
        let (snap_tx, snap_rx) = mpsc::sync_channel(8);
        drop(snap_rx);
        let trigger = ScanTrigger::new();
        let handle = idle_scanner(snap_tx)
            .with_trigger(trigger.clone())
            .spawn()
            .unwrap();
        assert!(trigger.scan_now());
        // The pass finds the snapshot channel gone and ends the thread on
        // its own, before anything asks it to stop.
        let deadline = Instant::now() + Duration::from_secs(60);
        while !handle.is_finished() {
            assert!(
                Instant::now() < deadline,
                "a gone snapshot channel never ended the scanner"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        handle.stop();
    }

    #[test]
    fn walk_every_n_cycles_clamps_zero_to_one() {
        let (snap_tx, _snap_rx) = mpsc::sync_channel(8);
        let scanner = idle_scanner(snap_tx).with_walk_every_n_cycles(0);
        assert_eq!(scanner.walk_every_n_cycles, 1);
    }

    /// REQ-1095: an edit that keeps the file's modification time is found by
    /// its content, and a file whose text matches is not reported.
    #[test]
    fn a_pass_reports_an_edit_that_kept_its_modification_time() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path().join("A.java");
        std::fs::write(&path, "class A {}").unwrap();
        let mut vfs = Vfs::new();
        let id = vfs.intern_file(path.clone(), crate::FileLanguage::Java);
        vfs.load_file(id).unwrap();
        let snapshot = vfs.snapshot_for_scanner();
        let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();

        let (disk_tx, disk_rx) = disk_channel(8);
        let (snap_tx, _snap_rx) = mpsc::sync_channel(1);
        let scanner = BackgroundScanner::new(Vec::new, disk_tx, snap_tx);
        let running = AtomicBool::new(false);
        assert!(scanner.verify_known_files(&snapshot, &running));
        assert!(matches!(disk_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));

        std::fs::write(&path, "class A { int x; }").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
        assert!(scanner.verify_known_files(&snapshot, &running));
        let Ok(DiskItem::Event(event)) = disk_rx.try_recv() else {
            panic!("the preserved-mtime edit must be reported");
        };
        assert_eq!(event.kind, ChangeKind::Modified);
    }

    #[test]
    fn scan_now_never_blocks_when_control_channel_is_full() {
        let trigger = ScanTrigger::new();
        let (tx, rx) = mpsc::sync_channel::<Control>(1);
        trigger.listen(tx);
        for _ in 0..16 {
            assert!(trigger.scan_now());
        }
        drop(rx);
        assert!(!trigger.scan_now());
    }

    #[test]
    fn scan_known_files_reports_directory_replacement_even_with_changed_mtime() {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = Vfs::canonical_path(&tmp.path().join("Replaced.java"));
        std::fs::write(&path, "class Replaced {}").unwrap();

        let mut vfs = Vfs::new();
        let id = vfs.intern_file(&path, crate::FileLanguage::Java);
        vfs.load_file(id).unwrap();
        let mut snapshot = vfs.snapshot_for_scanner();
        // Force a distinct stored mtime so a metadata-first check would see an
        // mtime change and wrongly classify the replacement directory as Modified.
        snapshot.files[0].mtime = Some(SystemTime::UNIX_EPOCH);

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();

        let KnownFileScan { events, unread } = scan_known_files_with_errors(&snapshot);
        assert!(events.is_empty(), "expected no events, got {events:?}");
        assert_eq!(unread, vec![path]);
    }
}
