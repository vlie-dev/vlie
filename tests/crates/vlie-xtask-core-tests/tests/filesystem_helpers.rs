// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_test_support as _;
use vlie_xtask_core::filesystem::copy_tree;

#[test]
fn copies_nested_directories() {
    let from = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(from.path().join("a/b")).unwrap();
    std::fs::write(from.path().join("a/b/c.txt"), "text").unwrap();
    let to = tempfile::tempdir().unwrap();
    let target = to.path().join("copy");
    copy_tree(from.path(), &target).unwrap();
    assert_eq!(
        std::fs::read_to_string(target.join("a/b/c.txt")).unwrap(),
        "text"
    );
}

#[cfg(unix)]
#[test]
fn lookup_passes_over_a_file_that_is_not_executable() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::PathBuf;
    use std::process::Command;
    use vlie_xtask_core::process::find_on_path;

    const EXPECTED: &str = "VLIE_TEST_LOOKUP_EXPECTED";
    const CHILD: &str = "VLIE_TEST_LOOKUP_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let expected = std::env::var_os(EXPECTED).map(PathBuf::from);
        assert_eq!(find_on_path("tool"), expected);
        assert_eq!(find_on_path("absent"), None);
        return;
    }
    let (plain, runnable) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for (directory, mode) in [(&plain, 0o644), (&runnable, 0o755)] {
        let file = directory.path().join("tool");
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let both = std::env::join_paths([plain.path(), runnable.path()]).unwrap();
    let one = plain.path().as_os_str().to_owned();
    for (path, expected) in [(both, Some(runnable.path().join("tool"))), (one, None)] {
        // Each child gets its own PATH, so concurrently running tests keep their environment.
        let mut child = Command::new(std::env::current_exe().unwrap());
        child
            .args([
                "--exact",
                "lookup_passes_over_a_file_that_is_not_executable",
            ])
            .env(CHILD, "1")
            .env("PATH", path)
            .env_remove(EXPECTED);
        if let Some(expected) = expected {
            child.env(EXPECTED, expected);
        }
        let result = child.output().unwrap();
        assert!(
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
            "{result:?}"
        );
    }
}

