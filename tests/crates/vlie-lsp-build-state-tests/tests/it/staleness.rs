// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Freshness generations, the folders a change reaches and the verdicts.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_lsp_build_state::prompts::BuildPrompts;
use vlie_lsp_build_state::staleness::{Folder, ModelCheck, Staleness, check};
use vlie_sync_dispatch::BuildInputs;
use vlie_test_mocks::lsp_ports::HeldModelCheck;

use crate::support::{Build, EDITOR, observation, observe, regular, start};

/// Construct a fresh [`Folder`] verdict for virtual `root` and `inputs`.
fn verdict(root: &Path, inputs: BuildInputs) -> Folder {
    Folder::new(root.to_path_buf(), Vec::new(), Arc::new(inputs))
}

/// Check `root` through `checker` and install the verdict as the latest of its folder.
fn install_with(
    staleness: &mut Staleness,
    prompts: &mut BuildPrompts,
    root: &Path,
    checker: &HeldModelCheck,
) {
    let generation = staleness.start(&[root.to_path_buf()]);
    let (checked_root, folder) = checker.check(root.to_path_buf());
    staleness.install(checked_root, generation, folder, prompts);
}

fn installed(staleness: &Staleness) -> Vec<&Path> {
    let mut roots: Vec<_> = staleness
        .folders()
        .map(|(root, _)| root.as_path())
        .collect();
    roots.sort_unstable();
    roots
}

#[test]
fn each_check_gets_a_generation_of_its_own() {
    let (a, b) = (PathBuf::from("/w/a"), PathBuf::from("/w/b"));
    let mut staleness = Staleness::default();
    assert_eq!(staleness.started(), 0);
    let both = staleness.start(&[a.clone(), b.clone()]);
    let again = staleness.start(std::slice::from_ref(&a));
    assert_ne!(both, again);
    assert_eq!(staleness.started(), 2);
    assert!(
        !staleness.is_current(&a, both),
        "a later check of the folder"
    );
    assert!(staleness.is_current(&a, again));
    assert!(
        staleness.is_current(&b, both),
        "no later check of this folder"
    );
    assert!(
        !staleness.is_current(Path::new("/w/c"), again),
        "never checked"
    );
}

/// A late verdict would put back inputs that a later check replaced.
#[test]
fn only_the_latest_check_of_a_folder_installs_its_verdict() {
    let root = PathBuf::from("/virtual/staleness-latest");
    let pom = root.join("pom.xml");
    let checker = HeldModelCheck::new();
    let mut staleness = Staleness::default();
    let mut prompts = BuildPrompts::default();
    let roots = std::slice::from_ref(&root);
    let early = staleness.start(roots);
    checker.set_verdict(
        &root,
        verdict(&root, BuildInputs::default().with_build_tree(&root, false)),
    );
    let (checked_root, before) = checker.check(root.clone());

    checker.set_verdict(
        &root,
        verdict(
            &root,
            BuildInputs::default()
                .with_build_tree(&root, false)
                .with_file(&pom),
        ),
    );
    let late = staleness.start(roots);
    let (_, after) = checker.check(root.clone());

    staleness.install(checked_root.clone(), early, before, &mut prompts);
    assert!(installed(&staleness).is_empty());
    assert!(staleness.inputs(&root).is_none());

    staleness.install(checked_root, late, after, &mut prompts);
    assert_eq!(installed(&staleness), [root.as_path()]);
    assert!(staleness.inputs(&root).unwrap().contains_file(&pom));
}

/// Installing the inputs of a check retires what the prompts remember of a
/// file that is no input anymore.
#[test]
fn an_installed_verdict_retires_the_prompts_of_departed_inputs() {
    let root = PathBuf::from("/virtual/staleness-retire");
    let script = root.join("gone.gradle");
    let checker = HeldModelCheck::new();
    checker.set_verdict(
        &root,
        verdict(
            &root,
            BuildInputs::default()
                .with_build_tree(&root, false)
                .with_file(&script),
        ),
    );
    let mut staleness = Staleness::default();
    let mut prompts = BuildPrompts::default();
    install_with(&mut staleness, &mut prompts, &root, &checker);
    let inputs = staleness.inputs(&root).unwrap().clone();
    assert!(observe(&mut prompts, &root, &script, &inputs, regular("1")));
    let late = start(&mut prompts, EDITOR, &root, &[&script]);

    checker.set_verdict(
        &root,
        verdict(&root, BuildInputs::default().with_build_tree(&root, false)),
    );
    install_with(&mut staleness, &mut prompts, &root, &checker);
    assert_eq!(prompts.counts().observations, 0);
    let stale = observation(&root, &script, &inputs, regular("2"));
    let current = staleness.inputs(&root).unwrap();
    assert!(!prompts.observe(late, &stale, Some(current)));
}

