// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! When an observed build input asks for a sync, and how checks end.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_lsp_build_state::observations::Outcome;
use vlie_lsp_build_state::prompts::BuildPrompts;
use vlie_sync_dispatch::{BuildInput, BuildInputs};

use crate::support::{EDITOR, observation, observe, regular, start};

/// Another editor of the same workspace.
const OTHER: u64 = 2;

/// Build-input discovery for virtual `root` containing `files`.
fn inputs_with(root: &Path, files: &[&Path]) -> Arc<BuildInputs> {
    let mut inputs = BuildInputs::default().with_build_tree(root, false);
    for file in files {
        inputs = inputs.with_file(*file);
    }
    Arc::new(inputs)
}

/// Observations are raw bytes, and neither a failed read nor a special
/// file is assigned the digest of an empty file. Missing breaks the
/// digest history, including when a file is recreated byte for byte.
#[test]
fn build_prompt_distinguishes_create_edit_delete_unreadable_and_recreate() {
    let root = Path::new("/virtual/prompts-distinguish");
    let path = root.join("build.gradle.kts");
    let mut prompts = BuildPrompts::default();
    let initial = inputs_with(root, &[]);
    let empty = BuildInput::of_bytes(&[]);
    assert!(observe(&mut prompts, root, &path, &initial, empty.clone()));
    let live = inputs_with(root, &[&path]);
    prompts.reconcile(root, Some(&initial), &live);
    assert!(!observe(&mut prompts, root, &path, &live, empty.clone()));
    let edited = BuildInput::of_bytes(&[0xff, 0x80]);
    assert_ne!(edited, empty);
    assert!(observe(&mut prompts, root, &path, &live, edited.clone()));
    assert!(!observe(&mut prompts, root, &path, &live, edited.clone()));
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &live,
        BuildInput::Unreadable
    ));
    assert!(!observe(&mut prompts, root, &path, &live, edited.clone()));
    assert!(observe(
        &mut prompts,
        root,
        &path,
        &live,
        BuildInput::Missing
    ));
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &live,
        BuildInput::Missing
    ));
    assert!(observe(&mut prompts, root, &path, &live, edited.clone()));
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &live,
        BuildInput::NotRegular
    ));
    assert!(observe(&mut prompts, root, &path, &live, edited));
}

#[test]
fn build_prompt_churn_retires_membership_and_rejects_late_checks() {
    let root = Path::new("/virtual/prompts-churn");
    let mut prompts = BuildPrompts::default();
    let absent = inputs_with(root, &[]);
    let digest = BuildInput::of_bytes(&[]);
    for n in 0..32 {
        let path = root.join(format!("script{n}.gradle"));
        let live = inputs_with(root, &[&path]);
        assert!(observe(&mut prompts, root, &path, &live, digest.clone()));
        let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        let stale = observation(root, &path, &live, digest.clone());
        prompts.reconcile(root, Some(&live), &absent);
        assert!(prompts.counts().observations == 0);
        assert!(!prompts.observe(late, &stale, Some(&absent)));
        // Even joining the same name again does not restore an older
        // observation. A new check starts a fresh digest history.
        let rejoined = inputs_with(root, &[&path]);
        prompts.reconcile(root, Some(&absent), &rejoined);
        assert!(!prompts.observe(late, &stale, Some(&rejoined)));
        prompts.finish(late);
        assert!(prompts.counts().retired == 0);
        assert!(observe(
            &mut prompts,
            root,
            &path,
            &rejoined,
            digest.clone()
        ));
        prompts.reconcile(root, Some(&rejoined), &absent);
        assert!(prompts.counts().observations == 0);
    }
    let path = root.join("pom.xml");
    let live = inputs_with(root, &[&path]);
    let digest = BuildInput::of_bytes(b"<project/>");
    assert!(observe(&mut prompts, root, &path, &live, digest.clone()));
    let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    prompts.retain_roots(&[]);
    assert!(prompts.counts().observations == 0);
    assert!(prompts.counts().pending == 0);
    assert!(!prompts.observe(late, &observation(root, &path, &live, digest), Some(&live)));
}

