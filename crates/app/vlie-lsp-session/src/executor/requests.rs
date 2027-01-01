// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed request entry points, availability, rerun policy, and replies.

use std::future::Future;
use std::sync::Arc;

use async_lsp::{ErrorCode, ResponseError};
use gen_lsp_types::{Request, Uri};
use vlie_salsa::VlieDatabase;

use super::{
    CancelHandle, PROPAGATED, Reruns, Run, Snapshots, Ticket, Work, reruns, resumed, reused,
};
use crate::cancellation::{cancellation_error, server_cancellable, superseded};
use vlie_lsp_editor_state::document::{Document, Located};
use crate::server::ServerState;
use vlie_lsp_protocol::text::Text;

/// Run request `R`'s `work` on a snapshot of `state`'s revision, again on a
/// newer one when an edit cancels it, and answer the last run.
pub fn on_snapshot<R, T, F>(
    state: &mut ServerState,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Send + 'static,
    F: Fn(&VlieDatabase) -> T + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    futures::future::Either::Right(request_snapshot::<R, T, F>(state, work))
}

/// [`on_snapshot`] for work that depends on more of the server state than
/// the snapshot holds: `prepare` takes it when each run starts, so a run
/// that waited sees the state of its own turn.
pub fn on_snapshot_prepared<R, T, P, W>(
    state: &mut ServerState,
    empty: T,
    prepare: P,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, P, W>
where
    R: Request,
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: FnOnce(&VlieDatabase) -> T + Send + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let reruns = reruns_of::<R>(state);
    futures::future::Either::Right(run_on_snapshot::<R, T, P, W>(state, prepare, reruns, None))
}

/// Whether request `R` can run on the current revision.
pub fn available<R: Request>(state: &ServerState) -> bool {
    state.workspace.db.availability()
        >= crate::registration::minimum_execution_level(R::METHOD.as_str())
}

