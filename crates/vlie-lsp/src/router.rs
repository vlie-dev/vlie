// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The typed router over `gen-lsp-types` (ADR-0440).
//!
//! `async-lsp`'s own router is bound to `lsp-types` 0.95, which predates
//! 3.18, so Vlie dispatches with its own: a request handler takes the typed
//! parameters and returns a future of the typed result, and a notification
//! handler runs synchronously on the state, because notifications are
//! ordered and alone may change it (REQ-1305). Every result passes the
//! capability filter on its way out (REQ-9819).

use std::any::TypeId;
use std::future::{Future, ready};
use std::ops::ControlFlow;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_lsp::{AnyEvent, AnyNotification, AnyRequest, ErrorCode, LspService, ResponseError};
use gen_lsp_types::{LspNotificationMethod, LspRequestMethod, Notification, Request, Uri};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use tower::Service;

use crate::capabilities::CapabilityFilter;

mod uinteger;

type BoxResponse = Pin<Box<dyn Future<Output = Result<Value, ResponseError>> + Send>>;
type RequestHandler<St> =
    Box<dyn Fn(&mut St, AnyRequest, Option<Refusal<St>>) -> BoxResponse + Send>;
type NotificationHandler<St> =
    Box<dyn Fn(&mut St, AnyNotification) -> ControlFlow<async_lsp::Result<()>> + Send>;
type Refusal<St> = fn(&mut St, &Uri) -> Option<ResponseError>;
type EventHandler<St> = Box<dyn Fn(&mut St, AnyEvent) -> ControlFlow<async_lsp::Result<()>> + Send>;

/// Dispatches each message to the handler registered for its method.
pub struct Router<St> {
    state: St,
    filter: Arc<CapabilityFilter>,
    requests: FxHashMap<&'static str, RequestHandler<St>>,
    notifications: FxHashMap<&'static str, NotificationHandler<St>>,
    events: FxHashMap<TypeId, EventHandler<St>>,
    /// Called with the method before each request and notification from the
    /// client, never for a loopback event, so the state knows when the
    /// client last acted.
    activity: Option<fn(&mut St, &str)>,
    /// Asked after decoding a request whether the state refuses its document.
    refusal: Option<Refusal<St>>,
}

