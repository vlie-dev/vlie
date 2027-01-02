// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The delivery state itself: its mode, its debounce, and what a close or
//! a new file table does to what the client holds.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use gen_lsp_types::{Code, MarkupContent, MarkupKind, Message, ProgressToken, Uri};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};
use vlie_lsp_delivery::push::{ComputedReport, publish_computed, publish_descriptors};
use vlie_lsp_delivery::{
    DEBOUNCE, DebounceElapsed, Delivery, Mode, PARTIAL_CHUNK, log_internal_errors, renumber,
    schedule, sources, stream_partial,
};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_lsp_protocol::position::Encoding;
use vlie_test_mocks::lsp::Wire;
use vlie_test_mocks::lsp_delivery::CountingDebounceTimer;

use crate::support::{Workspace, editor, gone, publishes, report, sent, uri};

/// REQ-9858: a client that declares `textDocument/diagnostic` pulls, and
/// every other one gets its diagnostics pushed. Markup belongs to the pull
/// capability, so a client that pushes never gets it.
#[test]
fn capabilities_choose_the_mode_and_the_rendering() {
    let cases = [
        (json!({}), Mode::Push, false),
        (
            json!({"textDocument": {"publishDiagnostics": {"markupMessageSupport": true}}}),
            Mode::Push,
            false,
        ),
        (
            json!({"textDocument": {"diagnostic": {}}}),
            Mode::Pull,
            false,
        ),
        (
            json!({"textDocument": {"diagnostic": {"markupMessageSupport": true}}}),
            Mode::Pull,
            true,
        ),
    ];
    for (capabilities, mode, markup) in cases {
        let filter = CapabilityFilter::new();
        filter.set_client(capabilities.clone());
        let mut delivery = Delivery::default();
        delivery.configure(&filter, Encoding::Utf32);
        assert_eq!(delivery.mode(), mode, "{capabilities}");
        assert_eq!(delivery.rendering.markup, markup, "{capabilities}");
        assert!(
            matches!(delivery.rendering.encoding, Encoding::Utf32),
            "{capabilities}"
        );
    }
}

/// The generation of the next debounce, or `None` when `within` passes.
async fn elapsed(events: &mut UnboundedReceiver<DebounceElapsed>, within: Duration) -> Option<u64> {
    let event = timeout(within, events.recv()).await.ok()?;
    event.map(|DebounceElapsed(generation)| generation)
}

/// SPC-0262: edits debounce for 200 ms on one timer, which each edit
/// resets without spawning another timer task, so a burst ends in one push,
/// of the last edit's generation.
#[tokio::test(start_paused = true)]
async fn a_burst_of_edits_debounces_once_after_the_last() {
    let (client, _wire, mut events) = editor::<DebounceElapsed>();
    let timer = Arc::new(CountingDebounceTimer::new());
    let mut delivery =
        Delivery::with_timer(Arc::clone(&timer) as Arc<dyn vlie_lsp_delivery::DebounceTimer>);
    let start = Instant::now();
    for _ in 0..5 {
        schedule(&mut delivery, &client);
        sleep(Duration::from_millis(150)).await;
    }
    assert_eq!(timer.spawn_count(), 1, "burst must reuse one timer task");
    assert_eq!(timer.last_delay(), Some(DEBOUNCE));
    assert!(events.try_recv().is_err(), "an edit didn't reset the timer");
    // The last edit came 150 ms before the end of the loop.
    let generation = elapsed(&mut events, Duration::from_secs(1)).await.unwrap();
    assert_eq!(generation, delivery.generation());
    let waited = start.elapsed();
    assert!(
        (Duration::from_millis(800)..Duration::from_millis(810)).contains(&waited),
        "{waited:?}"
    );
    assert_eq!(elapsed(&mut events, Duration::from_secs(60)).await, None);

    // The same single timer serves the next burst without respawning.
    schedule(&mut delivery, &client);
    assert_eq!(
        timer.spawn_count(),
        1,
        "second burst must reuse the same timer"
    );
    let next = elapsed(&mut events, Duration::from_secs(1)).await.unwrap();
    assert_eq!(next, generation + 1);
}

