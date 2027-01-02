// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which features a cause refreshes, when, and for which client.

use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::{Instant, sleep, timeout};
use vlie_core::FileId;
use vlie_lsp_delivery::Mode;
use vlie_lsp_delivery::refresh::{
    Cause, Feature, Refresh, RefreshDue, document_changed, document_closed, document_opened,
    request, send_feature, settle, take_due,
};
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::capabilities::CapabilityFilter;
use vlie_salsa::VlieDatabase;
use vlie_test_mocks::lsp::Wire;

use crate::support::{Workspace, editor, gone};

const FEATURES: [Feature; 7] = [
    Feature::Diagnostics,
    Feature::SemanticTokens,
    Feature::FoldingRanges,
    Feature::InlayHints,
    Feature::InlineValues,
    Feature::CodeLenses,
    Feature::LibraryContent,
];

/// A client of no session that declared `capabilities`.
fn client_with(capabilities: Value) -> Client {
    let filter = CapabilityFilter::new();
    filter.set_client(capabilities);
    Client::closed(Arc::new(filter))
}

/// The capability that lets the server refresh `section`.
fn refreshes(section: &str) -> Value {
    json!({"workspace": {section: {"refreshSupport": true}}})
}

/// REQ-9927: a client gets the refreshes it declares and no other. A client
/// that gets its diagnostics pushed gets no refresh for them, whatever it
/// declares, and the library asks for each of its documents itself.
#[test]
fn each_refresh_needs_its_own_capability() {
    use Feature::{
        CodeLenses, Diagnostics, FoldingRanges, InlayHints, InlineValues, LibraryContent,
        SemanticTokens,
    };
    let refused_tokens = json!({
        "textDocument": {"semanticTokens": {"formats": ["absolute"]}},
        "workspace": {"semanticTokens": {"refreshSupport": true}}
    });
    for (capabilities, mode, supported) in [
        (json!({}), Mode::Pull, None),
        (refreshes("diagnostics"), Mode::Pull, Some(Diagnostics)),
        (refreshes("diagnostics"), Mode::Push, None),
        (
            refreshes("semanticTokens"),
            Mode::Push,
            Some(SemanticTokens),
        ),
        (refused_tokens, Mode::Push, None),
        (refreshes("foldingRange"), Mode::Push, Some(FoldingRanges)),
        (refreshes("inlayHint"), Mode::Push, Some(InlayHints)),
        (refreshes("inlineValue"), Mode::Push, Some(InlineValues)),
        (refreshes("codeLens"), Mode::Push, Some(CodeLenses)),
    ] {
        let client = client_with(capabilities.clone());
        let found: Vec<_> = FEATURES
            .into_iter()
            .filter(|feature| feature.supported(&client, mode))
            .collect();
        let expected: Vec<_> = supported.into_iter().chain([LibraryContent]).collect();
        assert_eq!(found, expected, "{capabilities} {mode:?}");
    }
}

/// The features due after `causes` in one window.
fn due_after(causes: &[Cause]) -> Vec<Feature> {
    let client = gone();
    let workspace = Workspace::new();
    let mut refresh = Refresh::default();
    for &cause in causes {
        request(&mut refresh, &client, cause);
    }
    take_due(&mut refresh, &workspace.refresh_view(&client, Mode::Pull))
}

/// SPC-0260: each cause refreshes the features whose answers it can change
/// (REQ-1383, REQ-9854, REQ-9907, REQ-9927, REQ-9937, REQ-9942, REQ-9950).
#[tokio::test(start_paused = true)]
async fn a_cause_stales_the_features_that_read_it() {
    use Feature::{CodeLenses, Diagnostics, InlayHints, InlineValues, SemanticTokens};
    let across_files: &[_] = &[
        Diagnostics,
        SemanticTokens,
        InlayHints,
        InlineValues,
        CodeLenses,
    ];
    for (cause, expected) in [
        (Cause::LevelReached, &[Diagnostics, SemanticTokens][..]),
        (Cause::Indexed, &FEATURES),
        (Cause::InlayHintSettingsChanged, &[InlayHints]),
        (Cause::ConfigurationChanged, across_files),
        (Cause::FilesChanged, across_files),
        (Cause::DeclarationsChanged, across_files),
        (Cause::DocumentEdited, &[InlineValues]),
        (Cause::DocumentPoisoned, &[Diagnostics]),
        (Cause::LeftWorkingSet, &[Diagnostics]),
        (Cause::UsagesCollected, &[CodeLenses]),
    ] {
        assert_eq!(due_after(&[cause]), expected, "{cause:?}");
    }
}