/// Native and editor watcher reports can finish out of order. A
/// confirmed deletion still asks once if membership was retired while
/// the hash was in flight, then releases all temporary fences.
#[test]
fn build_prompt_duplicate_and_retired_deletion_results_are_ordered() {
    let root = Path::new("/virtual/prompts-order");
    let path = root.join("pom.xml");
    let live = inputs_with(root, &[&path]);
    let absent = inputs_with(root, &[]);
    let mut prompts = BuildPrompts::default();
    let old = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let stale = observation(root, &path, &live, BuildInput::of_bytes(b"<project/>"));
    let latest = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let edited = observation(
        root,
        &path,
        &live,
        BuildInput::of_bytes(b"<project> </project>"),
    );
    assert!(prompts.observe(latest, &edited, Some(&live)));
    prompts.finish(latest);
    assert!(!prompts.observe(old, &stale, Some(&live)));
    prompts.finish(old);
    let deletion = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let duplicate = prompts.start(2, vec![path.clone()], vec![root.to_path_buf()], 0);
    prompts.reconcile(root, Some(&live), &absent);
    let missing = observation(root, &path, &live, BuildInput::Missing);
    assert!(prompts.observe(deletion, &missing, Some(&absent)));
    assert!(!prompts.observe(duplicate, &missing, Some(&absent)));
    prompts.finish(duplicate);
    prompts.finish(deletion);
    assert!(prompts.counts().observations == 0);
    assert!(prompts.counts().retired == 0);
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &absent,
        BuildInput::Missing
    ));
}

#[test]
fn build_prompt_untrusted_duplicate_does_not_supersede_trusted_check() {
    let root = Path::new("/virtual/prompts-untrusted");
    let path = root.join("pom.xml");
    let live = inputs_with(root, &[&path]);
    let content = BuildInput::of_bytes(b"<project/>");
    let mut prompts = BuildPrompts::default();
    let trusted = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let untrusted = prompts.start(2, vec![path.clone()], vec![root.to_path_buf()], 0);
    let mut refused = observation(root, &path, &live, BuildInput::Unreadable);
    refused.outcome = Outcome::Refused("not trusted".to_owned());
    assert!(!prompts.observe(untrusted, &refused, Some(&live)));
    prompts.finish(untrusted);
    let readable = observation(root, &path, &live, content.clone());
    assert!(prompts.observe(trusted, &readable, Some(&live)));
    prompts.finish(trusted);
    assert!(!observe(&mut prompts, root, &path, &live, content));
}

/// Removing the reference to an external input retires its history and its
/// late checks, although the file still has the same bytes.
#[test]
fn a_dropped_reference_retires_an_external_input() {
    let root = Path::new("/virtual/prompts-external/app");
    let path = Path::new("/virtual/prompts-external/company.xml");
    let pom = root.join("pom.xml");
    let inputs = inputs_with(root, &[&pom, path]);
    assert!(inputs.contains_file(path));
    let mut prompts = BuildPrompts::default();
    let digest = BuildInput::of_bytes(b"<project/>");
    assert!(observe(&mut prompts, root, path, &inputs, digest.clone()));
    let late = prompts.start(1, vec![path.to_path_buf()], vec![root.to_path_buf()], 0);
    // Removing the reference retires membership even though the
    // external file still exists and has exactly the same bytes.
    let unreferenced = inputs_with(root, &[&pom]);
    assert!(!unreferenced.contains_file(path));
    prompts.reconcile(root, Some(&inputs), &unreferenced);
    assert!(prompts.counts().observations == 0);
    let stale = observation(root, path, &inputs, digest);
    assert!(!prompts.observe(late, &stale, Some(&unreferenced)));
    prompts.finish(late);
    assert!(prompts.counts().retired == 0);
}

