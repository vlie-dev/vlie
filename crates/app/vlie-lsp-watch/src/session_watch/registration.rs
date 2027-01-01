// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Connection-owned protocol registrations driven by the workspace writer.

use std::collections::BTreeMap;
use std::time::Duration;

use gen_lsp_types::{
    Registration, RegistrationParams, RegistrationRequest, Unregistration, UnregistrationParams,
    UnregistrationRequest,
};
use serde_json::{Value, json};

use super::Watch;
use std::path::PathBuf;
use vlie_lsp_protocol::bridge::Client;
use vlie_lsp_protocol::window_log as window;

use crate::{baseline_watchers, extension_config_watchers, input_watchers, watchers};

/// The id of the file watchers' registration.
const WATCHERS: &str = "vlie:watched-files";

/// Time allowed for either half of a client watch handoff. The writer never
/// waits for it, and native coverage remains active throughout.
const WATCH_REPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// One outstanding registration operation and its coverage revision.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum WatchRequest {
    /// Register the desired revision.
    Register(u64),
    /// Remove the confirmed revision before registering a replacement.
    Remove(u64),
}

/// The connection that owns the watch transport. A confirmed revision is
/// retained until removal succeeds, even if its coverage is superseded.
pub(super) struct ClientCoverage {
    owner: u64,
    client: Client,
    desired: u64,
    /// What the client watches at the desired revision, once a change has
    /// computed it.
    patterns: Option<Patterns>,
    confirmed: Option<u64>,
    phase: RegistrationPhase,
}

/// The client's watchers, each once, by their text.
type Patterns = BTreeMap<String, Value>;

/// State of the owning connection's registration handshake.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum RegistrationPhase {
    /// The client has no request awaiting an answer.
    Idle,
    /// The client owes an answer to this request.
    Pending(WatchRequest),
    /// A failed or timed-out request makes native coverage permanent.
    Rejected,
}

impl ClientCoverage {
    /// A connection owns the protocol requests and the watch event transport.
    pub(super) fn new(owner: u64, client: Client) -> Self {
        Self {
            owner,
            client,
            desired: 0,
            patterns: None,
            confirmed: None,
            phase: RegistrationPhase::Idle,
        }
    }

    /// The connection whose departure loses this coverage.
    pub(super) fn owner(&self) -> u64 {
        self.owner
    }

    /// The transport used by the workspace's disk sources.
    pub(super) fn client(&self) -> Client {
        self.client.clone()
    }

    /// A new coverage revision supersedes all earlier registration replies.
    pub(super) fn supersede(&mut self) {
        self.desired += 1;
        self.patterns = None;
    }
}

/// The asynchronous reply to a registration operation.
pub struct WatchReply {
    /// The connection that owned the operation.
    pub owner: u64,
    /// The operation to which the client answered.
    pub request: WatchRequest,
    /// Failure reported by the client or the request timeout.
    pub error: Option<String>,
}

/// The exact registration state observed by deterministic handoff tests.
#[cfg(feature = "test-utils")]
pub struct RegistrationState {
    /// Latest desired coverage revision.
    pub desired: u64,
    /// Confirmed client coverage.
    pub confirmed: Option<u64>,
    /// Status of the in-flight handshake.
    pub phase: RegistrationPhase,
}

#[cfg(feature = "test-utils")]
impl ClientCoverage {
    pub(super) fn state(&self) -> RegistrationState {
        RegistrationState {
            desired: self.desired,
            confirmed: self.confirmed,
            phase: self.phase,
        }
    }
}

/// Cover what the configuration and the build inputs lead to now. Begin a new
/// desired coverage revision if the client has to watch something else for it:
/// two sources can name one place, and the client watches it once. Install
/// native coverage before waiting for any client request, including removal of
/// an old registration.
pub(super) fn coverage_changed(watch: &mut Watch, roots: &[PathBuf], client: &Client) {
    let patterns = watch
        .coverage
        .as_ref()
        .map(|coverage| client_patterns(watch, roots, coverage));
    let covered = watch
        .coverage
        .as_ref()
        .filter(|coverage| coverage.patterns == patterns);
    if covered.is_some_and(|coverage| coverage.confirmed == Some(coverage.desired)) {
        return;
    }
    let covered = covered.is_some();
    if let Some(sink) = watch.sink.clone() {
        super::watch_natively(watch, roots, client, sink);
    }
    if covered {
        return;
    }
    let Some(coverage) = watch.coverage.as_mut() else {
        return;
    };
    coverage.supersede();
    coverage.patterns = patterns;
    drive_registration(watch, roots);
}

