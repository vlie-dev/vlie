// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sync generations, cancellation, first-sync offers and trust messages.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_lsp_build_state::sync::{Ended, Syncs, refusal_message, trust_remedy};
use vlie_sync_dispatch::TrustPolicy;

use crate::support::Build;

const A: &str = "/w/a";
const B: &str = "/w/b";

fn flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

/// Every folder's sync counts, a failure included, and the workspace is
/// indexed again once, after the last one ends.
#[test]
fn the_last_folder_sync_to_end_reloads_once() {
    let mut syncs = Syncs::default();
    let a = syncs.start(Path::new(A));
    let b = syncs.start(Path::new(B));
    assert_eq!(syncs.end(Path::new(A), a, false), Ended::Waiting);
    assert_eq!(syncs.end(Path::new(B), b, true), Ended::Reload);

    let a = syncs.start(Path::new(A));
    let b = syncs.start(Path::new(B));
    assert_eq!(syncs.end(Path::new(B), b, false), Ended::Waiting);
    assert_eq!(syncs.end(Path::new(A), a, false), Ended::Unchanged);
}

/// The success of a folder that ended early still asks for the reload when
/// the last folder fails.
#[test]
fn an_early_success_outlives_a_later_failure() {
    let mut syncs = Syncs::default();
    let a = syncs.start(Path::new(A));
    let b = syncs.start(Path::new(B));
    assert_eq!(syncs.end(Path::new(A), a, true), Ended::Waiting);
    assert_eq!(syncs.end(Path::new(B), b, false), Ended::Reload);
}

/// A reload spends the success, so the next failed sync asks for none.
#[test]
fn a_reload_is_asked_for_once() {
    let mut syncs = Syncs::default();
    let first = syncs.start(Path::new(A));
    assert_eq!(syncs.end(Path::new(A), first, true), Ended::Reload);
    let second = syncs.start(Path::new(A));
    assert_eq!(syncs.end(Path::new(A), second, false), Ended::Unchanged);
}

/// A later sync of a folder supersedes the earlier one's result, and the
/// later one's end decides.
#[test]
fn a_later_sync_of_a_folder_supersedes_the_earlier() {
    let mut syncs = Syncs::default();
    let first = syncs.start(Path::new(A));
    let second = syncs.start(Path::new(A));
    assert_eq!(syncs.end(Path::new(A), first, true), Ended::Superseded);
    assert!(syncs.is_running(Path::new(A)), "the later sync still runs");
    assert_eq!(syncs.end(Path::new(A), second, true), Ended::Reload);
}

/// The result of a superseded sync is dropped, so its success doesn't make
/// the failed later one ask for a reload.
#[test]
fn a_superseded_success_is_forgotten() {
    let mut syncs = Syncs::default();
    let first = syncs.start(Path::new(A));
    let second = syncs.start(Path::new(A));
    assert_eq!(syncs.end(Path::new(A), first, true), Ended::Superseded);
    assert_eq!(syncs.end(Path::new(A), second, false), Ended::Unchanged);
}

#[test]
fn a_sync_that_ended_cannot_end_again() {
    let mut syncs = Syncs::default();
    let generation = syncs.start(Path::new(A));
    assert_eq!(syncs.end(Path::new(A), generation, true), Ended::Reload);
    assert_eq!(syncs.end(Path::new(A), generation, true), Ended::Superseded);
    assert_eq!(
        syncs.end(Path::new(B), generation, true),
        Ended::Superseded,
        "a folder without a sync"
    );
}

#[test]
fn only_a_folder_with_a_sync_is_running() {
    let mut syncs = Syncs::default();
    assert!(!syncs.in_flight());
    let generation = syncs.start(Path::new(A));
    assert!(syncs.in_flight());
    assert!(syncs.is_running(Path::new(A)));
    assert!(!syncs.is_running(Path::new(B)));
    syncs.end(Path::new(A), generation, false);
    assert!(!syncs.in_flight());
    assert!(!syncs.is_running(Path::new(A)));
}