#[cfg(unix)]
#[test]
fn build_prompt_deduplicates_physical_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("root");
    let alias = dir.path().join("alias");
    std::fs::create_dir(&root).unwrap();
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let path = root.join("pom.xml");
    std::fs::write(&path, "<project/>").unwrap();
    let inputs = crate::support::discover(&alias);
    let mut prompts = BuildPrompts::default();
    assert!(observe(
        &mut prompts,
        &alias,
        &path,
        &inputs,
        vlie_sync_dispatch::hash_build_input(&path)
    ));
    let other = alias.join("pom.xml");
    assert!(!observe(
        &mut prompts,
        &alias,
        &other,
        &inputs,
        vlie_sync_dispatch::hash_build_input(&other)
    ));
    assert_eq!(prompts.counts().observations, 1);
}

/// What one check of an input asks for, given the one before it. Content
/// that could not be read never stands for a change, and is not taken for
/// the content either.
#[test]
fn a_prompt_follows_from_the_last_two_observations() {
    use BuildInput::{Missing, NotRegular, Unreadable};
    let root = Path::new("/virtual/prompts-last-two");
    let path = root.join("pom.xml");
    let live = inputs_with(root, &[&path]);
    for (before, now, prompts_again) in [
        (None, regular("1"), true),
        (None, Missing, true),
        (None, NotRegular, false),
        (None, Unreadable, false),
        (Some(regular("1")), regular("1"), false),
        (Some(regular("1")), regular("2"), true),
        (Some(regular("1")), Missing, true),
        (Some(regular("1")), NotRegular, false),
        (Some(regular("1")), Unreadable, false),
        (Some(Missing), Missing, false),
        (Some(Missing), regular("1"), true),
        (Some(NotRegular), regular("1"), true),
        (Some(Unreadable), regular("1"), true),
        (Some(Unreadable), Missing, true),
    ] {
        let case = format!("{before:?} then {now:?}");
        let mut prompts = BuildPrompts::default();
        if let Some(before) = before {
            observe(&mut prompts, root, &path, &live, before);
        }
        let asked = observe(&mut prompts, root, &path, &live, now);
        assert_eq!(asked, prompts_again, "{case}");
        assert_eq!(prompts.counts().observations, 1, "{case}");
    }
}

/// A file that discovery has not seen yet asks when it has content. That it
/// is missing is no news: it may be gone before anything read it.
#[test]
fn an_undiscovered_file_asks_when_it_has_content() {
    let root = Path::new("/virtual/prompts-undiscovered");
    let path = root.join("pom.xml");
    let before = inputs_with(root, &[]);
    // `new.gradle` is conventional, and no discovery names it.
    let script = root.join("new.gradle");
    let mut prompts = BuildPrompts::default();
    assert!(!observe(
        &mut prompts,
        root,
        &script,
        &before,
        BuildInput::Missing
    ));
    assert_eq!(prompts.counts().observations, 0, "nothing is remembered");
    assert!(observe(&mut prompts, root, &script, &before, regular("1")));

    // The same holds before the first discovery lands.
    let check = start(&mut prompts, EDITOR, root, &[&path]);
    let mut early = observation(root, &path, &before, regular("1"));
    early.membership = None;
    assert!(prompts.observe(check, &early, None));
}

/// Once a later discovery has landed, it decides what an input is. A check
/// that started under an earlier one can't bring back what it left out.
#[test]
fn a_later_discovery_overrules_the_one_a_check_captured() {
    let root = Path::new("/virtual/prompts-later-discovery");
    let script = root.join("new.gradle");
    let before = inputs_with(root, &[]);
    let mut prompts = BuildPrompts::default();
    let check = start(&mut prompts, EDITOR, root, &[&script]);
    let created = observation(root, &script, &before, regular("1"));
    let later = inputs_with(root, &[]);
    assert!(!prompts.observe(check, &created, Some(&later)), "left out");
    assert!(
        !prompts.observe(check, &created, None),
        "the folder restarted"
    );

    let with_script = inputs_with(root, &[&script]);
    assert!(
        prompts.observe(check, &created, Some(&with_script)),
        "the later discovery names it"
    );
}

