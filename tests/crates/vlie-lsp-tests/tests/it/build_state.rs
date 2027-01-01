// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::Arc;

use vlie_lsp_build_state::observations::{Observation, Outcome, owner};
use vlie_lsp_build_state::prompts::BuildPrompts;
use vlie_lsp_build_state::sync::{Ended, Syncs};
use vlie_sync_dispatch::{BuildInput, BuildInputs, build_input_path, hash_build_input};

fn discover(root: &Path) -> Arc<BuildInputs> {
    Arc::new(vlie_sync_dispatch::check_model(root, None).1)
}

fn observation(
    root: &Path,
    path: &Path,
    membership: &Arc<BuildInputs>,
    input: BuildInput,
) -> Observation {
    Observation {
        reported: path.to_path_buf(),
        physical: build_input_path(path),
        root: root.to_path_buf(),
        membership: Some(membership.clone()),
        outcome: Outcome::Read(input),
    }
}

fn observe(
    prompts: &mut BuildPrompts,
    root: &Path,
    path: &Path,
    membership: &Arc<BuildInputs>,
    input: BuildInput,
) -> bool {
    let check = prompts.start(1, vec![path.to_path_buf()], vec![root.to_path_buf()], 0);
    let prompt = prompts.observe(
        check,
        &observation(root, path, membership, input),
        Some(membership),
    );
    prompts.finish(check);
    prompt
}



/// Observations are raw bytes, and neither a failed read nor a special
/// file is assigned the digest of an empty file. Missing breaks the
/// digest history, including when a file is recreated byte for byte.
#[test]
fn build_prompt_distinguishes_create_edit_delete_unreadable_and_recreate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("build.gradle.kts");
    let mut prompts = BuildPrompts::default();
    let initial = discover(root);
    std::fs::write(&path, []).unwrap();
    let empty = hash_build_input(&path);
    assert!(observe(&mut prompts, root, &path, &initial, empty.clone()));
    let live = discover(root);
    prompts.reconcile(root, Some(&initial), &live);
    assert!(!observe(&mut prompts, root, &path, &live, empty.clone()));
    std::fs::write(&path, [0xff, 0x80]).unwrap();
    let edited = hash_build_input(&path);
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
    assert!(!observe(&mut prompts, root, &path, &live, edited));
    std::fs::remove_file(&path).unwrap();
    assert!(observe(
        &mut prompts,
        root,
        &path,
        &live,
        hash_build_input(&path)
    ));
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &live,
        hash_build_input(&path)
    ));
    std::fs::write(&path, [0xff, 0x80]).unwrap();
    assert!(observe(
        &mut prompts,
        root,
        &path,
        &live,
        hash_build_input(&path)
    ));
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &live,
        hash_build_input(&path)
    ));
    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, [0xff, 0x80]).unwrap();
    assert!(observe(
        &mut prompts,
        root,
        &path,
        &live,
        hash_build_input(&path)
    ));
}

