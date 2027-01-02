// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Names that lead elsewhere. A confined worker follows none of them, at any
//! place in a path and whenever they appear.
#![cfg(unix)]

use std::fs;
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use vlie_runtime::filesystem::*;
use vlie_runtime_tests::fifo;

use crate::{area, listed, until_won};

type Operation = (&'static str, fn(&Path) -> io::Result<()>);

/// Every operation that opens what its path names.
const OPENS: [Operation; 10] = [
    ("open_read", |path| open_read(path).map(drop)),
    ("open_read_no_follow", |path| {
        open_read_no_follow(path).map(drop)
    }),
    ("open_canonical_read", |path| {
        open_canonical_read(path).map(drop)
    }),
    ("open_workspace_read", |path| {
        open_workspace_read(path).map(drop)
    }),
    ("open_write", |path| open_write(path)?.write_all(b"x")),
    ("open_canonical_write", |path| {
        open_canonical_write(path)?.write_all(b"x")
    }),
    ("read_metadata", |path| read_metadata(path).map(drop)),
    ("read_path_exists", |path| read_path_exists(path).map(drop)),
    ("validate_workspace_target", validate_workspace_target),
    ("publish_workspace_file", |path| {
        publish_workspace_file(path, b"x")
    }),
];

/// The link is refused also where it leads to a file that is granted, because
/// it can lead elsewhere a moment later.
#[test]
fn a_link_is_refused_at_the_end_of_a_path_and_within() {
    let area = area();
    let (workspace, outside) = (area.workspace.path(), area.outside.path());
    for target in [workspace.join("real"), outside.join("real")] {
        fs::create_dir(&target).unwrap();
        fs::write(target.join("file"), b"keep").unwrap();
        let (file, directory) = (workspace.join("file"), workspace.join("directory"));
        symlink(target.join("file"), &file).unwrap();
        symlink(&target, &directory).unwrap();
        for (name, open) in OPENS {
            for path in [&file, &directory.join("file")] {
                let error = open(path).expect_err(name);
                assert_eq!(error.kind(), ErrorKind::PermissionDenied, "{name}");
            }
        }
        for open in [open_workspace_directory, create_new] {
            let error = open(&directory).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::PermissionDenied);
        }
        for path in [&directory, &directory.join("new")] {
            assert!(create_directories(path).is_err());
            assert!(create_directory(path).is_err());
        }
        assert!(read_directory(&directory).is_err());
        assert!(remove_directory_tree(&directory).is_err());
        assert!(remove_file(&directory.join("file")).is_err());
        assert!(!workspace_file_exists(&file));
        assert!(!workspace_directory_exists(&directory));
        assert!(workspace_contains(&file), "its spelling is inside");
        assert_eq!(fs::read(target.join("file")).unwrap(), b"keep");
        assert_eq!(listed(&target), ["file"]);
        fs::remove_file(file).unwrap();
        fs::remove_file(directory).unwrap();
    }
}

/// A new file can't be created through a link that leads nowhere yet.
#[test]
fn a_link_that_leads_nowhere_creates_nothing() {
    let area = area();
    let link = area.workspace.path().join("link");
    symlink(area.outside.path().join("new"), &link).unwrap();
    for open in [create_new, open_write, open_canonical_write] {
        let error = open(&link).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }
    assert!(listed(area.outside.path()).is_empty());
}

/// Renames move regular files only. A link is no source, and not overwritten.
#[test]
fn a_rename_refuses_everything_but_files() {
    let area = area();
    let root = area.workspace.path();
    fs::write(root.join("file"), b"file").unwrap();
    fs::create_dir(root.join("directory")).unwrap();
    symlink("file", root.join("link")).unwrap();
    fifo(&root.join("fifo")).unwrap();
    let before = listed(root);
    for (name, kind) in [
        ("directory", ErrorKind::InvalidInput),
        ("link", ErrorKind::PermissionDenied),
        ("fifo", ErrorKind::InvalidInput),
    ] {
        let (file, other) = (root.join("file"), root.join(name));
        for rename in [rename_workspace_file, rename_workspace_file_no_replace] {
            let error = rename(&other, &root.join("new")).unwrap_err();
            assert_eq!(error.kind(), kind, "{name}");
        }
        let replaced = rename_workspace_file(&file, &other).unwrap_err();
        assert_eq!(replaced.kind(), kind, "{name}");
        let taken = rename_workspace_file_no_replace(&file, &other).unwrap_err();
        assert_eq!(taken.kind(), ErrorKind::AlreadyExists, "{name}");
        assert_eq!(listed(root), before);
    }
}