/// Only the newest report of a path may deliver for its connection.
#[test]
fn a_newer_report_of_the_same_path_supersedes_the_older() {
    let root = Path::new("/virtual/prompts-supersede");
    let pom = root.join("pom.xml");
    let settings = root.join("settings.gradle");
    let live = inputs_with(root, &[&pom, &settings]);
    let mut prompts = BuildPrompts::default();
    let old = start(&mut prompts, EDITOR, root, &[&pom, &settings]);
    let new = start(&mut prompts, EDITOR, root, &[&pom]);
    let of_pom = observation(root, &pom, &live, regular("1"));
    let of_settings = observation(root, &settings, &live, regular("1"));
    assert!(!prompts.accepts(old, &of_pom), "superseded");
    assert!(prompts.accepts(old, &of_settings), "reported by it alone");
    assert!(prompts.accepts(new, &of_pom));
    assert!(!prompts.accepts(new, &of_settings), "not in this report");

    prompts.finish(new);
    assert!(
        !prompts.accepts(old, &of_pom),
        "the end of the newer report revives no older one"
    );
    assert!(!prompts.accepts(new, &of_pom), "it ended");
    prompts.finish(old);
    assert_eq!(prompts.counts().pending, 0);
    assert_eq!(prompts.counts().started, 2);
}

/// An observation is delivered only for a folder its report was checked
/// against.
#[test]
fn a_report_delivers_in_its_own_folders_only() {
    let root = Path::new("/virtual/prompts-own-folder");
    let pom = root.join("pom.xml");
    let live = inputs_with(root, &[&pom]);
    let mut prompts = BuildPrompts::default();
    let check = start(&mut prompts, EDITOR, Path::new("/w/other"), &[&pom]);
    let found = observation(root, &pom, &live, regular("1"));
    assert!(!prompts.accepts(check, &found));
    assert!(!prompts.observe(check, &found, Some(&live)));
}

/// Reports of two connections share the history of the file. The older read
/// that arrives last is no news.
#[test]
fn an_older_read_of_another_connection_does_not_undo_a_newer_one() {
    let root = Path::new("/virtual/prompts-two-connections");
    let pom = root.join("pom.xml");
    let live = inputs_with(root, &[&pom]);
    let mut prompts = BuildPrompts::default();
    let old = start(&mut prompts, EDITOR, root, &[&pom]);
    let new = start(&mut prompts, OTHER, root, &[&pom]);
    let before = observation(root, &pom, &live, regular("before"));
    let after = observation(root, &pom, &live, regular("after"));
    assert!(prompts.observe(new, &after, Some(&live)));
    assert!(!prompts.observe(old, &before, Some(&live)));
    prompts.finish(old);
    prompts.finish(new);
    assert!(
        !observe(&mut prompts, root, &pom, &live, regular("after")),
        "the newer content is still the last known one"
    );
}

/// A failed read is ordered as any other: a slower check that began before
/// it can't ask anymore.
#[test]
fn an_unreadable_file_outdates_the_checks_before_it() {
    let root = Path::new("/virtual/prompts-unreadable");
    let pom = root.join("pom.xml");
    let live = inputs_with(root, &[&pom]);
    let mut prompts = BuildPrompts::default();
    assert!(observe(&mut prompts, root, &pom, &live, regular("1")));
    let slow = start(&mut prompts, EDITOR, root, &[&pom]);
    let failed = start(&mut prompts, OTHER, root, &[&pom]);
    let unreadable = observation(root, &pom, &live, BuildInput::Unreadable);
    assert!(!prompts.observe(failed, &unreadable, Some(&live)));
    let edited = observation(root, &pom, &live, regular("2"));
    assert!(!prompts.observe(slow, &edited, Some(&live)));
}