#[test]
fn build_prompt_churn_retires_membership_and_rejects_late_checks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut prompts = BuildPrompts::default();
    for n in 0..32 {
        let path = root.join(format!("script{n}.gradle"));
        std::fs::write(&path, "").unwrap();
        let live = discover(root);
        let digest = hash_build_input(&path);
        assert!(observe(&mut prompts, root, &path, &live, digest.clone()));
        let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
        let stale = observation(root, &path, &live, digest.clone());
        std::fs::remove_file(&path).unwrap();
        let absent = discover(root);
        prompts.reconcile(root, Some(&live), &absent);
        assert!(prompts.counts().observations == 0);
        assert!(!prompts.observe(late, &stale, Some(&absent)));
        // Even joining the same name again does not restore an older
        // observation. A new check starts a fresh digest history.
        std::fs::write(&path, "").unwrap();
        let rejoined = discover(root);
        prompts.reconcile(root, Some(&absent), &rejoined);
        assert!(!prompts.observe(late, &stale, Some(&rejoined)));
        prompts.finish(late);
        assert!(prompts.counts().retired == 0);
        assert!(observe(&mut prompts, root, &path, &rejoined, digest));
        std::fs::remove_file(&path).unwrap();
        prompts.reconcile(root, Some(&rejoined), &absent);
        assert!(prompts.counts().observations == 0);
    }
    let path = root.join("pom.xml");
    std::fs::write(&path, "<project/>").unwrap();
    let live = discover(root);
    let digest = hash_build_input(&path);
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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("pom.xml");
    std::fs::write(&path, "<project/>").unwrap();
    let live = discover(root);
    let mut prompts = BuildPrompts::default();
    let old = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let stale = observation(root, &path, &live, hash_build_input(&path));
    let latest = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    std::fs::write(&path, "<project> </project>").unwrap();
    let edited = observation(root, &path, &live, hash_build_input(&path));
    assert!(prompts.observe(latest, &edited, Some(&live)));
    prompts.finish(latest);
    assert!(!prompts.observe(old, &stale, Some(&live)));
    prompts.finish(old);
    std::fs::remove_file(&path).unwrap();
    let deletion = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let duplicate = prompts.start(2, vec![path.clone()], vec![root.to_path_buf()], 0);
    let absent = discover(root);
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
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("pom.xml");
    std::fs::write(&path, "<project/>").unwrap();
    let live = discover(root);
    let mut prompts = BuildPrompts::default();
    let trusted = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    let untrusted = prompts.start(2, vec![path.clone()], vec![root.to_path_buf()], 0);
    let mut refused = observation(root, &path, &live, BuildInput::Unreadable);
    refused.outcome = Outcome::Refused("not trusted".to_owned());
    assert!(!prompts.observe(untrusted, &refused, Some(&live)));
    prompts.finish(untrusted);
    let readable = observation(root, &path, &live, hash_build_input(&path));
    assert!(prompts.observe(trusted, &readable, Some(&live)));
    prompts.finish(trusted);
    assert!(!observe(
        &mut prompts,
        root,
        &path,
        &live,
        hash_build_input(&path)
    ));
}
#[test]
fn build_prompt_nested_repositories_are_never_admitted_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let nested = root.join("nested");
    std::fs::create_dir(&nested).unwrap();
    let path = nested.join("pom.xml");
    std::fs::write(&path, "<project/>").unwrap();
    let physical = build_input_path(&path);
    let correct = discover(root);
    assert!(correct.contains_file(&physical));
    for (marker, directory) in [
        (".git", true),
        (".git", false),
        (".hg", true),
        (".svn", true),
        (".jj", true),
    ] {
        let marker = nested.join(marker);
        if directory {
            std::fs::create_dir(&marker).unwrap();
        } else {
            std::fs::write(&marker, "gitdir: ../.git/modules/nested\n").unwrap();
        }
        let mut discovered = discover(root);
        let mut prompts = BuildPrompts::default();
        for _ in 0..2 {
            assert!(!discovered.contains_file(&physical));
            assert!(discovered.allows_file(&physical));
            let roots = [(root.to_path_buf(), Some(discovered.clone()))];
            assert!(owner(&roots, &path, &physical).is_none());
            assert!(owner(&[(root.to_path_buf(), None)], &path, &physical).is_none());
            let current = discover(root);
            prompts.reconcile(root, Some(&discovered), &current);
            assert!(prompts.counts().observations == 0);
            discovered = current;
        }
        // Explicit nested workspace ownership still takes precedence.
        let own = discover(&nested);
        let roots = [
            (root.to_path_buf(), Some(discovered)),
            (nested.clone(), Some(own)),
        ];
        assert_eq!(owner(&roots, &path, &physical).unwrap().0, nested);
        if directory {
            std::fs::remove_dir(&marker).unwrap();
        } else {
            std::fs::remove_file(&marker).unwrap();
        }
    }
}

