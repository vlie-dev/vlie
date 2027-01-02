// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use vlie_test_mocks::xtask_copy::{CopyRequest, ScriptedCopy};
use vlie_xtask_core::filesystem::{CopyMode, CopyOutcome, clone_directory};

#[test]
fn a_successful_reflink_needs_no_cleanup_or_plain_copy() {
    let transport = ScriptedCopy::new([Ok(CopyOutcome::Success), Ok(CopyOutcome::Success)]);
    assert_eq!(
        clone_directory(&transport, Path::new("source"), Path::new("target")).unwrap(),
        "copy-on-write"
    );
    assert_eq!(
        &*transport.calls(),
        [
            CopyRequest::RequireAbsent("target".into()),
            CopyRequest::Copy(CopyMode::Reflink, "source".into(), "target".into())
        ]
    );
}

#[test]
fn a_failed_reflink_removes_partial_output_before_falling_back() {
    let transport = ScriptedCopy::new([
        Ok(CopyOutcome::Success),
        Ok(CopyOutcome::Failed("exit 1".to_owned())),
        Ok(CopyOutcome::Success),
        Ok(CopyOutcome::Success),
    ]);
    assert_eq!(
        clone_directory(&transport, Path::new("source"), Path::new("target")).unwrap(),
        "plain copy fallback"
    );
    assert_eq!(
        &*transport.calls(),
        [
            CopyRequest::RequireAbsent("target".into()),
            CopyRequest::Copy(CopyMode::Reflink, "source".into(), "target".into()),
            CopyRequest::RemovePartial("target".into()),
            CopyRequest::Copy(CopyMode::Plain, "source".into(), "target".into())
        ]
    );
}

#[test]
fn a_partial_copy_that_cannot_be_removed_stops_the_fallback() {
    let transport = ScriptedCopy::new([
        Ok(CopyOutcome::Success),
        Ok(CopyOutcome::Failed("exit 1".to_owned())),
        Err(anyhow::anyhow!("cleanup failed")),
    ]);
    assert_eq!(
        clone_directory(&transport, Path::new("source"), Path::new("target"))
            .unwrap_err()
            .to_string(),
        "cleanup failed"
    );
    assert_eq!(transport.calls().len(), 3);
}

#[test]
fn failures_from_both_copy_methods_appear_in_the_error() {
    let transport = ScriptedCopy::new([
        Ok(CopyOutcome::Success),
        Ok(CopyOutcome::Failed("exit 1".to_owned())),
        Ok(CopyOutcome::Success),
        Ok(CopyOutcome::Failed("exit 2".to_owned())),
    ]);
    let error = clone_directory(&transport, Path::new("source"), Path::new("target"))
        .unwrap_err()
        .to_string();
    assert!(error.contains("exit 1") && error.contains("exit 2"));
}

#[test]
fn recursive_copy_follows_distinct_aliases_but_refuses_cycles_and_special_entries() {
    use std::io::ErrorKind;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};

    let mut files = MemoryFileSystem::default();
    files.put_file("source/nested/file", b"contents");
    files.put_symlink("source/alias", "nested");
    files
        .copy_tree(Path::new("source"), Path::new("destination"))
        .unwrap();
    for path in ["destination/nested/file", "destination/alias/file"] {
        assert_eq!(files.read_bytes(Path::new(path)).unwrap(), b"contents");
        assert_eq!(files.entry_kind(Path::new(path)).unwrap(), EntryKind::File);
    }

    files.put_symlink("source/loop", ".");
    let error = files
        .copy_tree(Path::new("source"), Path::new("cycle"))
        .unwrap_err();
    assert!(error.to_string().contains("directory cycle"));
    files.remove_file(Path::new("source/loop")).unwrap();
    files.put_other("source/special");
    let error = files
        .copy_tree(Path::new("source"), Path::new("special"))
        .unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidInput);
    assert!(
        error
            .to_string()
            .contains("not a regular file or directory")
    );
}

#[test]
fn recursive_copy_refuses_dangling_destinations_and_aliases_into_the_source() {
    use std::io::ErrorKind;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::effects::FileSystem;

    let mut files = MemoryFileSystem::default();
    files.put_file("source/payload", b"data");
    files.put_symlink("alias", "source");
    files.put_symlink("dangling", "absent");
    for (destination, kind) in [
        ("dangling", ErrorKind::AlreadyExists),
        ("source/new/copy", ErrorKind::InvalidInput),
        ("alias/new/copy", ErrorKind::InvalidInput),
    ] {
        assert_eq!(
            files
                .copy_tree(Path::new("source"), Path::new(destination))
                .unwrap_err()
                .kind(),
            kind
        );
    }
    assert_eq!(
        files
            .entry_kind(Path::new("source/new"))
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        files.entry_kind(Path::new("absent")).unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn recursive_copy_propagates_metadata_creation_listing_and_copy_failures() {
    use std::io::ErrorKind;
    use vlie_test_mocks::xtask_effects::{FileOperation, MemoryFileSystem};
    use vlie_xtask_core::filesystem::effects::FileSystem;

    for (operation, path) in [
        (FileOperation::Metadata, "target"),
        (FileOperation::Canonicalize, "source"),
        (FileOperation::Create, "target"),
        (FileOperation::Children, "source"),
        (FileOperation::Copy, "target/file"),
    ] {
        let mut files = MemoryFileSystem::default();
        files.put_file("source/file", b"contents");
        files.set_failure(operation, path, ErrorKind::PermissionDenied);
        assert_eq!(
            files
                .copy_tree(Path::new("source"), Path::new("target"))
                .unwrap_err()
                .kind(),
            ErrorKind::PermissionDenied
        );
        assert_eq!(
            files.read_bytes(Path::new("source/file")).unwrap(),
            b"contents"
        );
    }
}

#[test]
fn a_refused_destination_or_unavailable_copy_program_has_no_fallback() {
    for (responses, count) in [
        (vec![Err(anyhow::anyhow!("exists"))], 1),
        (
            vec![
                Ok(CopyOutcome::Success),
                Err(anyhow::anyhow!("cp unavailable")),
            ],
            2,
        ),
    ] {
        let transport = ScriptedCopy::new(responses);
        assert!(clone_directory(&transport, Path::new("source"), Path::new("target")).is_err());
        assert_eq!(transport.calls().len(), count);
    }
}