#[test]
fn a_refused_read_is_no_observation() {
    let root = Path::new("/virtual/prompts-refused");
    let pom = root.join("pom.xml");
    let live = inputs_with(root, &[&pom]);
    let mut prompts = BuildPrompts::default();
    let check = start(&mut prompts, EDITOR, root, &[&pom]);
    let mut refused = observation(root, &pom, &live, regular("1"));
    refused.outcome = Outcome::Refused("not trusted".to_owned());
    assert!(!prompts.observe(check, &refused, Some(&live)));
    assert_eq!(prompts.counts().observations, 0);
}

/// The fence of a retired file goes with the last check that is older than
/// the retirement, and not with a younger one.
#[test]
fn a_fence_lasts_until_the_older_checks_end() {
    let root = Path::new("/virtual/prompts-fence");
    let script = root.join("gone.gradle");
    let live = inputs_with(root, &[&script]);
    let absent = inputs_with(root, &[]);
    let mut prompts = BuildPrompts::default();
    let first = start(&mut prompts, EDITOR, root, &[&script]);
    let second = start(&mut prompts, OTHER, root, &[&script]);
    prompts.reconcile(root, Some(&live), &absent);
    let younger = start(&mut prompts, EDITOR, root, &[&script]);
    assert_eq!(prompts.counts().retired, 1);
    prompts.finish(first);
    assert_eq!(prompts.counts().retired, 1, "the second check is older too");
    prompts.finish(second);
    assert_eq!(prompts.counts().retired, 0, "only a younger check is left");
    prompts.finish(younger);
}

/// Without a check in flight nothing can arrive late, so no fence is kept.
#[test]
fn retiring_a_file_with_no_check_in_flight_needs_no_fence() {
    let root = Path::new("/virtual/prompts-no-fence");
    let script = root.join("gone.gradle");
    let live = inputs_with(root, &[&script]);
    let absent = inputs_with(root, &[]);
    let mut prompts = BuildPrompts::default();
    assert!(observe(&mut prompts, root, &script, &live, regular("1")));
    prompts.reconcile(root, Some(&live), &absent);
    let counts = prompts.counts();
    assert_eq!((counts.observations, counts.retired), (0, 0));
}

/// A deletion that was asked about before its file retired is not asked
/// about again by a duplicate of its report.
#[test]
fn a_deletion_asked_before_retirement_is_not_asked_again() {
    let root = Path::new("/virtual/prompts-deletion-before-retire");
    let script = root.join("gone.gradle");
    let live = inputs_with(root, &[&script]);
    let absent = inputs_with(root, &[]);
    let mut prompts = BuildPrompts::default();
    let missing = observation(root, &script, &live, BuildInput::Missing);
    let first = start(&mut prompts, EDITOR, root, &[&script]);
    let duplicate = start(&mut prompts, OTHER, root, &[&script]);
    assert!(prompts.observe(first, &missing, Some(&live)));
    prompts.reconcile(root, Some(&live), &absent);
    assert!(!prompts.observe(duplicate, &missing, Some(&absent)));
}

/// The inputs of one folder don't touch the history of another that reads
/// the same file.
#[test]
fn reconciling_one_folder_leaves_the_others_alone() {
    let app = Path::new("/virtual/prompts-reconcile/app");
    let other = Path::new("/virtual/prompts-reconcile/other");
    let pom = app.join("pom.xml");
    let live = inputs_with(app, &[&pom]);
    let mut prompts = BuildPrompts::default();
    assert!(observe(&mut prompts, app, &pom, &live, regular("1")));
    prompts.reconcile(other, None, &inputs_with(other, &[]));
    assert_eq!(prompts.counts().observations, 1);
    assert!(!observe(&mut prompts, app, &pom, &live, regular("1")));
}

