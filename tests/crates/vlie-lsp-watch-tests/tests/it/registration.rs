// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The handoff of the watch between the server and the client that
//! registers watchers for it, isolated behind [`MockWatchRuntime`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use vlie_lsp_watch::ConfigWatch;
use vlie_lsp_watch::session_watch::{Watch, WatchReply, WatchRequest, registration_finished};
use vlie_test_mocks::lsp_watch::MockWatchRuntime;
use vlie_vfs::{ChangeKind, ScanTrigger};

use crate::support::{
    Asked, Editor, Project, declaring, extensions, mock_watch, project, relative,
};

/// The connection that owns the watch of each test.
const OWNER: u64 = 7;

/// A workspace of one folder and the editor that owns its watch.
struct Session {
    project: Project,
    editor: Editor,
    watch: Watch,
    runtime: Arc<MockWatchRuntime>,
}

impl Session {
    fn with(editor: Editor) -> Self {
        let (mut watch, runtime) = mock_watch();
        watch.set_trigger(ScanTrigger::new());
        watch.set_walk_every_n_cycles(1);
        Session {
            project: project(),
            editor,
            watch,
            runtime,
        }
    }

    /// A watch that started and whose client owes an answer to what it was
    /// asked.
    async fn asked() -> (Self, Asked) {
        let mut session = Self::with(Editor::registering());
        session.start();
        let asked = session.editor.asked().await;
        (session, asked)
    }

    /// A watch the client has taken over, and the revision it confirmed.
    async fn confirmed() -> (Self, u64) {
        let (mut session, asked) = Self::asked().await;
        let reply = session.editor.accept(&asked).await;
        let revision = registered(&reply);
        assert!(session.finish(reply), "the handoff is complete");
        (session, revision)
    }

    /// A new generation, as each indexing starts one.
    fn start(&mut self) {
        self.watch.invalidate();
        self.watch.start_coverage(
            OWNER,
            &self.editor.client,
            &self.project.roots(),
            ConfigWatch::default(),
        );
    }

    fn finish(&mut self, reply: WatchReply) -> bool {
        registration_finished(&mut self.watch, &self.project.roots(), reply)
    }

    /// Cover the extension configuration `name` besides the folder.
    fn cover(&mut self, name: &str) {
        self.watch.refresh_config(
            &self.project.roots(),
            &self.editor.client,
            extensions(&[name], &[]),
        );
    }

    /// Verify native watching is active and forwards build-file changes.
    async fn sees_natively(&mut self) {
        assert!(self.runtime.is_native_active());
        let script = self.project.root.join("build.gradle");
        assert!(self.runtime.emit_native(&script, ChangeKind::Modified));
        self.editor.reported(&script).await;
    }

    /// Verify native watching has been retired cleanly.
    fn sees_nothing_natively(&self) {
        assert!(!self.runtime.is_native_active());
        let script = self.project.root.join("pom.xml");
        assert!(!self.runtime.emit_native(&script, ChangeKind::Modified));
    }
}

/// The revision a registration was for.
fn registered(reply: &WatchReply) -> u64 {
    assert!(reply.error.is_none(), "{:?}", reply.error);
    match reply.request {
        WatchRequest::Register(revision) => revision,
        WatchRequest::Remove(_) => panic!("the client was asked to remove"),
    }
}

/// A client that can't register watchers is asked for nothing, and the
/// server's own watcher stays (SPC-0266).
#[tokio::test]
async fn a_client_that_cannot_register_leaves_the_native_watcher() {
    let mut session = Session::with(Editor::new());
    session.start();
    session.cover("own.config");
    session.editor.sent_nothing().await;
    session.sees_natively().await;
}

/// One registration carries all the patterns, each once, and the folder is
/// watched natively until the client has confirmed it.
#[tokio::test]
async fn a_confirmed_registration_retires_the_native_watcher() {
    let (mut session, asked) = Session::asked().await;
    let registrations = asked.params["registrations"].as_array().unwrap();
    assert_eq!(registrations.len(), 1);
    assert_eq!(registrations[0]["id"], "vlie:watched-files");
    assert_eq!(
        registrations[0]["method"],
        "workspace/didChangeWatchedFiles"
    );
    let watchers = asked.watchers();
    assert!(watchers.contains(&json!({"globPattern": "**/*.{java,kt,kts}"})));
    let distinct: std::collections::BTreeSet<_> =
        watchers.iter().map(ToString::to_string).collect();
    assert_eq!(distinct.len(), watchers.len());
    session.sees_natively().await;
    let reply = session.editor.accept(&asked).await;
    assert_eq!(reply.owner, OWNER);
    registered(&reply);
    assert!(
        session.finish(reply),
        "changes of the handoff are recovered"
    );
    session.sees_nothing_natively();
    session.editor.sent_nothing().await;
}

