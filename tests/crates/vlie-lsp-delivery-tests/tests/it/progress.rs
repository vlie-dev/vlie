// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Work-done progress from its creation to its end, and who can cancel the
//! work it reports.

use std::sync::atomic::{AtomicBool, Ordering};

use gen_lsp_types::ProgressToken;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use vlie_lsp_delivery::window::{Progress, ProgressReady, Window, start_progress};
use vlie_lsp_protocol::bridge::Client;
use vlie_test_mocks::lsp::Wire;

use crate::support::{editor, gone, sent};

const CREATE: &str = "window/workDoneProgress/create";

/// A session whose client reports work-done progress.
struct Session {
    window: Window,
    client: Client,
    wire: Wire,
    ready: UnboundedReceiver<ProgressReady<&'static str>>,
}

impl Session {
    fn new() -> Self {
        let (client, wire, ready) = editor();
        let mut window = Window::default();
        window.configure(None, false, true);
        Self {
            window,
            client,
            wire,
            ready,
        }
    }

    /// Ask the client for the progress of `work`, and return the request.
    async fn ask(&mut self, work: &'static str) -> Value {
        start_progress(&mut self.window, &self.client, "Indexing", work);
        loop {
            let message = self.wire.next().await;
            if message["method"] == CREATE {
                return message;
            }
            assert_eq!(message["method"], "$/progress");
        }
    }

    /// Start `work` on the progress `request` asked for.
    async fn created(&mut self, request: &Value) -> Progress {
        let id = &request["id"];
        self.wire
            .send(json!({"jsonrpc": "2.0", "id": id, "result": null}))
            .await;
        self.ready.recv().await.unwrap().progress
    }

    /// A progress the client created, with its token.
    async fn progress(&mut self) -> (Progress, ProgressToken) {
        let request = self.ask("index").await;
        let token = request["params"]["token"].as_str().unwrap().to_owned();
        let progress = self.created(&request).await;
        (progress, ProgressToken::String(token))
    }

    /// The token and the value of each `$/progress` sent so far.
    async fn reported(&mut self) -> Vec<(String, Value)> {
        sent(&self.client, &mut self.wire)
            .await
            .into_iter()
            .map(|message| {
                assert_eq!(message["method"], "$/progress");
                let params = &message["params"];
                (
                    params["token"].as_str().unwrap().to_owned(),
                    params["value"].clone(),
                )
            })
            .collect()
    }
}

fn is_set(flag: &AtomicBool) -> bool {
    flag.load(Ordering::SeqCst)
}

/// REQ-9826: the client creates each token before anything is reported on
/// it, and then sees the work begin, report and end, cancellable all along.
#[tokio::test]
async fn a_created_progress_reports_from_begin_to_end() {
    let mut session = Session::new();
    let mut tokens = Vec::new();
    for _ in 0..2 {
        let request = session.ask("index").await;
        let token = request["params"]["token"].as_str().unwrap().to_owned();
        assert_eq!(request["params"], json!({"token": token}));
        assert!(
            session.ready.try_recv().is_err(),
            "started before its token"
        );
        assert_eq!(session.reported().await, []);
        let progress = session.created(&request).await;
        progress.report("Scanning", None);
        progress.report("Parsing", Some(40));
        progress.end("Done");
        let values = [
            json!({"kind": "begin", "title": "Indexing", "cancellable": true}),
            json!({"kind": "report", "message": "Scanning", "cancellable": true}),
            json!({
                "kind": "report", "message": "Parsing", "percentage": 40, "cancellable": true
            }),
            json!({"kind": "end", "message": "Done"}),
        ];
        assert_eq!(
            session.reported().await,
            values.map(|value| (token.clone(), value))
        );
        tokens.push(token);
    }
    assert_ne!(tokens[0], tokens[1]);
}

/// SPC-0264: a client without work-done progress, and one that refuses the
/// token, gets the work all the same, and no progress of it.
#[tokio::test]
async fn work_without_a_token_runs_unreported() {
    for refuses in [false, true] {
        let mut session = Session::new();
        if refuses {
            let request = session.ask("index").await;
            let refusal = json!({"code": -32603, "message": "declined"});
            let id = &request["id"];
            session
                .wire
                .send(json!({"jsonrpc": "2.0", "id": id, "error": refusal}))
                .await;
        } else {
            session.window.configure(None, false, false);
            let Session { window, client, .. } = &mut session;
            start_progress(window, client, "Indexing", "index");
        }
        let ProgressReady { progress, work } = session.ready.recv().await.unwrap();
        assert_eq!(work, "index");
        progress.report("Scanning", Some(1));
        // The server itself can still cancel it, as a shutdown does.
        session.window.cancel_progress();
        assert!(progress.is_cancelled(), "refuses: {refuses}");
        progress.end("Done");
        assert_eq!(session.reported().await, [], "refuses: {refuses}");
    }
}

