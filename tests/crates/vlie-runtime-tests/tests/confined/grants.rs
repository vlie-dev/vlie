// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where a confined worker reads and where it writes.

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::{Path, PathBuf};

use vlie_core::ContentHash;
use vlie_runtime::filesystem::*;
use vlie_runtime::{hash_authorized_classpath_entry_cached, jdk_feature_version};
use vlie_runtime_tests::{is_child, run_again};

use crate::{area, listed, roots};

/// An operation that a request names a path for, and whether its path is that
/// of a directory.
type Operation = (&'static str, bool, fn(&Path) -> io::Result<()>);

const READS: [Operation; 6] = [
    ("open_read", false, |path| open_read(path).map(drop)),
    ("open_read_no_follow", false, |path| {
        open_read_no_follow(path).map(drop)
    }),
    ("open_canonical_read", false, |path| {
        open_canonical_read(path).map(drop)
    }),
    ("read_metadata", false, |path| read_metadata(path).map(drop)),
    ("read_path_exists", false, |path| {
        read_path_exists(path).map(|found| assert!(found))
    }),
    ("read_directory", true, |path| {
        read_directory(path).map(|entries| assert_eq!(entries.len(), 1))
    }),
];

const WORKSPACE_ONLY: [Operation; 15] = [
    ("open_workspace_read", false, |path| {
        open_workspace_read(path).map(drop)
    }),
    ("open_workspace_directory", true, |path| {
        open_workspace_directory(path).map(drop)
    }),
    ("workspace_metadata", false, |path| {
        workspace_metadata(path).map(drop)
    }),
    (
        "validate_workspace_target",
        false,
        validate_workspace_target,
    ),
    ("workspace_path_exists", false, |path| {
        workspace_path_exists(path).map(|found| assert!(found))
    }),
    ("open_write", false, |path| {
        open_write(path)?.write_all(b"changed")
    }),
    ("open_canonical_write", false, |path| {
        open_canonical_write(path)?.write_all(b"changed")
    }),
    ("publish_workspace_file", false, |path| {
        publish_workspace_file(path, b"changed")
    }),
    ("create_new", false, |path| {
        create_new(&path.with_file_name("new")).map(drop)
    }),
    ("create_directory", false, |path| {
        create_directory(&path.with_file_name("new"))
    }),
    ("create_directories", false, |path| {
        create_directories(&path.with_file_name("new").join("below"))
    }),
    ("rename_workspace_file", false, |path| {
        rename_workspace_file(path, &path.with_file_name("new"))
    }),
    ("rename_workspace_file_no_replace", false, |path| {
        rename_workspace_file_no_replace(path, &path.with_file_name("new"))
    }),
    ("remove_file", false, remove_file),
    ("remove_directory_tree", true, remove_directory_tree),
];

/// Runs `operation` on a directory `sub` with a file in it below `parent`, and
/// gives its result and whether anything was changed there.
fn run(operation: Operation, parent: &Path) -> (io::Result<()>, bool) {
    let sub = parent.join("sub");
    let file = sub.join("file");
    fs::create_dir(&sub).unwrap();
    fs::write(&file, b"content").unwrap();
    let (_, directory, act) = operation;
    let result = act(if directory { &sub } else { &file });
    let changed = fs::read(&file).ok().as_deref() != Some(b"content") || listed(&sub) != ["file"];
    if sub.exists() {
        fs::remove_dir_all(&sub).unwrap();
    }
    (result, changed)
}

/// The sources and classpath of a request are read where it was granted, and
/// only the workspace is ever changed.
#[test]
fn each_operation_stays_in_the_roots_it_is_granted() {
    let area = area();
    assert!(is_confined());
    for (operations, library) in [(&READS[..], true), (&WORKSPACE_ONLY[..], false)] {
        for &operation in operations {
            let name = operation.0;
            run(operation, area.workspace.path())
                .0
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            let (result, changed) = run(operation, area.library.path());
            assert_eq!(result.is_ok(), library, "{name}");
            assert!(!changed, "{name}");
            let (outside, changed) = run(operation, area.outside.path());
            assert!(!changed, "{name}");
            for error in [result.err(), outside.err()].into_iter().flatten() {
                assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{name}");
            }
        }
    }
}

/// A move has two ends, and each of them is in the workspace.
#[test]
fn a_move_reaches_into_no_other_root() {
    let area = area();
    let inside = area.workspace.path().join("inside");
    for other in [area.library.path(), area.outside.path()] {
        let foreign = other.join("foreign");
        for rename in [rename_workspace_file, rename_workspace_file_no_replace] {
            for (from, to) in [(&inside, &foreign), (&foreign, &inside)] {
                fs::write(from, b"source").unwrap();
                let error = rename(from, to).unwrap_err();
                assert_eq!(error.kind(), ErrorKind::PermissionDenied);
                assert_eq!(fs::read(from).unwrap(), b"source");
                assert!(!to.exists());
                fs::remove_file(from).unwrap();
            }
        }
    }
}

/// An answer about a path is no for one that a worker may not see.
#[test]
fn a_path_outside_the_workspace_is_neither_file_nor_directory() {
    let area = area();
    for (parent, inside) in [
        (area.workspace.path(), true),
        (area.library.path(), false),
        (area.outside.path(), false),
    ] {
        let file = parent.join("file");
        fs::write(&file, b"").unwrap();
        assert_eq!(workspace_contains(&file), inside);
        assert_eq!(workspace_contains(&parent.join("absent")), inside);
        assert_eq!(workspace_file_exists(&file), inside);
        assert_eq!(workspace_directory_exists(parent), inside);
        assert!(!workspace_file_exists(parent));
        assert!(!workspace_directory_exists(&file));
        assert!(!workspace_file_exists(&parent.join("absent")));
    }
}

/// A missing file is absent wherever it might be, and on Unix a path through a
/// file is an error, not an absence.
#[test]
fn a_missing_path_below_a_grant_is_absent() {
    let area = area();
    let absent = area.workspace.path().join("absent/below/file");
    assert!(!read_path_exists(&absent).unwrap());
    assert!(!workspace_path_exists(&absent).unwrap());
    validate_workspace_target(&absent).unwrap();
    assert!(!read_path_exists(&area.library.path().join("absent")).unwrap());
    for operation in [
        open_read,
        open_read_no_follow,
        open_canonical_read,
        open_workspace_read,
        open_workspace_directory,
        open_write,
        create_new,
    ] {
        let error = operation(&absent).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
    #[cfg(unix)]
    {
        let file = area.workspace.path().join("file");
        fs::write(&file, b"").unwrap();
        assert!(read_path_exists(&file.join("below")).is_err());
        assert!(workspace_path_exists(&file.join("below/file")).is_err());
    }
}

/// The root is a directory like those below it, but its own name belongs to
/// the directory around it, which isn't granted.
#[test]
fn the_root_can_be_listed_and_not_changed() {
    let area = area();
    let root = &roots().workspace;
    let entries = read_directory(root).unwrap();
    let name = area.workspace.path().file_name().unwrap();
    assert!(entries.iter().any(|entry| entry.name == name));
    assert!(read_directory(&roots().library).is_ok());
    assert!(workspace_metadata(root).unwrap().is_dir());
    assert!(open_workspace_directory(root).unwrap().metadata().is_ok());
    assert!(workspace_path_exists(root).unwrap());
    create_directories(root).unwrap();
    for operation in [
        create_directory,
        remove_file,
        remove_directory,
        remove_directory_tree,
        |path: &Path| publish_workspace_file(path, b""),
        |path: &Path| rename_workspace_file(path, path),
        |path: &Path| open_write(path).map(drop),
        |path: &Path| open_read(path).map(drop),
    ] {
        let error = operation(root).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
    assert!(area.workspace.path().is_dir());
}

/// The classpath lies in the libraries. What the index doesn't read there may
/// be a link, which is passed over.
#[test]
fn a_classpath_entry_is_hashed_through_the_grants() {
    let area = area();
    for parent in [area.library.path(), area.workspace.path()] {
        let archive = parent.join("lib.jar");
        fs::write(&archive, b"an archive").unwrap();
        assert_eq!(
            hash_authorized_classpath_entry_cached(&archive).unwrap(),
            ContentHash::of_bytes(b"an archive")
        );
        let classes = parent.join("classes");
        fs::create_dir_all(classes.join("a")).unwrap();
        fs::write(classes.join("a/A.class"), b"1").unwrap();
        crate::link_directory(area.outside.path(), &classes.join("link"));
        assert_eq!(
            hash_authorized_classpath_entry_cached(&classes).unwrap(),
            vlie_runtime::hash_classpath_entry_cached(&classes).unwrap()
        );
        let missing = hash_authorized_classpath_entry_cached(&parent.join("absent"));
        assert_eq!(missing.unwrap_err().kind(), ErrorKind::NotFound);
    }
    fs::write(area.outside.path().join("A.class"), b"1").unwrap();
    for path in [
        area.outside.path().to_path_buf(),
        area.outside.path().join("A.class"),
    ] {
        let error = hash_authorized_classpath_entry_cached(&path).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }
}

#[test]
fn the_version_of_a_jdk_is_read_where_it_is_granted() {
    let area = area();
    for (home, version) in [(area.library.path(), Some(25)), (area.outside.path(), None)] {
        fs::write(home.join("release"), "JAVA_VERSION=\"25\"\n").unwrap();
        assert_eq!(jdk_feature_version(home), version);
    }
}

/// A worker that got its scope keeps it: a second one is refused and changes
/// nothing.
#[test]
fn a_scope_is_installed_once() {
    let area = area();
    let outside = area.outside.path().canonicalize().unwrap();
    assert!(install(outside.clone(), vec![outside.clone()]).is_err());
    assert!(!workspace_contains(&outside));
    assert!(workspace_contains(area.workspace.path()));
}

/// Runs the rest of a test in a process that has no scope yet.
fn in_new_process(test: &str) -> bool {
    if is_child() {
        assert!(!is_confined());
        return true;
    }
    run_again(test, |_| {});
    false
}

/// A root that isn't what the daemon validated leaves the process without a
/// scope, and the worker reports that.
#[test]
fn a_scope_needs_directories_without_links() {
    if !in_new_process("grants::a_scope_needs_directories_without_links") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(base.join("file"), b"").unwrap();
    crate::link_directory(&root, &base.join("link"));
    let mut above = root.clone().into_os_string();
    above.push(format!("{0}..{0}root", std::path::MAIN_SEPARATOR));
    for bad in [
        PathBuf::from("relative"),
        PathBuf::new(),
        base.join("absent"),
        base.join("file"),
        base.join("link"),
        above.into(),
    ] {
        for (root, libraries) in [(&bad, vec![]), (&root, vec![root.clone(), bad.clone()])] {
            assert!(install(root.clone(), libraries).is_err(), "{bad:?}");
            assert!(!is_confined(), "{bad:?}");
        }
    }
    install(root, vec![]).unwrap();
    assert!(is_confined());
}

/// A grant is the directory that was validated, not its name: whoever takes
/// the name later gains nothing.
#[cfg(unix)]
#[test]
fn a_grant_follows_its_directory_and_not_its_name() {
    use std::io::Read as _;

    if !in_new_process("grants::a_grant_follows_its_directory_and_not_its_name") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = base.join("root");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file"), b"granted").unwrap();
    install(root.clone(), vec![]).unwrap();
    fs::rename(&root, base.join("moved")).unwrap();
    fs::create_dir(&root).unwrap();
    fs::write(root.join("file"), b"planted").unwrap();

    let mut text = String::new();
    open_read(&root.join("file"))
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "granted");
    create_new(&root.join("new")).unwrap();
    assert_eq!(listed(&base.join("moved")), ["file", "new"]);
    assert_eq!(listed(&root), ["file"]);
}

/// A relative path is one below the working directory, which is granted or not
/// like any other.
#[cfg(unix)]
#[test]
fn a_relative_path_starts_at_the_working_directory() {
    if is_child() {
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        install(here.join("root"), vec![]).unwrap();
        assert!(read_path_exists(Path::new("root/file")).unwrap());
        let error = read_path_exists(Path::new("file")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("root")).unwrap();
    for file in ["file", "root/file"] {
        fs::write(temp.path().join(file), b"").unwrap();
    }
    run_again(
        "grants::a_relative_path_starts_at_the_working_directory",
        |command| {
            command.current_dir(temp.path());
        },
    );
}