/// What the configuration, the baselines and the build need is one set, and
/// a client that takes bases gets it relative to them.
#[tokio::test]
async fn a_registration_covers_configuration_baselines_and_inputs() {
    let mut session = Session::with(Editor::declaring(json!({
        "workspace": {"didChangeWatchedFiles": {
            "dynamicRegistration": true, "relativePatternSupport": true
        }}
    })));
    let roots = session.project.roots();
    let base = session.project.base.clone();
    let import = session.project.write("shared/lombok.properties", "");
    let input = base.join("versions.list");
    session.watch.watch_inputs(
        &roots,
        &session.editor.client,
        vec![declaring(&session.project.root, &[&input])],
    );
    let config = extensions(&["own.config"], &[import])
        .with_projects(&roots, std::iter::once(base.join("lint.jsonl")));
    session
        .watch
        .start_coverage(OWNER, &session.editor.client, &roots, config);
    let watchers = session.editor.asked().await.watchers();
    for expected in [
        relative(&roots[0], "**/*.{java,kt,kts}"),
        relative(&roots[0], "**/own.config"),
        relative(&base.join("shared"), "lombok.properties"),
        relative(&base, "lint.jsonl"),
        relative(&base, "versions.list"),
        relative(&base, ".vlie.toml"),
    ] {
        // The configuration above the folder is named by the plan and by the
        // build, and asked for once.
        let times = watchers.iter().filter(|watcher| **watcher == expected);
        assert_eq!(times.count(), 1, "{expected}");
    }
}

/// Falling back from one inherited configuration to the next, and a build
/// check that names the same places, need no other registration. A place
/// nothing covered yet does.
#[tokio::test]
async fn watch_coverage_is_replaced_only_for_new_places() {
    let mut session = Session::with(Editor::registering());
    let root = session.project.root.clone();
    let roots = session.project.roots();
    let own = session.project.write("app/.vlie.toml", "");
    let ancestor = session.project.write(".vlie.toml", "");
    session.start();
    /// Refresh the plan as the workspace does after a change, and complete
    /// every handoff it begins. Returns how many registrations it took.
    async fn settle(session: &mut Session, roots: &[PathBuf]) -> usize {
        let config = ConfigWatch::default().with_projects(roots, std::iter::empty());
        session
            .watch
            .refresh_config(roots, &session.editor.client, config);
        let (_, inputs) = vlie_sync_dispatch::check_model(&roots[0], None);
        session
            .watch
            .watch_inputs(roots, &session.editor.client, vec![inputs.into()]);
        let mut asks = 0;
        loop {
            let message = session.editor.wire.next().await;
            if message["method"] == "window/logMessage" {
                return asks;
            }
            let asked = Asked {
                id: message["id"].clone(),
                method: message["method"].as_str().unwrap().to_owned(),
                params: message["params"].clone(),
            };
            asks += usize::from(asked.registers());
            let reply = session.editor.accept(&asked).await;
            if session.finish(reply) {
                // All it sends after this would come before the mark.
                tokio::task::yield_now().await;
                vlie_lsp_protocol::window_log::log_info(&session.editor.client, "settled");
            }
        }
    }
    // An unchanged plan sends nothing, so a mark alone ends the wait.
    async fn unchanged(session: &mut Session, roots: &[PathBuf]) {
        vlie_lsp_protocol::window_log::log_info(&session.editor.client, "nothing to settle");
        assert_eq!(settle(session, roots).await, 0);
        session.editor.sent_nothing().await;
    }
    assert!(settle(&mut session, &roots).await > 0);
    std::fs::remove_file(&own).unwrap();
    let inherited = settle(&mut session, &roots).await;
    assert_eq!(inherited, 1, "the inherited places are new");
    std::fs::remove_file(&ancestor).unwrap();
    unchanged(&mut session, &roots).await;
    std::fs::write(&ancestor, "").unwrap();
    unchanged(&mut session, &roots).await;
    std::fs::write(&own, "").unwrap();
    unchanged(&mut session, &roots).await;
    session.sees_nothing_natively();
    std::fs::write(
        root.join("pom.xml"),
        "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
    )
    .unwrap();
    assert_eq!(settle(&mut session, &roots).await, 1);
}