#[test]
fn readers_agree_on_files_directories_and_missing_paths() {
    use vlie_test_mocks::xtask_files::MemoryFiles;
    use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};

    let disk = tempfile::tempdir().unwrap();
    let root = disk.path();
    let dir = root.join("dir");
    let file = dir.join("file.txt");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&file, "é\n").unwrap();
    let mut memory = MemoryFiles::default();
    memory.insert(file.clone(), "é\n");
    for source in [&OsFiles as &dyn ReadFileSystem, &memory] {
        assert!(source.is_dir(&dir));
        assert!(!source.is_dir(&file));
        assert_eq!(
            source.children(&dir).unwrap().as_slice(),
            std::slice::from_ref(&file)
        );
        assert_eq!(source.file_len(&file), Some(3));
        assert_eq!(source.read_text(&file).unwrap(), "é\n");
        assert_eq!(source.file_len(&dir), None);
        let missing = root.join("missing");
        assert_eq!(
            source.read_text(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            source.children(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    }
}

#[test]
fn writable_filesystems_agree_on_copy_append_move_and_remove() {
    use std::io::ErrorKind;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::OsFiles;
    use vlie_xtask_core::filesystem::effects::{EntryKind, FileSystem};

    let disk = tempfile::tempdir().unwrap();
    let mut memory = MemoryFileSystem::default();
    let mut native = OsFiles;
    for (files, root) in [
        (
            &mut native as &mut dyn FileSystem,
            disk.path().to_path_buf(),
        ),
        (&mut memory as &mut dyn FileSystem, "root".into()),
    ] {
        let source = root.join("source");
        let input = source.join("file");
        let copy = root.join("copy");
        let moved = root.join("moved");
        files.create_dir_all(&source).unwrap();
        files.write(&input, b"a").unwrap();
        files.append(&input, b"bc").unwrap();
        assert_eq!(files.entry_kind(&source).unwrap(), EntryKind::Directory);
        assert_eq!(files.entry_kind(&input).unwrap(), EntryKind::File);
        assert_eq!(files.file_len(&input), Some(3));
        files.copy_tree(&source, &copy).unwrap();
        assert!(files.copy_tree(&source, &copy).is_err());
        files.rename(&copy, &moved).unwrap();
        assert_eq!(files.read_bytes(&moved.join("file")).unwrap(), b"abc");
        assert_eq!(
            files.entry_kind(&copy).unwrap_err().kind(),
            ErrorKind::NotFound
        );
        files.remove_tree(&moved).unwrap();
        files.remove_file(&input).unwrap();
        assert_eq!(
            files.read_bytes(&input).unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }
}

#[test]
fn copies_refuse_an_existing_destination_without_changing_it() {
    use vlie_xtask_core::filesystem::copy_cow;
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("source");
    let destination = scratch.path().join("destination");
    std::fs::create_dir(&source).unwrap();
    std::fs::create_dir(&destination).unwrap();
    std::fs::write(source.join("file"), "source").unwrap();
    std::fs::write(destination.join("file"), "destination").unwrap();
    assert!(copy_tree(&source, &destination).is_err());
    assert!(copy_cow(&source, &destination).is_err());
    assert_eq!(
        std::fs::read_to_string(destination.join("file")).unwrap(),
        "destination"
    );
    assert!(!destination.join("source").exists());
}

#[cfg(unix)]
#[test]
fn copying_a_directory_rejects_an_ancestor_symlink_without_recursing() {
    let scratch = tempfile::tempdir().unwrap();
    let source = scratch.path().join("source");
    let destination = scratch.path().join("destination");
    std::fs::create_dir(&source).unwrap();
    std::os::unix::fs::symlink(&source, source.join("loop")).unwrap();
    let error = copy_tree(&source, &destination).unwrap_err();
    assert!(format!("{error:#}").contains("directory cycle"));
}

#[test]
fn copying_into_the_source_is_rejected_before_creating_directories() {
    let scratch = tempfile::tempdir().unwrap();
    let destination = scratch.path().join("new/copy");
    assert!(copy_tree(scratch.path(), &destination).is_err());
    assert!(!scratch.path().join("new").exists());
}

#[test]
fn copy_checks_resolved_ancestry_after_parent_components() {
    use std::io::ErrorKind;
    use std::path::Path;
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::OsFiles;
    use vlie_xtask_core::filesystem::effects::FileSystem;

    let disk = tempfile::tempdir().unwrap();
    let mut memory = MemoryFileSystem::default();
    for (files, root) in [
        (&mut OsFiles as &mut dyn FileSystem, disk.path()),
        (&mut memory as &mut dyn FileSystem, Path::new("root")),
    ] {
        let source = root.join("source");
        files.create_dir_all(&source).unwrap();
        files.write(&source.join("file"), b"content").unwrap();
        let sibling = source.join("../copy");
        files.copy_tree(&source, &sibling).unwrap();
        assert_eq!(
            files.read_bytes(&root.join("copy/file")).unwrap(),
            b"content"
        );
        // Missing prefixes followed by a parent component can reenter an existing source.
        let inside = root.join("missing/../source/new/deep");
        assert_eq!(
            files.copy_tree(&source, &inside).unwrap_err().kind(),
            ErrorKind::InvalidInput
        );
        assert!(!files.is_dir(&root.join("missing")));
        assert!(!files.is_dir(&source.join("new")));
    }
}

#[test]
fn writable_filesystems_agree_on_metadata_and_directory_replacement() {
    use std::{
        fs,
        path::Path,
        time::{Duration, UNIX_EPOCH},
    };
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{
        OsFiles,
        effects::{EntryKind, FileSystem},
    };

    let disk = tempfile::tempdir().unwrap();
    let mut memory = MemoryFileSystem::default();
    let modified = UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let accessed = UNIX_EPOCH + Duration::from_secs(1_000_000_001);
    let actual = disk.path().join("file");
    fs::write(&actual, b"content").unwrap();
    fs::File::options()
        .write(true)
        .open(&actual)
        .unwrap()
        .set_times(
            fs::FileTimes::new()
                .set_modified(modified)
                .set_accessed(accessed),
        )
        .unwrap();
    memory.put_file("file", b"content");
    memory.set_modified(Path::new("./file"), modified).unwrap();
    memory.set_accessed(Path::new("./file"), accessed).unwrap();
    for (files, root) in [
        (&mut OsFiles as &mut dyn FileSystem, disk.path()),
        (&mut memory as &mut dyn FileSystem, Path::new("")),
    ] {
        let file = root.join("./file");
        assert_eq!(files.modified(&file).unwrap(), modified);
        assert_eq!(files.accessed(&file).unwrap(), accessed);
        let canonical = files.canonicalize(&file).unwrap();
        assert_eq!(canonical.file_name().unwrap(), "file");
        assert!(files.canonicalize(&root.join("missing")).is_err());
        let old_dir = root.join("old");
        let new_dir = root.join("new");
        files.create_dir(&old_dir).unwrap();
        files.create_dir(&new_dir).unwrap();
        files.write(&old_dir.join("child"), b"kept").unwrap();
        assert!(files.rename(&new_dir, &old_dir).is_err());
        assert!(files.rename(&file, &old_dir).is_err());
        assert!(files.rename(&old_dir, &file).is_err());
        assert_eq!(files.read_bytes(&old_dir.join("child")).unwrap(), b"kept");
        assert_eq!(files.entry_kind(&file).unwrap(), EntryKind::File);
        files.rename(&old_dir, &new_dir).unwrap();
        assert_eq!(files.read_bytes(&new_dir.join("child")).unwrap(), b"kept");
        assert!(files.entry_kind(&old_dir).is_err());
    }
}

#[cfg(unix)]
#[test]
fn writable_filesystems_agree_on_link_renames_and_executable_permissions() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    use std::{fs, path::Path};
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{
        OsFiles,
        effects::{EntryKind, FileSystem},
    };

    let disk = tempfile::tempdir().unwrap();
    let mut memory = MemoryFileSystem::default();
    fs::write(disk.path().join("target"), "untouched").unwrap();
    fs::write(disk.path().join("payload"), "payload").unwrap();
    symlink("target", disk.path().join("link")).unwrap();
    symlink("target", disk.path().join("second")).unwrap();
    memory.put_file("target", "untouched");
    memory.put_file("payload", "payload");
    memory.put_symlink("link", "target");
    memory.put_symlink("second", "target");
    for (files, root) in [
        (&mut OsFiles as &mut dyn FileSystem, disk.path()),
        (&mut memory as &mut dyn FileSystem, Path::new("")),
    ] {
        let target = root.join("target");
        let link = root.join("link");
        let payload = root.join("payload");
        let second = root.join("second");
        files.rename(&payload, &link).unwrap();
        assert_eq!(files.entry_kind(&link).unwrap(), EntryKind::File);
        assert_eq!(files.read_bytes(&target).unwrap(), b"untouched");
        files.rename(&second, &link).unwrap();
        assert_eq!(files.entry_kind(&link).unwrap(), EntryKind::Symlink);
        assert_eq!(files.read_bytes(&link).unwrap(), b"untouched");
        assert!(!files.executable(&root.join("missing")));
        files.set_readonly(&target, true).unwrap();
        files.set_executable(&link).unwrap();
        assert!(files.executable(&link));
        assert!(files.executable(&target));
        assert!(files.set_executable(root).is_err());
    }
    let permissions = fs::metadata(disk.path().join("target"))
        .unwrap()
        .permissions();
    assert_eq!(permissions.mode() & 0o777, 0o755);
    assert!(!permissions.readonly());
    assert!(!memory.readonly(Path::new("./target")));
}

#[cfg(unix)]
#[test]
fn copy_resolves_a_link_before_its_following_parent_component() {
    use std::os::unix::fs::symlink;
    use std::{fs, path::Path};
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};

    let disk = tempfile::tempdir().unwrap();
    let mut memory = MemoryFileSystem::default();
    fs::create_dir_all(disk.path().join("source")).unwrap();
    fs::create_dir_all(disk.path().join("outside/deep")).unwrap();
    fs::write(disk.path().join("source/file"), "contents").unwrap();
    symlink("../outside/deep", disk.path().join("source/link")).unwrap();
    memory.put_file("source/file", "contents");
    memory.put_directory("outside/deep");
    memory.put_symlink("source/link", "../outside/deep");
    for (files, root) in [
        (&mut OsFiles as &mut dyn FileSystem, disk.path()),
        (&mut memory as &mut dyn FileSystem, Path::new("")),
    ] {
        let source = root.join("source");
        let copy = source.join("link/../copy");
        files.copy_tree(&source, &copy).unwrap();
        assert_eq!(
            files.read_bytes(&root.join("outside/copy/file")).unwrap(),
            b"contents"
        );
        assert!(!files.is_dir(&source.join("copy")));
    }
}

#[cfg(unix)]
#[test]
fn a_link_to_the_copy_parent_cannot_turn_output_into_input() {
    use std::os::unix::fs::symlink;
    use std::{fs, path::Path};
    use vlie_test_mocks::xtask_effects::MemoryFileSystem;
    use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};

    let disk = tempfile::tempdir().unwrap();
    let mut memory = MemoryFileSystem::default();
    fs::create_dir(disk.path().join("source")).unwrap();
    fs::create_dir(disk.path().join("outside")).unwrap();
    symlink("../outside", disk.path().join("source/alias")).unwrap();
    memory.put_directory("outside");
    memory.put_symlink("source/alias", "../outside");
    for (files, root) in [
        (&mut OsFiles as &mut dyn FileSystem, disk.path()),
        (&mut memory as &mut dyn FileSystem, Path::new("")),
    ] {
        let copy = root.join("outside/copy");
        let error = files.copy_tree(&root.join("source"), &copy).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(error.to_string().contains("linked source directory"));
        assert!(!files.is_dir(&copy.join("alias")));
    }
}