/// A check of several folders goes on for those that stay open, and ends
/// with the last of them.
#[test]
fn a_check_ends_with_the_last_of_its_folders() {
    let kept = PathBuf::from("/virtual/prompts-folders/kept");
    let gone = PathBuf::from("/virtual/prompts-folders/gone");
    let in_kept = kept.join("pom.xml");
    let in_gone = gone.join("pom.xml");
    let mut prompts = BuildPrompts::default();
    let check = prompts.start(
        EDITOR,
        vec![in_kept.clone(), in_gone.clone()],
        vec![kept.clone(), gone.clone()],
        0,
    );
    let of_kept = observation(
        &kept,
        &in_kept,
        &inputs_with(&kept, &[&in_kept]),
        regular("1"),
    );
    let of_gone = observation(
        &gone,
        &in_gone,
        &inputs_with(&gone, &[&in_gone]),
        regular("1"),
    );
    assert!(prompts.accepts(check, &of_kept) && prompts.accepts(check, &of_gone));
    prompts.retain_roots(std::slice::from_ref(&kept));
    assert!(prompts.accepts(check, &of_kept));
    assert!(!prompts.accepts(check, &of_gone));
    assert_eq!(prompts.counts().pending, 1);
    prompts.retain_roots(&[]);
    assert_eq!(prompts.counts().pending, 0);
    assert!(!prompts.accepts(check, &of_kept));
}

/// A folder that left takes its fences along, and the check that still runs
/// for another folder can't deliver in it when it is opened again.
#[test]
fn a_reopened_folder_starts_without_the_checks_from_before() {
    let kept = PathBuf::from("/virtual/prompts-reopen/kept");
    let app = PathBuf::from("/virtual/prompts-reopen/app");
    let script = app.join("gone.gradle");
    let live = inputs_with(&app, &[&script]);
    let absent = inputs_with(&app, &[]);
    let mut prompts = BuildPrompts::default();
    let check = prompts.start(
        EDITOR,
        vec![script.clone()],
        vec![kept.clone(), app.clone()],
        0,
    );
    prompts.reconcile(&app, Some(&live), &absent);
    assert_eq!(prompts.counts().retired, 1);
    prompts.retain_roots(std::slice::from_ref(&kept));
    assert_eq!(prompts.counts().retired, 0);
    let missing = observation(&app, &script, &live, BuildInput::Missing);
    assert!(!prompts.observe(check, &missing, Some(&live)));
}

/// The checks that wait for a new watch generation, in the order they began.
fn replays(prompts: &BuildPrompts) -> Vec<(u64, u64)> {
    let mut replays: Vec<_> = prompts.replays().collect();
    replays.sort_unstable();
    replays
}

/// Indexing interrupts the checks. Their results are dropped, and each
/// report is read again once for the connection that made it.
#[test]
fn a_paused_report_delivers_after_it_is_admitted_again() {
    let root = Path::new("/virtual/prompts-pause");
    let pom = root.join("pom.xml");
    let live = inputs_with(root, &[&pom]);
    let found = observation(root, &pom, &live, regular("1"));
    let mut prompts = BuildPrompts::default();
    let ours = start(&mut prompts, EDITOR, root, &[&pom]);
    let theirs = start(&mut prompts, OTHER, root, &[&pom]);
    assert!(replays(&prompts).is_empty());
    assert!(
        prompts.resume(ours, EDITOR, 1).is_none(),
        "nothing paused it"
    );

    prompts.pause();
    assert_eq!(replays(&prompts), [(ours, EDITOR), (theirs, OTHER)]);
    assert!(!prompts.accepts(ours, &found), "read before the pause");

    assert!(
        prompts.resume(ours, OTHER, 1).is_none(),
        "not its connection"
    );
    let (paths, roots) = prompts.resume(ours, EDITOR, 1).unwrap();
    assert_eq!((paths, roots), (vec![pom], vec![root.to_path_buf()]));
    assert!(prompts.accepts(ours, &found));
    assert_eq!(replays(&prompts), [(theirs, OTHER)]);
    assert!(prompts.resume(ours, EDITOR, 1).is_none(), "resumed already");
}