/// Coverage that changes while the client owes its answer is asked for after
/// it: what it installed goes first, and only the newest comes.
#[tokio::test]
async fn watch_coverage_superseded_acknowledgment_keeps_native() {
    let (mut session, asked) = Session::asked().await;
    session.cover("first.config");
    session.cover("second.config");
    session.editor.sent_nothing().await;
    let reply = session.editor.accept(&asked).await;
    let earlier = registered(&reply);
    assert!(!session.finish(reply), "the newest coverage is missing");
    session.sees_natively().await;

    let removal = session.editor.asked().await;
    assert_eq!(removal.method, "client/unregisterCapability");
    assert_eq!(
        removal.params["unregisterations"],
        json!([{"id": "vlie:watched-files", "method": "workspace/didChangeWatchedFiles"}])
    );
    // Another change while the removal is under way asks for nothing yet.
    session.cover("third.config");
    session.editor.sent_nothing().await;
    let reply = session.editor.accept(&removal).await;
    assert_eq!(reply.request, WatchRequest::Remove(earlier));
    assert!(!session.finish(reply));

    let newest = session.editor.asked().await;
    let text = json!(newest.watchers()).to_string();
    assert!(text.contains("third.config"), "{text}");
    assert!(!text.contains("second.config"), "{text}");
    let reply = session.editor.accept(&newest).await;
    assert!(registered(&reply) > earlier);
    assert!(session.finish(reply));
    session.sees_nothing_natively();
}

/// A change that leads back to what the client is asked for already, or
/// watches already, asks for nothing.
#[tokio::test]
async fn coverage_that_stays_the_same_is_asked_for_once() {
    let (mut session, asked) = Session::asked().await;
    session
        .watch
        .watch_inputs(&session.project.roots(), &session.editor.client, Vec::new());
    session.editor.sent_nothing().await;
    let reply = session.editor.accept(&asked).await;
    assert!(session.finish(reply));
    session
        .watch
        .watch_inputs(&session.project.roots(), &session.editor.client, Vec::new());
    session.editor.sent_nothing().await;
    session.sees_nothing_natively();
}

/// Rejected removal keeps the confirmed registration and native coverage.
/// A reply from the departed owner cannot affect its successor.
#[tokio::test]
async fn watch_coverage_rejected_removal_retains_confirmed_revision() {
    let (mut session, earlier) = Session::confirmed().await;
    session.start();
    let removal = session.editor.asked().await;
    let reply = session.editor.refuse(&removal).await;
    assert_eq!(reply.request, WatchRequest::Remove(earlier));
    assert!(session.finish(reply), "the rejected handoff is recovered");
    let (severity, text) = session.editor.logged().await;
    assert_eq!(severity, 1, "REQ-9822: {text}");
    session.sees_natively().await;
    // The identifier is still in use, so nothing is registered under it.
    session.cover("own.config");
    session.editor.sent_nothing().await;

    assert!(session.watch.disconnected(OWNER));
    let mut heir = Editor::registering();
    let roots = session.project.roots();
    session
        .watch
        .start_coverage(OWNER + 1, &heir.client, &roots, ConfigWatch::default());
    let asked = heir.asked().await;
    assert!(asked.registers(), "the heir has nothing to remove");
    let reply = heir.accept(&asked).await;
    let late = WatchReply {
        owner: OWNER,
        request: reply.request,
        error: None,
    };
    assert!(!session.finish(late), "the former owner decides nothing");
    assert!(session.finish(reply), "the heir still owed its answer");
}

/// A refused registration leaves the connection to the native watcher for
/// good (REQ-9862), and the refusal is logged (REQ-9822).
#[tokio::test]
async fn a_refused_registration_is_not_repeated() {
    let (mut session, asked) = Session::asked().await;
    let reply = session.editor.refuse(&asked).await;
    assert!(reply.error.is_some());
    assert!(
        session.finish(reply),
        "changes of the handoff are recovered"
    );
    assert_eq!(session.editor.logged().await.0, 1);
    session.cover("own.config");
    session.sees_natively().await;
    session.start();
    session.editor.sent_nothing().await;
    session.sees_natively().await;
}

/// A client that doesn't answer within five seconds counts as one that
/// refused, and what it answers later changes nothing.
#[tokio::test(start_paused = true)]
async fn a_registration_without_an_answer_ends_after_five_seconds() {
    let (mut session, asked) = Session::asked().await;
    tokio::time::sleep(Duration::from_millis(4_900)).await;
    assert!(session.editor.waiting().is_none(), "the client has time");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let reply = session.editor.reply().await;
    let request = reply.request;
    assert!(reply.error.is_some());
    assert!(session.finish(reply));
    assert_eq!(session.editor.logged().await.0, 1);
    session
        .editor
        .wire
        .send(json!({"jsonrpc": "2.0", "id": asked.id, "result": null}))
        .await;
    session.editor.sent_nothing().await;
    assert!(session.editor.waiting().is_none());
    let late = WatchReply {
        owner: OWNER,
        request,
        error: None,
    };
    assert!(!session.finish(late));
}

