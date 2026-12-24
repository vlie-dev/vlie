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
use gen_lsp_types::{Notification, Request};
use rustc_hash::FxHashMap;
use serde_json::Value;
use tower::Service;

use crate::capabilities::CapabilityFilter;

type BoxResponse = Pin<Box<dyn Future<Output = Result<Value, ResponseError>> + Send>>;
type RequestHandler<St> = Box<dyn Fn(&mut St, AnyRequest) -> BoxResponse + Send>;
type NotificationHandler<St> =
    Box<dyn Fn(&mut St, AnyNotification) -> ControlFlow<async_lsp::Result<()>> + Send>;
type Refusal<St> = fn(&mut St, &AnyRequest) -> Option<ResponseError>;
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
    /// Asked before each request whether the state refuses it.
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

    /// Answer each request `refusal` returns an error for with that error,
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
            Box::new(move |state, request| {
                match serde_json::from_value::<R::Params>(request.params) {
                    Ok(params) => {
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
                match serde_json::from_value::<N::Params>(notification.params) {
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
        if let Some(refusal) = self.refusal
            && let Some(error) = refusal(&mut self.state, &request)
        {
            return Box::pin(ready(Err(error)));
        }
        match self.requests.get(request.method.as_str()) {
            Some(handler) => handler(&mut self.state, request),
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