impl<St: Send + 'static> Router<St> {
    /// A router over `state` with no handlers, filtering results through
    /// `filter`.
    pub fn new(state: St, filter: Arc<CapabilityFilter>) -> Self {
        Router {
            state,
            filter,
            requests: FxHashMap::default(),
            notifications: FxHashMap::default(),
            events: FxHashMap::default(),
            activity: None,
            refusal: None,
        }
    }

    /// Call `hook` with the method before each request and notification the
    /// client sends.
    pub fn on_activity(&mut self, hook: fn(&mut St, &str)) -> &mut Self {
        self.activity = Some(hook);
        self
    }

    /// Answer a decoded request with the state's refusal of its document,
    /// without running its handler.
    pub(crate) fn refuse_requests(&mut self, refusal: Refusal<St>) -> &mut Self {
        self.refusal = Some(refusal);
        self
    }

    /// Handle request `R` with `handler`.
    pub fn request<R, Fut>(
        &mut self,
        handler: impl Fn(&mut St, R::Params) -> Fut + Send + 'static,
    ) -> &mut Self
    where
        R: Request,
        Fut: Future<Output = Result<R::Result, ResponseError>> + Send + 'static,
    {
        let method = R::METHOD.as_str();
        let filter = self.filter.clone();
        self.requests.insert(
            method,
            Box::new(move |state, request, refusal| {
                if !matches!(R::METHOD, LspRequestMethod::Custom(_))
                    && !object_or_absent(&request.params)
                {
                    return Box::pin(ready(Err(ResponseError::new(
                        ErrorCode::INVALID_PARAMS,
                        format_args!("invalid parameters for {method}: expected an object"),
                    ))));
                }
                // Preserve just the URI across decoding, which consumes the
                // JSON parameters. Unknown fields cannot name a document
                // for this request, and invalid input cannot inspect one.
                let target = refusal.and_then(|check| {
                    request_document(method, &request.params).map(|uri| (check, uri))
                });
                match decode::<R::Params>(request.params) {
                    Ok(params) => {
                        if let Some((check, uri)) = target
                            && let Some(error) = check(state, &uri)
                        {
                            return Box::pin(ready(Err(error)));
                        }
                        let response = handler(state, params);
                        let filter = filter.clone();
                        Box::pin(async move {
                            let result = response.await?;
                            let mut value = serde_json::to_value(result)
                                .map_err(|e| ResponseError::new(ErrorCode::INTERNAL_ERROR, e))?;
                            filter.apply(method, &mut value);
                            Ok(value)
                        })
                    }
                    Err(e) => Box::pin(ready(Err(ResponseError::new(
                        ErrorCode::INVALID_PARAMS,
                        format_args!("invalid parameters for {method}: {e}"),
                    )))),
                }
            }),
        );
        self
    }

    /// Handle notification `N` with `handler`.
    ///
    /// Parameters that don't decode are logged and the notification is
    /// dropped: a malformed notification has no answer to carry an error,
    /// and stopping the server over one would lose the session.
    pub fn notification<N: Notification>(
        &mut self,
        handler: impl Fn(&mut St, N::Params) -> ControlFlow<async_lsp::Result<()>> + Send + 'static,
    ) -> &mut Self {
        let method = N::METHOD.as_str();
        self.notifications.insert(
            method,
            Box::new(move |state, notification| {
                if !matches!(N::METHOD, LspNotificationMethod::Custom(_))
                    && !object_or_absent(&notification.params)
                {
                    tracing::warn!(method, "dropping a notification with non-object parameters");
                    return ControlFlow::Continue(());
                }
                match decode::<N::Params>(notification.params) {
                    Ok(params) => handler(state, params),
                    Err(e) => {
                        tracing::warn!(method, "dropping a notification that doesn't decode: {e}");
                        ControlFlow::Continue(())
                    }
                }
            }),
        );
        self
    }

    /// Handle the server's own loopback event `E` with `handler`.
    pub fn event<E: Send + 'static>(
        &mut self,
        handler: impl Fn(&mut St, E) -> ControlFlow<async_lsp::Result<()>> + Send + 'static,
    ) -> &mut Self {
        self.events.insert(
            TypeId::of::<E>(),
            Box::new(move |state, event| match event.downcast::<E>() {
                Ok(event) => handler(state, event),
                Err(_) => ControlFlow::Continue(()),
            }),
        );
        self
    }

    /// The methods of every request with a handler.
    pub fn handled_requests(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.requests.keys().copied()
    }

    /// The methods of every notification with a handler.
    pub fn handled_notifications(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.notifications.keys().copied()
    }

    /// The state the handlers share.
    pub fn state(&self) -> &St {
        &self.state
    }

    /// The state the handlers share, mutably.
    pub fn state_mut(&mut self) -> &mut St {
        &mut self.state
    }
}

/// Why a message can't have its typed parameters.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Undecodable {
    #[error(transparent)]
    Shape(#[from] serde_json::Error),
    #[error(transparent)]
    Range(#[from] uinteger::OutOfRange),
}

/// The typed parameters of a message, from its JSON value or a reference to it.
pub(crate) fn decode<'de, T: Deserialize<'de> + Serialize>(
    params: impl Deserializer<'de, Error = serde_json::Error>,
) -> Result<T, Undecodable> {
    let params = T::deserialize(params)?;
    uinteger::check(&params)?;
    Ok(params)
}

/// Standard LSP parameters are named. The transport represents omitted
/// parameters as `null`; the typed decoder decides whether that is valid.
fn object_or_absent(params: &Value) -> bool {
    params.is_object() || params.is_null()
}

/// The document field each request family actually reads. The other
/// families' fields can be unknown extension properties and must be ignored.
fn request_document(method: &str, params: &Value) -> Option<Uri> {
    let pointer = match method {
        "vlie/syntaxTree" | "vlie/itemTree" => "/textDocument/uri",
        "workspace/executeCommand" => "/arguments/0/uri",
        method if method.starts_with("textDocument/") => "/textDocument/uri",
        method if method.ends_with("/resolve") => "/data/uri",
        method if method.starts_with("callHierarchy/") || method.starts_with("typeHierarchy/") => {
            "/item/uri"
        }
        _ => return None,
    };
    Some(Uri(params.pointer(pointer)?.as_str()?.to_owned()))
}

impl<St> Service<AnyRequest> for Router<St> {
    type Response = Value;
    type Error = ResponseError;
    type Future = BoxResponse;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, request: AnyRequest) -> Self::Future {
        if let Some(activity) = self.activity {
            activity(&mut self.state, &request.method);
        }
        let handler = (!request.method.starts_with("$/"))
            .then(|| self.requests.get(request.method.as_str()))
            .flatten();
        match handler {
            Some(handler) => handler(&mut self.state, request, self.refusal),
            None => Box::pin(ready(Err(ResponseError::new(
                ErrorCode::METHOD_NOT_FOUND,
                format_args!("no handler for {}", request.method),
            )))),
        }
    }
}