/// Starting again stops the build that runs for the folder, and no other.
#[test]
fn a_new_sync_cancels_the_build_it_supersedes() {
    let mut syncs = Syncs::default();
    let (ours, other) = (flag(), flag());
    let first = syncs.start(Path::new(A));
    let elsewhere = syncs.start(Path::new(B));
    assert!(syncs.attach_cancel(Path::new(A), first, ours.clone()));
    assert!(syncs.attach_cancel(Path::new(B), elsewhere, other.clone()));
    syncs.start(Path::new(A));
    assert!(ours.load(Ordering::Acquire));
    assert!(!other.load(Ordering::Acquire));
}

/// A build may start only for the generation that still holds the folder.
#[test]
fn a_superseded_removed_or_ended_sync_takes_no_cancellation() {
    let mut syncs = Syncs::default();
    let first = syncs.start(Path::new(A));
    let second = syncs.start(Path::new(A));
    assert!(
        !syncs.attach_cancel(Path::new(A), first, flag()),
        "superseded"
    );
    assert!(syncs.attach_cancel(Path::new(A), second, flag()), "current");
    syncs.end(Path::new(A), second, true);
    assert!(!syncs.attach_cancel(Path::new(A), second, flag()), "ended");
    let third = syncs.start(Path::new(A));
    syncs.remove(Path::new(A));
    assert!(!syncs.attach_cancel(Path::new(A), third, flag()), "removed");
}

/// A sync that ended by itself leaves its flag alone when the folder syncs
/// again.
#[test]
fn an_ended_sync_is_not_cancelled_later() {
    let mut syncs = Syncs::default();
    let cancel = flag();
    let first = syncs.start(Path::new(A));
    assert!(syncs.attach_cancel(Path::new(A), first, cancel.clone()));
    syncs.end(Path::new(A), first, true);
    syncs.start(Path::new(A));
    assert!(!cancel.load(Ordering::Acquire));
}

#[test]
fn removing_a_folder_cancels_its_sync_and_drops_its_result() {
    let mut syncs = Syncs::default();
    let cancel = flag();
    let generation = syncs.start(Path::new(A));
    assert!(syncs.attach_cancel(Path::new(A), generation, cancel.clone()));
    syncs.remove(Path::new(A));
    assert!(cancel.load(Ordering::Acquire));
    assert!(!syncs.in_flight());
    assert_eq!(syncs.end(Path::new(A), generation, true), Ended::Superseded);
}

/// The change of the workspace folders reloads the model itself. A success
/// from before it must not ask for another reload after the next failure.
#[test]
fn removing_the_last_syncing_folder_clears_an_earlier_success() {
    let mut syncs = Syncs::default();
    let a = syncs.start(Path::new(A));
    syncs.start(Path::new(B));
    assert_eq!(syncs.end(Path::new(A), a, true), Ended::Waiting);
    syncs.remove(Path::new(B));
    let again = syncs.start(Path::new(A));
    assert_eq!(syncs.end(Path::new(A), again, false), Ended::Unchanged);
}

/// While another folder still syncs, its end has to ask for the reload the
/// earlier success needs.
#[test]
fn removing_one_of_several_syncing_folders_keeps_an_earlier_success() {
    let mut syncs = Syncs::default();
    let a = syncs.start(Path::new(A));
    let b = syncs.start(Path::new(B));
    syncs.start(Path::new("/w/c"));
    assert_eq!(syncs.end(Path::new(A), a, true), Ended::Waiting);
    syncs.remove(Path::new("/w/c"));
    assert_eq!(syncs.end(Path::new(B), b, false), Ended::Reload);
}

/// A folder opened through a link and under its own name is one folder.
#[cfg(unix)]
#[test]
fn a_linked_folder_shares_the_sync_of_its_target() {
    let build = Build::new();
    let alias = build.outside().join("alias");
    std::os::unix::fs::symlink(&build.root, &alias).unwrap();
    let mut syncs = Syncs::default();
    let first = syncs.start(&build.root);
    assert!(syncs.is_running(&alias));
    let second = syncs.start(&alias);
    assert_eq!(syncs.end(&build.root, first, true), Ended::Superseded);
    assert_eq!(syncs.end(&build.root, second, true), Ended::Reload);
}

fn offers(syncs: &mut Syncs, queued: &[&PathBuf], open: &[&PathBuf]) -> Vec<PathBuf> {
    syncs.queue_first_syncs(queued.iter().map(|root| (*root).clone()));
    let open: Vec<_> = open.iter().map(|root| (*root).clone()).collect();
    syncs.take_first_syncs(&open)
}

