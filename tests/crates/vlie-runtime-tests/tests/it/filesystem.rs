// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a process without a filesystem scope may do: a command that a user
//! runs by hand reads and writes wherever the user can.

use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::Path;

use vlie_runtime::filesystem::*;

fn read(mut file: fs::File) -> String {
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    text
}

/// The names in a directory with their kinds, in the order of the names.
fn listed(path: &Path) -> Vec<(String, EntryKind)> {
    let mut entries: Vec<_> = read_directory(path)
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name.into_string().unwrap(), entry.kind))
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

#[test]
fn every_reader_opens_a_regular_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap().join("source");
    fs::write(&path, b"text").unwrap();
    for open in [
        open_read,
        open_read_no_follow,
        open_workspace_read,
        open_canonical_read,
    ] {
        assert_eq!(read(open(&path).unwrap()), "text");
        assert!(open(path.parent().unwrap()).is_err(), "a directory");
        let missing = open(&path.with_file_name("absent")).unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
    }
}

/// An editor's configuration is often a link into a directory of its own. Only
/// the readers that say so refuse one.
#[cfg(unix)]
#[test]
fn a_link_is_followed_unless_the_reader_refuses_links() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::write(root.join("target"), b"text").unwrap();
    let link = root.join("link");
    std::os::unix::fs::symlink("target", &link).unwrap();
    assert_eq!(read(open_read(&link).unwrap()), "text");
    assert_eq!(read(open_workspace_read(&link).unwrap()), "text");
    for open in [
        open_read_no_follow,
        open_canonical_read,
        open_canonical_write,
    ] {
        assert!(open(&link).is_err());
    }
    fs::create_dir(root.join("real")).unwrap();
    fs::write(root.join("real/file"), b"inner").unwrap();
    std::os::unix::fs::symlink("real", root.join("linked")).unwrap();
    let below = root.join("linked/file");
    assert_eq!(read(open_read_no_follow(&below).unwrap()), "inner");
    let refused = open_canonical_read(&below).unwrap_err();
    assert_eq!(
        refused.kind(),
        ErrorKind::PermissionDenied,
        "a linked parent"
    );
}

/// Neither a FIFO nor a device is a file to read, and looking at one waits for
/// nobody.
#[cfg(unix)]
#[test]
fn special_files_are_refused_without_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().canonicalize().unwrap().join("fifo");
    vlie_runtime_tests::fifo(&fifo).unwrap();
    for path in [&*fifo, Path::new("/dev/null")] {
        for open in [
            open_read,
            open_read_no_follow,
            open_workspace_read,
            open_canonical_read,
            open_write,
        ] {
            assert_eq!(open(path).unwrap_err().kind(), ErrorKind::InvalidInput);
        }
        assert!(read_metadata(path).is_err());
        assert!(!workspace_file_exists(path));
        assert!(!workspace_directory_exists(path));
    }
    assert!(workspace_path_exists(&fifo).unwrap(), "something is there");
}

#[test]
fn a_canonical_path_is_absolute_and_names_a_file() {
    for path in ["relative", "sub/relative", "", "/"] {
        for open in [open_canonical_read, open_canonical_write] {
            let error = open(Path::new(path)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidInput, "{path:?}");
        }
    }
}

/// Opening for writing neither empties a file nor needs one.
#[test]
fn a_writer_creates_a_file_and_keeps_an_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, open) in [
        ("plain", open_write as fn(&Path) -> _),
        ("canonical", open_canonical_write),
    ] {
        let path = root.join(name);
        open(&path).unwrap().write_all(b"long text").unwrap();
        let mut file = open(&path).unwrap();
        file.write_all(b"LONG").unwrap();
        assert_eq!(read(file), " text", "readable through the same handle");
        assert_eq!(fs::read(&path).unwrap(), b"LONG text");
        assert!(open(&root).is_err(), "a directory");
        let missing = open(&root.join("absent/file")).unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
    }
}

#[test]
fn a_new_file_takes_no_name_that_is_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new");
    create_new(&path).unwrap().write_all(b"first").unwrap();
    for taken in [&*path, dir.path()] {
        let error = create_new(taken).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    }
    assert_eq!(fs::read(&path).unwrap(), b"first");
}