impl<St> LspService for Router<St> {
    fn notify(&mut self, notification: AnyNotification) -> ControlFlow<async_lsp::Result<()>> {
        if let Some(activity) = self.activity {
            activity(&mut self.state, &notification.method);
        }
        match self.notifications.get(notification.method.as_str()) {
            Some(handler) => handler(&mut self.state, notification),
            None => {
                // `$/` notifications are optional by the specification, and
                // an unknown one is logged, not fatal.
                if !notification.method.starts_with("$/") {
                    tracing::warn!(method = %notification.method, "no handler for notification");
                }
                ControlFlow::Continue(())
            }
        }
    }

    fn emit(&mut self, event: AnyEvent) -> ControlFlow<async_lsp::Result<()>> {
        match self.events.get(&event.inner().type_id()) {
            Some(handler) => handler(&mut self.state, event),
            None => ControlFlow::Continue(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::ready;

    use gen_lsp_types::{HoverRequest, LspRequestMethod, MessageDirection, Request};
    use serde_json::{Value, json};

    use crate::guard::tests::Wire;

    enum Echo {}

    impl Request for Echo {
        type Params = Value;
        type Result = Value;
        const METHOD: LspRequestMethod<'static> = LspRequestMethod::Custom("test/echo");
        const MESSAGE_DIRECTION: MessageDirection = MessageDirection::ClientToServer;
    }

    /// The actual wire retains exact IDs, UTF-8 bytes and JSON values. The
    /// router checks standard named parameters while accepting the custom
    /// method's own shape and ignoring unknown notifications.
    #[tokio::test]
    async fn review_envelopes_preserve_fields_and_validate_named_params() {
        let mut wire = Wire::serve(|router| {
            router
                .request::<Echo, _>(|_, params| ready(Ok(params)))
                .request::<HoverRequest, _>(|_, _| ready(Ok(None)));
        });
        wire.initialize().await;
        let payload = json!({
            "array": [null, true, false, -2147483648i64, 2147483647, 0, 0.125, "é😀"],
            "object": {"name": "漢字"}
        });
        for id in [json!(-2147483648i64), json!(2147483647), json!("漢字😀")] {
            wire.send(
                json!({"jsonrpc": "2.0", "id": id, "method": "test/echo", "params": payload}),
            )
            .await;
            let response = wire.until(|message| message.get("id") == Some(&id)).await;
            assert_eq!(
                response,
                json!({"jsonrpc": "2.0", "id": id, "result": payload})
            );
        }
        wire.send(json!({"jsonrpc": "2.0", "id": 10, "method": "test/echo"}))
            .await;
        assert_eq!(
            wire.response(10).await,
            json!({"jsonrpc": "2.0", "id": 10, "result": null})
        );
        wire.send_request(11, "test/echo", json!(["custom", 42]))
            .await;
        assert_eq!(wire.response(11).await["result"], json!(["custom", 42]));

        let named = json!({"textDocument": {"uri": "file:///A.java"}, "position": {"line": 0, "character": 0}});
        for (id, method, params, code) in [
            (12, "test/Echo", Value::Null, -32601),
            (13, "$/custom", named.clone(), -32601),
            (
                14,
                "textDocument/hover",
                json!([named["textDocument"], named["position"]]),
                -32602,
            ),
            (
                15,
                "textDocument/hover",
                json!({"textDocument": named["textDocument"]}),
                -32602,
            ),
        ] {
            wire.send_request(id, method, params).await;
            let response = wire.response(id).await;
            assert_eq!(response["jsonrpc"], "2.0");
            assert_eq!(response["id"], id);
            assert_eq!(response["error"]["code"], code);
            assert!(
                response["error"]["message"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            );
            assert!(response.get("result").is_none());
            assert!(response.get("method").is_none());
        }

        wire.forget_seen();
        wire.notify("$/unknown", json!({})).await;
        wire.notify("unknown/notification", json!({})).await;
        wire.notify("textDocument/didOpen", json!([])).await;
        let mut extra = named;
        extra["unknownField"] = json!("ignored");
        wire.send_request(16, "textDocument/hover", extra).await;
        assert_eq!(
            wire.response(16).await,
            json!({"jsonrpc": "2.0", "id": 16, "result": null})
        );
        assert!(
            wire.seen()
                .iter()
                .all(|message| message.get("method").is_some()),
            "notifications answered: {:?}",
            wire.seen()
        );
    }
}
