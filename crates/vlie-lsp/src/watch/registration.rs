// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Connection-owned protocol registrations driven by the workspace writer.

use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::time::Duration;

use gen_lsp_types::{
    Registration, RegistrationParams, RegistrationRequest, Unregistration, UnregistrationParams,
    UnregistrationRequest,
};
use serde_json::{Value, json};

use crate::bridge::Client;
use crate::router::Router;
use crate::server::ServerState;
use crate::window;

use super::{baseline_watchers, extension_config_watchers, input_watchers, watchers};

/// The id of the file watchers' registration.
const WATCHERS: &str = "vlie:watched-files";

/// Time allowed for either half of a client watch handoff. The writer never
/// waits for it, and native coverage remains active throughout.
const WATCH_REPLY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum WatchRequest {
    Register(u64),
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
    phase: Phase,
}

/// The client's watchers, each once, by their text.
type Patterns = BTreeMap<String, Value>;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Pending(WatchRequest),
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
            phase: Phase::Idle,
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

struct WatchReply {
    owner: u64,
    request: WatchRequest,
    error: Option<String>,
}

/// Cover what the configuration and the build inputs lead to now. Begin a new
/// desired coverage revision if the client has to watch something else for it:
/// two sources can name one place, and the client watches it once. Install
/// native coverage before waiting for any client request, including removal of
/// an old registration.
pub(super) fn coverage_changed(state: &mut ServerState) {
    let patterns = state
        .workspace
        .watch
        .coverage
        .as_ref()
        .map(|coverage| client_patterns(state, coverage));
    let covered = state
        .workspace
        .watch
        .coverage
        .as_ref()
        .filter(|coverage| coverage.patterns == patterns);
    if covered.is_some_and(|coverage| coverage.confirmed == Some(coverage.desired)) {
        return;
    }
    let covered = covered.is_some();
    if let Some(sink) = state.workspace.watch.sink.clone() {
        super::watch_natively(state, sink);
    }
    if covered {
        return;
    }
    let Some(coverage) = state.workspace.watch.coverage.as_mut() else {
        return;
    };
    coverage.supersede();
    coverage.patterns = patterns;
    drive_registration(state);
}

/// Everything the client has to watch for the current configuration and build
/// inputs.
fn client_patterns(state: &ServerState, coverage: &ClientCoverage) -> Patterns {
    let relative = coverage
        .client
        .filter()
        .negotiated()
        .watched_files_relative;
    let config = state.workspace.watch.config.read();
    watchers(&state.roots, relative, &config.project_watch_targets)
        .into_iter()
        .chain(input_watchers(&state.workspace.watch.input_watch, relative))
        .chain(extension_config_watchers(&state.roots, relative, &config))
        .chain(baseline_watchers(relative, &config))
        .map(|watcher| (watcher.to_string(), watcher))
        .collect()
}