/// The timer ends with the delivery it belongs to, so a session that ends
/// within the window pushes nothing afterwards.
#[tokio::test(start_paused = true)]
async fn a_dropped_delivery_ends_its_debounce() {
    let (client, _wire, mut events) = editor::<DebounceElapsed>();
    let mut delivery = Delivery::default();
    schedule(&mut delivery, &client);
    sleep(Duration::from_millis(100)).await;
    drop(delivery);
    assert_eq!(elapsed(&mut events, Duration::from_secs(60)).await, None);
}

/// A debounce still collects usages after a configuration change made its
/// push old, and does neither once a newer edit restarted it. A client that
/// pulls gets no push.
#[tokio::test(start_paused = true)]
async fn only_the_newest_debounce_is_due() {
    let client = gone();
    let mut delivery = Delivery::default();
    schedule(&mut delivery, &client);
    let first = delivery.generation();
    assert_eq!(delivery.debounce_due(first), (true, true));
    delivery.invalidate();
    assert_eq!(delivery.debounce_due(first), (true, false), "configuration");
    schedule(&mut delivery, &client);
    assert_eq!(delivery.debounce_due(first), (false, false), "newer edit");
    let second = delivery.generation();
    assert_eq!(delivery.debounce_due(second), (true, true));

    let filter = CapabilityFilter::new();
    filter.set_client(json!({"textDocument": {"diagnostic": {}}}));
    delivery.configure(&filter, Encoding::default());
    assert_eq!(delivery.debounce_due(second), (true, false), "pull");
}

/// A published report of one file.
fn computed(
    workspace: &Workspace,
    file: vlie_core::FileId,
    version: Option<i32>,
    n: usize,
) -> ComputedReport {
    ComputedReport {
        file,
        uri: vlie_lsp_protocol::uri::from_path(workspace.vfs.file_path(file)),
        version,
        report: report(n),
    }
}

fn publish(
    delivery: &mut Delivery,
    client: &Client,
    workspace: &Workspace,
    reports: Vec<ComputedReport>,
) {
    publish_computed(
        delivery,
        client,
        &workspace.open,
        &workspace.view(),
        reports,
    );
}

/// REQ-8799: a close clears the document's diagnostics, whatever the text
/// on disk has, and the recheck from disk sends only what differs from that
/// empty set.
#[tokio::test]
async fn a_close_clears_the_document_and_a_recheck_restores_it() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let path = "/w/A.java";
    let file = workspace.name(path);
    workspace.open(file, 4);
    let held = computed(&workspace, file, Some(4), 2);
    publish(&mut delivery, &client, &workspace, vec![held]);
    workspace.close(file);
    delivery.close_document(&client, file, uri(path), true, false, Path::new(path));
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri(path).0, None, 2), (uri(path).0, None, 0)]
    );
    assert_eq!(
        delivery.retained_paths().collect::<Vec<_>>(),
        [PathBuf::from(path)],
        "a closed file is rechecked while the client may hold a report"
    );
    let recheck = computed(&workspace, file, None, 2);
    publish(&mut delivery, &client, &workspace, vec![recheck]);
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri(path).0, None, 2)]
    );

    // A file that is clean on disk needs no second empty set.
    workspace.open(file, 5);
    delivery.close_document(&client, file, uri(path), true, false, Path::new(path));
    workspace.close(file);
    let clean = computed(&workspace, file, None, 0);
    publish(&mut delivery, &client, &workspace, vec![clean]);
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri(path).0, None, 0)]
    );
    assert_eq!(delivery.retained_paths().count(), 0);
}