/// REQ-9826: the client cancels the work of the token it names and no other,
/// also while it still creates the token. A token the server didn't name
/// cancels nothing.
#[tokio::test]
async fn a_cancel_stops_the_work_of_its_token() {
    let mut session = Session::new();
    let (first, first_token) = session.progress().await;
    let (second, _) = session.progress().await;
    let ProgressToken::String(name) = &first_token else {
        panic!("{first_token:?}");
    };
    let number = name.strip_prefix("vlie/").unwrap().parse().unwrap();
    for unknown in [
        ProgressToken::Int(number),
        ProgressToken::String(number.to_string()),
        ProgressToken::String("vlie/99".to_owned()),
    ] {
        session.window.cancel_token(&unknown);
        assert!(!first.is_cancelled() && !second.is_cancelled());
    }
    let worker = first.clone();
    session.window.cancel_token(&first_token);
    assert!(first.is_cancelled() && worker.is_cancelled());
    assert!(is_set(&first.cancel_flag()));
    assert!(!second.is_cancelled());

    let request = session.ask("index").await;
    let token = request["params"]["token"].as_str().unwrap().to_owned();
    session.window.cancel_token(&ProgressToken::String(token));
    assert!(session.created(&request).await.is_cancelled());
}

/// REQ-9826: what ends gives up its token, whether it ended, all its
/// workers dropped it, or the client never answered, so a late cancel
/// reaches no flag and a session keeps none of a finished work's.
#[tokio::test]
async fn a_finished_progress_gives_up_its_token() {
    let mut session = Session::new();
    for ends in [true, false] {
        let (progress, token) = session.progress().await;
        let worker = progress.clone();
        let flag = progress.cancel_flag();
        if ends {
            progress.end("Done");
        } else {
            drop(progress);
            session.window.cancel_token(&token);
            assert!(is_set(&flag), "a worker still owns it");
            flag.store(false, Ordering::SeqCst);
            drop(worker);
        }
        session.window.cancel_token(&token);
        session.window.cancel_progress();
        assert!(!is_set(&flag), "ends: {ends}");
    }
}

/// A worker that outlives the end of its progress can neither report on it
/// nor end it again, because the client forgot the token.
#[tokio::test]
async fn a_stale_worker_reports_nothing_after_the_end() {
    let mut session = Session::new();
    let (progress, _) = session.progress().await;
    let worker = progress.clone();
    worker.report("Scanning", Some(10));
    progress.end("Superseded");
    worker.report("Stale", Some(20));
    worker.end("Stale end");
    drop(progress);
    worker.end("Later still");
    let reported = session.reported().await;
    let kinds: Vec<_> = reported
        .iter()
        .map(|(_, value)| value["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["begin", "report", "end"]);
}

/// Workers that race the end of a progress never report behind it.
#[tokio::test]
async fn nothing_follows_the_end_of_a_progress() {
    let mut session = Session::new();
    for _ in 0..20 {
        let (progress, _) = session.progress().await;
        std::thread::scope(|scope| {
            for _ in 0..3 {
                let worker = progress.clone();
                scope.spawn(move || {
                    for _ in 0..4 {
                        worker.report("Scanning", None);
                    }
                    worker.end("Done");
                });
            }
        });
        let reported = session.reported().await;
        let ends: Vec<_> = reported
            .iter()
            .enumerate()
            .filter(|(_, (_, value))| value["kind"] == "end")
            .map(|(index, _)| index)
            .collect();
        assert_eq!(ends, [reported.len() - 1]);
    }
}

/// An unreported progress is cancelled by its owner alone: it has no token
/// for the client to name.
#[test]
fn an_unreported_progress_is_cancelled_by_its_owner() {
    let window = Window::default();
    let progress = Progress::unreported(gone());
    window.cancel_progress();
    assert!(!progress.is_cancelled());
    progress.report("Scanning", None);
    progress.end("Done");
    let worker = progress.clone();
    progress.cancel();
    assert!(worker.is_cancelled());
}

/// Two handles are of one progress when they report on the same work, not
/// when they look the same.
#[test]
fn a_progress_is_known_by_its_work() {
    let progress = Progress::unreported(gone());
    assert!(progress.is(&progress.clone()));
    assert!(!progress.is(&Progress::unreported(gone())));
}

/// A session that ended gets its work with a progress that reports nowhere,
/// or none when its main loop is gone too, and neither blocks.
#[tokio::test]
async fn a_session_that_ends_while_it_asks_drops_the_work() {
    let mut session = Session::new();
    session.ask("index").await;
    let Session {
        window,
        wire,
        mut ready,
        ..
    } = session;
    drop(wire);
    assert!(ready.recv().await.is_none());
    drop(window);
}
