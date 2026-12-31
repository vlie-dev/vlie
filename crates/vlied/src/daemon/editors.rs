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
use vlie_lsp::session::{SessionEndpoint, WorkspaceActor};

/// How long a worker may take to answer. It reads its buffers without a turn
/// of its main loop, so only a stuck or swapped out process takes longer.
const ANSWER_PATIENCE: Duration = Duration::from_secs(10);

/// How long a registration outlasts the daemon's stop. A draining daemon
/// kills a worker after five seconds, and until then the worker's editor may
/// still hold unsaved buffers.
const DRAIN_PATIENCE: Duration = Duration::from_secs(10);

/// How often a registration that can no longer be read looks whether its
/// worker is still there.
const PROBE_INTERVAL: Duration = Duration::from_secs(5);

/// What a session answers, or why it couldn't be asked.
type Answer = Result<Vec<(OsString, String)>, String>;

struct Query {
    paths: Vec<OsString>,
    reply: oneshot::Sender<Answer>,
}

/// The editor sessions that can hold unsaved buffers.
pub(super) struct Editors {
    served: Mutex<Vec<Weak<SessionEndpoint>>>,
    workers: Mutex<Vec<mpsc::Sender<Query>>>,
    /// [`ANSWER_PATIENCE`], shorter in tests.
    patience: Duration,
    #[cfg(test)]
    writer_lookups: std::sync::atomic::AtomicUsize,
}

