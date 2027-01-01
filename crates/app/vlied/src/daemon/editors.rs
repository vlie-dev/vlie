// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Every editor session of this daemon, asked which files it holds with
//! unsaved changes (`REQ-0650`, `SPC-0755`): those the daemon serves itself,
//! and those that run in a worker and registered over the control channel.

use std::ffi::OsString;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use parking_lot::Mutex;
use rustc_hash::FxHashSet;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use vlie::daemon::{OverlayAnswer, OverlayQuery};
use vlie_ipc::{Message, Receiver, Sender};
use vlie_lsp_session::session::{SessionEndpoint, WorkspaceActor};

/// How long a worker may take to answer. It reads its buffers without a turn
/// of its main loop, so only a stuck or swapped out process takes longer.
const ANSWER_PATIENCE: Duration = Duration::from_secs(10);

/// How long a registration outlasts the daemon's stop. A draining daemon
/// kills a worker after five seconds, and until then the worker's editor may
/// still hold unsaved buffers.
pub const DRAIN_PATIENCE: Duration = Duration::from_secs(10);

/// How often a registration that can no longer be read looks whether its
/// worker is still there.
const PROBE_INTERVAL: Duration = Duration::from_secs(5);

/// What a session answers, or why it couldn't be asked.
pub type Answer = Result<Vec<(OsString, String)>, String>;

struct Query {
    paths: Vec<OsString>,
    reply: oneshot::Sender<Answer>,
}

/// The editor sessions that can hold unsaved buffers.
pub struct Editors {
    served: Mutex<Vec<Weak<SessionEndpoint>>>,
    workers: Mutex<Vec<mpsc::Sender<Query>>>,
    /// [`ANSWER_PATIENCE`], shorter in tests.
    patience: Duration,
    #[cfg(feature = "test-utils")]
    writer_lookups: std::sync::atomic::AtomicUsize,
}

impl Default for Editors {
    fn default() -> Self {
        Self::with_patience(ANSWER_PATIENCE)
    }
}

impl Editors {
    /// Create an editor registry with the given answer deadline.
    pub fn with_patience(patience: Duration) -> Self {
        Self {
            served: Mutex::default(),
            workers: Mutex::default(),
            patience,
            #[cfg(feature = "test-utils")]
            writer_lookups: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Editors {
    /// Count writer lookups made by the registry.
    #[cfg(feature = "test-utils")]
    pub fn writer_lookups(&self) -> usize {
        self.writer_lookups.load(Ordering::Relaxed)
    }

    /// Record a session this daemon serves itself.
    pub fn serve(&self, endpoint: &Arc<SessionEndpoint>) {
        let mut served = self.served.lock();
        served.retain(|session| session.strong_count() > 0);
        served.push(Arc::downgrade(endpoint));
    }

    /// The distinct writers of the live editor sessions, in registration order.
    pub fn served_writers(&self) -> Vec<Arc<WorkspaceActor>> {
        let mut writers = Vec::new();
        let mut seen = FxHashSet::default();
        for endpoint in self.served.lock().iter().filter_map(Weak::upgrade) {
            let Some(writer) = endpoint.attached_actor() else {
                continue;
            };
            #[cfg(feature = "test-utils")]
            self.writer_lookups.fetch_add(1, Ordering::Relaxed);
            // Each retained Arc keeps its identity alive throughout the scan.
            if seen.insert(Arc::as_ptr(&writer)) {
                writers.push(writer);
            }
        }
        writers
    }

    /// Which of `paths` any session holds with unsaved changes. Reads disk, so
    /// it blocks.
    fn served_overlays(&self, paths: &[OsString]) -> Vec<(OsString, String)> {
        let writers = self.served_writers();
        vlied_edit_commands::editor_session::among(
            writers.iter().flat_map(|writer| writer.unsaved_overlays()),
            paths,
        )
    }

    /// Ask every session which of `paths` it holds with unsaved changes.
    ///
    /// # Errors
    /// Returns an error if a registered worker can't be asked or doesn't
    /// answer.
    pub async fn unsaved(&self, paths: Vec<OsString>) -> Answer {
        let mut found = tokio::task::block_in_place(|| self.served_overlays(&paths));
        let workers = {
            let mut workers = self.workers.lock();
            workers.retain(|worker| !worker.is_closed());
            workers.clone()
        };
        for worker in workers {
            let (reply, answer) = oneshot::channel();
            let query = Query {
                paths: paths.clone(),
                reply,
            };
            // A registration that ended took its process's buffers with it.
            if worker.send(query).await.is_ok() {
                let answer = answer
                    .await
                    .map_err(|_| "an editor session couldn't be asked".to_owned())?;
                found.extend(answer?);
            }
        }
        Ok(found)
    }

    /// Carry the registration of one worker until its connection ends, or for
    /// [`DRAIN_PATIENCE`] after `stopping` turns true.
    pub async fn register(
        &self,
        id: u64,
        sender: &mut Sender,
        receiver: &mut Receiver,
        mut stopping: watch::Receiver<bool>,
    ) {
        // One query at a time: a full channel holds back the next writer until
        // the worker has answered the one in flight.
        let (queries, mut incoming) = mpsc::channel::<Query>(1);
        {
            let mut workers = self.workers.lock();
            workers.retain(|worker| !worker.is_closed());
            workers.push(queries);
        }
        let registered = Message::Progress {
            id,
            payload: Vec::new(),
        };
        if sender.send(&registered).await.is_err() {
            return;
        }
        let mut connection = Connection::new(id, sender, receiver, self.patience);
        let mut deadline = None;
        let mut probes = tokio::time::interval(PROBE_INTERVAL);
        probes.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                query = incoming.recv() => {
                    let Some(query) = query else { return };
                    let Some(answer) = connection.ask(query.paths).await else {
                        // The worker is gone, and its buffers with it.
                        drop(query.reply.send(Ok(Vec::new())));
                        break;
                    };
                    drop(query.reply.send(answer));
                }
                message = connection.receiver.receive(), if connection.broken.is_none() => {
                    match message {
                        // A late answer to a query that was given up.
                        Ok(Some(Message::Progress { .. })) => {}
                        Ok(Some(_)) => {
                            connection.broken = Some("unexpected message".to_owned());
                        }
                        Ok(None) => break,
                        Err(error) if error.is_unserved() => break,
                        Err(error) => connection.broken = Some(error.to_string()),
                    }
                }
                _ = probes.tick(), if connection.broken.is_some() => {
                    if !connection.probe().await {
                        break;
                    }
                }
                () = async { drop(stopping.wait_for(|s| *s).await); }, if deadline.is_none() => {
                    deadline = Some(Instant::now() + DRAIN_PATIENCE);
                }
                () = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)),
                    if deadline.is_some() => return,
            }
        }
        // Queries that waited behind the worker's end find nothing to hold.
        incoming.close();
        while let Ok(query) = incoming.try_recv() {
            drop(query.reply.send(Ok(Vec::new())));
        }
    }
}

