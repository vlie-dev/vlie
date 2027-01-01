// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use serde_json::json;
use vlie_lsp_session::server::ServerState;
use vlie_lsp_session::watch::{begin, refresh_config_watch, registration_finished, watch_inputs};
use vlie_lsp_tests::state::closed_state;
use vlie_lsp_watch::session_watch::{
    RegistrationPhase, RegistrationState, WatchReply, WatchRequest,
};

/// A client whose capabilities permit registration but whose replies are
/// delivered directly to the real writer-side response adapter.
fn registering_state() -> ServerState {
    let mut state = closed_state();
    state.client.filter().set_client(json!({
        "workspace": {"didChangeWatchedFiles": {"dynamicRegistration": true}}
    }));
    // Recoveries record loss without starting unrelated disk jobs.
    state.workspace.scanning_sources = true;
    state
}

fn coverage(state: &ServerState) -> RegistrationState {
    state.workspace.watch.registration_state().unwrap()
}

fn answer(state: &mut ServerState, request: WatchRequest, error: Option<String>) {
    let owner = state.connection_id;
    registration_finished(
        state,
        WatchReply {
            owner,
            request,
            error,
        },
    );
}

fn settle_registration(state: &mut ServerState) -> u64 {
    // The writer dispatches at most one remove and one subsequent install
    // when an acknowledgement supersedes the earlier registration.
    for _ in 0..3 {
        let coverage = coverage(state);
        if let RegistrationPhase::Pending(request) = coverage.phase {
            answer(state, request, None);
        } else {
            break;
        }
    }
    let coverage = coverage(state);
    assert_eq!(coverage.confirmed, Some(coverage.desired));
    assert_eq!(coverage.phase, RegistrationPhase::Idle);
    assert!(!state.workspace.watch.native_running());
    coverage.desired
}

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
    let mut state = registering_state();
    state.roots = vec![root.clone()];
    begin(&mut state);
    let settle = |state: &mut ServerState| {
        refresh_config_watch(state);
        let (_, inputs) = vlie_sync_dispatch::check_model(&root, None);
        watch_inputs(state, vec![Arc::new(inputs)]);
        settle_registration(state)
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
    let (_, inputs) = vlie_sync_dispatch::check_model(&root, None);
    watch_inputs(&mut state, vec![Arc::new(inputs)]);
    assert!(
        !state.workspace.watch.native_running(),
        "the client's confirmed watchers cover the same places"
    );
    std::fs::write(
        root.join("pom.xml"),
        "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
    )
    .unwrap();
    assert_eq!(settle(&mut state), inherited + 1);
}

/// Rejected removal keeps the confirmed registration and native coverage.
/// A reply from the departed owner cannot affect its successor.
#[tokio::test]
async fn watch_coverage_rejected_removal_retains_confirmed_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = registering_state();
    state.roots = vec![dir.path().to_path_buf()];
    begin(&mut state);
    let owner = state.connection_id;
    let earlier = settle_registration(&mut state);
    state.workspace.watch.discard_buffered();
    begin(&mut state);
    let removal = WatchRequest::Remove(earlier);
    assert_eq!(coverage(&state).phase, RegistrationPhase::Pending(removal));
    answer(
        &mut state,
        removal,
        Some("client refused removal".to_owned()),
    );
    assert_eq!(coverage(&state).confirmed, Some(earlier));
    assert_eq!(coverage(&state).phase, RegistrationPhase::Rejected);
    assert!(state.workspace.watch.native_running());
    assert!(state.workspace.watch.buffered_loss());
    assert!(state.workspace.watch.disconnected(owner));
    state.connection_id += 1;
    begin(&mut state);
    let pending = WatchRequest::Register(coverage(&state).desired);
    assert_eq!(coverage(&state).phase, RegistrationPhase::Pending(pending));
    registration_finished(
        &mut state,
        WatchReply {
            owner,
            request: pending,
            error: None,
        },
    );
    assert_eq!(coverage(&state).phase, RegistrationPhase::Pending(pending));
    assert!(state.workspace.watch.native_running());
}

/// A superseded acknowledgement can record installation, but only current
/// coverage may retire native watches.
#[tokio::test]
async fn watch_coverage_superseded_acknowledgment_keeps_native() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = registering_state();
    state.roots = vec![dir.path().to_path_buf()];
    begin(&mut state);
    let earlier = coverage(&state).desired;
    let installation = WatchRequest::Register(earlier);
    assert_eq!(
        coverage(&state).phase,
        RegistrationPhase::Pending(installation)
    );
    begin(&mut state);
    answer(&mut state, installation, None);
    assert_eq!(coverage(&state).confirmed, Some(earlier));
    assert!(state.workspace.watch.native_running());
    assert!(!state.workspace.watch.buffered_loss());
    let removal = WatchRequest::Remove(earlier);
    assert_eq!(coverage(&state).phase, RegistrationPhase::Pending(removal));
    answer(&mut state, removal, None);
    assert_eq!(coverage(&state).confirmed, None);
    let current = coverage(&state).desired;
    let installation = WatchRequest::Register(current);
    assert_eq!(
        coverage(&state).phase,
        RegistrationPhase::Pending(installation)
    );
    answer(&mut state, installation, None);
    assert_eq!(coverage(&state).confirmed, Some(current));
    assert!(!state.workspace.watch.native_running());
    assert!(state.workspace.watch.buffered_loss());
}
