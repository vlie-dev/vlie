// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Barrier;

use vlie_runtime::fs::write_atomic;
use vlie_runtime_tests::{is_child, run_again};

#[test]
fn atomic_replaces_the_whole_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("record");
    write_atomic(&path, |file| file.write_all(b"old longer record")).unwrap();
    write_atomic(&path, |file| {
        file.write_all(b"nXw")?;
        assert_eq!(file.buffer(), b"nXw");
        file.seek(SeekFrom::Start(1))?;
        file.write_all(b"e")
    })
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new");
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn atomic_writer_failure_preserves_the_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("record");
    fs::write(&path, b"old").unwrap();
    let result = write_atomic(&path, |file| {
        file.write_all(b"partial")?;
        file.flush()?;
        Err::<(), _>(io::Error::other("writer failed"))
    });
    assert_eq!(result.unwrap_err().to_string(), "writer failed");
    assert_eq!(fs::read(&path).unwrap(), b"old");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn atomic_rename_failure_removes_the_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("directory");
    fs::create_dir(&path).unwrap();
    assert!(write_atomic(&path, |file| file.write_all(b"new")).is_err());
    assert!(path.is_dir());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn atomic_concurrent_writers_publish_whole_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("record");
    let barrier = Barrier::new(2);
    std::thread::scope(|scope| {
        for byte in *b"ab" {
            let barrier = &barrier;
            let path = &path;
            scope.spawn(move || {
                write_atomic(path, |file| {
                    file.write_all(&[byte; 4096])?;
                    barrier.wait();
                    file.write_all(&[byte; 4096])
                })
                .unwrap();
            });
        }
    });
    let bytes = fs::read(&path).unwrap();
    assert!(bytes == vec![b'a'; 8192] || bytes == vec![b'b'; 8192]);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// Whatever the writer had written, a published file was never seen in part.
#[test]
fn a_new_file_appears_when_it_is_complete() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("record");
    write_atomic(&path, |file| {
        file.write_all(b"first ")?;
        file.flush()?;
        assert!(!path.exists());
        file.write_all(b"second")
    })
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"first second");
}

#[test]
fn a_path_without_a_parent_is_refused_before_anything_is_written() {
    for path in ["", "/"] {
        let result = write_atomic(Path::new(path), |_| -> io::Result<()> {
            panic!("the writer must not run")
        });
        assert!(result.is_err(), "{path:?}");
    }
}