#[test]
fn a_change_reaches_the_folders_that_read_it() {
    let app = PathBuf::from("/virtual/staleness-app");
    let other = PathBuf::from("/virtual/staleness-other");
    let pom = app.join("pom.xml");
    let source = app.join("src/main/java/App.java");
    let others = other.join("pom.xml");
    let checker = HeldModelCheck::new();
    checker.set_verdict(
        &app,
        verdict(
            &app,
            BuildInputs::default()
                .with_build_tree(&app, false)
                .with_file(&pom),
        ),
    );
    checker.set_verdict(
        &other,
        verdict(
            &other,
            BuildInputs::default()
                .with_build_tree(&other, false)
                .with_file(&others),
        ),
    );
    let mut staleness = Staleness::default();
    let mut prompts = BuildPrompts::default();
    install_with(&mut staleness, &mut prompts, &app, &checker);
    install_with(&mut staleness, &mut prompts, &other, &checker);
    let open = [app.clone(), other.clone()];
    for (changed, expected) in [
        (vec![&pom], vec![&app]),
        (vec![&source], vec![]),
        (vec![], vec![]),
        (vec![&pom, &pom], vec![&app]),
        (vec![&others, &source, &pom], vec![&other, &app]),
    ] {
        let reached = staleness.affected_roots(&open, changed.iter().map(|path| path.as_path()));
        assert_eq!(reached.iter().collect::<Vec<_>>(), expected, "{changed:?}");
    }
    assert!(
        staleness.affected_roots(&[], [pom.as_path()]).is_empty(),
        "no open folder"
    );
}

/// An input outside of every folder can belong to several builds.
#[test]
fn one_change_can_reach_several_folders() {
    let shared = PathBuf::from("/virtual/staleness-shared/company.xml");
    let first = PathBuf::from("/virtual/staleness-shared/app");
    let second = PathBuf::from("/virtual/staleness-shared/second");
    let checker = HeldModelCheck::new();
    for root in [&first, &second] {
        checker.set_verdict(
            root,
            verdict(
                root,
                BuildInputs::default()
                    .with_build_tree(root, false)
                    .with_file(root.join("pom.xml"))
                    .with_file(&shared),
            ),
        );
    }
    let open = [first, second];
    let mut staleness = Staleness::default();
    let mut prompts = BuildPrompts::default();
    for root in &open {
        install_with(&mut staleness, &mut prompts, root, &checker);
    }
    assert_eq!(staleness.affected_roots(&open, [shared.as_path()]), open);
}

/// Before its first verdict nothing is known of a folder, so any change
/// below it asks for a check, and one beside it doesn't.
#[test]
fn a_folder_without_a_verdict_is_reached_by_every_change_below_it() {
    let app = PathBuf::from("/w/app");
    let staleness = Staleness::default();
    let open = std::slice::from_ref(&app);
    for (path, reached) in [
        ("/w/app/src/App.java", true),
        ("/w/app", true),
        ("/w/app-two/pom.xml", false),
        ("/w", false),
    ] {
        let roots = staleness.affected_roots(open, [Path::new(path)]);
        assert_eq!(roots.len(), usize::from(reached), "{path}");
    }
}

/// A watcher can name a file by its physical path although the editor
/// opened the folder through a link. The change must not be lost while the
/// first check runs.
#[cfg(unix)]
#[test]
fn a_linked_folder_without_a_verdict_is_reached_by_its_physical_paths() {
    let build = Build::new();
    let pom = build.write("pom.xml", "<project/>");
    let alias = build.outside().join("alias");
    std::os::unix::fs::symlink(&build.root, &alias).unwrap();
    let open = std::slice::from_ref(&alias);
    let mut staleness = Staleness::default();
    assert_eq!(
        staleness.affected_roots(open, [pom.as_path()]),
        std::slice::from_ref(&alias)
    );
    let beside = build.outside().join("pom.xml");
    assert!(
        staleness
            .affected_roots(open, [beside.as_path()])
            .is_empty()
    );

    let generation = staleness.start(open);
    let (root, folder) = check(alias.clone());
    staleness.install(root, generation, folder, &mut BuildPrompts::default());
    assert_eq!(
        staleness.affected_roots(open, [pom.as_path()]),
        std::slice::from_ref(&alias)
    );
}

#[test]
fn a_departed_folder_keeps_neither_verdict_nor_generation() {
    let kept = PathBuf::from("/virtual/staleness-kept");
    let gone = PathBuf::from("/virtual/staleness-gone");
    let checker = HeldModelCheck::new();
    checker.set_verdict(
        &kept,
        verdict(&kept, BuildInputs::default().with_build_tree(&kept, false)),
    );
    checker.set_verdict(
        &gone,
        verdict(&gone, BuildInputs::default().with_build_tree(&gone, false)),
    );
    let mut staleness = Staleness::default();
    let mut prompts = BuildPrompts::default();
    install_with(&mut staleness, &mut prompts, &kept, &checker);
    install_with(&mut staleness, &mut prompts, &gone, &checker);
    let running = staleness.start(&[kept.clone(), gone.clone()]);
    staleness.retain_roots(std::slice::from_ref(&kept));
    assert_eq!(installed(&staleness), [kept.as_path()]);
    assert!(staleness.is_current(&kept, running));
    assert!(!staleness.is_current(&gone, running));

    let (root, folder) = checker.check(gone.clone());
    staleness.install(root, running, folder, &mut prompts);
    assert!(
        staleness.inputs(&gone).is_none(),
        "the check ran when the folder left"
    );
}