impl Default for Editors {
    fn default() -> Self {
        Self {
            served: Mutex::default(),
            workers: Mutex::default(),
            patience: ANSWER_PATIENCE,
            #[cfg(test)]
            writer_lookups: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl Editors {
    /// Record a session this daemon serves itself.
    pub(super) fn serve(&self, endpoint: &Arc<SessionEndpoint>) {
        let mut served = self.served.lock();
        served.retain(|session| session.strong_count() > 0);
        served.push(Arc::downgrade(endpoint));
    }

    /// The distinct writers of the live editor sessions, in registration order.
    fn served_writers(&self) -> Vec<Arc<WorkspaceActor>> {
        let mut writers = Vec::new();
        let mut seen = FxHashSet::default();
        for endpoint in self.served.lock().iter().filter_map(Weak::upgrade) {
            let Some(writer) = endpoint.attached_actor() else {
                continue;
            };
            #[cfg(test)]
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
        vlied::editor_session::among(
            writers.iter().flat_map(|writer| writer.unsaved_overlays()),
            paths,
        )
    }

    /// Ask every session which of `paths` it holds with unsaved changes.
    ///
    /// # Errors
    /// Returns an error if a registered worker can't be asked or doesn't
    /// answer.
    pub(super) async fn unsaved(&self, paths: Vec<OsString>) -> Answer {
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
    pub(super) async fn register(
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
        let mut connection = Connection {
            id,
            sender,
            receiver,
            patience: self.patience,
            broken: None,
        };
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
struct Connection<'a> {
    id: u64,
    sender: &'a mut Sender,
    receiver: &'a mut Receiver,
    patience: Duration,
    /// Why nothing more can be read from a worker that may still run. Every
    /// query then fails, so its buffers are never taken for saved.
    broken: Option<String>,
}

impl Connection<'_> {
    /// Send one query and wait for its answer: `None` once the worker is gone.
    async fn ask(&mut self, paths: Vec<OsString>) -> Option<Answer> {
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
    async fn probe(&mut self) -> bool {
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

#[cfg(test)]
mod tests {
    use tokio::task::JoinHandle;
    use vlie_ipc::{Channel, Listener, Token, connect_at};

    use super::*;

    #[test]
    fn shared_editor_writers_are_selected_once_in_registration_order() {
        let editors = Editors::default();
        let writers: Vec<_> = (0..4).map(|_| WorkspaceActor::new().unwrap()).collect();
        let mut endpoints = Vec::new();
        for writer in writers.iter().cycle().take(32) {
            let endpoint = SessionEndpoint::new(|_, _, _| Ok(()));
            endpoint.set_actor(writer.clone());
            editors.serve(&endpoint);
            endpoints.push(endpoint);
        }
        let unattached = SessionEndpoint::new(|_, _, _| Ok(()));
        editors.serve(&unattached);
        let disconnected = SessionEndpoint::new(|_, _, _| Ok(()));
        disconnected.set_actor(WorkspaceActor::new().unwrap());
        editors.serve(&disconnected);
        drop(disconnected);

        let selected = editors.served_writers();
        assert_eq!(selected.len(), writers.len());
        assert!(
            selected
                .iter()
                .zip(&writers)
                .all(|(a, b)| Arc::ptr_eq(a, b))
        );
        assert_eq!(
            editors.writer_lookups.load(Ordering::Relaxed),
            endpoints.len()
        );
    }

    struct Registration {
        editors: Arc<Editors>,
        worker: Channel,
        stop: watch::Sender<bool>,
        daemon: JoinHandle<()>,
    }

    /// A registered worker whose end of the connection the test drives.
    async fn registration() -> Registration {
        let token = Token::new("token").unwrap();
        let listener =
            Listener::bind_at(&"tcp://127.0.0.1:0".parse().unwrap(), Some(token.clone()))
                .await
                .unwrap();
        let address = format!("tcp://127.0.0.1:{}", listener.port().unwrap())
            .parse()
            .unwrap();
        let editors = Arc::new(Editors {
            patience: Duration::from_millis(500),
            ..Editors::default()
        });
        let (stop, stopping) = watch::channel(false);
        let served = Arc::clone(&editors);
        let daemon = tokio::spawn(async move {
            let channel = listener.accept().await.unwrap().handshake().await.unwrap();
            let (mut sender, mut receiver) = channel.split();
            served
                .register(1, &mut sender, &mut receiver, stopping)
                .await;
        });
        let mut worker = connect_at(&address, "test", Some(&token)).await.unwrap();
        assert!(matches!(
            worker.receive().await.unwrap(),
            Some(Message::Progress { .. })
        ));
        Registration {
            editors,
            worker,
            stop,
            daemon,
        }
    }

    fn ask(editors: &Arc<Editors>, path: &str) -> JoinHandle<Answer> {
        let editors = Arc::clone(editors);
        let paths = vec![OsString::from(path)];
        tokio::spawn(async move { editors.unsaved(paths).await })
    }

    async fn query(worker: &mut Channel) -> OverlayQuery {
        match worker.receive().await.unwrap() {
            Some(Message::Progress { payload, .. }) => {
                vlie::daemon::from_payload(&payload).unwrap()
            }
            other => panic!("no query: {other:?}"),
        }
    }

    async fn send(worker: &mut Channel, payload: Vec<u8>) {
        worker
            .send(&Message::Progress { id: 1, payload })
            .await
            .unwrap();
    }

    /// Answer the next query with one held file.
    async fn assert_answers(registration: &mut Registration) {
        let asked = ask(&registration.editors, "/a");
        let query = query(&mut registration.worker).await;
        let held = vec![(OsString::from("/a"), "session".to_owned())];
        let answer = OverlayAnswer {
            number: query.number,
            held: held.clone(),
        };
        let payload = vlie::daemon::to_payload(&answer).unwrap();
        send(&mut registration.worker, payload).await;
        assert_eq!(asked.await.unwrap(), Ok(held));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_worker_that_does_not_answer_refuses_and_stays_registered() {
        let mut registration = registration().await;
        let asked = ask(&registration.editors, "/a");
        let _unanswered = query(&mut registration.worker).await;

        let refused = asked.await.unwrap().unwrap_err();

        assert!(refused.contains("didn't answer"), "{refused}");
        assert_answers(&mut registration).await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_worker_that_stops_reading_cannot_block_a_query_or_probe() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempfile::Builder::new()
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in("/tmp")
            .unwrap();
        let endpoint =
            vlie_ipc::Endpoint::in_directory("overlay-backpressure", directory.path()).unwrap();
        let listener = endpoint.bind().unwrap();
        let (server, worker) = tokio::join!(
            async { listener.accept().await.unwrap().handshake().await.unwrap() },
            endpoint.connect(),
        );
        let worker = worker.unwrap();
        let (mut sender, mut receiver) = server.split();
        let mut connection = Connection {
            id: 1,
            sender: &mut sender,
            receiver: &mut receiver,
            patience: Duration::from_millis(100),
            broken: None,
        };
        // The worker is alive but does not drain its socket. A frame well
        // within the wire limit exceeds the Unix socket's send buffer.
        let path = OsString::from("a".repeat(3 * 1024 * 1024));
        let refused = tokio::time::timeout(Duration::from_secs(2), connection.ask(vec![path]))
            .await
            .expect("the query deadline includes sending")
            .unwrap()
            .unwrap_err();
        assert!(refused.contains("didn't accept"), "{refused}");
        assert!(
            tokio::time::timeout(Duration::from_secs(2), connection.probe())
                .await
                .expect("probing is bounded")
        );
        drop(worker);
        assert!(!connection.probe().await);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unreadable_answer_refuses_and_stays_registered() {
        let mut registration = registration().await;
        let asked = ask(&registration.editors, "/a");
        let _query = query(&mut registration.worker).await;
        send(&mut registration.worker, vec![0xff; 3]).await;

        assert!(asked.await.unwrap().is_err());
        assert_answers(&mut registration).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_query_too_large_to_send_refuses_and_stays_registered() {
        let mut registration = registration().await;
        let huge = "a".repeat(9 * 1024 * 1024);

        assert!(ask(&registration.editors, &huge).await.unwrap().is_err());

        assert_answers(&mut registration).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_protocol_error_refuses_every_later_query_while_the_worker_runs() {
        let mut registration = registration().await;
        let asked = ask(&registration.editors, "/a");
        let _query = query(&mut registration.worker).await;
        registration
            .worker
            .send(&Message::Cancel { id: 1 })
            .await
            .unwrap();

        assert!(asked.await.unwrap().is_err());
        assert!(ask(&registration.editors, "/a").await.unwrap().is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_worker_that_leaves_holds_nothing() {
        let Registration {
            editors,
            mut worker,
            daemon,
            stop: _stop,
        } = registration().await;
        let asked = ask(&editors, "/a");
        let _query = query(&mut worker).await;
        drop(worker);

        assert_eq!(asked.await.unwrap(), Ok(Vec::new()));
        daemon.await.unwrap();
        assert_eq!(ask(&editors, "/a").await.unwrap(), Ok(Vec::new()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_draining_daemon_still_asks_and_then_lets_go() {
        let mut registration = registration().await;
        registration.stop.send_replace(true);
        assert_answers(&mut registration).await;

        tokio::time::timeout(DRAIN_PATIENCE * 2, registration.daemon)
            .await
            .expect("the registration ends")
            .unwrap();
    }
}