#[test]
fn a_bare_file_name_is_written_in_the_working_directory() {
    if is_child() {
        write_atomic(Path::new("record"), |file| file.write_all(b"here")).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    run_again(
        "atomic_files::a_bare_file_name_is_written_in_the_working_directory",
        |command| {
            command.current_dir(dir.path());
        },
    );
    assert_eq!(fs::read(dir.path().join("record")).unwrap(), b"here");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// The name of a temporary file of this process. The sequence starts at zero,
/// so a test that counts on a name runs in a process of its own.
fn temporary(sequence: u32) -> String {
    format!(".vlie-atomic.{}.{sequence}.tmp", std::process::id())
}

/// A process that had the same number and was killed can leave its temporary
/// file behind. It is no file of this write.
#[test]
fn a_leftover_temporary_file_is_neither_used_nor_removed() {
    if !is_child() {
        run_again(
            "atomic_files::a_leftover_temporary_file_is_neither_used_nor_removed",
            |_| {},
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let left = [0, 1, 3].map(|sequence| dir.path().join(temporary(sequence)));
    for path in &left {
        fs::write(path, b"left").unwrap();
    }
    let path = dir.path().join("record");
    for content in [b"first", b"again"] {
        write_atomic(&path, |file| file.write_all(content)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), content);
    }
    for path in &left {
        assert_eq!(fs::read(path).unwrap(), b"left");
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 4);
}

/// A target can have the name that the next temporary file would get. It still
/// appears only when it is complete.
#[test]
fn a_target_named_like_a_temporary_file_is_published_whole() {
    if !is_child() {
        run_again(
            "atomic_files::a_target_named_like_a_temporary_file_is_published_whole",
            |_| {},
        );
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for next in [0, 2, 4] {
        let path = dir.path().join(temporary(next));
        write_atomic(&path, |file| {
            assert!(!path.exists());
            assert!(dir.path().join(temporary(next + 1)).exists());
            file.write_all(b"new")
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn a_parent_that_cannot_be_created_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, b"keep").unwrap();
    assert!(write_atomic(&file.join("record"), |file| file.write_all(b"new")).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"keep");
}

/// The write needs the right to create a file in the directory. It has no use
/// for the right to list it, without which the directory can't be flushed.
#[cfg(unix)]
#[test]
fn a_directory_without_a_right_is_written_when_the_right_is_not_needed() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("record");
    let write = |mode, content: &[u8]| {
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
        let result = write_atomic(&path, |file| file.write_all(content));
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        result
    };
    write(0o300, b"unlisted").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"unlisted");
    let error = write(0o500, b"refused").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(fs::read(&path).unwrap(), b"unlisted");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
mod failing_disk {
    use std::fs::File;

    use super::*;
    use vlie_runtime_tests::faults::{Fault, failing, inject};

    /// The disk can fill up, or fail, after the writer has returned. The old
    /// file stays then, and nothing else.
    #[test]
    fn a_failure_before_publication_preserves_the_old_file() {
        for (call, error) in [
            (libc::SYS_write, libc::ENOSPC),
            (libc::SYS_fsync, libc::EIO),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("record");
            fs::write(&path, b"old").unwrap();
            let result = failing(&[Fault::new(call, error)], || {
                write_atomic(&path, |file| file.write_all(b"new"))
            });
            assert_eq!(result.unwrap_err().raw_os_error(), Some(error));
            assert_eq!(fs::read(&path).unwrap(), b"old");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    /// Writes `path` where the directory, and only it, can't be synchronized.
    /// The directory is opened when the new file is closed, and gets the lowest
    /// free number, which is the one given back here. The file has a higher
    /// one. That holds while no other thread opens a file.
    fn write_with_failing_directory_sync(path: &Path, error: i32) -> io::Result<()> {
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| {
                let free = File::open("/dev/null").unwrap();
                let number = std::os::fd::AsRawFd::as_raw_fd(&free);
                inject(&[Fault::new(libc::SYS_fsync, error).when(0, number.unsigned_abs())]);
                write_atomic(path, |file| {
                    drop(free);
                    file.write_all(b"new")
                })
            });
            writer.join().unwrap()
        })
    }

    /// A filesystem that has no such operation is as durable as it can be. Any
    /// other error says that the new name may not survive a crash.
    #[test]
    fn only_an_unsupported_directory_sync_is_ignored() {
        if !is_child() {
            run_again(
                "atomic_files::failing_disk::only_an_unsupported_directory_sync_is_ignored",
                |_| {},
            );
            return;
        }
        for (error, ignored) in [
            (libc::EINVAL, true),
            (libc::ENOTSUP, true),
            (libc::EIO, false),
            (libc::EACCES, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("record");
            fs::write(&path, b"old").unwrap();
            let result = write_with_failing_directory_sync(&path, error);
            assert_eq!(result.is_ok(), ignored, "{error}: {result:?}");
            if let Err(reported) = result {
                assert_eq!(reported.raw_os_error(), Some(error));
            }
            assert_eq!(fs::read(&path).unwrap(), b"new", "already published");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        }
    }

    /// Too many open files are no lack of support.
    #[test]
    fn a_directory_that_cannot_be_opened_is_reported_after_publication() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record");
        let read_only = (libc::O_RDONLY | libc::O_CLOEXEC).unsigned_abs();
        let result = failing(
            &[Fault::new(libc::SYS_openat, libc::EMFILE).when(2, read_only)],
            || write_atomic(&path, |file| file.write_all(b"new")),
        );
        assert_eq!(result.unwrap_err().raw_os_error(), Some(libc::EMFILE));
        assert_eq!(fs::read(&path).unwrap(), b"new");
    }
}
