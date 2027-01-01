// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{self, Seek, SeekFrom, Write};
use std::sync::Barrier;
use vlie_runtime::fs::write_atomic;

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
