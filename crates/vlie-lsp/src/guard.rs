// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The snapshot guard (REQ-8796, SPC-0260).
//!
//! A database write waits until every snapshot of the revision drops. A
//! run on an analysis thread drops its snapshot once Salsa's cancellation
//! reaches it, but a run still queued for a thread holds its snapshot until
//! a thread takes it, so a saturated pool would hold the write up. Every
//! snapshot handed to an analysis thread therefore waits in a [`Claim`]
//! the thread takes it from when the run starts. Before a main-loop write
//! that finds more than [`MAX_OUTSTANDING_SNAPSHOTS`] live, the guard drops
//! every snapshot no thread has claimed yet, and the write cancels the
//! runs that did.
//!
//! The guard never changes what a run answers. A run whose snapshot it
//! dropped ends cancelled, as the write would have cancelled it, and goes
//! on by its request's or job's cancellation rules: it asks the main loop
//! for a snapshot of the revision the write made, which the main loop
//! hands out only after the write, once every snapshot of the old revision
//! has dropped.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use vlie_salsa::VlieDatabase;

use crate::server::ServerState;
use crate::window;

/// Live snapshots a main-loop write tolerates before the guard drops the
/// unclaimed ones (REQ-8796).
pub(crate) const MAX_OUTSTANDING_SNAPSHOTS: usize = 16;

/// The window in which repeated breaches warn the user (REQ-8796).
const BREACH_WINDOW: Duration = Duration::from_secs(60);

/// Breaches within [`BREACH_WINDOW`] that warn the user (REQ-8796).
const WARN_BREACH_THRESHOLD: usize = 3;

/// A weak reference to a [`Claim`]'s snapshot slot so a superseding
/// cancellation can drop an unclaimed snapshot before an analysis thread takes
/// it (`REQ-1355`).
pub(crate) type ClaimSlot = Weak<Mutex<Option<VlieDatabase>>>;

/// A snapshot handed to an analysis thread, which the thread claims when
/// the run starts, unless the guard or a superseding request dropped it first.
pub(crate) struct Claim(Arc<Mutex<Option<VlieDatabase>>>);

impl Claim {
    /// The snapshot, or `None` when the guard or a superseding request dropped
    /// it before the run started.
    pub(crate) fn take(self) -> Option<VlieDatabase> {
        // The mutex holds only `Option<VlieDatabase>`, and every caller
        // performs a single `Option::take` with no intermediate state, so no
        // partial update can escape even if another thread poisoned the lock.
        self.0.lock().take()
    }

    /// A weak handle to this claim's snapshot slot.
    pub(crate) fn slot(&self) -> ClaimSlot {
        Arc::downgrade(&self.0)
    }

    /// Drop the snapshot held in `slot` if no analysis thread has claimed it
    /// yet. Returns whether it released a snapshot.
    pub(crate) fn release(slot: &ClaimSlot) -> bool {
        if let Some(slot) = slot.upgrade() {
            let snapshot = slot.lock().take();
            // Drop outside the slot's lock; another thread can take it
            // while the snapshot's storage is being released.
            snapshot.is_some()
        } else {
            false
        }
    }
}

/// The main-loop write a guard check comes before, which the breach log
/// names so a report of one says what the write was (REQ-8796).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Update {
    /// An open document's text, from `didOpen`, `didClose`, or the open
    /// documents put back after an index install or a reload.
    Document,
    /// A single open document edit from `didChange`, whose diagnostic cache
    /// invalidation is scoped to the edited file's cross-file surface.
    DocumentEdit,
    /// A file change from the disk: a watcher report, the scanner, a
    /// rescan or a membership change.
    Disk,
    /// The workspace index a scan built.
    Index,
    /// The classpath a build sync resolved.
    Classpath,
    /// A `.vlie.toml` change.
    Configuration,
    /// A reload, which replaces the database.
    Reload,
    /// The completion usage counts a collection gathered.
    UsageCounts,
    /// A memo sweep, which cancels every snapshot as a write does.
    Sweep,
    /// The proposed texts of a script's write turn, which the turn removes
    /// again.
    Gate,
}

impl Update {
    /// The write, as the breach log names it.
    fn describe(self) -> &'static str {
        match self {
            Update::Document | Update::DocumentEdit => "a document change",
            Update::Disk => "a disk change",
            Update::Index => "an index install",
            Update::Classpath => "a classpath install",
            Update::Configuration => "a configuration change",
            Update::Reload => "a reload",
            Update::UsageCounts => "a usage count update",
            Update::Sweep => "a memo sweep",
            Update::Gate => "a script's write turn",
        }
    }
}