/// REQ-9907: a document that leaves the working set when it closes is
/// cleared and never rechecked, though a recheck of it waited.
#[tokio::test]
async fn closing_a_document_outside_the_working_set_forgets_it() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [inside, outside] = ["/w/In.java", "/w/Out.java"].map(|path| workspace.name(path));
    let held = [inside, outside].map(|file| computed(&workspace, file, None, 1));
    publish(&mut delivery, &client, &workspace, held.into());
    delivery.queue_closed(&workspace.open);
    let path = Path::new("/w/Out.java");
    delivery.close_document(&client, outside, uri("/w/Out.java"), false, false, path);
    assert_eq!(
        publishes(&client, &mut wire).await.last().unwrap(),
        &(uri("/w/Out.java").0, None, 0)
    );
    assert_eq!(
        delivery.retained_paths().collect::<Vec<_>>(),
        [PathBuf::from("/w/In.java")]
    );
    let queued: Vec<_> = delivery
        .closed_targets(&workspace.open, &workspace.view())
        .into_iter()
        .map(|target| target.file)
        .collect();
    assert_eq!(queued, [inside]);
}

/// REQ-9858: a client that pulls never receives a publish, not even the
/// empty one of a close. The closed document still stops being the active
/// one.
#[tokio::test]
async fn a_close_sends_a_pulling_client_nothing() {
    let (client, mut wire) = Wire::capture();
    client
        .filter()
        .set_client(json!({"textDocument": {"diagnostic": {}}}));
    let mut workspace = Workspace::new();
    let [file, other] = ["/w/A.java", "/w/B.java"].map(|path| workspace.name(path));
    let mut delivery = Delivery::default();
    delivery.configure(client.filter(), Encoding::default());
    let path = Path::new("/w/pom.xml");
    delivery.last_active = Some(other);
    assert!(!delivery.close_document(&client, file, uri("/w/A.java"), true, true, path));
    assert_eq!(delivery.last_active, Some(other), "another document closed");
    assert!(!delivery.close_document(&client, other, uri("/w/B.java"), true, true, path));
    assert_eq!(delivery.last_active, None);
    assert_eq!(publishes(&client, &mut wire).await, []);
}

/// SPC-0262: the client holds one list per file, so a close that clears a
/// build file asks for what goes on it as a build file again.
#[tokio::test]
async fn closing_a_build_file_asks_for_its_descriptor_report() {
    let (client, _wire) = Wire::capture();
    let path = Path::new("/w/build.gradle.kts");
    let mut workspace = Workspace::new();
    let file = workspace.name("/w/build.gradle.kts");
    let closes = |delivery: &mut Delivery, is_build| {
        delivery.close_document(
            &client,
            file,
            uri("/w/build.gradle.kts"),
            true,
            is_build,
            path,
        )
    };
    let mut delivery = Delivery::default();
    assert!(!closes(&mut delivery, false), "a source file");
    assert!(closes(&mut delivery, true), "a descriptor of the model");
    delivery.stale = Arc::new([path.to_owned()].into());
    assert!(
        closes(&mut delivery, false),
        "a build file of a stale model"
    );

    let mut delivery = Delivery::default();
    publish_descriptors(
        &mut delivery,
        &client,
        &workspace.open,
        &[],
        vec![(path.to_owned(), report(1))],
    );
    assert!(closes(&mut delivery, false), "a file it published one for");
    assert!(!closes(&mut delivery, false), "the close cleared that one");
}