/// Whether a window ends before `within` passes.
async fn ends(events: &mut UnboundedReceiver<RefreshDue>, within: u64) -> bool {
    timeout(Duration::from_millis(within), events.recv())
        .await
        .is_ok_and(|event| event.is_some())
}

/// SPC-0260: causes collect for 50 ms from the first one, and then each
/// feature any of them stales is refreshed once. A window the main loop is
/// slow to settle takes later causes too, and the next one starts anew.
#[tokio::test(start_paused = true)]
async fn causes_in_one_window_are_settled_together() {
    let (client, _wire, mut events) = editor::<RefreshDue>();
    let workspace = Workspace::new();
    let view = workspace.refresh_view(&client, Mode::Pull);
    let mut refresh = Refresh::default();
    let start = Instant::now();
    request(&mut refresh, &client, Cause::UsagesCollected);
    sleep(Duration::from_millis(40)).await;
    request(&mut refresh, &client, Cause::DocumentEdited);
    request(&mut refresh, &client, Cause::UsagesCollected);
    assert!(events.try_recv().is_err());
    assert!(ends(&mut events, 1000).await);
    let waited = start.elapsed();
    assert!(
        (Duration::from_millis(50)..Duration::from_millis(60)).contains(&waited),
        "{waited:?}"
    );

    request(&mut refresh, &client, Cause::LeftWorkingSet);
    assert!(!ends(&mut events, 1000).await, "a second window opened");
    assert_eq!(
        take_due(&mut refresh, &view),
        [
            Feature::CodeLenses,
            Feature::InlineValues,
            Feature::Diagnostics
        ]
    );
    assert_eq!(take_due(&mut refresh, &view), [], "settled twice");

    request(&mut refresh, &client, Cause::DocumentEdited);
    assert!(ends(&mut events, 1000).await);
    assert_eq!(take_due(&mut refresh, &view), [Feature::InlineValues]);
}

/// One open document and the dispatcher of its session, whose client
/// declared some capabilities. It records each declaration hash computed.
struct Session {
    workspace: Workspace,
    client: Client,
    mode: Mode,
    refresh: Refresh,
    file: FileId,
    log: Arc<Mutex<Option<Vec<String>>>>,
}

impl Session {
    fn open(capabilities: Value, mode: Mode, path: &str, text: &str) -> Self {
        let log = Arc::new(Mutex::new(Some(Vec::new())));
        let mut workspace = Workspace::over(VlieDatabase::with_logs(log.clone()));
        let file = workspace.add(path, text);
        workspace.open(file, 1);
        let mut session = Session {
            workspace,
            client: client_with(capabilities),
            mode,
            refresh: Refresh::default(),
            file,
            log,
        };
        session.opened();
        session
    }

    fn opened(&mut self) {
        let view = self.workspace.refresh_view(&self.client, self.mode);
        document_opened(&mut self.refresh, &view, self.file);
    }

    fn change(&mut self, text: &str) {
        self.workspace.edit(self.file, text);
        self.changed();
    }

    fn changed(&mut self) {
        let view = self.workspace.refresh_view(&self.client, self.mode);
        document_changed(&mut self.refresh, &view, self.file);
    }

    fn close(&mut self) {
        self.workspace.close(self.file);
        let view = self.workspace.refresh_view(&self.client, self.mode);
        document_closed(&mut self.refresh, &view, self.file);
    }

    fn due(&mut self) -> Vec<Feature> {
        let view = self.workspace.refresh_view(&self.client, self.mode);
        take_due(&mut self.refresh, &view)
    }

    /// How many declaration hashes were computed since the last call.
    fn hashes(&self) -> usize {
        let events = self.log.lock().replace(Vec::new()).unwrap();
        events
            .iter()
            .filter(|event| event.contains("file_declaration_hash("))
            .count()
    }
}

/// The features a changed declaration refreshes, after the inline values
/// that any edit refreshes.
const DECLARATIONS: [Feature; 5] = [
    Feature::InlineValues,
    Feature::Diagnostics,
    Feature::SemanticTokens,
    Feature::InlayHints,
    Feature::CodeLenses,
];