/// What [`SnapshotGuard::breach`] did for a write that found more than
/// [`MAX_OUTSTANDING_SNAPSHOTS`] live snapshots.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Breach {
    /// Snapshots dropped before any analysis thread claimed them.
    pub(crate) released: usize,
    /// Breaches within [`BREACH_WINDOW`], this one included.
    pub(crate) breaches_in_window: usize,
    /// Whether this breach warns the user through `window/showMessage`.
    pub(crate) warn_user: bool,
}

/// The snapshots handed to analysis threads and the recent breaches
/// (REQ-8796).
#[derive(Default)]
pub(crate) struct SnapshotGuard {
    /// Each handed-off snapshot's slot. The run owns the slot, so one the
    /// runtime drops unrun drops its snapshot too.
    unclaimed: Vec<ClaimSlot>,
    /// Purge expired weak slots when the list doubles what the previous
    /// purge kept, making a burst of handoffs linear in its length.
    purge_at: usize,
    breaches: VecDeque<Instant>,
    last_warned: Option<Instant>,
}

impl SnapshotGuard {
    /// Hold `snapshot` for the run an analysis thread starts, so a breach
    /// can drop it while the run waits for a thread.
    pub(crate) fn hand_off(&mut self, snapshot: VlieDatabase) -> Claim {
        if self.unclaimed.len() >= self.purge_at {
            self.unclaimed.retain(|slot| {
                slot.upgrade().is_some_and(|slot| slot.lock().is_some())
            });
            if self.unclaimed.len().saturating_mul(4) < self.unclaimed.capacity() {
                self.unclaimed.shrink_to_fit();
            }
            self.purge_at = self
                .unclaimed
                .len()
                .saturating_mul(2)
                .max(MAX_OUTSTANDING_SNAPSHOTS);
        }
        let slot = Arc::new(Mutex::new(Some(snapshot)));
        self.unclaimed.push(Arc::downgrade(&slot));
        Claim(slot)
    }

    /// Drop every snapshot no analysis thread has claimed, and record the
    /// breach at `now`.
    pub(crate) fn breach(&mut self, now: Instant) -> Breach {
        let released = self.release_unclaimed();
        while self
            .breaches
            .front()
            .is_some_and(|&earlier| now.saturating_duration_since(earlier) > BREACH_WINDOW)
        {
            self.breaches.pop_front();
        }
        self.breaches.push_back(now);
        let breaches_in_window = self.breaches.len();
        let warn_user = breaches_in_window >= WARN_BREACH_THRESHOLD
            && self
                .last_warned
                .is_none_or(|prev| now.saturating_duration_since(prev) >= BREACH_WINDOW);
        if warn_user {
            self.last_warned = Some(now);
        }
        Breach {
            released,
            breaches_in_window,
            warn_user,
        }
    }

    /// Release every queued snapshot and reset the handoff list.
    fn release_unclaimed(&mut self) -> usize {
        self.purge_at = MAX_OUTSTANDING_SNAPSHOTS;
        std::mem::take(&mut self.unclaimed)
            .into_iter()
            .filter(Claim::release)
            .count()
    }
}

impl Drop for SnapshotGuard {
    fn drop(&mut self) {
        self.release_unclaimed();
    }
}

impl ServerState {
    /// Guard `update`, the main-loop write about to happen, against runaway
    /// snapshots (REQ-8796). Call it only before a write that changes an
    /// input, as a write is what waits on the snapshots. It also counts the
    /// write in `db_mutations`, which tells a deferred request a write
    /// landed.
    pub(crate) fn before_db_mutation(&mut self, update: Update) {
        match update {
            Update::UsageCounts | Update::Sweep => {}
            Update::DocumentEdit => {
                self.workspace.diagnostics.lock().bump_generation();
            }
            Update::Document
            | Update::Disk
            | Update::Index
            | Update::Classpath
            | Update::Configuration
            | Update::Reload
            | Update::Gate => {
                self.workspace.diagnostics.lock().clear();
            }
        }
        self.workspace.db_mutations += 1;
        self.workspace.gates.before_write();
        self.guard_snapshots(update, Instant::now());
    }