/// A reload's new file ids keep the open documents' last publishes, so a
/// close still clears them, and drop every other file's.
#[tokio::test]
async fn a_renumbered_document_keeps_its_last_publish() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [open, other, new] =
        ["/A.java", "/B.java", "/renumbered/A.java"].map(|path| workspace.name(path));
    let (uri_a, uri_b) = (uri("/A.java"), uri("/B.java"));
    workspace.open(open, 1);
    delivery.remember_opened(&workspace.db, open);
    let reports = vec![
        computed(&workspace, open, Some(1), 1),
        computed(&workspace, other, None, 2),
    ];
    publish(&mut delivery, &client, &workspace, reports);
    publishes(&client, &mut wire).await;
    delivery.queue_closed(&workspace.open);
    let planned = delivery.generation();

    renumber(&mut delivery, &client, &[(open, new)]);
    for document in workspace.open.values_mut() {
        document.file = new;
    }
    assert!(delivery.generation() > planned, "old jobs still publish");
    assert_eq!(delivery.last_active, Some(new));
    assert_eq!(
        delivery.retained_paths().collect::<Vec<_>>(),
        [PathBuf::from("/A.java")]
    );
    assert!(
        delivery
            .closed_targets(&workspace.open, &workspace.view())
            .is_empty()
    );
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri_b.0.clone(), None, 0)]
    );

    // The renumbered open file's result still deduplicates. The old closed
    // file's result was forgotten, so an identical computation is sent.
    let again = vec![
        ComputedReport {
            file: new,
            uri: uri_a,
            version: Some(1),
            report: report(1),
        },
        computed(&workspace, other, None, 2),
    ];
    publish(&mut delivery, &client, &workspace, again);
    assert_eq!(publishes(&client, &mut wire).await, [(uri_b.0, None, 2)]);
}

/// A file table that replaces the old one clears each report the client
/// still shows, and not one a close cleared before.
#[tokio::test]
async fn a_new_file_table_clears_no_report_twice() {
    let (client, mut wire) = Wire::capture();
    let mut workspace = Workspace::new();
    let mut delivery = Delivery::default();
    let [shown, closed] = ["/w/A.java", "/w/B.java"].map(|path| workspace.name(path));
    let held = [shown, closed].map(|file| computed(&workspace, file, None, 1));
    publish(&mut delivery, &client, &workspace, held.into());
    let path = Path::new("/w/B.java");
    delivery.close_document(&client, closed, uri("/w/B.java"), true, false, path);
    publishes(&client, &mut wire).await;
    renumber(&mut delivery, &client, &[]);
    assert_eq!(
        publishes(&client, &mut wire).await,
        [(uri("/w/A.java").0, None, 0)]
    );
    assert_eq!(delivery.retained_paths().count(), 0);
}

/// REQ-9822: an internal error, `J90001` or `K90001`, is logged at level
/// `Error` with the file it is about, however its message is rendered, and
/// no other diagnostic is.
#[tokio::test]
async fn internal_errors_reach_the_client_log() {
    let (client, mut wire) = Wire::capture();
    let mut errors = report(6);
    let codes = ["J90001", "J90002", "K90001", "J01001"];
    for (item, code) in errors.items.iter_mut().zip(codes) {
        item.code = Some(Code::String(code.into()));
        item.message = Message::String(format!("failure {code}"));
    }
    errors.items[2].message = Message::MarkupContent(MarkupContent {
        kind: MarkupKind::Markdown,
        value: "`failure` K90001".to_owned(),
    });
    // A code of the number type is no code of the server's.
    errors.items[4].code = Some(Code::Int(90001));
    log_internal_errors(&client, &Uri::from("file:///input"), &errors);
    let logged: Vec<_> = sent(&client, &mut wire)
        .await
        .iter()
        .map(|message| {
            assert_eq!(message["method"], "window/logMessage");
            (
                message["params"]["type"].clone(),
                message["params"]["message"].clone(),
            )
        })
        .collect();
    assert_eq!(
        logged,
        [
            (json!(1), json!("file:///input: failure J90001")),
            (json!(1), json!("file:///input: `failure` K90001")),
        ]
    );
}

/// A file's sources are those of the views the database holds, in order,
/// and a file without one has none to analyze.
#[test]
fn a_file_has_the_sources_its_database_holds() {
    let mut workspace = Workspace::new();
    let file = workspace.add("/w/A.java", "class A {}");
    let gap = workspace.vfs.add_view(file);
    let view = workspace.add_view(file, "/w/A.java", "class A {}");
    let held = [file, view].map(|id| workspace.db.lookup_file(id).unwrap());
    assert!(sources(&workspace.db, &[file, gap, view]) == Some(held.to_vec()));
    assert!(sources(&workspace.db, &[gap]).is_none());
    assert!(sources(&workspace.db, &[]).is_none());
}