/// A name that changes after the worker looked at it is judged again by what
/// was opened. The failing look stands for the moment before the change.
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_changes_after_the_look_is_refused() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let area = area();
    let root = area.workspace.path();
    fs::write(area.outside.path().join("file"), b"keep").unwrap();
    symlink(area.outside.path().join("file"), root.join("link")).unwrap();
    symlink(area.outside.path(), root.join("directory")).unwrap();
    fifo(&root.join("fifo")).unwrap();
    fs::write(root.join("file"), b"inside").unwrap();
    let unseen = [Fault::new(libc::SYS_newfstatat, libc::ENOENT)];
    failing(&unseen, || {
        for (name, open) in OPENS {
            for path in ["link", "directory/file", "fifo"] {
                // A missing file is no reason to refuse its name, and no
                // content was given for it.
                let result = open(&root.join(path));
                assert!(result.is_err(), "{name} {path}");
            }
        }
        for (path, kind) in [
            ("link", ErrorKind::PermissionDenied),
            ("fifo", ErrorKind::InvalidInput),
        ] {
            for open in [open_read, open_write] {
                assert_eq!(open(&root.join(path)).unwrap_err().kind(), kind);
            }
        }
        assert!(create_new(&root.join("directory/new")).is_err());
        let mut text = String::new();
        open_read(&root.join("file"))
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert_eq!(text, "inside", "a file that is there after all");
    });
    assert_eq!(listed(area.outside.path()), ["file"]);
    let kept = fs::read(area.outside.path().join("file")).unwrap();
    assert_eq!(kept, b"keep");
}

/// A look that fails for another reason than a missing file is an error.
#[cfg(target_os = "linux")]
#[test]
fn a_failed_look_is_reported() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let area = area();
    let file = area.workspace.path().join("file");
    fs::write(&file, b"").unwrap();
    failing(&[Fault::new(libc::SYS_newfstatat, libc::EIO)], || {
        for (name, open) in OPENS {
            let error = open(&file).expect_err(name);
            assert_eq!(error.raw_os_error(), Some(libc::EIO), "{name}");
        }
    });
}

/// Another process replaces a directory with a link and back while files below
/// it are opened. Whatever is opened is the file inside.
#[test]
fn a_directory_swapped_for_a_link_never_leads_outside() {
    let area = area();
    let root = area.workspace.path();
    let (parent, aside, link) = (root.join("sub"), root.join("aside"), root.join("link"));
    fs::create_dir(&parent).unwrap();
    fs::write(parent.join("file"), b"inside").unwrap();
    fs::write(area.outside.path().join("file"), b"outside").unwrap();
    symlink(area.outside.path(), &link).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                fs::rename(&parent, &aside).unwrap();
                fs::rename(&link, &parent).unwrap();
                fs::rename(&parent, &link).unwrap();
                fs::rename(&aside, &parent).unwrap();
            }
        });
        let (mut opened, mut refused) = (0, 0);
        until_won(|| {
            match open_read(&parent.join("file")) {
                Ok(mut file) => {
                    let mut text = String::new();
                    file.read_to_string(&mut text).unwrap();
                    assert_eq!(text, "inside");
                    opened += 1;
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => refused += 1,
            }
            let _ = create_new(&parent.join("new"));
            opened > 20 && refused > 20
        });
        done.store(true, Ordering::Relaxed);
    });
    assert_eq!(listed(area.outside.path()), ["file"]);
}