/// REQ-9953: a folder of a build that was never synced is offered its first
/// sync, and one without a build or with a model is not.
#[test]
fn only_an_unsynced_build_is_offered_its_first_sync() {
    let (unsynced, synced, plain) = (Build::new(), Build::new(), Build::new());
    unsynced.write("pom.xml", "<project/>");
    synced.write("pom.xml", "<project/>");
    synced.write(".vlie/project.json", "{}");
    plain.write("README.md", "");
    let roots = [&unsynced.root, &synced.root, &plain.root];
    let mut syncs = Syncs::default();
    assert_eq!(
        offers(&mut syncs, &roots, &roots),
        std::slice::from_ref(&unsynced.root)
    );
    assert_eq!(syncs.first_offer_count(), 1);
}

#[test]
fn a_folder_is_offered_its_first_sync_once_a_session() {
    let build = Build::new();
    build.write("pom.xml", "<project/>");
    let root = [&build.root];
    let mut syncs = Syncs::default();
    assert_eq!(
        offers(&mut syncs, &[&build.root, &build.root], &root).len(),
        1
    );
    assert!(
        offers(&mut syncs, &[], &root).is_empty(),
        "the queue is taken"
    );
    assert!(
        offers(&mut syncs, &root, &root).is_empty(),
        "it joined again"
    );
    assert_eq!(syncs.first_offer_count(), 1);
}

/// What changed between joining and the editor's settings is looked at
/// again, and an offer withheld then doesn't count as made.
#[test]
fn an_offer_is_withheld_when_it_no_longer_applies() {
    let build = Build::new();
    build.write("pom.xml", "<project/>");
    let root = [&build.root];
    let mut syncs = Syncs::default();

    assert!(offers(&mut syncs, &root, &[]).is_empty(), "the folder left");

    syncs.queue_first_syncs([build.root.clone()]);
    let running = syncs.start(&build.root);
    assert!(offers(&mut syncs, &[], &root).is_empty(), "a sync runs");
    syncs.end(&build.root, running, false);

    syncs.queue_first_syncs([build.root.clone()]);
    let model = build.write(".vlie/project.json", "{}");
    assert!(offers(&mut syncs, &[], &root).is_empty(), "it was synced");
    assert_eq!(syncs.first_offer_count(), 0);

    std::fs::remove_file(model).unwrap();
    assert_eq!(
        offers(&mut syncs, &root, &root),
        std::slice::from_ref(&build.root)
    );
}

#[cfg(unix)]
#[test]
fn a_linked_folder_is_not_offered_the_sync_of_its_target_again() {
    let build = Build::new();
    build.write("pom.xml", "<project/>");
    let alias = build.outside().join("alias");
    std::os::unix::fs::symlink(&build.root, &alias).unwrap();
    let roots = [&build.root, &alias];
    let mut syncs = Syncs::default();
    assert_eq!(
        offers(&mut syncs, &roots, &roots),
        std::slice::from_ref(&build.root)
    );
}

/// REQ-0757: the remedy names what can grant trust to this caller. An
/// editor that declared the folder untrusted overrides the trust list, so
/// the command that edits the list must not be named.
#[test]
fn the_trust_remedy_names_what_the_caller_can_use() {
    let root = Path::new("/w/my app");
    let command = "vlie trust --grant";
    for policy in [TrustPolicy::UserList, TrustPolicy::ClientTrusted] {
        let remedy = trust_remedy(policy, root);
        assert!(remedy.contains(command), "{policy:?}: {remedy}");
        assert!(remedy.contains("/w/my app"), "{policy:?}: {remedy}");
    }
    let remedy = trust_remedy(TrustPolicy::ClientUntrusted, root);
    assert!(!remedy.contains(command), "{remedy}");
    assert!(remedy.contains("editor"), "{remedy}");
}

#[test]
fn a_refusal_names_the_folder_the_build_tool_and_the_remedy() {
    for (file, tool) in [("pom.xml", "Maven"), ("build.gradle", "Gradle")] {
        let build = Build::new();
        build.write(file, "");
        let refusal = refusal_message(TrustPolicy::UserList, &build.root);
        for part in [
            &*build.root.to_string_lossy(),
            tool,
            "refused",
            "vlie trust --grant",
        ] {
            assert!(refusal.contains(part), "{file}: {part} in {refusal}");
        }
    }
}