/// The size of each `$/progress` value among `messages`.
fn chunks(messages: &[Value]) -> Vec<usize> {
    messages
        .iter()
        .filter(|message| message["method"] == "$/progress")
        .map(|message| message["params"]["value"].as_array().unwrap().len())
        .collect()
}

/// REQ-9827: every item reaches the client through the request's token, in
/// order and in chunks of at most [`PARTIAL_CHUNK`], and no item sends none.
#[tokio::test]
async fn partial_results_arrive_in_bounded_chunks() {
    let (client, mut wire) = Wire::capture();
    let token = ProgressToken::String("partial".to_owned());
    let guard = client
        .partials()
        .register(token.clone(), "workspace/symbol")
        .unwrap();
    let stream = client.partial_sender(token).unwrap();
    for (count, expected) in [
        (0, vec![]),
        (1, vec![1]),
        (PARTIAL_CHUNK, vec![64]),
        (PARTIAL_CHUNK + 1, vec![64, 1]),
        (2 * PARTIAL_CHUNK, vec![64, 64]),
    ] {
        let items: Vec<usize> = (0..count).collect();
        stream_partial(&stream, &items).unwrap();
        let messages = sent(&client, &mut wire).await;
        assert_eq!(chunks(&messages), expected, "{count} items");
        let received: Vec<Value> = messages
            .iter()
            .flat_map(|message| {
                assert_eq!(message["params"]["token"], "partial");
                message["params"]["value"].as_array().unwrap().clone()
            })
            .collect();
        assert_eq!(received, items, "{count} items");
    }
    drop(guard);
    stream_partial(&stream, &[0]).unwrap();
    assert_eq!(
        chunks(&sent(&client, &mut wire).await),
        [0_usize; 0],
        "late results"
    );
}

/// An item that cancels its request when it is written as the `at`th.
struct Cancels<'a, G> {
    guard: &'a Mutex<Option<G>>,
    written: &'a AtomicUsize,
    at: usize,
}

impl<G> serde::Serialize for Cancels<'_, G> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.written.fetch_add(1, Ordering::Relaxed) + 1 == self.at {
            self.guard.lock().take();
        }
        serializer.serialize_unit()
    }
}

/// A request canceled while a chunk is written sends neither that chunk nor
/// a later one, and the rest of its items are never read.
#[tokio::test]
async fn a_canceled_stream_reads_no_more_items() {
    let (client, mut wire) = Wire::capture();
    let token = ProgressToken::Int(7);
    let guard = client
        .partials()
        .register(token.clone(), "textDocument/references")
        .unwrap();
    let stream = client.partial_sender(token).unwrap();
    let guard = Mutex::new(Some(guard));
    let written = AtomicUsize::new(0);
    let items: Vec<_> = (0..4 * PARTIAL_CHUNK)
        .map(|_| Cancels {
            guard: &guard,
            written: &written,
            at: PARTIAL_CHUNK + 6,
        })
        .collect();
    stream_partial(&stream, &items).unwrap();
    assert_eq!(written.into_inner(), 2 * PARTIAL_CHUNK);
    assert_eq!(chunks(&sent(&client, &mut wire).await), [PARTIAL_CHUNK]);
}

/// Results the client can't take end the request with an internal error
/// rather than an answer that claims they were sent.
#[test]
fn partial_results_for_a_gone_client_fail_the_request() {
    let client = gone();
    let token = ProgressToken::Int(1);
    let _guard = client
        .partials()
        .register(token.clone(), "workspace/symbol")
        .unwrap();
    let stream = client.partial_sender(token).unwrap();
    let error = stream_partial(&stream, &[1]).unwrap_err();
    assert_eq!(error.code, async_lsp::ErrorCode::INTERNAL_ERROR);
}
