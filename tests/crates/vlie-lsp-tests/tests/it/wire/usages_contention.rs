// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A server whose workspace store another writer holds, as another process
//! or a slow disk can for seconds: what lands meanwhile, and what the counts
//! and the store tell once the writer lets go (REQ-6049, REQ-9909).

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::oneshot;
use vlie_core::ContentHash;
use vlie_item_tree::persist::{CheckoutStore, StoreEntry};
use vlie_lsp_execution::SnapshotRequest;
use vlie_lsp_scheduling::revisions::SnapshotVersion;
use vlie_vfs::ChangeKind;

use super::Wire;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_session::server::ServerState;

/// How long one state of the server may take to come.
const PATIENCE: Duration = Duration::from_secs(30);

/// Work for the main loop, sent as an event. The server's own watcher sends
/// its reports that way, and they still arrive once the client asked it to
/// shut down, when it answers no other message.
struct OnLoop(Box<dyn FnOnce(&mut ServerState) + Send>);

/// The asks of the run that asked last, which are all of one revision. Only
/// the collection and the shutdown flush ask the main loop here, because the
/// client pulls its diagnostics.
#[derive(Default)]
struct Asks {
    revision: SnapshotVersion,
    answered: usize,
}

impl Asks {
    /// The asks of a run that waits on the store with its first values: one
    /// before it records its files, one for the snapshot it encodes the
    /// values on, and one just before it writes them.
    const WRITING: usize = 3;

    fn answer(&mut self, state: &mut ServerState, request: SnapshotRequest) {
        let revision = state.snapshot_version();
        if revision != self.revision {
            *self = Self {
                revision,
                answered: 0,
            };
        }
        self.answered += 1;
        let identity = state.workspace.rebuilds.identity();
        request.deliver(&identity, state.snapshot_access());
    }
}

/// What the main loop holds of one file when a message's turn comes.
struct Look {
    /// The collections started so far.
    jobs: u64,
    /// Whether no collection runs or waits for edits to pause.
    idle: bool,
    /// The file's text.
    text: Arc<str>,
    /// The entry the store holds the file's values under.
    entry: StoreEntry,
    /// Whether the file's handle names every content table for its text.
    attached: bool,
    /// The uses of `A.g` counted.
    uses: Option<u32>,
}

impl Look {
    fn at(state: &ServerState, path: &Path) -> Self {
        let file = state.workspace.vfs.lookup(path).expect("a tracked file");
        let file = state
            .workspace
            .db
            .lookup_file(file)
            .expect("a file of the database");
        let text = file.content(&state.workspace.db).clone();
        let attached = file.persisted(&state.workspace.db).is_some_and(|handle| {
            handle.content_hash == ContentHash::of(&text)
                && vlie_ide_workspace_indexes::content_indexes()
                    .iter()
                    .all(|index| handle.has_table(index.table().bit()))
        });
        Look {
            jobs: vlie_lsp_tests::state::jobs_started(state, "usage collection"),
            idle: !state.workspace.usages.is_running() && !state.workspace.usages.is_pending(),
            text,
            entry: StoreEntry::of(&state.workspace.db, file),
            attached,
            uses: state.workspace.db.completion_stats().and_then(|stats| {
                let counts = stats.counts(&state.workspace.db);
                counts.overall.get("A#g()").copied()
            }),
        }
    }
}