/// A document in each language: its path, its text, the text with another
/// body, and the text with another declaration.
const DOCUMENTS: [[&str; 4]; 2] = [
    [
        "/w/A.java",
        "class A { int f() { return 1; } }",
        "class A { int f() { return 2; } }",
        "class A { int f() { return 1; } int n; }",
    ],
    [
        "/w/A.kt",
        "class A { fun f(): Int { return 1 } }",
        "class A { fun f(): Int { return 2 } }",
        "class A { fun f(): Int { return 1 }\nval n = 1 }",
    ],
];

/// REQ-9883, REQ-9927: an edit computes no declaration hash, which is left
/// to the end of the window. There each file edited in it is compared once,
/// and only a changed declaration refreshes what other files show.
#[tokio::test(start_paused = true)]
async fn declarations_are_compared_once_at_the_end_of_the_window() {
    for [path, original, body, declared] in DOCUMENTS {
        let mut session = Session::open(refreshes("semanticTokens"), Mode::Push, path, original);
        assert_eq!(session.hashes(), 1, "{path}: the open's baseline");
        assert_eq!(session.due(), [Feature::InlineValues], "{path}: open");
        assert_eq!(session.hashes(), 0, "{path}: nothing to compare");

        session.change(body);
        assert_eq!(session.hashes(), 0, "{path}: an edit hashed");
        assert_eq!(session.due(), [Feature::InlineValues], "{path}: body");
        assert_eq!(session.hashes(), 1, "{path}: body");

        session.change(declared);
        // A save and a duplicate open in the window neither compare again
        // nor replace the declarations the client last saw.
        session.changed();
        session.opened();
        assert_eq!(session.hashes(), 0, "{path}: hashed within the window");
        assert_eq!(session.due(), DECLARATIONS, "{path}: declaration");
        assert_eq!(session.hashes(), 1, "{path}: declaration");
        assert_eq!(session.due(), [], "{path}: settled");

        session.change(original);
        session.change(declared);
        assert_eq!(session.due(), [Feature::InlineValues], "{path}: undone");
    }
}

/// REQ-9927: declarations are hashed only for a client that can take a
/// refresh for them. Any other still gets what an edit alone refreshes.
#[tokio::test(start_paused = true)]
async fn declarations_are_tracked_for_clients_that_refresh_them() {
    for (section, mode, tracked) in [
        ("foldingRange", Mode::Pull, false),
        ("diagnostics", Mode::Push, false),
        ("diagnostics", Mode::Pull, true),
        ("semanticTokens", Mode::Push, true),
        ("inlayHint", Mode::Push, true),
        ("inlineValue", Mode::Push, true),
        ("codeLens", Mode::Push, true),
    ] {
        for [path, original, _, declared] in DOCUMENTS {
            let mut session = Session::open(refreshes(section), mode, path, original);
            session.due();
            session.change(declared);
            let expected = if tracked {
                &DECLARATIONS[..]
            } else {
                &DECLARATIONS[..1]
            };
            assert_eq!(session.due(), expected, "{section} {mode:?} {path}");
            let hashes = if tracked { 2 } else { 0 };
            assert_eq!(session.hashes(), hashes, "{section} {mode:?} {path}");
        }
    }
}

/// REQ-9927: a document that closes within the window is compared at once
/// with its final text, so a saved declaration still refreshes the files
/// that read it, and an edit that was given up refreshes nothing.
#[tokio::test(start_paused = true)]
async fn closing_a_document_settles_its_declarations() {
    for [path, original, _, declared] in DOCUMENTS {
        for (on_disk, expected) in [
            (declared, &DECLARATIONS[..]),
            (original, &DECLARATIONS[..1]),
        ] {
            let mut session =
                Session::open(refreshes("semanticTokens"), Mode::Push, path, original);
            session.due();
            session.change(declared);
            session.workspace.edit(session.file, on_disk);
            session.close();
            assert_eq!(session.due(), expected, "{path}: {on_disk}");

            // The closed file is tracked no more, until it opens again.
            session.hashes();
            session.change("");
            assert_eq!(session.due(), [Feature::InlineValues], "{path}");
            assert_eq!(session.hashes(), 0, "{path}");
        }
    }
}

/// A new file table gives each file another id, so neither a hash nor a
/// waiting comparison of the old one outlives it. Nothing says what the
/// client last saw then, so the next edit refreshes once.
#[tokio::test(start_paused = true)]
async fn a_new_file_table_forgets_the_declarations() {
    let [path, original, body, declared] = DOCUMENTS[0];
    let mut session = Session::open(refreshes("semanticTokens"), Mode::Push, path, original);
    session.due();
    session.change(declared);
    session.refresh.forget_declarations();
    assert_eq!(session.due(), [Feature::InlineValues]);
    session.change(original);
    assert_eq!(session.due(), DECLARATIONS);
    session.change(body);
    assert_eq!(session.due(), [Feature::InlineValues]);
}