/// A kind is that of the entry itself: a link is neither the file nor the
/// directory it leads to.
#[test]
fn a_listing_names_each_entry_with_its_own_kind() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("file"), b"").unwrap();
    fs::create_dir(root.join("directory")).unwrap();
    let mut expected = vec![
        ("directory".to_owned(), EntryKind::Directory),
        ("file".to_owned(), EntryKind::File),
    ];
    #[cfg(unix)]
    for (link, target) in [("x", "file"), ("y", "directory"), ("z", "absent")] {
        std::os::unix::fs::symlink(target, root.join(link)).unwrap();
        expected.push((link.to_owned(), EntryKind::Other));
    }
    assert_eq!(listed(root), expected);
    expected.clear();
    assert_eq!(listed(&root.join("directory")), expected);
    assert!(read_directory(&root.join("file")).is_err());
    let missing = read_directory(&root.join("absent")).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn a_directory_is_opened_to_flush_it() {
    let dir = tempfile::tempdir().unwrap();
    let directory = open_workspace_directory(dir.path()).unwrap();
    assert!(directory.metadata().unwrap().is_dir());
    directory.sync_all().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    assert!(open_workspace_directory(&file).is_err());
}

#[test]
fn metadata_describe_a_file_or_a_directory() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, b"text").unwrap();
    for metadata in [read_metadata, workspace_metadata] {
        assert_eq!(metadata(&file).unwrap().len(), 4);
        assert!(metadata(dir.path()).unwrap().is_dir());
        let missing = metadata(&dir.path().join("absent")).unwrap_err();
        assert_eq!(missing.kind(), ErrorKind::NotFound);
    }
}

/// What each question about a path answers.
#[derive(Debug, PartialEq, Eq)]
struct Presence {
    read: bool,
    workspace: bool,
    file: bool,
    directory: bool,
}

fn presence(path: &Path) -> Presence {
    Presence {
        read: read_path_exists(path).unwrap(),
        workspace: workspace_path_exists(path).unwrap(),
        file: workspace_file_exists(path),
        directory: workspace_directory_exists(path),
    }
}

#[test]
fn a_path_is_a_file_a_directory_or_absent() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    let answers = |present, file, directory| Presence {
        read: present,
        workspace: present,
        file,
        directory,
    };
    assert_eq!(presence(&file), answers(true, true, false));
    assert_eq!(presence(dir.path()), answers(true, false, true));
    let absent = dir.path().join("absent/below");
    assert_eq!(presence(&absent), answers(false, false, false));
    // A new file can't take the name of a link that leads nowhere.
    #[cfg(unix)]
    {
        let broken = dir.path().join("broken");
        std::os::unix::fs::symlink("absent", &broken).unwrap();
        let mut nowhere = answers(false, false, false);
        nowhere.workspace = true;
        assert_eq!(presence(&broken), nowhere);
    }
}

/// A path through a file can't be answered with a plain no.
#[cfg(unix)]
#[test]
fn a_path_below_a_file_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, b"").unwrap();
    let below = file.join("below");
    for exists in [read_path_exists, workspace_path_exists] {
        assert_eq!(exists(&below).unwrap_err().kind(), ErrorKind::NotADirectory);
    }
}

/// Without a scope every path counts as the workspace's, so an upward search
/// goes on to the root of the filesystem.
#[test]
fn a_standalone_process_has_no_bounds() {
    assert!(!is_confined());
    for path in ["/", "/etc", "relative", "../above", "/absent/../x"] {
        assert!(workspace_contains(Path::new(path)));
        validate_workspace_target(Path::new(path)).unwrap();
    }
}