/// Run a request on a snapshot with its method's rerun policy.
pub fn request_snapshot<R, T, F>(
    state: &mut ServerState,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Send + 'static,
    F: Fn(&VlieDatabase) -> T + Send + Sync + 'static,
{
    let reruns = reruns_of::<R>(state);
    run_on_snapshot::<R, T, _, _>(state, reused(work), reruns, None)
}

/// The reruns request `R` takes. A request the server may cancel answers
/// `ServerCancelled` rather than rerun; the client asks again. A user-invoked
/// command (`workspace/executeCommand`) cannot be silently retried by the
/// client, so it reruns across non-reload internal changes (such as
/// background usage collection) as well as document edits. Any other request
/// reruns after document edits alone, and one an internal change cancelled
/// answers `ContentModified`.
fn reruns_of<R: Request>(state: &ServerState) -> Reruns {
    if server_cancellable(R::METHOD.as_str(), state.client.filter()) {
        Reruns::NEVER
    } else if R::METHOD == gen_lsp_types::ExecuteCommandRequest::METHOD {
        Reruns::ALWAYS
    } else {
        Reruns::AFTER_EDITS
    }
}

/// Run request `R`'s work until a run ends, whatever change cancels the
/// runs before it. It's for a request the client can't send again, such as
/// `workspace/willRenameFiles`, whose edit the client applies once as the
/// file moves: a cancelled run would lose the edit and leave the moved
/// file's package and references behind.
///
/// `prepare` gives each run its work from the server state when the run
/// starts, so a run after a reload names the files by their new ids, and a
/// run waits while the workspace is indexed, so it reads the workspace
/// rather than the empty file table indexing fills (REQ-9865).
pub fn on_snapshot_to_completion<R, T, P, W>(
    state: &mut ServerState,
    prepare: P,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, P, W>
where
    R: Request,
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: FnOnce(&VlieDatabase) -> T + Send + 'static,
{
    run_on_snapshot::<R, T, P, W>(state, prepare, Reruns::TO_COMPLETION, None)
}

/// [`on_snapshot`] for resuming work: request `R`'s `work` takes newer
/// snapshots from its [`Snapshots`] while the change that cancelled it is
/// one the request reruns after, and answers `None` once they give out.
pub fn on_snapshot_resuming<R, T, F>(
    state: &mut ServerState,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Send + 'static,
    F: Fn(&mut Snapshots) -> Option<T> + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let reruns = reruns_of::<R>(state);
    futures::future::Either::Right(run_on_snapshot::<R, T, _, _>(
        state,
        resumed(work),
        reruns,
        None,
    ))
}

/// Run request `R`'s work on a snapshot, again on a newer one while a
/// change cancels it and `reruns` allows it.
pub fn run_on_snapshot<R, T, P, W>(
    state: &mut ServerState,
    prepare: P,
    reruns: Reruns,
    cancel: Option<CancelHandle>,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, P, W>
where
    R: Request,
    T: Send + 'static,
    P: Fn(&ServerState) -> W + Send + Sync + 'static,
    W: Work<Output = T>,
{
    let method = R::METHOD.as_str();
    let cancelled = cancellation_error(method, state.client.filter());
    let background = vlie_lsp_scheduling::priority::claim_background_pool();
    let ended = reruns::runs(state, prepare, reruns, background, cancel);
    async move { answer(method, ended.await, cancelled) }
}

/// What request `method` answers for how its last run ended, with
/// `cancelled` the error a cancellation gets.
fn answer<T>(
    method: &str,
    ended: Result<T, Run<T>>,
    cancelled: ResponseError,
) -> Result<T, ResponseError> {
    match ended {
        Ok(value) => Ok(value),
        Err(Run::Panicked(message)) => {
            crate::logging::record_panic(Some(method), None);
            Err(ResponseError::new(
                ErrorCode::INTERNAL_ERROR,
                format_args!("{method} panicked: {message}"),
            ))
        }
        Err(Run::Propagated) => Err(ResponseError::new(
            ErrorCode::INTERNAL_ERROR,
            format_args!("{method} {PROPAGATED}"),
        )),
        Err(Run::Failed(error)) => Err(error),
        Err(Run::Gated(cause)) => {
            let mut error = cancelled;
            error.message = format!("a script's {} cancelled {method}", cause.describe());
            Err(error)
        }
        Err(Run::Cancelled | Run::Done(_)) => Err(cancelled),
    }
}

/// Run request `R`'s `work` on the document `uri` names, a workspace file
/// or a library document alike, with its text. Answer `empty` when the
/// request is unavailable or the server holds no such document. It reruns as
/// [`on_snapshot`] does, resolving the document again on each snapshot.
pub fn on_document<R, T, F>(
    state: &mut ServerState,
    uri: &Uri,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Clone + Send + Sync + 'static,
    F: Fn(&VlieDatabase, &Document, &Text) -> T + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let located: Located = crate::document::locate(state, uri);
    let encoding = state.encoding;
    futures::future::Either::Right(request_snapshot::<R, T, _>(state, move |db| {
        match Document::resolve(db, &located) {
            Some(document) => {
                let text = document.text(db, encoding);
                work(db, &document, &text)
            }
            None => empty.clone(),
        }
    }))
}

/// A document request that must finish after an internal change, resolving
/// the URI and its mapper again for every snapshot. Before initial semantic
/// availability the handler's ordinary empty result is still appropriate.
pub fn on_document_to_completion<R, T, F>(
    state: &mut ServerState,
    uri: &Uri,
    empty: T,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Clone + Send + Sync + 'static,
    F: Fn(&VlieDatabase, &Document, &Text, &crate::server::UriMapper) -> T + Send + Sync + 'static,
{
    if !available::<R>(state) {
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let uri = uri.clone();
    let work = Arc::new(work);
    futures::future::Either::Right(on_snapshot_to_completion::<R, T, _, _>(
        state,
        move |state| {
            let located = crate::document::locate(state, &uri);
            let encoding = state.encoding;
            let uris = state.uri_mapper();
            let empty = empty.clone();
            let work = work.clone();
            move |db| match Document::resolve(db, &located) {
                Some(document) => {
                    let text = document.text(db, encoding);
                    work(db, &document, &text, &uris)
                }
                None => empty,
            }
        },
    ))
}

/// [`on_document`] for a request a newer one of its method for the same
/// document supersedes (REQ-1355), holding `ticket` from that method's
/// [`vlie_lsp_scheduling::superseding::Superseding`] tracker. A superseded request drops its
/// unclaimed snapshot, takes no rerun, and answers
/// `-32800 RequestCancelled` at once;
/// `work` gets the request's [`CancelHandle`] to stop early on its own.
pub fn on_document_superseding<R, T, F>(
    state: &mut ServerState,
    uri: &Uri,
    empty: T,
    ticket: Ticket,
    work: F,
) -> impl Future<Output = Result<T, ResponseError>> + Send + 'static + use<R, T, F>
where
    R: Request,
    T: Clone + Send + Sync + 'static,
    F: Fn(&VlieDatabase, &Document, &Text, &CancelHandle) -> T + Send + Sync + 'static,
{
    let Ticket {
        cancel,
        superseded: newer,
        done,
    } = ticket;
    if !available::<R>(state) {
        done.finish();
        return futures::future::Either::Left(std::future::ready(Ok(empty)));
    }
    let located: Located = crate::document::locate(state, uri);
    let encoding = state.encoding;
    let reruns = reruns_of::<R>(state);
    let worker_cancel = cancel.clone();
    let ran = run_on_snapshot::<R, T, _, _>(
        state,
        reused(move |db| {
            if worker_cancel.is_cancelled() {
                return empty.clone();
            }
            match Document::resolve(db, &located) {
                Some(document) => {
                    let text = document.text(db, encoding);
                    work(db, &document, &text, &worker_cancel)
                }
                None => empty.clone(),
            }
        }),
        reruns,
        Some(cancel),
    );
    futures::future::Either::Right(async move {
        // Prefer cancellation even when the worker just posted its result.
        let answer = tokio::select! {
            biased;
            Ok(()) = newer => Err(superseded()),
            answer = ran => answer,
        };
        done.finish();
        answer
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cancellation::SERVER_CANCELLED;

    #[test]
    fn unavailable_requests_finish_without_dispatching_work() {
        use futures::FutureExt as _;
        use gen_lsp_types::{ReferencesRequest, WorkspaceSymbolRequest};
        let mut state = ServerState::for_test();
        let uri = Uri("file:///Untitled.java".to_owned());
        let refs =
            on_document::<ReferencesRequest, _, _>(&mut state, &uri, None, |_, _, _| Some(1));
        assert!(matches!(refs.now_or_never(), Some(Ok(None))));
        let symbols =
            on_snapshot::<WorkspaceSymbolRequest, _, _>(&mut state, Vec::new(), |_| vec![1]);
        assert!(matches!(symbols.now_or_never(), Some(Ok(found)) if found.is_empty()));
    }

    /// REQ-9816: a diagnostic pull is server-cancellable, so it takes no
    /// second round: a change ends it with `-32802` and the client pulls
    /// again. A request the client can't cancel goes on across edits.
    #[test]
    fn a_diagnostic_pull_never_reruns() {
        use gen_lsp_types::{
            DocumentDiagnosticRequest, ExecuteCommandRequest, HoverRequest,
            WorkspaceDiagnosticRequest,
        };
        let state = ServerState::for_test();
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
        let cancelled =
            || cancellation_error(method, &crate::capabilities::CapabilityFilter::new());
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
}
