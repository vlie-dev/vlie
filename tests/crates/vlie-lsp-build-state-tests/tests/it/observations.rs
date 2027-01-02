// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which folder a reported build input belongs to, and what a read of it
//! finds, tested strictly through the [`ObservationReader`] port substitute.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_lsp_build_state::observations::{
    FolderInputs, Observation, Outcome, read_observation_with,
};
use vlie_sync_dispatch::{BuildInput, BuildInputs, TrustPolicy};
use vlie_test_mocks::lsp_ports::MemoryObservationReader;

fn read(
    reader: &MemoryObservationReader,
    folders: &[FolderInputs],
    path: &Path,
) -> Option<Observation> {
    read_observation_with(
        folders,
        |_| true,
        TrustPolicy::UserList,
        path.to_path_buf(),
        reader,
    )
}

/// The folder that owns `path`, or none where the report is not admitted.
fn owner(
    reader: &MemoryObservationReader,
    folders: &[FolderInputs],
    path: &Path,
) -> Option<PathBuf> {
    read(reader, folders, path).map(|observation| observation.root)
}

fn content(observation: Option<Observation>) -> BuildInput {
    match observation.expect("the report is admitted").outcome {
        Outcome::Read(input) => input,
        Outcome::Refused(message) => panic!("refused: {message}"),
    }
}

fn build_tree(root: &Path) -> Arc<BuildInputs> {
    Arc::new(
        BuildInputs::default()
            .with_build_tree(root.to_path_buf(), false)
            .with_file(root.join(".vlie/project.json")),
    )
}

/// Before the first discovery only the conventional names of a build are
/// admitted.
#[test]
fn an_undiscovered_folder_admits_conventional_names_alone() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    reader.create_dir(&root);
    let folders = [(root.clone(), None)];
    for (name, admitted) in [
        ("pom.xml", true),
        ("module/build.gradle.kts", true),
        ("App.java", false),
        ("company.xml", false),
    ] {
        let path = root.join(name);
        reader.write_file(&path, "");
        assert_eq!(
            owner(&reader, &folders, &path).is_some(),
            admitted,
            "{name}"
        );
    }
    let outside = PathBuf::from("/virtual/pom.xml");
    reader.write_file(&outside, "");
    assert!(owner(&reader, &folders, &outside).is_none());
    assert!(owner(&reader, &[], &outside).is_none(), "no folder is open");
}

/// Nested VCS repositories are builds of their own: a conventional name in
/// one can't prompt for the folder around it. An explicitly opened nested
/// folder owns its files all the same.
#[test]
fn build_prompt_nested_repositories_are_never_admitted_by_name() {
    let root = PathBuf::from("/virtual/app");
    let nested = root.join("nested");
    let path = nested.join("pom.xml");
    for (marker, directory) in [
        (".git", true),
        (".git", false),
        (".hg", true),
        (".svn", true),
        (".jj", true),
    ] {
        let reader = MemoryObservationReader::new();
        reader.write_file(&path, "<project/>");
        let marker_path = nested.join(marker);
        if directory {
            reader.create_dir(&marker_path);
        } else {
            reader.write_file(&marker_path, "gitdir: ../.git/modules/nested\n");
        }
        let label = format!("{marker}:{directory}");
        let discovered = build_tree(&root);
        assert!(!discovered.contains_file(&path), "{label}");
        assert!(discovered.allows_file(&path), "{label}");
        let outer = (root.clone(), Some(discovered));
        assert!(
            owner(&reader, std::slice::from_ref(&outer), &path).is_none(),
            "{label}"
        );
        assert!(
            owner(&reader, &[(root.clone(), None)], &path).is_none(),
            "{label}"
        );
        let own_inputs = Arc::new(
            BuildInputs::default()
                .with_build_tree(nested.clone(), false)
                .with_file(path.clone()),
        );
        let own = (nested.clone(), Some(own_inputs));
        assert_eq!(
            owner(&reader, &[outer, own], &path),
            Some(nested.clone()),
            "{label}"
        );
    }
}