#[test]
fn directories_are_created_one_by_one_or_together() {
    let dir = tempfile::tempdir().unwrap();
    let one = dir.path().join("one");
    create_directory(&one).unwrap();
    let again = create_directory(&one).unwrap_err();
    assert_eq!(again.kind(), ErrorKind::AlreadyExists);
    let deep = dir.path().join("two/three/four");
    assert_eq!(
        create_directory(&deep).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    create_directories(&deep).unwrap();
    create_directories(&deep).unwrap();
    assert!(deep.is_dir());
}

#[test]
fn removals_take_what_they_name() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("tree/sub")).unwrap();
    fs::write(root.join("tree/sub/file"), b"").unwrap();
    fs::write(root.join("file"), b"").unwrap();
    fs::create_dir(root.join("empty")).unwrap();

    assert!(remove_file(&root.join("empty")).is_err());
    assert!(remove_directory(&root.join("file")).is_err());
    assert!(remove_directory(&root.join("tree")).is_err(), "not empty");
    assert_eq!(listed(root).len(), 3);
    remove_file(&root.join("file")).unwrap();
    remove_directory(&root.join("empty")).unwrap();
    remove_directory_tree(&root.join("tree")).unwrap();
    assert!(listed(root).is_empty());
    for remove in [remove_file, remove_directory, remove_directory_tree] {
        let error = remove(&root.join("absent")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
}

#[test]
fn a_replacing_rename_takes_the_place_of_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("from"), dir.path().join("to"));
    for content in ["first", "second"] {
        fs::write(&from, content).unwrap();
        rename_workspace_file(&from, &to).unwrap();
        assert!(!from.exists());
        assert_eq!(fs::read_to_string(&to).unwrap(), content);
    }
    let missing = rename_workspace_file(&from, &to).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert_eq!(fs::read(&to).unwrap(), b"second");
}

/// Everything that can hold the new name stops the move, and both sides stay
/// as they were.
#[test]
fn a_move_refuses_a_name_that_is_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let from = root.join("from");
    fs::write(&from, b"source").unwrap();
    fs::write(root.join("file"), b"keep").unwrap();
    fs::create_dir(root.join("directory")).unwrap();
    let mut names = vec!["file", "directory"];
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("absent", root.join("broken")).unwrap();
        names.extend(["broken", "from"]);
    }
    for name in names {
        let error = rename_workspace_file_no_replace(&from, &root.join(name)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists, "{name}");
        assert_eq!(fs::read(&from).unwrap(), b"source");
    }
    assert_eq!(fs::read(root.join("file")).unwrap(), b"keep");
    rename_workspace_file_no_replace(&from, &root.join("free")).unwrap();
    assert!(!from.exists());
    assert_eq!(fs::read(root.join("free")).unwrap(), b"source");
    let missing = rename_workspace_file_no_replace(&from, &root.join("other")).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
}

/// The link itself is moved, because it is the file that the name holds.
#[cfg(unix)]
#[test]
fn a_moved_link_stays_a_link() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("target"), b"text").unwrap();
    std::os::unix::fs::symlink("target", root.join("link")).unwrap();
    rename_workspace_file_no_replace(&root.join("link"), &root.join("moved")).unwrap();
    assert_eq!(
        fs::read_link(root.join("moved")).unwrap(),
        Path::new("target")
    );
    assert!(root.join("link").symlink_metadata().is_err());
    assert_eq!(fs::read(root.join("target")).unwrap(), b"text");
}

#[cfg(unix)]
#[test]
fn a_directory_is_no_source_of_a_file_move() {
    let dir = tempfile::tempdir().unwrap();
    let (from, to) = (dir.path().join("from"), dir.path().join("to"));
    fs::create_dir(&from).unwrap();
    assert!(rename_workspace_file_no_replace(&from, &to).is_err());
    assert!(from.is_dir());
    assert!(!to.exists());
}

/// Two moves can find the name free at the same time. One of them gets it, and
/// the file of the other stays where it was.
#[test]
fn of_two_moves_to_one_name_one_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for round in 0..50 {
        let to = root.join(format!("to-{round}"));
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            ["a", "b"]
                .map(|name| {
                    let (to, barrier, from) = (&to, &barrier, root.join(name));
                    fs::write(&from, name).unwrap();
                    scope.spawn(move || {
                        barrier.wait();
                        rename_workspace_file_no_replace(&from, to)
                    })
                })
                .map(|moved| moved.join().unwrap())
        });
        let (winner, loser) = if results[0].is_ok() {
            ("a", "b")
        } else {
            ("b", "a")
        };
        assert_eq!(fs::read_to_string(&to).unwrap(), winner);
        assert_eq!(fs::read_to_string(root.join(loser)).unwrap(), loser);
        assert!(!root.join(winner).exists());
        let error = results.into_iter().find_map(Result::err).unwrap();
        assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_refused_step_leaves_the_files_of_a_standalone_process() {
    use crate::disk_errors::*;

    for check in [
        check_exclusive_rename,
        check_refused_move,
        check_undone_move,
        check_failed_publication,
    ] {
        let dir = tempfile::tempdir().unwrap();
        check(dir.path());
        assert!(names(dir.path()).is_empty());
    }
}