/// A report that starts during the pause is newer than the paused one, so
/// only what it doesn't name is read again.
#[test]
fn a_paused_report_gives_up_the_paths_of_a_newer_one() {
    let root = Path::new("/virtual/prompts-pause-newer");
    let pom = root.join("pom.xml");
    let settings = root.join("settings.gradle");
    let mut prompts = BuildPrompts::default();
    let partly = start(&mut prompts, EDITOR, root, &[&pom, &settings]);
    prompts.pause();
    let newer = start(&mut prompts, EDITOR, root, &[&pom]);
    assert_eq!(replays(&prompts), [(partly, EDITOR)], "the newer one runs");
    let (paths, _) = prompts.resume(partly, EDITOR, 1).unwrap();
    assert_eq!(paths, std::slice::from_ref(&settings));

    prompts.pause();
    start(&mut prompts, EDITOR, root, &[&settings]);
    assert!(prompts.resume(partly, EDITOR, 2).is_none());
    assert_eq!(prompts.counts().pending, 2, "nothing was left of it");
    prompts.finish(newer);
    assert!(prompts.resume(partly, EDITOR, 2).is_none(), "it ended");
}

/// A failure is reported for the watch generation the check ran in. When
/// the report was taken into a later one, or waits for it, it goes on.
#[test]
fn a_failed_check_ends_in_its_own_watch_generation_only() {
    let root = Path::new("/virtual/prompts-abandon");
    let pom = root.join("pom.xml");
    let mut prompts = BuildPrompts::default();
    let check = start(&mut prompts, EDITOR, root, &[&pom]);
    prompts.abandon(check, 1);
    assert_eq!(prompts.counts().pending, 1, "another generation");

    prompts.pause();
    prompts.abandon(check, 0);
    assert_eq!(prompts.counts().pending, 1, "it waits to be read again");

    prompts.resume(check, EDITOR, 1).unwrap();
    prompts.abandon(check, 0);
    assert_eq!(prompts.counts().pending, 1, "the failure of the first read");
    prompts.abandon(check, 1);
    assert_eq!(prompts.counts().pending, 0);
    prompts.abandon(check, 1);
    assert_eq!(prompts.counts().pending, 0, "it ended already");
}

#[test]
fn a_disconnect_ends_the_checks_of_that_connection_alone() {
    let root = Path::new("/virtual/prompts-disconnect");
    let pom = root.join("pom.xml");
    let live = inputs_with(root, &[&pom]);
    let mut prompts = BuildPrompts::default();
    let first = start(&mut prompts, EDITOR, root, &[&pom]);
    let second = start(&mut prompts, EDITOR, root, &[&pom]);
    let theirs = start(&mut prompts, OTHER, root, &[&pom]);
    prompts.disconnect(EDITOR);
    let found = observation(root, &pom, &live, regular("1"));
    assert!(!prompts.accepts(first, &found) && !prompts.accepts(second, &found));
    assert!(prompts.accepts(theirs, &found));
    assert_eq!(prompts.counts().pending, 1);
}

/// Ending a check that is unknown or has ended changes nothing.
#[test]
fn a_check_ends_once() {
    let root = Path::new("/virtual/prompts-ends-once");
    let pom = root.join("pom.xml");
    let mut prompts = BuildPrompts::default();
    let old = start(&mut prompts, EDITOR, root, &[&pom]);
    prompts.finish(old);
    let new = start(&mut prompts, EDITOR, root, &[&pom]);
    prompts.finish(old);
    prompts.finish(new + 1);
    let found = observation(root, &pom, &inputs_with(root, &[&pom]), regular("1"));
    assert!(prompts.accepts(new, &found));
    assert_eq!(prompts.counts().pending, 1);
}

/// A report without a path has nothing to deliver, and leaves nothing.
#[test]
fn an_empty_report_leaves_nothing_behind() {
    let mut prompts = BuildPrompts::default();
    let check = prompts.start(EDITOR, Vec::new(), vec![PathBuf::from("/w")], 0);
    prompts.pause();
    assert!(prompts.resume(check, EDITOR, 1).is_none());
    assert_eq!(prompts.counts().pending, 0);
}