/// Of the folders that hold an input the deepest one owns it, in whatever
/// order they were opened.
#[test]
fn the_deepest_folder_owns_an_input() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let module = root.join("module");
    let path = module.join("pom.xml");
    let above = root.join("pom.xml");
    reader.write_file(&path, "<project/>");
    reader.write_file(&above, "<project/>");
    let outer = (
        root.clone(),
        Some(Arc::new(
            BuildInputs::default()
                .with_build_tree(root.clone(), false)
                .with_file(above.clone())
                .with_file(path.clone()),
        )),
    );
    let inner = (
        module.clone(),
        Some(Arc::new(
            BuildInputs::default()
                .with_build_tree(module.clone(), false)
                .with_file(path.clone()),
        )),
    );
    for folders in [[outer.clone(), inner.clone()], [inner, outer]] {
        assert_eq!(owner(&reader, &folders, &path), Some(module.clone()));
        assert_eq!(owner(&reader, &folders, &above), Some(root.clone()));
    }
}

/// A named input outside of every folder belongs to the first build that
/// uses it, though its name is no conventional one.
#[test]
fn an_external_input_belongs_to_the_first_build_that_names_it() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/ws/app");
    let unrelated = PathBuf::from("/virtual/ws/other");
    let external = PathBuf::from("/virtual/ws/company.xml");
    reader.write_file(&external, "<project/>");
    reader.write_file(unrelated.join("pom.xml"), "<project/>");
    reader.write_file(root.join("pom.xml"), "<project/>");
    let uses = (
        root.clone(),
        Some(Arc::new(
            BuildInputs::default()
                .with_build_tree(root.clone(), false)
                .with_file(external.clone()),
        )),
    );
    let other = (unrelated.clone(), Some(build_tree(&unrelated)));
    let undiscovered = (PathBuf::from("/virtual/ws/undiscovered"), None);
    assert_eq!(
        owner(&reader, &[undiscovered, other.clone(), uses], &external),
        Some(root)
    );
    assert_eq!(owner(&reader, &[other], &external), None);
}

/// A linked directory outside of the discovered tree is not a build input
/// merely because a conventional name is below it.
#[test]
fn a_link_out_of_the_folder_admits_no_input() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let elsewhere = PathBuf::from("/virtual/elsewhere");
    reader.create_dir(&root);
    reader.write_file(elsewhere.join("pom.xml"), "<project/>");
    reader.symlink(&elsewhere, root.join("linked"));
    let folders = [(root.clone(), Some(build_tree(&root)))];
    assert_eq!(owner(&reader, &folders, &root.join("linked/pom.xml")), None);
}

#[test]
fn an_observation_carries_what_the_check_captured() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let pom = root.join("pom.xml");
    reader.write_file(&pom, "<project/>");
    let inputs = Arc::new(
        BuildInputs::default()
            .with_build_tree(root.clone(), false)
            .with_file(pom.clone()),
    );
    let folders = [(root.clone(), Some(inputs.clone()))];
    let observation = read(&reader, &folders, &pom).unwrap();
    assert_eq!(observation.reported, pom);
    assert_eq!(observation.physical, pom);
    assert_eq!(observation.root, root);
    assert!(Arc::ptr_eq(&observation.membership.unwrap(), &inputs));
}

/// The report keeps the name the watcher gave, and the identity is the file
/// it leads to.
#[test]
fn a_report_through_a_link_keeps_its_name_and_gets_the_physical_identity() {
    let reader = MemoryObservationReader::new();
    let real_root = PathBuf::from("/virtual/real/app");
    let alias = PathBuf::from("/virtual/alias");
    let pom = real_root.join("pom.xml");
    reader.write_file(&pom, "<project/>");
    reader.symlink(&real_root, &alias);
    let folders = [(alias.clone(), Some(build_tree(&real_root)))];
    let observation = read(&reader, &folders, &alias.join("pom.xml")).unwrap();
    assert_eq!(observation.reported, alias.join("pom.xml"));
    assert_eq!(observation.physical, pom);
    assert_eq!(observation.root, alias);
}

