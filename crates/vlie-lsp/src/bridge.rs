// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed messages to the client.
//!
//! Every message the server sends by itself goes through [`Client`], which
//! passes its parameters through the capability filter first (REQ-9819,
//! REQ-9820) and queues it on the session's transport.

use std::sync::Arc;

use async_lsp::ClientSocket;
use gen_lsp_types::{Notification, ProgressToken, Request};

use crate::capabilities::CapabilityFilter;
use crate::concurrency::Ongoing;
use crate::partial::{PartialSender, Streams};
use crate::transport::Link;

/// The server's handle on the client: typed sends in `gen-lsp-types` terms,
/// each through the capability filter.
#[derive(Clone)]
pub struct Client {
    /// Delivers the server's own events. It sends the client nothing.
    socket: ClientSocket,
    shared: Arc<Shared>,
}

/// What every handle on one client shares.
pub(crate) struct Shared {
    link: Link,
    filter: Arc<CapabilityFilter>,
    partials: Streams,
    ongoing: Ongoing,
}

impl Shared {
    pub(crate) fn new(filter: Arc<CapabilityFilter>) -> Arc<Self> {
        Arc::new(Self {
            link: Link::default(),
            filter,
            partials: Streams::default(),
            ongoing: Ongoing::default(),
        })
    }
}

impl Client {
    /// A handle on the client of a session whose main loop `socket` reaches.
    pub(crate) fn connect(socket: ClientSocket, shared: Arc<Shared>) -> Self {
        Client { socket, shared }
    }

    /// A handle on no client: every send fails as it does once a session has
    /// ended.
    pub fn closed(filter: Arc<CapabilityFilter>) -> Self {
        let client = Self::connect(ClientSocket::new_closed(), Shared::new(filter));
        client.link().close();
        client
    }

    /// The capability filter every outgoing message passes.
    pub fn filter(&self) -> &Arc<CapabilityFilter> {
        &self.shared.filter
    }

    /// Reserve and release partial-result streams at the middleware boundary.
    pub(crate) fn partials(&self) -> &Streams {
        &self.shared.partials
    }

    /// Capture this request's stream in its synchronous handler, before
    /// the work can outlive the request or the token is reused.
    pub(crate) fn partial_sender(&self, token: ProgressToken) -> Option<PartialSender> {
        self.partials().sender(self, token)
    }

    /// Send request `R` to the client and wait for its answer.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the parameters don't serialize, the session has
    /// ended or the client answers with an error.
    pub async fn request<R: Request>(&self, params: R::Params) -> async_lsp::Result<R::Result> {
        let mut value = serde_json::to_value(params)?;
        self.filter().apply(R::METHOD.as_str(), &mut value);
        let answer = self.link().request(R::METHOD.as_str(), &value)?;
        let answer = answer.await.map_err(|_| async_lsp::Error::ServiceStopped)?;
        Ok(serde_json::from_value(
            answer.map_err(async_lsp::Error::Response)?,
        )?)
    }

    /// Send notification `N` to the client.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the parameters don't serialize or the session has
    /// ended.
    pub fn notify<N: Notification>(&self, params: N::Params) -> async_lsp::Result<()> {
        let mut value = serde_json::to_value(params)?;
        self.filter().apply(N::METHOD.as_str(), &mut value);
        self.link().notify(N::METHOD.as_str(), &value)
    }

    /// Queue `event` for the server's own event handlers.
    ///
    /// # Errors
    ///
    /// Returns `Err` when the main loop has stopped.
    pub fn emit<E: Send + 'static>(&self, event: E) -> async_lsp::Result<()> {
        self.socket.emit(event)
    }

    /// The way to the client, shared with the session's transport.
    pub(crate) fn link(&self) -> &Link {
        &self.shared.link
    }

    /// The client's requests in flight, shared between the layer that runs
    /// them and the transport that reads their cancellation.
    pub(crate) fn ongoing(&self) -> &Ongoing {
        &self.shared.ongoing
    }

    /// The raw socket, for the layers that take one.
    pub(crate) fn socket(&self) -> &ClientSocket {
        &self.socket
    }
}

#[cfg(test)]
mod tests {
    use gen_lsp_types::{ProgressNotification, ProgressParams, WorkspaceFoldersRequest};
    use serde_json::json;

    use crate::guard::tests::Wire;

    use super::*;

    /// Outgoing standard messages serialize the same JSON-RPC envelope as
    /// incoming replies. The bridge preserves the typed response, the
    /// peer's error, and both forms of progress token with an opaque value.
    #[tokio::test]
    async fn review_client_bridge_round_trips_responses_and_notifications() {
        let (client, mut wire) = Wire::capture();
        let caller = client.clone();
        let reply =
            tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
        let request = wire
            .until(|message| message["method"] == "workspace/workspaceFolders")
            .await;
        let id = request["id"].clone();
        assert!(id.is_i64());
        assert_eq!(
            request,
            json!({
                "jsonrpc": "2.0", "id": id, "method": "workspace/workspaceFolders"
            })
        );
        let folders = json!([{"uri": "file:///É", "name": "漢字"}]);
        wire.send(json!({"jsonrpc": "2.0", "id": id, "result": folders}))
            .await;
        let result = reply.await.unwrap().unwrap();
        assert_eq!(serde_json::to_value(result).unwrap(), folders);

        let caller = client.clone();
        let reply =
            tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
        let empty = wire
            .until(|message| message["method"] == "workspace/workspaceFolders")
            .await;
        assert_ne!(empty["id"], id);
        wire.send(json!({"jsonrpc": "2.0", "id": empty["id"], "result": null}))
            .await;
        assert_eq!(reply.await.unwrap().unwrap(), None);

        let caller = client.clone();
        let reply =
            tokio::spawn(async move { caller.request::<WorkspaceFoldersRequest>(()).await });
        let second = wire
            .until(|message| message["method"] == "workspace/workspaceFolders")
            .await;
        assert_ne!(second["id"], id);
        assert_ne!(second["id"], empty["id"]);
        let data = json!({"detail": [1, null, "É"]});
        wire.send(json!({"jsonrpc": "2.0", "id": second["id"], "error": {
            "code": -32803, "message": "client unable to list folders", "data": data
        }}))
        .await;
        let error = reply.await.unwrap().unwrap_err();
        match error {
            async_lsp::Error::Response(error) => {
                assert_eq!(error.code.0, -32803);
                assert_eq!(error.message, "client unable to list folders");
                assert_eq!(error.data, Some(data));
            }
            other => panic!("expected peer error: {other}"),
        }

        let value = json!([true, null, 0.125, "é😀"]);
        for token in [
            ProgressToken::Int(i32::MIN),
            ProgressToken::String("漢字".to_owned()),
        ] {
            client
                .notify::<ProgressNotification>(ProgressParams {
                    token: token.clone(),
                    value: value.clone(),
                })
                .unwrap();
            let progress = wire
                .until(|message| message["method"] == "$/progress")
                .await;
            assert_eq!(
                progress,
                json!({"jsonrpc": "2.0", "method": "$/progress", "params": {
                    "token": token, "value": value
                }})
            );
        }
    }
}