/// A named input outside its folder belongs to the build that uses it,
/// even when the path's name is no conventional descriptor.
#[test]
fn build_prompt_uses_discovery_for_external_named_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("app");
    std::fs::create_dir(&root).unwrap();
    let path = dir.path().join("company.xml");
    std::fs::write(&path, "<project/>").unwrap();
    std::fs::write(
        root.join("pom.xml"),
        "<project><parent><relativePath>../company.xml</relativePath></parent></project>",
    )
    .unwrap();
    let inputs = discover(&root);
    let physical = build_input_path(&path);
    assert!(inputs.contains_file(&physical));
    let roots = [(root.clone(), Some(inputs.clone()))];
    assert_eq!(owner(&roots, &path, &physical).unwrap().0, root);
    let mut prompts = BuildPrompts::default();
    let digest = hash_build_input(&path);
    assert!(observe(&mut prompts, &root, &path, &inputs, digest.clone()));
    let late = prompts.start(1, vec![path.clone()], vec![root.to_path_buf()], 0);
    // Removing the reference retires membership even though the
    // external file still exists and has exactly the same bytes.
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();
    let unreferenced = discover(&root);
    assert!(!unreferenced.contains_file(&physical));
    prompts.reconcile(&root, Some(&inputs), &unreferenced);
    assert!(prompts.counts().observations == 0);
    let stale = observation(&root, &path, &inputs, digest);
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
    let inputs = discover(&alias);
    let mut prompts = BuildPrompts::default();
    assert!(observe(
        &mut prompts,
        &alias,
        &path,
        &inputs,
        hash_build_input(&path)
    ));
    let other = alias.join("pom.xml");
    assert!(!observe(
        &mut prompts,
        &alias,
        &other,
        &inputs,
        hash_build_input(&other)
    ));
    assert_eq!(prompts.counts().observations, 1);

    // A linked directory outside the discovered build tree is not a
    // build input merely because a conventional name is below it.
    let unrelated = dir.path().join("unrelated");
    std::fs::create_dir(&unrelated).unwrap();
    std::fs::write(unrelated.join("pom.xml"), "<project/>").unwrap();
    std::os::unix::fs::symlink(&unrelated, root.join("linked")).unwrap();
    let linked = root.join("linked/pom.xml");
    let roots = [(alias, Some(discover(&root)))];
    assert!(owner(&roots, &linked, &build_input_path(&linked)).is_none());
}

/// Every folder's sync counts, a failure included, and the workspace is
/// indexed again once, after the last one ends.
#[test]
fn the_last_folder_sync_to_end_reloads_once() {
    let mut syncs = Syncs::default();
    let a = syncs.start(Path::new("/w/a"));
    let b = syncs.start(Path::new("/w/b"));
    assert_eq!(syncs.end(Path::new("/w/a"), a, false), Ended::Waiting);
    assert_eq!(syncs.end(Path::new("/w/b"), b, true), Ended::Reload);

    let a = syncs.start(Path::new("/w/a"));
    let b = syncs.start(Path::new("/w/b"));
    assert_eq!(syncs.end(Path::new("/w/b"), b, false), Ended::Waiting);
    assert_eq!(syncs.end(Path::new("/w/a"), a, false), Ended::Unchanged);
}

/// A later sync of a folder supersedes the earlier one's result, and the
/// later one's end decides.
#[test]
fn a_later_sync_of_a_folder_supersedes_the_earlier() {
    let mut syncs = Syncs::default();
    let first = syncs.start(Path::new("/w/a"));
    let second = syncs.start(Path::new("/w/a"));
    assert_eq!(syncs.end(Path::new("/w/a"), first, true), Ended::Superseded);
    assert_eq!(syncs.end(Path::new("/w/a"), second, true), Ended::Reload);
}


/// Stale-model anchors use the same physical path identity as source
/// files, even when the editor opened its workspace through a symlink.
#[cfg(unix)]
#[test]
fn stale_model_anchors_use_physical_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    let model = root.join(".vlie/project.json");
    std::fs::write(
        &model,
        r#"{"version": 3, "build_system": "gradle", "modules": [
            {"id": ":app", "path": ".", "source_roots": []}]}"#,
    )
    .unwrap();
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(&root, &alias).unwrap();
    let (_, folder) = vlie_lsp_build_state::staleness::check(alias);
    assert_eq!(folder.anchors, [vlie_vfs::Vfs::canonical_path(&model)]);
}


/// REQ-1132: the files a sync conventionally reads and the model it
/// writes are told apart from sources.
#[test]
fn conventional_inputs_are_told_apart_from_sources() {
    for input in [
        "/w/pom.xml",
        "/w/app/build.gradle",
        "/w/gradle/conventions.gradle",
        "/w/gradle/libs.versions.toml",
        "/w/gradle.properties",
        "/w/.mvn/maven.config",
        "/w/buildSrc/src/main/java/Plugin.java",
        "/w/.vlie/project.json",
    ] {
        assert!(
            vlie_lsp_watch::is_conventional_input(Path::new(input)),
            "{input}"
        );
    }
    for pattern in BuildInputs::name_patterns() {
        let input = format!("/w/app/{}", pattern.replace('*', "x"));
        assert!(
            vlie_lsp_watch::is_conventional_input(Path::new(&input)),
            "{input}"
        );
    }
    for other in ["/w/src/App.java", "/w/src/App.kts", "/w/project.json"] {
        assert!(
            !vlie_lsp_watch::is_conventional_input(Path::new(other)),
            "{other}"
        );
    }
}