    /// The check of [`Self::before_db_mutation`] at `now`, with the breach it
    /// recorded, if any. A semantic gate calls it alone, because its writes
    /// leave the workspace at the revision it was.
    pub(crate) fn guard_snapshots(&mut self, update: Update, now: Instant) -> Option<Breach> {
        let outstanding = self.workspace.db.outstanding_snapshots();
        if outstanding <= MAX_OUTSTANDING_SNAPSHOTS {
            return None;
        }
        // Read before the breach releases any snapshot: each permit taken
        // backs one handle background work holds, and the rest are
        // interactive requests' (REQ-1300).
        let background = self.background.as_ref().map_or_else(String::new, |budget| {
            format!(
                ", {} of {} background permits taken",
                budget.taken(),
                budget.slots()
            )
        });
        let breach = self.workspace.snapshots.breach(now);
        window::log_warning(
            &self.client,
            format!(
                "{outstanding} database snapshots were live at {} (limit \
                 {MAX_OUTSTANDING_SNAPSHOTS}{background}): released {} queued for analysis \
                 and cancelled the {} claimed",
                update.describe(),
                breach.released,
                outstanding.saturating_sub(breach.released),
            ),
        );
        if breach.warn_user {
            window::show_warning(
                &self.client,
                format!(
                    "Vlie cancelled analysis {} times in 60 seconds because more than \
                     {MAX_OUTSTANDING_SNAPSHOTS} database snapshots were live during an update",
                    breach.breaches_in_window,
                ),
            );
        }
        Some(breach)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    mod reference_retries;
    mod wire_server;

    use std::sync::mpsc;

    use gen_lsp_types::{LspRequestMethod, MessageDirection, Request};
    use salsa::Database;
    use serde_json::{Value, json};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};
    use tokio::sync::mpsc::{Receiver, Sender, channel};
    use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

    use super::*;
    use crate::bridge::Client;
    use crate::capabilities::CapabilityFilter;

    /// How long one wait for a wire message lasts before the test fails.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Bounded frame queue for [`Wire`]; if a test stops draining messages,
    /// `read_frames` applies backpressure on the duplex pipe rather than
    /// growing memory without bound.
    const WIRE_CAPACITY: usize = 256;

    /// The client end of an in-memory pipe to a server or a bare main loop.
    pub(crate) struct Wire {
        writer: tokio::io::WriteHalf<DuplexStream>,
        incoming: Receiver<Value>,
        /// Every message [`Wire::response`] passed over, in arrival order.
        seen: Vec<Value>,
    }

    enum UsageCollectionRunning {}