/// Everything the client has to watch for the current configuration and build
/// inputs.
fn client_patterns(watch: &Watch, roots: &[PathBuf], coverage: &ClientCoverage) -> Patterns {
    let relative = coverage.client.filter().negotiated().watched_files_relative;
    let config = watch.configuration();
    watchers(roots, relative, config.project_watch_targets())
        .into_iter()
        .chain(input_watchers(&watch.input_watch, relative))
        .chain(extension_config_watchers(roots, relative, &config))
        .chain(baseline_watchers(relative, &config))
        .map(|watcher| (watcher.to_string(), watcher))
        .collect()
}

/// Only one operation may be in flight on the owning connection. An
/// obsolete successful registration must be removed before its replacement.
fn drive_registration(watch: &mut Watch, roots: &[PathBuf]) {
    if watch.sink.is_none() {
        return;
    }
    let Some(coverage) = watch.coverage.as_ref() else {
        return;
    };
    if !coverage
        .client
        .filter()
        .negotiated()
        .watched_files_registration
        || coverage.phase != RegistrationPhase::Idle
        || coverage.confirmed == Some(coverage.desired)
    {
        return;
    }
    let request = coverage.confirmed.map_or(
        WatchRequest::Register(coverage.desired),
        WatchRequest::Remove,
    );
    let owner = coverage.owner;
    let client = coverage.client.clone();
    let registration = match request {
        WatchRequest::Register(_) => {
            let patterns: Vec<_> = client_patterns(watch, roots, coverage)
                .into_values()
                .collect();
            Some(Registration {
                id: WATCHERS.to_owned(),
                method: "workspace/didChangeWatchedFiles".to_owned(),
                register_options: Some(json!({"watchers": patterns})),
            })
        }
        WatchRequest::Remove(_) => None,
    };
    if let Some(coverage) = watch.coverage.as_mut() {
        coverage.phase = RegistrationPhase::Pending(request);
    }
    vlie_runtime::context::spawn(async move {
        let reply = tokio::time::timeout(WATCH_REPLY_TIMEOUT, async {
            if let Some(registration) = registration {
                client
                    .request::<RegistrationRequest>(RegistrationParams {
                        registrations: vec![registration],
                    })
                    .await
                    .map(|_| ())
            } else {
                client
                    .request::<UnregistrationRequest>(UnregistrationParams {
                        unregisterations: vec![Unregistration {
                            id: WATCHERS.to_owned(),
                            method: "workspace/didChangeWatchedFiles".to_owned(),
                        }],
                    })
                    .await
                    .map(|_| ())
            }
        })
        .await;
        let error = match reply {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.to_string()),
            Err(_) => Some("client did not answer".to_owned()),
        };
        let _ = client.emit(WatchReply {
            owner,
            request,
            error,
        });
    });
}

/// Apply an answer from the owning connection to its current handshake.
pub fn registration_finished(watch: &mut Watch, roots: &[PathBuf], reply: WatchReply) -> bool {
    let Some(coverage) = watch.coverage.as_mut() else {
        return false;
    };
    if coverage.owner != reply.owner || coverage.phase != RegistrationPhase::Pending(reply.request)
    {
        return false;
    }
    coverage.phase = RegistrationPhase::Idle;
    if let Some(error) = reply.error {
        // A timed-out registration may have reached the client. Never reuse
        // its identifier on this connection, and retain a confirmed watch
        // until its removal has actually been acknowledged.
        coverage.phase = RegistrationPhase::Rejected;
        let operation = match reply.request {
            WatchRequest::Register(_) => "register",
            WatchRequest::Remove(_) => "unregister",
        };
        window::log_error(
            &coverage.client,
            format!("could not {operation} file watchers: {error}; using native watchers"),
        );
        return watch.sink.is_some();
    }
    match reply.request {
        WatchRequest::Register(revision) => coverage.confirmed = Some(revision),
        WatchRequest::Remove(_) => coverage.confirmed = None,
    }
    if coverage.confirmed == Some(coverage.desired) && watch.sink.is_some() {
        watch.native = None;
        watch.native_targets = None;
        true
    } else {
        drive_registration(watch, roots);
        false
    }
}