/// The workspace store's writer, held until this drops.
struct Held(#[expect(dead_code, reason = "dropping it lets the writer go")] mpsc::Sender<()>);

impl Held {
    fn hold(store: &Arc<CheckoutStore>) -> Self {
        let (held, holding) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let store = store.clone();
        std::thread::spawn(move || {
            store.write(|_| {
                let _ = held.send(());
                let _ = released.recv();
                Ok(())
            })
        });
        holding.recv_timeout(PATIENCE).expect("the store is held");
        Held(release)
    }
}

/// A client of a server over a folder with a class `A`, its user `B` and a
/// class `C` neither uses.
struct Session {
    wire: Wire,
    /// Reaches the main loop.
    server: Client,
    asks: Arc<Mutex<Asks>>,
    /// The workspace store, which the server opened too.
    store: Arc<CheckoutStore>,
    root: TempDir,
    kotlin: bool,
    version: i32,
    /// The collections started when the test last looked for one.
    jobs: u64,
}

impl Session {
    /// A session whose first collections are done, with `a` and `b` in the
    /// files.
    async fn start(kotlin: bool, a: &str, b: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let name = |name: &str| root.path().join(file_name(name, kotlin));
        std::fs::write(name("A"), a).unwrap();
        std::fs::write(name("B"), b).unwrap();
        std::fs::write(name("C"), CLASS_C).unwrap();
        let (sender, client) = oneshot::channel();
        let asks = Arc::new(Mutex::new(Asks::default()));
        let answering = asks.clone();
        let mut wire = super::serve(move |router| {
            let _ = sender.send(router.state().client.clone());
            router.event::<OnLoop>(|state, work| {
                (work.0)(state);
                std::ops::ControlFlow::Continue(())
            });
            router.event::<SnapshotRequest>(move |state, request| {
                answering.lock().answer(state, request);
                std::ops::ControlFlow::Continue(())
            });
        });
        wire.initialize_ready(json!({
            "processId": null,
            "rootUri": vlie_lsp_protocol::uri::from_path(root.path()).0,
            "capabilities": {"textDocument": {"diagnostic": {}}},
            "trace": "messages"
        }))
        .await;
        let server = client.await.expect("the server runs");
        let store = vlie_item_tree::persist::open_workspace_store(
            root.path(),
            &vlie_ide_workspace_indexes::workspace_indexes(),
        )
        .expect("the workspace store");
        let mut session = Session {
            wire,
            server,
            asks,
            store,
            root,
            kotlin,
            version: 1,
            jobs: 0,
        };
        let look = session.settled("A").await;
        assert_eq!(session.missing(&look, a), Vec::<&str>::new());
        session
    }

    /// The content tables the store holds no value in for the file of `look`
    /// with `text`.
    fn missing(&self, look: &Look, text: &str) -> Vec<&'static str> {
        let indexes = vlie_ide_workspace_indexes::content_indexes();
        assert_eq!(indexes.len(), 7);
        let entry = StoreEntry {
            content_hash: ContentHash::of(text),
            ..look.entry.clone()
        };
        let mask = vlie_item_tree::persist::present_masks(&self.store, &[entry], &indexes)[0];
        indexes
            .iter()
            .map(|index| index.table())
            .filter(|table| mask & table.bit() == 0)
            .map(|table| table.name())
            .collect()
    }

    /// Whether a run waits to write its first values to the store, which the
    /// test holds.
    fn writing(&self) -> bool {
        self.asks.lock().answered == Asks::WRITING
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(file_name(name, self.kotlin))
    }

    fn uri(&self, name: &str) -> String {
        vlie_lsp_protocol::uri::from_path(&self.path(name)).0
    }

    /// What `work` gives on the main loop.
    async fn on_loop<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut ServerState) -> R + Send + 'static,
    ) -> R {
        let (sender, receiver) = oneshot::channel();
        let work = OnLoop(Box::new(move |state| {
            let _ = sender.send(work(state));
        }));
        assert!(self.server.emit(work).is_ok(), "the server runs");
        tokio::time::timeout(PATIENCE, receiver)
            .await
            .expect("the main loop is free")
            .expect("the work ran")
    }

    async fn look(&self, name: &str) -> Look {
        let path = self.path(name);
        self.on_loop(move |state| Look::at(state, &path)).await
    }

    /// The first look at `name` that `wanted` accepts.
    async fn until(&self, name: &str, wanted: impl Fn(&Look) -> bool) -> Look {
        let started = Instant::now();
        loop {
            let look = self.look(name).await;
            if wanted(&look) {
                return look;
            }
            assert!(
                started.elapsed() < PATIENCE,
                "{} collections, idle: {}, attached: {}, uses: {:?}, text: {}",
                look.jobs,
                look.idle,
                look.attached,
                look.uses,
                look.text
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Wait until a collection started since the last look for one
    /// delivered.
    async fn settled(&mut self, name: &str) -> Look {
        let jobs = self.jobs;
        let look = self.until(name, |look| look.idle && look.jobs > jobs).await;
        self.jobs = look.jobs;
        look
    }

    /// Record that the folder holds `text` in `name`, as a run on that text
    /// does before it writes. The run then has only values to write, and those
    /// wait on a held store.
    async fn record(&self, name: &str, text: &str) {
        let path = self.path(name);
        let content = ContentHash::of(text);
        let store = self.store.clone();
        self.on_loop(move |state| {
            let changed = state.workspace.vfs.lookup(&path).expect("a tracked file");
            let db = &state.workspace.db;
            let members = db.workspace_handle().expect("the indexed workspace");
            let entries: Vec<StoreEntry> = members
                .files(db)
                .iter()
                .filter_map(|&id| {
                    let mut entry = StoreEntry::of(db, db.lookup_file(id)?);
                    if id == changed {
                        entry.content_hash = content;
                    }
                    Some(entry)
                })
                .collect();
            assert_eq!(entries.len(), 3);
            store.hold(&entries);
        })
        .await;
    }

    /// Wait until the collection started since the last look for one has
    /// checked its revision and waits to write.
    async fn blocked(&mut self, name: &str) -> Look {
        let jobs = self.jobs;
        let look = self
            .until(name, |look| look.jobs > jobs && self.writing())
            .await;
        assert!(!look.idle);
        self.jobs = look.jobs;
        look
    }

    async fn open(&mut self, name: &str, text: &str) {
        let language = if self.kotlin { "kotlin" } else { "java" };
        let document = json!({
            "uri": self.uri(name), "languageId": language, "version": self.version, "text": text,
        });
        self.wire
            .notify("textDocument/didOpen", json!({"textDocument": document}))
            .await;
    }

    /// Replace the text of the open document `name`.
    async fn edit(&mut self, name: &str, text: &str) {
        self.version += 1;
        let document = json!({"uri": self.uri(name), "version": self.version});
        self.wire
            .notify(
                "textDocument/didChange",
                json!({"textDocument": document, "contentChanges": [{"text": text}]}),
            )
            .await;
    }

    async fn save(&mut self, name: &str, text: &str) {
        std::fs::write(self.path(name), text).unwrap();
        let document = json!({"uri": self.uri(name)});
        self.wire
            .notify("textDocument/didSave", json!({"textDocument": document}))
            .await;
    }

    async fn close(&mut self, name: &str) {
        let document = json!({"uri": self.uri(name)});
        self.wire
            .notify("textDocument/didClose", json!({"textDocument": document}))
            .await;
    }

    /// Change `name` on disk, as another program does, and report it as the
    /// server's watcher does. It starts no collection.
    async fn change_on_disk(&self, name: &str, text: &str) {
        let path = self.path(name);
        std::fs::write(&path, text).unwrap();
        self.on_loop(|state| {
            vlie_lsp_session::disk_sync::sync_paths(state, [(path, ChangeKind::Modified)]);
        })
        .await;
        assert_eq!(&*self.look(name).await.text, text);
    }

    async fn ask_shutdown(&mut self) {
        self.wire.send_request(1, "shutdown", Value::Null).await;
    }

    async fn shut_down(&mut self) {
        let answer = self.wire.response(1).await;
        assert!(answer.get("error").is_none(), "{answer}");
    }
}

/// The text of class `C`.
const CLASS_C: &str = "class C {}\n";

fn file_name(name: &str, kotlin: bool) -> String {
    format!("{name}.{}", if kotlin { "kt" } else { "java" })
}

/// Class `A` with `g` and `uses` calls of it.
fn class_a(kotlin: bool, uses: usize) -> String {
    let calls: String = (0..uses)
        .map(|n| {
            if kotlin {
                format!("  fun f{n}(): Int {{\n    return g()\n  }}\n")
            } else {
                format!("  int f{n}() {{\n    return g();\n  }}\n")
            }
        })
        .collect();
    if kotlin {
        format!("class A {{\n  fun g(): Int {{\n    return 1\n  }}\n{calls}}}\n")
    } else {
        format!("class A {{\n  int g() {{\n    return 1;\n  }}\n{calls}}}\n")
    }
}

/// Class `B` with `uses` calls of `A.g`.
fn class_b(kotlin: bool, uses: usize) -> String {
    let calls: String = (0..uses)
        .map(|n| {
            if kotlin {
                format!("  fun h{n}(a: A): Int {{\n    return a.g()\n  }}\n")
            } else {
                format!("  int h{n}(A a) {{\n    return a.g();\n  }}\n")
            }
        })
        .collect();
    format!("class B {{\n{calls}}}\n")
}

/// REQ-6049, REQ-3988: a collection that waits on the workspace store holds
/// no snapshot there, so an edit meanwhile lands and a request on the new
/// text is answered. The collection the next save starts then delivers the
/// counts of the new text and stores its values.
#[tokio::test(flavor = "multi_thread")]
async fn an_edit_lands_while_the_collection_waits_on_the_store() {
    for kotlin in [false, true] {
        let mut session = Session::start(kotlin, &class_a(kotlin, 0), &class_b(kotlin, 0)).await;
        session.open("A", &class_a(kotlin, 0)).await;
        session.settled("A").await;
        session.record("A", &class_a(kotlin, 1)).await;
        let held = Held::hold(&session.store);

        // The saved text is new to the store, so the collection the save
        // starts has values to write.
        std::fs::write(session.path("A"), class_a(kotlin, 1)).unwrap();
        session.edit("A", &class_a(kotlin, 1)).await;
        session.save("A", &class_a(kotlin, 1)).await;
        session.blocked("A").await;

        session.edit("A", &class_a(kotlin, 2)).await;
        let document = json!({"textDocument": {"uri": session.uri("A")}});
        session
            .wire
            .send_request(2, "textDocument/foldingRange", document)
            .await;
        let folds = session.wire.response(2).await;
        let lines = folds["result"]
            .as_array()
            .expect("folding ranges")
            .iter()
            .filter_map(|fold| fold["startLine"].as_u64());
        assert_eq!(lines.max(), Some(7), "{kotlin}: {folds}");
        assert!(session.writing(), "{kotlin}: the store is held");

        session.save("A", &class_a(kotlin, 2)).await;
        drop(held);
        let after = session.settled("A").await;
        assert_eq!(after.uses, Some(2), "{kotlin}");
        assert_eq!(
            session.missing(&after, &class_a(kotlin, 2)),
            Vec::<&str>::new()
        );
        assert!(after.attached, "{kotlin}");
    }
}

/// REQ-9909, REQ-6223: a write of a text the editor has left records that
/// the workspace holds that text. The next collection, or the shutdown flush
/// when none runs first, records the text the editor went back to, although
/// that text's handle names every table and nothing is left to write. A
/// reclaim then keeps its values and removes the other text's.
#[tokio::test(flavor = "multi_thread")]
async fn a_text_saved_again_is_stored_after_another_texts_late_write() {
    for kotlin in [false, true] {
        let (first, second) = (class_a(kotlin, 1), class_a(kotlin, 2));
        let mut session = Session::start(kotlin, &first, &class_b(kotlin, 0)).await;
        session.open("A", &first).await;
        session.settled("A").await;
        for collects in [true, false] {
            let case = format!("kotlin: {kotlin}, collects: {collects}");
            let before = session.look("A").await;
            assert_eq!(
                session.missing(&before, &first),
                Vec::<&str>::new(),
                "{case}"
            );
            assert!(before.attached, "{case}");
            session.record("A", &second).await;
            let held = Held::hold(&session.store);

            std::fs::write(session.path("A"), &second).unwrap();
            session.edit("A", &second).await;
            session.save("A", &second).await;
            session.blocked("A").await;

            std::fs::write(session.path("A"), &first).unwrap();
            session.edit("A", &first).await;
            if collects {
                session.save("A", &first).await;
                let jobs = session.jobs;
                session.until("A", |look| look.jobs > jobs).await;
                drop(held);
                let after = session.settled("A").await;
                assert!(after.attached, "{case}");
                assert_eq!(after.uses, Some(1), "{case}");
            } else {
                session.ask_shutdown().await;
                drop(held);
                session.shut_down().await;
            }
            // The late write did land.
            assert_eq!(
                session.missing(&before, &second),
                Vec::<&str>::new(),
                "{case}"
            );
            session.store.reclaim(Duration::ZERO).unwrap();
            assert_eq!(
                session.missing(&before, &first),
                Vec::<&str>::new(),
                "{case}"
            );
            assert_eq!(session.missing(&before, &second).len(), 7, "{case}");
        }
    }
}

/// REQ-3988: a file changed on disk while a collection writes its last
/// batch cancels no snapshot and starts no collection. The counts delivered
/// are still those after the change: a closed file counts through its stored
/// usage list, which the change outdates.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_change_during_the_last_write_is_collected() {
    for kotlin in [false, true] {
        let (user, changed) = (class_b(kotlin, 1), class_b(kotlin, 2));
        let mut session = Session::start(kotlin, &class_a(kotlin, 0), &user).await;
        session.open("B", &user).await;
        session.settled("B").await;
        session.close("B").await;
        session.settled("B").await;
        session.open("A", &class_a(kotlin, 0)).await;
        let before = session.settled("B").await;
        assert_eq!(before.uses, Some(1), "{kotlin}");
        let reread = format!("{}// saved\n", class_a(kotlin, 0));
        session.record("A", &reread).await;
        let held = Held::hold(&session.store);

        // With no document open, the values of the text read back at the
        // close are the collection's only write. It declares what the last
        // text did, so the list of `B` still counts.
        std::fs::write(session.path("A"), &reread).unwrap();
        session.close("A").await;
        session.blocked("A").await;
        session.change_on_disk("B", &changed).await;
        assert!(session.writing(), "{kotlin}: the store is held");

        // The run starts over, or the main loop starts another.
        drop(held);
        let after = session.until("B", |look| look.idle).await;
        assert_eq!(after.uses, None, "{kotlin}: the changed text's list");
        assert_eq!(
            session.missing(&after, &changed),
            Vec::<&str>::new(),
            "{kotlin}"
        );
        assert!(after.attached, "{kotlin}");
    }
}

/// REQ-9909: the shutdown flush stores a file that changed on disk while it
/// wrote its last batch.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_change_during_the_shutdown_write_is_stored() {
    for kotlin in [false, true] {
        let mut session = Session::start(kotlin, &class_a(kotlin, 0), &class_b(kotlin, 0)).await;
        let before = session.look("B").await;
        session.record("A", &class_a(kotlin, 1)).await;
        let held = Held::hold(&session.store);

        session.change_on_disk("A", &class_a(kotlin, 1)).await;
        session.ask_shutdown().await;
        // No collection runs, so the write is the flush's.
        let flushing = session.until("B", |_| session.writing()).await;
        assert!(flushing.idle, "{kotlin}");
        session.change_on_disk("B", &class_b(kotlin, 1)).await;
        assert!(session.writing(), "{kotlin}: the store is held");

        drop(held);
        session.shut_down().await;
        assert_eq!(
            session.missing(&before, &class_b(kotlin, 1)),
            Vec::<&str>::new()
        );
    }
}