#[test]
fn a_read_tells_content_absence_and_special_files_apart() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let pom = root.join("pom.xml");
    reader.write_file(&pom, "<project/>");
    let inputs = Arc::new(
        BuildInputs::default()
            .with_build_tree(root.clone(), false)
            .with_file(pom.clone()),
    );
    let folders = [(root, Some(inputs))];
    let first = content(read(&reader, &folders, &pom));
    assert_eq!(first, BuildInput::of_bytes(b"<project/>"));
    assert!(matches!(first, BuildInput::Regular(_)));

    reader.write_file(&pom, "");
    let empty = content(read(&reader, &folders, &pom));
    assert!(matches!(empty, BuildInput::Regular(_)));
    assert_ne!(empty, first, "an empty file has content of its own");

    reader.remove(&pom);
    assert_eq!(content(read(&reader, &folders, &pom)), BuildInput::Missing);

    reader.create_dir(&pom);
    assert_eq!(
        content(read(&reader, &folders, &pom)),
        BuildInput::NotRegular,
        "a directory took the place of a known file"
    );

    reader.set_unreadable(&pom);
    assert_eq!(
        content(read(&reader, &folders, &pom)),
        BuildInput::Unreadable,
        "an unreadable file reports its distinct state"
    );
}

/// A new directory in the tree of a build plugin is ordinary, so its report
/// is dropped without a warning. A file there is an input of any name.
#[test]
fn a_directory_of_a_plugin_tree_is_no_observation() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let plugin_root = root.join("buildSrc");
    let source = plugin_root.join("src/main/java/plugin/Plugin.java");
    reader.write_file(&source, "");
    let inputs = Arc::new(
        BuildInputs::default()
            .with_build_tree(root.clone(), false)
            .with_plugin_tree(plugin_root),
    );
    let folders = [(root, Some(inputs))];
    assert!(read(&reader, &folders, source.parent().unwrap()).is_none());
    assert_eq!(
        content(read(&reader, &folders, &source)),
        BuildInput::of_bytes(b"")
    );
}

/// REQ-9824: without trust the input is not read, and the refusal says what
/// grants it.
#[test]
fn an_untrusted_folder_refuses_the_read() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let pom = root.join("pom.xml");
    reader.write_file(&pom, "<project/>");
    let folders = [(root.clone(), Some(build_tree(&root)))];
    let asked = RefCell::new(Vec::new());
    let observation = read_observation_with(
        &folders,
        |checked_root| {
            asked.borrow_mut().push(checked_root.to_path_buf());
            false
        },
        TrustPolicy::ClientUntrusted,
        pom,
        &reader,
    )
    .unwrap();
    assert_eq!(asked.into_inner(), std::slice::from_ref(&root));
    let Outcome::Refused(message) = observation.outcome else {
        panic!("an untrusted folder was read");
    };
    assert!(message.contains(&*root.to_string_lossy()), "{message}");
    assert!(
        message.contains("trust the folder in your editor"),
        "{message}"
    );
}

/// A report that no folder owns asks for no trust and gives no refusal.
#[test]
fn trust_is_not_asked_for_a_report_no_folder_owns() {
    let reader = MemoryObservationReader::new();
    let root = PathBuf::from("/virtual/app");
    let source = root.join("App.java");
    reader.write_file(&source, "");
    let folders = [(root, None)];
    let observation = read_observation_with(
        &folders,
        |_| panic!("no folder owns a source"),
        TrustPolicy::UserList,
        source,
        &reader,
    );
    assert!(observation.is_none());
}