    impl Request for UsageCollectionRunning {
        type Params = Value;
        type Result = bool;
        const METHOD: LspRequestMethod<'static> =
            LspRequestMethod::Custom("test/usageCollectionRunning");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    impl Wire {
        /// A client that talks to nothing: the main loop it belongs to has no
        /// handlers, so the wire carries exactly what a [`ServerState`] built
        /// on the client sends.
        pub(crate) fn capture() -> (Client, Wire) {
            let (client_io, server_io) = tokio::io::duplex(1 << 16);
            let (server_read, server_write) = tokio::io::split(server_io);
            let (main_loop, socket) =
                async_lsp::MainLoop::new_server(|_| async_lsp::router::Router::new(()));
            tokio::spawn(async move {
                let _ = main_loop
                    .run(
                        futures::io::BufReader::new(server_read.compat()),
                        server_write.compat_write(),
                    )
                    .await;
            });
            let client = Client::new(socket, Arc::new(CapabilityFilter::new()));
            (client, Wire::over(client_io))
        }

        fn over(client_io: DuplexStream) -> Wire {
            let (reader, writer) = tokio::io::split(client_io);
            let (sender, incoming) = channel(WIRE_CAPACITY);
            tokio::spawn(read_frames(BufReader::new(reader), sender));
            Wire {
                writer,
                incoming,
                seen: Vec::new(),
            }
        }

        /// Send `message` as one frame.
        pub(crate) async fn send(&mut self, message: Value) {
            let body = message.to_string();
            let frame = format!("Content-Length: {}\r\n\r\n{body}", body.len());
            let written = self.writer.write_all(frame.as_bytes()).await;
            assert!(written.is_ok(), "the server closed the pipe");
        }

        /// Send request `id` with `method` and `params`.
        pub(crate) async fn send_request(&mut self, id: i64, method: &str, params: Value) {
            self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
                .await;
        }

        /// Send notification `method`.
        pub(crate) async fn notify(&mut self, method: &str, params: Value) {
            self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}))
                .await;
        }

        /// Initialize a client with no capabilities and no workspace.
        pub(crate) async fn initialize(&mut self) {
            self.initialize_with(json!({"processId": null, "capabilities": {}}))
                .await;
        }

        /// Initialize a client with `params`.
        pub(crate) async fn initialize_with(&mut self, params: Value) {
            self.send_request(0, "initialize", params).await;
            let initialized = self.response(0).await;
            assert!(initialized.get("result").is_some(), "{initialized}");
            self.notify("initialized", json!({})).await;
        }

        /// Initialize a rootless session and wait until it loads the platform.
        pub(crate) async fn initialize_full(&mut self, capabilities: Value) {
            self.initialize_ready(json!({
                "processId": null,
                "capabilities": capabilities,
                "trace": "messages"
            }))
            .await;
        }

        /// Initialize a session with `params`, which must trace messages,
        /// and wait until it indexes its folders, or loads the platform
        /// when it has none.
        pub(crate) async fn initialize_ready(&mut self, params: Value) {
            self.initialize_with(params).await;
            loop {
                let message = self.next().await;
                if message["method"] == "$/logTrace"
                    && message["params"]["message"]
                        .as_str()
                        .is_some_and(|text| text.starts_with("indexed "))
                {
                    return;
                }
                if message.get("id").is_some() && message.get("method").is_some() {
                    self.send(json!({"jsonrpc": "2.0", "id": message["id"], "result": null}))
                        .await;
                }
                self.seen.push(message);
            }
        }

        /// Let index and usage refreshes settle before holding a snapshot.
        pub(crate) async fn wait_for_usage_collection(&mut self) {
            tokio::time::timeout(PATIENCE, async {
                loop {
                    self.send_request(-1, "test/usageCollectionRunning", Value::Null)
                        .await;
                    let response = self.response(-1).await;
                    match response["result"].as_bool() {
                        Some(false) => break,
                        Some(true) => tokio::time::sleep(Duration::from_millis(5)).await,
                        None => panic!("missing usage collection status: {response}"),
                    }
                }
            })
            .await
            .expect("usage collection settled");
        }

        /// The response to request `id`, answering every server request on the
        /// way with `null`, as a client does.
        pub(crate) async fn response(&mut self, id: i64) -> Value {
            self.until(|message| {
                message.get("id") == Some(&json!(id)) && message.get("method").is_none()
            })
            .await
        }

        /// The first message `matches` accepts, from those
        /// [`Wire::response`] passed over or the next to arrive, answering
        /// every server request on the way with `null`, as a client does.
        pub(crate) async fn until(&mut self, matches: impl Fn(&Value) -> bool) -> Value {
            if let Some(index) = self.seen.iter().position(&matches) {
                return self.seen.remove(index);
            }
            loop {
                let message = self.next().await;
                if matches(&message) {
                    return message;
                }
                if message.get("id").is_some() && message.get("method").is_some() {
                    self.send(json!({"jsonrpc": "2.0", "id": message["id"], "result": null}))
                        .await;
                }
                self.seen.push(message);
            }
        }

        /// Drop the messages passed over so far.
        pub(crate) fn forget_seen(&mut self) {
            self.seen.clear();
        }

        /// The messages [`Wire::response`] passed over.
        pub(crate) fn seen(&self) -> &[Value] {
            &self.seen
        }

        /// The next message, failing the test after [`PATIENCE`].
        async fn next(&mut self) -> Value {
            match tokio::time::timeout(PATIENCE, self.incoming.recv()).await {
                Ok(Some(message)) => message,
                Ok(None) => panic!("the server closed the pipe"),
                Err(_) => panic!(
                    "no message within {PATIENCE:?}; passed over {:?}",
                    self.seen
                ),
            }
        }
    }

    /// Parse frames from `reader` into `incoming` until the pipe closes.
    async fn read_frames(
        mut reader: BufReader<tokio::io::ReadHalf<DuplexStream>>,
        incoming: Sender<Value>,
    ) {
        loop {
            let mut length = None;
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.strip_prefix("Content-Length: ") {
                    length = value.trim().parse::<usize>().ok();
                }
            }
            let Some(length) = length else {
                return;
            };
            let mut body = vec![0; length];
            if reader.read_exact(&mut body).await.is_err() {
                return;
            }
            let Ok(message) = serde_json::from_slice(&body) else {
                return;
            };
            if incoming.send(message).await.is_err() {
                return;
            }
        }
    }

    /// REQ-8796: the third breach within 60 seconds warns, a fourth within
    /// the minute after a warning doesn't, a breach once it passed warns
    /// again, and three breaches spread over more than 60 seconds never do.
    #[test]
    fn three_breaches_within_sixty_seconds_warn_once_a_minute() {
        let t0 = Instant::now();
        let at = |seconds| t0 + Duration::from_secs(seconds);
        let mut guard = SnapshotGuard::default();
        let windows: Vec<(usize, bool)> = [0, 10, 20, 30, 85, 88]
            .into_iter()
            .map(|seconds| {
                let breach = guard.breach(at(seconds));
                (breach.breaches_in_window, breach.warn_user)
            })
            .collect();
        assert_eq!(
            windows,
            [
                (1, false),
                (2, false),
                (3, true),
                (4, false),
                // 30 s and 85 s are still in the window, 0 s to 20 s aren't.
                (2, false),
                (3, true),
            ]
        );

        let mut spread = SnapshotGuard::default();
        assert!(!spread.breach(at(0)).warn_user);
        assert!(!spread.breach(at(30)).warn_user);
        let expired = spread.breach(at(61));
        assert_eq!(expired.breaches_in_window, 2);
        assert!(!expired.warn_user);
    }

    /// Handing off a burst of live snapshots scans at most a geometric
    /// series of slots, and a later purge discards dropped claims.
    #[test]
    fn handoff_purges_only_when_the_slots_double() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let mut live = Vec::new();
        let mut purges = 0;
        for _ in 0..256 {
            let before = guard.purge_at;
            live.push(guard.hand_off(db.clone()));
            if before != guard.purge_at {
                purges += 1;
            }
        }
        assert_eq!(purges, 5);
        drop(live);
        let queued = guard.hand_off(db.clone());
        assert_eq!(guard.unclaimed.len(), 1);
        assert_eq!(guard.purge_at, MAX_OUTSTANDING_SNAPSHOTS);
        drop(queued);
    }

    /// Ending the workspace releases the queued snapshots before the writer
    /// cancels its revision, even if all analysis threads are busy.
    #[test]
    fn dropping_the_guard_releases_queued_snapshots() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let claim = guard.hand_off(db.clone());
        assert_eq!(db.outstanding_snapshots(), 1);
        drop(guard);
        assert_eq!(db.outstanding_snapshots(), 0);
        assert!(claim.take().is_none());
    }

    /// REQ-8796: a breach drops the snapshot of a run no thread claimed, so
    /// a write needn't wait for one, and leaves the claimed one to the
    /// write's cancellation.
    #[test]
    fn a_breach_drops_only_unclaimed_snapshots() {
        let db = VlieDatabase::new();
        let mut guard = SnapshotGuard::default();
        let queued = guard.hand_off(db.clone());
        let started = guard.hand_off(db.clone());
        let running = started.take().unwrap();
        assert_eq!(db.outstanding_snapshots(), 2);

        assert_eq!(guard.breach(Instant::now()).released, 1);
        assert_eq!(db.outstanding_snapshots(), 1);
        assert!(queued.take().is_none(), "the run finds its snapshot gone");
        drop(running);
        assert_eq!(db.outstanding_snapshots(), 0);
    }

    /// REQ-8796: sixteen live snapshots at a write leave the guard idle,
    /// with nothing logged or shown.
    #[tokio::test]
    async fn sixteen_snapshots_leave_the_guard_idle() {
        let (client, mut wire) = Wire::capture();
        let mut state = ServerState::new(client);
        let held: Vec<_> = (0..MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        assert_eq!(
            state.guard_snapshots(Update::Document, Instant::now()),
            None
        );
        // The pipe keeps the order, so the marker shows nothing came first.
        window::log_warning(&state.client, "end of notifications");
        let marker = wire.next().await;
        assert_eq!(marker["params"]["message"], "end of notifications");
        drop(held);
    }

    /// REQ-8796: a breach log names the update, the background permits
    /// taken, read before the breach releases any, the queued snapshots it
    /// released and the claimed ones the write cancels.
    #[tokio::test]
    async fn a_breach_log_counts_the_handles_and_permits() {
        let (client, mut wire) = Wire::capture();
        let mut state = ServerState::new(client);
        let budget = crate::priority::PriorityLayer::new(32).budget();
        let permits: Vec<_> = (0..5).map(|_| budget.pool().try_acquire_owned()).collect();
        assert!(permits.iter().all(Result::is_ok));
        state.background = Some(budget);
        // Three runs wait for a thread and fourteen hold their snapshots.
        let queued: Vec<_> = (0..3)
            .map(|_| {
                let snapshot = state.snapshot();
                state.workspace.snapshots.hand_off(snapshot)
            })
            .collect();
        let claimed: Vec<_> = (0..14).map(|_| state.snapshot()).collect();
        let breach = state.guard_snapshots(Update::Disk, Instant::now());
        assert_eq!(breach.map(|b| b.released), Some(3));
        let logged = wire.next().await;
        assert_eq!(
            logged["params"]["message"],
            "17 database snapshots were live at a disk change (limit 16, 5 of 32 background \
             permits taken): released 3 queued for analysis and cancelled the 14 claimed",
            "{logged}"
        );
        assert_eq!(state.workspace.db.outstanding_snapshots(), 14);
        drop((queued, claimed, permits));
    }

    /// REQ-8796: each write past 16 live snapshots logs a warning, and the
    /// third within 60 seconds also shows one, but a fourth within the
    /// minute shows none.
    #[tokio::test]
    async fn breaches_log_and_the_third_in_a_minute_warns() {
        let (client, mut wire) = Wire::capture();
        let mut state = ServerState::new(client);
        let held: Vec<_> = (0..=MAX_OUTSTANDING_SNAPSHOTS)
            .map(|_| state.snapshot())
            .collect();
        let t0 = Instant::now();
        let mut methods = Vec::new();
        for seconds in [0, 10, 20, 30] {
            let breach = state.guard_snapshots(Update::Document, t0 + Duration::from_secs(seconds));
            assert!(breach.is_some(), "a breach at {seconds} s");
        }
        window::log_warning(&state.client, "end of notifications");
        loop {
            let message = wire.next().await;
            if message["params"]["message"] == "end of notifications" {
                break;
            }
            assert_eq!(message["params"]["type"], 2, "{message}");
            methods.push(message["method"].as_str().unwrap_or_default().to_owned());
        }
        assert_eq!(
            methods,
            [
                "window/logMessage",
                "window/logMessage",
                "window/logMessage",
                // The notice is logged too, since the client doesn't log a popup.
                "window/logMessage",
                "window/showMessage",
                "window/logMessage",
            ]
        );
        drop(held);
    }

    /// The text the held document opens with.
    const OPENED: &str = "class A {}";

    /// A test request whose runs on the opened text hold their snapshot
    /// until a write cancels them, and whose runs on the edited text answer
    /// it.
    enum HeldText {}

    impl Request for HeldText {
        type Params = Value;
        type Result = Option<String>;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/heldText");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// Hold `db` until a write cancels it, telling `started` first. A run
    /// still holding it after 30 s returns, so a broken test fails rather
    /// than hangs.
    pub(crate) fn hold_until_cancelled(db: &VlieDatabase, started: &mpsc::Sender<()>) {
        let _ = started.send(());
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            db.unwind_if_revision_cancelled();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// REQ-8796, REQ-9818, REQ-9922: an edit that finds 17 live snapshots
    /// logs the breach, and the request it cancelled still answers on the
    /// edited text, never with `ContentModified`.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_edit_past_the_limit_still_answers_on_the_new_text() {
        let (started, holding) = mpsc::channel();
        // A job takes its snapshot only once it has a background permit,
        // so the budget must fit every holder beside the server's own jobs,
        // which may still hold permits, for the write to find them all live.
        let budget = crate::priority::PriorityLayer::new(2 * MAX_OUTSTANDING_SNAPSHOTS);
        let mut wire = Wire::serve_with_priority(&budget, move |router| {
            router.request::<HeldText, _>(move |state, params: Value| {
                let file = params["uri"]
                    .as_str()
                    .and_then(|uri| crate::uri::to_path(&gen_lsp_types::Uri(uri.to_owned())))
                    .and_then(|path| state.workspace.vfs.lookup(&path));
                // Sixteen jobs hold the revision with the request's run.
                for _ in 0..MAX_OUTSTANDING_SNAPSHOTS {
                    let started = started.clone();
                    crate::executor::spawn_job(
                        state,
                        "held",
                        crate::executor::Reruns::NEVER,
                        move |db| hold_until_cancelled(db, &started),
                    );
                }
                // The request's run holds only the opened revision, so the
                // run after the edit answers whether the write cancelled it
                // on a thread or dropped it before a thread took it.
                let started = started.clone();
                crate::executor::request_snapshot::<HeldText, _, _>(state, move |db| {
                    let source = db.lookup_file(file?)?;
                    let text = source.content(db).to_string();
                    if text == OPENED {
                        hold_until_cancelled(db, &started);
                    }
                    Some(text)
                })
            });
        });
        // Platform loading can invalidate held snapshots independently of the edit.
        wire.initialize_full(json!({})).await;
        let uri = "file:///held/A.java";
        wire.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri, "languageId": "java", "version": 1, "text": OPENED
                }
            }),
        )
        .await;
        // The open's usage collection ends in an internal change, which a
        // request it overlaps answers with `ContentModified` (REQ-9817).
        wire.wait_for_usage_collection().await;
        wire.send(
            json!({"jsonrpc": "2.0", "id": 7, "method": "test/heldText", "params": {"uri": uri}}),
        )
        .await;
        // Every run took its snapshot when the request was handled, before
        // the edit below, whether or not an analysis thread has started it:
        // any queued run still holds a snapshot. One run holding a thread
        // is enough to know the runs are live; none returns before the write
        // cancels it.
        holding
            .recv_timeout(Duration::from_secs(30))
            .expect("a run holds its snapshot");
        wire.notify(
            "textDocument/didChange",
            json!({
                "textDocument": {"uri": uri, "version": 2},
                "contentChanges": [{"text": "class B {}"}]
            }),
        )
        .await;
        let answered = wire.response(7).await;
        assert_eq!(answered["result"], "class B {}", "{answered}");
        // The log names the update and the budget's 32 permits; the
        // numbers it gives are checked where they are known exactly.
        let logged = |text: &str| {
            text.contains("database snapshots were live at a document change")
                && text.contains("of 32 background permits taken")
        };
        assert!(
            wire.seen()
                .iter()
                .any(|m| m["method"] == "window/logMessage"
                    && m["params"]["message"].as_str().is_some_and(logged)),
            "the breach is logged with the update that found it: {:?}",
            wire.seen()
        );
    }

    /// REQ-1031: even below `MAX_OUTSTANDING_SNAPSHOTS`, a snapshot handed to
    /// an analysis worker thread is cancelled by a main-loop write so the
    /// writer never blocks on a same-thread handle and completes once the
    /// worker unwinds and drops its snapshot.
    #[tokio::test]
    async fn main_loop_write_cancels_in_flight_worker_snapshot_below_limit() {
        use salsa::Database as _;
        use std::sync::mpsc;
        use vlie_common::{FileId, Language};
        use vlie_salsa::{Durability, VfsChange, apply_vfs_changes};

        let mut state = ServerState::for_test();
        let file = FileId::new(1);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::create(
                file,
                "class A {}".into(),
                Language::Java,
                "/w/A.java".into(),
                Durability::LOW,
            )],
        );

        let claim = state.workspace.snapshots.hand_off(state.snapshot());
        let (entered_tx, entered_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let snap = claim
                .take()
                .expect("single snapshot below limit is claimed");
            entered_tx.send(()).unwrap();
            loop {
                if let Err(cancelled) =
                    salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                        snap.unwind_if_revision_cancelled();
                    }))
                {
                    drop(snap);
                    return cancelled;
                }
                std::thread::yield_now();
            }
        });

        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker claimed snapshot");
        assert_eq!(state.workspace.db.outstanding_snapshots(), 1);
        assert!(
            state
                .guard_snapshots(Update::Document, Instant::now())
                .is_none(),
            "single snapshot stays below MAX_OUTSTANDING_SNAPSHOTS"
        );

        // Main-loop write must cancel the worker snapshot and complete cleanly.
        state.before_db_mutation(Update::Document);
        apply_vfs_changes(
            &mut state.workspace.db,
            &[VfsChange::modify(
                file,
                "class A { int x; }".into(),
                Durability::LOW,
            )],
        );
        let cancelled = worker.join().expect("worker joined cleanly");
        assert!(matches!(cancelled, vlie_salsa::Cancelled::PendingWrite));
        assert_eq!(state.workspace.db.outstanding_snapshots(), 0);
    }
}
