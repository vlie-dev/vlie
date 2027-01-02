// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::Path;

use vlie_sync_core::SyncError;
use vlie_sync_core::raw_files::{
    clear_generation_state, clear_raw_files, drop_operands, raw_output_path, remove_raw_files,
    state_path_for,
};

/// Bare source operands leave, including paths that contain spaces, but a
/// separate option value remains even when it starts with a dash.
#[test]
fn javac_option_values_survive_source_operand_filtering() {
    let args = [
        "A.java",
        "-d",
        "out classes",
        "B.java",
        "--class-path=lib.jar",
        "C.java",
        "--release",
        "8",
        "-Xlint:all",
        "--add-exports",
        "java.base/p=-module",
        "@options",
        "D.java",
        "-processorpath",
        "-path",
        "E.java",
        "-Aname=value",
    ];
    assert_eq!(
        drop_operands(args.into_iter().map(str::to_owned).collect()),
        [
            "-d",
            "out classes",
            "--class-path=lib.jar",
            "--release",
            "8",
            "-Xlint:all",
            "--add-exports",
            "java.base/p=-module",
            "@options",
            "-processorpath",
            "-path",
            "-Aname=value",
        ]
    );
    assert!(drop_operands(Vec::new()).is_empty());
    assert!(drop_operands(vec!["src/A.java".into()]).is_empty());
    assert_eq!(drop_operands(vec!["-d".into()]), ["-d"]);
}

#[test]
fn raw_model_and_generation_sidecar_are_siblings() {
    let root = Path::new("project");
    let raw = raw_output_path(root);
    assert_eq!(raw, root.join(".vlie/sync-output.json"));
    assert_eq!(
        state_path_for(&raw),
        root.join(".vlie/sync-generation.json")
    );
    assert_eq!(
        state_path_for(Path::new("other/model.json")),
        Path::new("other/sync-generation.json")
    );
}

/// The cleanup port treats missing files as already removed, leaves unrelated
/// files alone, and reports a refusal to delete a directory.
#[test]
fn cleanup_removes_exactly_the_raw_model_and_its_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let raw = raw_output_path(dir.path());
    let state = state_path_for(&raw);
    clear_raw_files(&raw).unwrap();
    fs::create_dir_all(raw.parent().unwrap()).unwrap();
    let other = raw.with_file_name("project.json");
    fs::write(&other, "published").unwrap();
    fs::write(&raw, "raw").unwrap();
    fs::write(&state, "state").unwrap();
    clear_generation_state(&raw).unwrap();
    assert!(!state.exists());
    assert_eq!(fs::read_to_string(&raw).unwrap(), "raw");
    fs::write(&state, "state").unwrap();
    clear_raw_files(&raw).unwrap();
    assert!(!raw.exists() && !state.exists());
    assert_eq!(fs::read_to_string(&other).unwrap(), "published");

    fs::create_dir(&raw).unwrap();
    fs::write(&state, "state").unwrap();
    assert!(matches!(clear_raw_files(&raw), Err(SyncError::IoError(_))));
    assert!(state.exists());
    remove_raw_files(&raw);
    assert!(raw.is_dir());
    assert!(!state.exists());

    fs::remove_dir(&raw).unwrap();
    fs::write(&raw, "raw").unwrap();
    fs::create_dir(&state).unwrap();
    assert!(matches!(clear_raw_files(&raw), Err(SyncError::IoError(_))));
    assert!(!raw.exists());
    assert!(state.is_dir());
    assert_eq!(fs::read_to_string(&other).unwrap(), "published");
}