/// Only the answer that is due counts: one of another connection, to another
/// request, or given twice changes nothing.
#[tokio::test]
async fn a_reply_that_is_not_due_is_ignored() {
    let (mut session, asked) = Session::asked().await;
    let reply = session.editor.accept(&asked).await;
    let revision = registered(&reply);
    let other = |owner, request| WatchReply {
        owner,
        request,
        error: None,
    };
    for stray in [
        other(OWNER + 1, reply.request),
        other(OWNER, WatchRequest::Register(revision + 1)),
        other(OWNER, WatchRequest::Remove(revision)),
    ] {
        let request = stray.request;
        assert!(!session.finish(stray), "{request:?}");
    }
    assert!(session.finish(reply), "the due answer still counts");
    assert!(!session.finish(other(OWNER, WatchRequest::Register(revision))));
    let mut unowned = Watch::default();
    let stray = other(OWNER, WatchRequest::Register(revision));
    assert!(!registration_finished(&mut unowned, &[], stray));
}

/// A reload can come between a request and its answer. The answer then tells
/// what the client has to remove before the new generation registers.
#[tokio::test]
async fn an_answer_after_a_reload_is_removed_first() {
    let (mut session, asked) = Session::asked().await;
    session.watch.invalidate();
    let reply = session.editor.accept(&asked).await;
    let earlier = registered(&reply);
    assert!(!session.finish(reply), "no generation runs to recover");
    session.editor.sent_nothing().await;
    session.start();
    let removal = session.editor.asked().await;
    assert!(!removal.registers());
    let reply = session.editor.accept(&removal).await;
    assert_eq!(reply.request, WatchRequest::Remove(earlier));
    assert!(!session.finish(reply));
    let renewed = session.editor.asked().await;
    let reply = session.editor.accept(&renewed).await;
    assert!(registered(&reply) > earlier);
    assert!(session.finish(reply));
}

/// A refusal after a reload is logged, with nothing running to recover, and
/// the next generation relies on the native watcher.
#[tokio::test]
async fn a_refusal_after_a_reload_leaves_the_native_watcher() {
    let (mut session, asked) = Session::asked().await;
    session.watch.invalidate();
    let reply = session.editor.refuse(&asked).await;
    assert!(!session.finish(reply), "no generation runs to recover");
    assert_eq!(session.editor.logged().await.0, 1);
    session.start();
    session.editor.sent_nothing().await;
    session.sees_natively().await;
}

/// REQ-9862: the watch of a shared workspace belongs to one connection. The
/// workspace is watched anew when that one leaves, and not for another.
#[tokio::test]
async fn the_watch_passes_on_when_its_owner_leaves() {
    let (mut session, _) = Session::confirmed().await;
    let generation = session.watch.generation();
    assert!(!session.watch.disconnected(OWNER + 1));
    assert!(session.watch.has_coverage());
    assert_eq!(session.watch.generation(), generation);
    session.sees_nothing_natively();

    assert!(session.watch.disconnected(OWNER));
    assert!(!session.watch.has_coverage());
    assert_ne!(session.watch.generation(), generation);
    assert!(!session.watch.disconnected(OWNER), "it has left already");

    session.editor = Editor::new();
    session.start();
    session.sees_natively().await;
}

/// Another connection of the workspace that starts an indexing doesn't take
/// the watch from the one that registered it.
#[tokio::test]
async fn an_indexing_of_another_connection_keeps_the_owner() {
    let (mut session, earlier) = Session::confirmed().await;
    let mut other = Editor::registering();
    session.watch.invalidate();
    session.watch.start_coverage(
        OWNER + 1,
        &other.client,
        &session.project.roots(),
        ConfigWatch::default(),
    );
    let removal = session.editor.asked().await;
    let reply = session.editor.accept(&removal).await;
    assert_eq!(reply.owner, OWNER);
    assert_eq!(reply.request, WatchRequest::Remove(earlier));
    session.sees_natively().await;
    other.sent_nothing().await;
}

/// The client left before it could be asked, which is no answer to wait for.
#[tokio::test]
async fn a_closed_client_leaves_the_native_watcher_to_its_heir() {
    let mut session = Session::with(Editor::registering());
    session.editor.client.link().close();
    session.start();
    let reply = session.editor.reply().await;
    assert!(reply.error.is_some());
    assert!(session.finish(reply));
    session.sees_natively().await;
}
