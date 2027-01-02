// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Paired contract tests for LSP outside-system port substitutes and their
//! production adapters.

use std::io;
use std::path::Path;
use std::time::Duration;

use vlie_lsp_build_state::observations::{
    DiskObservationReader, ObservationReader, Outcome, read_observation_with,
};
use vlie_lsp_build_state::staleness::{DiskModelCheck, ModelCheck};
use vlie_lsp_editor_state::read_selection::{DiskSavedFileReader, SavedFileReader};
use vlie_sync_dispatch::{BuildInput, TrustPolicy};
use vlie_test_mocks::lsp_ports::{
    CountingSavedFileReader, HeldModelCheck, MemoryObservationReader,
};
use vlie_vfs::{DiskRead, Vfs};

fn assert_model_check_contract(checker: &dyn ModelCheck, root: &Path) {
    let (checked_root, folder) = checker.check(root.to_path_buf());
    assert_eq!(checked_root, root);
    assert!(
        folder
            .anchors
            .iter()
            .any(|anchor| anchor.ends_with(".vlie/project.json")),
        "stale model must anchor on project.json: {:?}",
        folder.anchors
    );
    assert!(folder.inputs.allows_file(&root.join("pom.xml")));
}

#[test]
fn model_check_contract_holds_for_disk_and_held_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".vlie")).unwrap();
    std::fs::write(
        root.join(".vlie/project.json"),
        r#"{"version": 3, "build_system": "maven", "modules": []}"#,
    )
    .unwrap();
    std::fs::write(root.join("pom.xml"), "<project/>").unwrap();

    assert_model_check_contract(&DiskModelCheck, root);

    // `HeldModelCheck` runs purely in memory on a non-existent virtual path.
    let virtual_root = Path::new("/virtual/workspace/app");
    let held = HeldModelCheck::new();
    assert_model_check_contract(&held, virtual_root);
    assert_eq!(held.call_count(), 1);
    assert_eq!(held.count_for(virtual_root), 1);

    let running = held.hold();
    let check_root = virtual_root.to_path_buf();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| held.check(check_root));
        let release = running
            .recv_timeout(Duration::from_secs(5))
            .expect("held model check entered");
        release.send(()).unwrap();
        let (returned_root, _) = worker.join().unwrap();
        assert_eq!(returned_root, virtual_root);
    });
    assert_eq!(held.call_count(), 2);
}

fn assert_saved_file_reader_contract(adapter: &dyn SavedFileReader, dir: &Path) {
    let vfs = Vfs::new().with_max_file_size(32);
    let reader = vfs.disk_reader();

    let valid = dir.join("Valid.java");
    match adapter.read_saved(&reader, &valid).unwrap() {
        DiskRead::Loaded {
            content,
            undecodable,
            ..
        } => {
            assert_eq!(content.as_ref(), "class A {}");
            assert!(undecodable.is_none());
        }
        DiskRead::TooLarge => panic!("expected loaded text"),
    }

    let oversized = dir.join("Large.java");
    assert!(matches!(
        adapter.read_saved(&reader, &oversized).unwrap(),
        DiskRead::TooLarge
    ));

    let missing = dir.join("Missing.java");
    let err = adapter.read_saved(&reader, &missing).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::NotFound);
}

#[test]
fn saved_file_reader_contract_holds_for_disk_and_counting_substitute() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Valid.java"), "class A {}").unwrap();
    std::fs::write(dir.path().join("Large.java"), " ".repeat(33)).unwrap();

    assert_saved_file_reader_contract(&DiskSavedFileReader, dir.path());

    // `CountingSavedFileReader` operates purely in memory on virtual paths.
    let virtual_dir = Path::new("/virtual/saved");
    let counting = CountingSavedFileReader::new();
    counting.set_saved(virtual_dir.join("Valid.java"), "class A {}");
    counting.set_saved(virtual_dir.join("Large.java"), " ".repeat(33));
    assert_saved_file_reader_contract(&counting, virtual_dir);
    assert_eq!(counting.read_count(), 3);
    assert_eq!(counting.reads_of(&virtual_dir.join("Valid.java")), 1);

    let failed = virtual_dir.join("Valid.java");
    counting.fail_path(&failed, io::ErrorKind::PermissionDenied);
    let reader = Vfs::new().disk_reader();
    assert_eq!(
        counting.read_saved(&reader, &failed).unwrap_err().kind(),
        io::ErrorKind::PermissionDenied
    );
    counting.clear_failure(&failed);
    assert!(counting.read_saved(&reader, &failed).is_ok());
}

fn assert_observation_reader_contract(reader: &dyn ObservationReader, root: &Path) {
    let folders = [(root.to_path_buf(), None)];
    let pom = root.join("pom.xml");
    let observed =
        read_observation_with(&folders, |_| true, TrustPolicy::UserList, pom, reader).unwrap();
    assert_eq!(
        match observed.outcome {
            Outcome::Read(input) => input,
            Outcome::Refused(msg) => panic!("{msg}"),
        },
        BuildInput::of_bytes(b"<project/>")
    );

    let nested_pom = root.join("nested/pom.xml");
    assert!(
        read_observation_with(
            &folders,
            |_| true,
            TrustPolicy::UserList,
            nested_pom,
            reader
        )
        .is_none(),
        "nested VCS repository must be excluded by undiscovered root walk"
    );

    let missing_gradle = root.join("build.gradle");
    let absent = read_observation_with(
        &folders,
        |_| true,
        TrustPolicy::UserList,
        missing_gradle,
        reader,
    )
    .unwrap();
    assert!(matches!(absent.outcome, Outcome::Read(BuildInput::Missing)));
}

#[test]
fn observation_reader_contract_holds_for_disk_and_memory_substitute() {
    let dir = tempfile::tempdir().unwrap();
    let disk_root = dir.path().canonicalize().unwrap();
    std::fs::write(disk_root.join("pom.xml"), "<project/>").unwrap();
    std::fs::create_dir_all(disk_root.join("nested/.git")).unwrap();
    std::fs::write(disk_root.join("nested/pom.xml"), "<project/>").unwrap();
    assert_observation_reader_contract(&DiskObservationReader, &disk_root);

    let virtual_root = Path::new("/virtual/obs/app");
    let memory = MemoryObservationReader::new();
    memory.create_dir(virtual_root);
    memory.write_file(virtual_root.join("pom.xml"), "<project/>");
    memory.create_dir(virtual_root.join("nested/.git"));
    memory.write_file(virtual_root.join("nested/pom.xml"), "<project/>");
    assert_observation_reader_contract(&memory, virtual_root);
}