/// Only one operation may be in flight on the owning connection. An
/// obsolete successful registration must be removed before its replacement.
fn drive_registration(state: &mut ServerState) {
    if state.workspace.watch.sink.is_none() {
        return;
    }
    let Some(coverage) = state.workspace.watch.coverage.as_ref() else {
        return;
    };
    if !coverage
        .client
        .filter()
        .negotiated()
        .watched_files_registration
        || coverage.phase != Phase::Idle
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
            let patterns: Vec<_> = client_patterns(state, coverage).into_values().collect();
            Some(Registration {
                id: WATCHERS.to_owned(),
                method: "workspace/didChangeWatchedFiles".to_owned(),
                register_options: Some(json!({"watchers": patterns})),
            })
        }
        WatchRequest::Remove(_) => None,
    };
    if let Some(coverage) = state.workspace.watch.coverage.as_mut() {
        coverage.phase = Phase::Pending(request);
    }
    vlie_common::context::spawn(async move {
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

fn registration_finished(state: &mut ServerState, reply: WatchReply) {
    let Some(coverage) = state.workspace.watch.coverage.as_mut() else {
        return;
    };
    if coverage.owner != reply.owner || coverage.phase != Phase::Pending(reply.request) {
        return;
    }
    coverage.phase = Phase::Idle;
    if let Some(error) = reply.error {
        // A timed-out registration may have reached the client. Never reuse
        // its identifier on this connection, and retain a confirmed watch
        // until its removal has actually been acknowledged.
        coverage.phase = Phase::Rejected;
        let operation = match reply.request {
            WatchRequest::Register(_) => "register",
            WatchRequest::Remove(_) => "unregister",
        };
        window::log_error(
            &coverage.client,
            format!("could not {operation} file watchers: {error}; using native watchers"),
        );
        if state.workspace.watch.sink.is_some() {
            super::recover(state);
        }
        return;
    }
    match reply.request {
        WatchRequest::Register(revision) => coverage.confirmed = Some(revision),
        WatchRequest::Remove(_) => coverage.confirmed = None,
    }
    if coverage.confirmed == Some(coverage.desired) && state.workspace.watch.sink.is_some() {
        state.workspace.watch.native = None;
        state.workspace.watch.native_targets = None;
        super::recover(state);
    } else {
        drive_registration(state);
    }
}

/// Connect asynchronous watch replies to the serialized writer.
pub(super) fn register(router: &mut Router<ServerState>) {
    router.event::<WatchReply>(|state, reply| {
        registration_finished(state, reply);
        ControlFlow::Continue(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Falling back from one inherited configuration to the next, and a build
    /// check that names the same places, need no other registration. A place
    /// nothing covered yet does.
    #[tokio::test]
    async fn watch_coverage_is_replaced_only_for_new_places() {
        let base = tempfile::tempdir().unwrap();
        let base = base.path().canonicalize().unwrap();
        let root = base.join("app");
        std::fs::create_dir(&root).unwrap();
        let own = root.join(".vlie.toml");
        let ancestor = base.join(".vlie.toml");
        for file in [&own, &ancestor] {
            std::fs::write(file, "").unwrap();
        }
        let mut state = ServerState::for_test();
        state.roots = vec![root.clone()];
        super::super::begin(&mut state);
        let settle = |state: &mut ServerState| {
            super::super::refresh_config_watch(state);
            let (_, inputs) = vlie_project::check_model(&root, None);
            super::super::watch_inputs(state, vec![std::sync::Arc::new(inputs)]);
            let coverage = state.workspace.watch.coverage.as_mut().unwrap();
            coverage.confirmed = Some(coverage.desired);
            state.workspace.watch.native = None;
            coverage.desired
        };
        let first = settle(&mut state);
        std::fs::remove_file(&own).unwrap();
        let inherited = settle(&mut state);
        assert_eq!(inherited, first + 1, "the inherited places are new");
        std::fs::remove_file(&ancestor).unwrap();
        assert_eq!(settle(&mut state), inherited);
        std::fs::write(&ancestor, "").unwrap();
        assert_eq!(settle(&mut state), inherited);
        std::fs::write(&own, "").unwrap();
        assert_eq!(settle(&mut state), inherited);
        let (_, inputs) = vlie_project::check_model(&root, None);
        super::super::watch_inputs(&mut state, vec![std::sync::Arc::new(inputs)]);
        assert!(
            state.workspace.watch.native.is_none(),
            "the client's confirmed watchers cover the same places"
        );

        std::fs::write(
            root.join("pom.xml"),
            "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
        )
        .unwrap();
        assert_eq!(settle(&mut state), inherited + 1);
    }

    /// Rejected removal keeps the confirmed registration and native
    /// coverage. A reply from the departed owner cannot affect its successor.
    #[tokio::test]
    async fn watch_coverage_rejected_removal_retains_confirmed_revision() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![dir.path().to_path_buf()];
        super::super::begin(&mut state);
        let owner = state.connection_id;
        let coverage = state.workspace.watch.coverage.as_mut().unwrap();
        coverage.confirmed = Some(1);
        coverage.desired = 2;
        coverage.phase = Phase::Pending(WatchRequest::Remove(1));
        state.workspace.scanning_sources = true;
        registration_finished(
            &mut state,
            WatchReply {
                owner,
                request: WatchRequest::Remove(1),
                error: Some("client refused removal".to_owned()),
            },
        );
        let coverage = state.workspace.watch.coverage.as_ref().unwrap();
        assert_eq!(coverage.confirmed, Some(1));
        assert_eq!(coverage.phase, Phase::Rejected);
        assert!(state.workspace.watch.native.is_some());
        assert!(state.workspace.watch.buffered_loss);
        assert!(state.workspace.watch.disconnected(owner));
        state.connection_id += 1;
        super::super::begin(&mut state);
        let coverage = state.workspace.watch.coverage.as_mut().unwrap();
        let pending = WatchRequest::Register(coverage.desired);
        coverage.phase = Phase::Pending(pending);
        registration_finished(
            &mut state,
            WatchReply {
                owner,
                request: pending,
                error: None,
            },
        );
        assert_eq!(
            state.workspace.watch.coverage.as_ref().unwrap().phase,
            Phase::Pending(pending)
        );
        assert!(state.workspace.watch.native.is_some());
    }

    /// A superseded acknowledgement can record installation, but only
    /// current coverage may retire native watches.
    #[tokio::test]
    async fn watch_coverage_superseded_acknowledgment_keeps_native() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = ServerState::for_test();
        state.roots = vec![dir.path().to_path_buf()];
        super::super::begin(&mut state);
        state.workspace.scanning_sources = true;
        let owner = state.connection_id;
        let coverage = state.workspace.watch.coverage.as_mut().unwrap();
        let earlier = coverage.desired;
        coverage.phase = Phase::Pending(WatchRequest::Register(earlier));
        coverage.supersede();
        registration_finished(
            &mut state,
            WatchReply {
                owner,
                request: WatchRequest::Register(earlier),
                error: None,
            },
        );
        let coverage = state.workspace.watch.coverage.as_mut().unwrap();
        assert_eq!(coverage.confirmed, Some(earlier));
        assert!(state.workspace.watch.native.is_some());
        assert!(!state.workspace.watch.buffered_loss);
        coverage.phase = Phase::Pending(WatchRequest::Remove(earlier));
        registration_finished(
            &mut state,
            WatchReply {
                owner,
                request: WatchRequest::Remove(earlier),
                error: None,
            },
        );
        let coverage = state.workspace.watch.coverage.as_mut().unwrap();
        assert_eq!(coverage.confirmed, None);
        let current = coverage.desired;
        coverage.phase = Phase::Pending(WatchRequest::Register(current));
        registration_finished(
            &mut state,
            WatchReply {
                owner,
                request: WatchRequest::Register(current),
                error: None,
            },
        );
        assert_eq!(
            state.workspace.watch.coverage.as_ref().unwrap().confirmed,
            Some(current)
        );
        assert!(state.workspace.watch.native.is_none());
        assert!(state.workspace.watch.buffered_loss);
    }
}
