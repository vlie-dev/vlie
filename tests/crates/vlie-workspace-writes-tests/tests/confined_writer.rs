// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A confined writer's filesystem authority survives preflight substitutions.

use vlie_test_support as _;

use std::{fs, path::Path};

use vlie_core::ContentHash;
use vlie_runtime::filesystem;
use vlie_workspace_writes::write::{
    FileCreate, FileReplacement, WriteBatch, WriteError, WriteOptions, list_unfinished_runs,
    restore, write_batch, write_batch_with_storage,
};

#[test]
fn confined_writer_refuses_preflight_substitution_and_recovers() {
    let workspace = tempfile::tempdir().unwrap();
    let outside_temp = tempfile::tempdir().unwrap();
    let root = workspace.path().canonicalize().unwrap();
    let outside = outside_temp.path().canonicalize().unwrap();
    filesystem::install(root.clone(), vec![]).unwrap();

    let source = root.join("A.java");
    fs::write(&source, "old").unwrap();
    let parent = root.join("src");
    fs::create_dir(&parent).unwrap();
    let target = parent.join("K.kt");
    let options = WriteOptions {
        allow_dirty: true,
        ..WriteOptions::default()
    };
    let batch = WriteBatch {
        replacements: vec![FileReplacement::new(&source, ContentHash::of("old"), "new")],
        creates: vec![FileCreate::new(&target, "class K")],
        ..WriteBatch::default()
    };
    let result = write_batch(&root, &batch, &options, |_| {
        fs::remove_dir(&parent)?;
        link_dir(outside_temp.path(), &workspace.path().join("src"))?;
        Ok(Vec::new())
    });
    assert!(matches!(result, Err(WriteError::RolledBack { .. })));
    assert_eq!(fs::read_to_string(&source).unwrap(), "old");
    assert!(!outside.join("K.kt").exists());
    #[cfg(unix)]
    fs::remove_file(&parent).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&parent).unwrap();
    fs::create_dir(&parent).unwrap();

    // Substituting a replacement input after preflight must refuse the
    // backup read itself before any source mutation or durable run remains.
    let nested_source = parent.join("Nested.java");
    let external_source = outside.join("Nested.java");
    fs::write(&nested_source, "inside original").unwrap();
    fs::write(&external_source, "outside secret").unwrap();
    let parked = root.join("parked-src");
    let read_batch = WriteBatch {
        replacements: vec![FileReplacement::new(
            &nested_source,
            ContentHash::of("inside original"),
            "changed",
        )],
        ..WriteBatch::default()
    };
    let refused = write_batch(&root, &read_batch, &options, |_| {
        fs::rename(&parent, &parked)?;
        link_dir(outside_temp.path(), &workspace.path().join("src"))?;
        Ok(Vec::new())
    });
    assert!(matches!(refused, Err(WriteError::Io { path, .. }) if path == nested_source));
    assert_eq!(
        fs::read_to_string(&external_source).unwrap(),
        "outside secret"
    );
    assert_eq!(
        fs::read_to_string(parked.join("Nested.java")).unwrap(),
        "inside original"
    );
    assert!(list_unfinished_runs(&root).unwrap().is_empty());
    #[cfg(unix)]
    fs::remove_file(&parent).unwrap();
    #[cfg(windows)]
    fs::remove_dir(&parent).unwrap();
    fs::rename(&parked, &parent).unwrap();

    // A real interrupted transaction can still restore the original state.
    let Err(WriteError::CleanupFailed { run_id, .. }) = write_batch_with_storage(
        &root,
        &batch,
        &options,
        |_| Ok(Vec::new()),
        &mut vlie_test_mocks::writes::ScriptedFault::new([vlie_test_mocks::writes::Fault::under(
            vlie_test_mocks::writes::Operation::RemoveDirectoryTree,
            root.join(".vlie/transactions"),
        )]),
    ) else {
        panic!("expected an interrupted committed run");
    };
    assert_eq!(fs::read_to_string(&source).unwrap(), "new");
    assert!(target.exists());
    let outcome = restore(&root, &run_id).unwrap();
    assert!(outcome.skipped.is_empty());
    assert_eq!(fs::read_to_string(&source).unwrap(), "old");
    assert!(!target.exists());
}

#[cfg(unix)]
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn link_dir(target: &Path, link: &Path) -> std::io::Result<()> {
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other("mklink failed"))
    }
}