/// The names of the build's own trees are inputs, whether the file exists
/// or not, and a source is none.
#[test]
fn a_file_is_allowed_by_the_discovery_of_its_folder() {
    let root = PathBuf::from("/virtual/staleness-allow");
    let checker = HeldModelCheck::new();
    checker.set_verdict(
        &root,
        verdict(
            &root,
            BuildInputs::default()
                .with_build_tree(&root, false)
                .with_file(root.join("build.gradle")),
        ),
    );
    let mut staleness = Staleness::default();
    let script = root.join("module/build.gradle");
    assert!(
        !staleness.allows_file(&root, &script),
        "nothing is known yet"
    );
    install_with(
        &mut staleness,
        &mut BuildPrompts::default(),
        &root,
        &checker,
    );
    for (path, allowed) in [
        ("build.gradle", true),
        ("module/build.gradle", true),
        ("src/App.java", false),
    ] {
        let path = root.join(path);
        assert_eq!(
            staleness.allows_file(&root, &path),
            allowed,
            "{}",
            path.display()
        );
    }
    let outside = PathBuf::from("/virtual/other/module/build.gradle");
    assert!(!staleness.allows_file(&root, &outside));
}

/// Both spellings of a linked folder name the same inputs, and no lookup on
/// disk is needed for it.
#[cfg(unix)]
#[test]
fn a_linked_folder_allows_both_spellings_of_an_input() {
    let build = Build::new();
    build.write("build.gradle", "");
    let alias = build.outside().join("alias");
    std::os::unix::fs::symlink(&build.root, &alias).unwrap();
    let mut staleness = Staleness::default();
    let generation = staleness.start(std::slice::from_ref(&alias));
    let (root, folder) = check(alias.clone());
    staleness.install(root, generation, folder, &mut BuildPrompts::default());
    for base in [&alias, &build.root] {
        let input = base.join("module/build.gradle");
        assert!(staleness.allows_file(&alias, &input), "{}", input.display());
        let source = base.join("module/App.java");
        assert!(
            !staleness.allows_file(&alias, &source),
            "{}",
            source.display()
        );
    }
}

/// Without a model there is no last sync to be stale against.
#[test]
fn a_folder_without_a_readable_model_is_not_stale() {
    for model in [None, Some("{ not json")] {
        let build = Build::new();
        let pom = build.write("pom.xml", "<project/>");
        if let Some(text) = model {
            build.write(".vlie/project.json", text);
        }
        let (root, folder) = check(build.root.clone());
        assert_eq!(root, build.root, "{model:?}");
        assert!(folder.anchors.is_empty(), "{model:?}: {:?}", folder.anchors);
        assert!(folder.inputs.contains_file(&pom), "{model:?}");
    }
}

/// The diagnostic goes on the file that changed since the sync, and no
/// diagnostic is left when the recorded digests match again.
#[test]
fn a_changed_build_file_anchors_the_verdict() {
    let build = Build::new();
    let pom = build.write("pom.xml", "<project/>");
    let vlie_sync_dispatch::BuildInput::Regular(digest) =
        vlie_sync_dispatch::hash_build_input(&pom)
    else {
        panic!("the file was just written");
    };
    build.write(
        ".vlie/project.json",
        format!(
            r#"{{"version": 3, "build_system": "maven", "modules": [],
                "model_features": {}, "build_files": {{"pom.xml": "{digest}"}}}}"#,
            vlie_sync_dispatch::MODEL_FEATURES
        ),
    );
    let (_, fresh) = check(build.root.clone());
    assert!(fresh.anchors.is_empty(), "{:?}", fresh.anchors);

    build.write("pom.xml", "<project> </project>");
    let (_, stale) = check(build.root);
    assert_eq!(stale.anchors, [pom]);
}

/// Stale-model anchors use the same physical path identity as source
/// files, even when the editor opened its workspace through a symlink.
#[cfg(unix)]
#[test]
fn stale_model_anchors_use_physical_paths() {
    let build = Build::new();
    let model = build.write(
        ".vlie/project.json",
        r#"{"version": 3, "build_system": "gradle", "modules": [
            {"id": ":app", "path": ".", "source_roots": []}]}"#,
    );
    let alias = build.outside().join("alias");
    std::os::unix::fs::symlink(&build.root, &alias).unwrap();
    let (_, folder) = check(alias);
    assert_eq!(folder.anchors, [vlie_vfs::Vfs::canonical_path(&model)]);
}