/// The daemon's end of one registration.
pub struct Connection<'a> {
    id: u64,
    sender: &'a mut Sender,
    receiver: &'a mut Receiver,
    patience: Duration,
    /// Why nothing more can be read from a worker that may still run. Every
    /// query then fails, so its buffers are never taken for saved.
    broken: Option<String>,
}

impl<'a> Connection<'a> {
    /// Create a registration adapter over an established channel.
    pub fn new(
        id: u64,
        sender: &'a mut Sender,
        receiver: &'a mut Receiver,
        patience: Duration,
    ) -> Self {
        Self {
            id,
            sender,
            receiver,
            patience,
            broken: None,
        }
    }

    /// Send one query and wait for its answer: `None` once the worker is gone.
    pub async fn ask(&mut self, paths: Vec<OsString>) -> Option<Answer> {
        static NEXT_QUERY: AtomicU64 = AtomicU64::new(1);
        if let Some(why) = self.broken.clone() {
            return self.probe().await.then(|| Err(unusable(&why)));
        }
        let number = NEXT_QUERY.fetch_add(1, Ordering::Relaxed);
        let payload = match vlie::daemon::to_payload(&OverlayQuery { number, paths }) {
            Ok(payload) => payload,
            Err(error) => return Some(Err(unusable(&error.to_string()))),
        };
        let query = Message::Progress {
            id: self.id,
            payload,
        };
        let deadline = Instant::now() + self.patience;
        match tokio::time::timeout_at(deadline, self.sender.send(&query)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                return (!error.is_unserved()).then(|| Err(unusable(&error.to_string())));
            }
            Err(_) => return Some(Err("an editor session didn't accept the query".to_owned())),
        }
        loop {
            let Ok(message) = tokio::time::timeout_at(deadline, self.receiver.receive()).await
            else {
                return Some(Err("an editor session didn't answer".to_owned()));
            };
            let why = match message {
                Ok(Some(Message::Progress { payload, .. })) => {
                    return match vlie::daemon::from_payload::<OverlayAnswer>(&payload) {
                        Ok(answer) if answer.number == number => Some(Ok(answer.held)),
                        Ok(_) => continue,
                        Err(error) => Some(Err(unusable(&error.to_string()))),
                    };
                }
                Ok(Some(_)) => "unexpected message".to_owned(),
                Ok(None) => return None,
                Err(error) if error.is_unserved() => return None,
                Err(error) => error.to_string(),
            };
            let answer = Err(unusable(&why));
            self.broken = Some(why);
            return Some(answer);
        }
    }

    /// Whether the worker may still hold buffers. A timed-out probe leaves the
    /// registration intact until a disconnect.
    pub async fn probe(&mut self) -> bool {
        let probe = Message::Progress {
            id: self.id,
            payload: Vec::new(),
        };
        match tokio::time::timeout(self.patience, self.sender.send(&probe)).await {
            Ok(Err(error)) => !error.is_unserved(),
            Ok(Ok(())) | Err(_) => true,
        }
    }
}

fn unusable(why: &str) -> String {
    format!("an editor session couldn't be asked: {why}")
}