/// REQ-6223: a file deleted while the session runs gives up its entries at
/// the next collection, and a file with an unsaved buffer keeps those of its
/// saved text.
#[tokio::test(flavor = "multi_thread")]
async fn a_live_deletion_releases_the_files_entries() {
    for kotlin in [false, true] {
        let (open, gone) = (class_a(kotlin, 0), class_b(kotlin, 0));
        let mut session = Session::start(kotlin, &open, &gone).await;
        session.open("A", &open).await;
        session.settled("A").await;
        let texts = [("A", &*open), ("B", &*gone), ("C", CLASS_C)];
        let mut looks = Vec::new();
        for (name, text) in texts {
            looks.push((session.look(name).await, text));
        }
        let missing = |session: &Session| {
            looks
                .iter()
                .map(|(look, text)| session.missing(look, text).len())
                .collect::<Vec<_>>()
        };
        assert_eq!(missing(&session), [0; 3], "{kotlin}");

        session.edit("A", &class_a(kotlin, 1)).await;
        session.settled("A").await;
        let deleted = session.path("B");
        std::fs::remove_file(&deleted).unwrap();
        session
            .on_loop(|state| {
                vlie_lsp_session::disk_sync::sync_paths(state, [(deleted, ChangeKind::Deleted)]);
            })
            .await;

        // The open starts a collection after the deletion.
        session.open("C", CLASS_C).await;
        session.settled("A").await;
        session.store.reclaim(Duration::ZERO).unwrap();
        assert_eq!(missing(&session), [0, 7, 0], "{kotlin}");
    }
}
