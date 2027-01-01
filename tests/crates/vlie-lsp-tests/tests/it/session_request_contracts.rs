// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use async_lsp::ErrorCode;
use gen_lsp_types::Uri;
use vlie_lsp_execution::response::answer;
use vlie_lsp_scheduling::execution::Run;
use vlie_lsp_scheduling::revisions::Reruns;
use vlie_lsp_session::cancellation::SERVER_CANCELLED;
use vlie_lsp_session::cancellation::cancellation_error;
use vlie_lsp_session::executor::requests::{on_document, on_snapshot, reruns_of};

#[test]
fn unavailable_requests_finish_without_dispatching_work() {
    use futures::FutureExt as _;
    use gen_lsp_types::{ReferencesRequest, WorkspaceSymbolRequest};
    let mut state = vlie_lsp_tests::state::closed_state();
    let uri = Uri("file:///Untitled.java".to_owned());
    let refs = on_document::<ReferencesRequest, _, _>(&mut state, &uri, None, |_, _, _| Some(1));
    assert!(matches!(refs.now_or_never(), Some(Ok(None))));
    let symbols = on_snapshot::<WorkspaceSymbolRequest, _, _>(&mut state, Vec::new(), |_| vec![1]);
    assert!(matches!(symbols.now_or_never(), Some(Ok(found)) if found.is_empty()));
}

/// REQ-9816: a diagnostic pull is server-cancellable, so it takes no
/// second round: a change ends it with `-32802` and the client pulls
/// again. A request the client can't cancel goes on across edits.
#[test]
fn a_diagnostic_pull_never_reruns() {
    use gen_lsp_types::{
        DocumentDiagnosticRequest, ExecuteCommandRequest, HoverRequest, WorkspaceDiagnosticRequest,
    };
    let state = vlie_lsp_tests::state::closed_state();
    assert_eq!(
        reruns_of::<WorkspaceDiagnosticRequest>(&state),
        Reruns::NEVER
    );
    assert_eq!(
        reruns_of::<DocumentDiagnosticRequest>(&state),
        Reruns::NEVER
    );
    assert_eq!(reruns_of::<ExecuteCommandRequest>(&state), Reruns::ALWAYS);
    assert_eq!(reruns_of::<HoverRequest>(&state), Reruns::AFTER_EDITS);
}

/// REQ-8309: a diagnostics pull that met a propagated panic answers an
/// internal error naming the propagation, never the cancellation the
/// client retries; a cancelled one still answers the cancellation.
#[test]
fn a_propagated_panic_answers_an_internal_error() {
    let method = "textDocument/diagnostic";
    let cancelled = || {
        cancellation_error(
            method,
            &vlie_lsp_session::capabilities::CapabilityFilter::new(),
        )
    };
    let Err(error) = answer::<u8>(method, Err(Run::Propagated), cancelled()) else {
        panic!("a propagated panic answered a result");
    };
    assert_eq!(error.code, ErrorCode::INTERNAL_ERROR);
    assert!(error.message.contains("propagated"), "{}", error.message);
    let Err(error) = answer::<u8>(method, Err(Run::Cancelled), cancelled()) else {
        panic!("a cancellation answered a result");
    };
    assert_eq!(error.code, SERVER_CANCELLED);
}