/// A document the database doesn't hold has no answers to refresh.
#[tokio::test(start_paused = true)]
async fn a_document_without_source_refreshes_nothing() {
    let mut workspace = Workspace::new();
    let file = workspace.name("/w/A.java");
    workspace.open(file, 1);
    let client = client_with(refreshes("semanticTokens"));
    let mut refresh = Refresh::default();
    let view = workspace.refresh_view(&client, Mode::Pull);
    document_opened(&mut refresh, &view, file);
    document_changed(&mut refresh, &view, file);
    document_closed(&mut refresh, &view, file);
    assert_eq!(take_due(&mut refresh, &view), []);
}

/// REQ-9927: each feature has the refresh request LSP 3.18 gives it, with
/// no parameters. The library content has none for the workspace.
#[tokio::test]
async fn each_feature_sends_its_refresh_request() {
    let (client, mut wire) = Wire::capture();
    for (feature, method) in [
        (Feature::Diagnostics, "workspace/diagnostic/refresh"),
        (Feature::SemanticTokens, "workspace/semanticTokens/refresh"),
        (Feature::FoldingRanges, "workspace/foldingRange/refresh"),
        (Feature::InlayHints, "workspace/inlayHint/refresh"),
        (Feature::InlineValues, "workspace/inlineValue/refresh"),
        (Feature::CodeLenses, "workspace/codeLens/refresh"),
    ] {
        send_feature(client.clone(), Feature::LibraryContent);
        send_feature(client.clone(), feature);
        let sent = wire.next().await;
        assert_eq!(sent["method"], method);
        assert!(sent["id"].is_i64() || sent["id"].is_string(), "{sent}");
        // A client that refuses keeps the session going.
        let refusal = json!({"code": -32601, "message": "no such method"});
        wire.send(json!({"jsonrpc": "2.0", "id": sent["id"], "error": refusal}))
            .await;
    }
}

/// REQ-9927: `settle` drains due features onto the JSON-RPC wire only for the
/// capabilities the client declared, and reports whether library content also
/// needs refetching.
#[tokio::test(start_paused = true)]
async fn settle_sends_only_supported_refresh_requests_over_the_wire() {
    let (client, mut wire, mut events) = editor::<RefreshDue>();
    client.filter().set_client(json!({
        "workspace": {
            "semanticTokens": {"refreshSupport": true},
            "codeLens": {"refreshSupport": true},
        }
    }));
    let mut workspace = Workspace::new();
    let file = workspace.add("/w/A.java", "class A { int f() { return 1; } }");
    workspace.open(file, 1);
    let mut refresh = Refresh::default();

    document_opened(
        &mut refresh,
        &workspace.refresh_view(&client, Mode::Push),
        file,
    );
    assert!(ends(&mut events, 1000).await);
    // Opening only queues `InlineValues`, which this client did not declare.
    assert!(!settle(
        &mut refresh,
        &workspace.refresh_view(&client, Mode::Push)
    ));
    let sent_after_open = crate::support::sent(&client, &mut wire).await;
    assert!(sent_after_open.is_empty(), "{sent_after_open:?}");

    // Changing a declaration triggers both declared features (`semanticTokens` and `codeLens`),
    // and skips undeclared ones (`inlayHint`, `inlineValue`, `diagnostic`).
    workspace.edit(file, "class A { int f() { return 1; } int added; }");
    document_changed(
        &mut refresh,
        &workspace.refresh_view(&client, Mode::Push),
        file,
    );
    request(&mut refresh, &client, Cause::Indexed);
    assert!(ends(&mut events, 1000).await);
    let needs_library = settle(&mut refresh, &workspace.refresh_view(&client, Mode::Push));
    assert!(needs_library, "Cause::Indexed includes LibraryContent");

    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    let messages = crate::support::sent(&client, &mut wire).await;
    let mut methods: Vec<&str> = messages
        .iter()
        .filter_map(|m| m["method"].as_str())
        .collect();
    methods.sort_unstable();
    assert_eq!(
        methods,
        [
            "workspace/codeLens/refresh",
            "workspace/semanticTokens/refresh",
        ]
    );
}
