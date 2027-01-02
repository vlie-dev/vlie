// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File};
use std::io::ErrorKind;
#[cfg(unix)]
use std::io::{Seek as _, Write as _};
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::time::{Duration, Instant, SystemTime};

use vlie_core::ContentHash;
#[cfg(unix)]
use vlie_core::FileStamp;
use vlie_runtime::cancellation::{is_checkpoint, scoped};
use vlie_runtime::{
    class_directory_snapshot, hash_authorized_classpath_entry_cached, hash_classpath_entry_cached,
    hash_file, hash_open_archive_cached,
};

fn archive(entries: &[u8], directory: &[u8], comment: &[u8]) -> Vec<u8> {
    let mut bytes = entries.to_vec();
    bytes.extend(directory);
    bytes.extend(b"PK\x05\x06\0\0\0\0\x01\0\x01\0");
    bytes.extend((directory.len() as u32).to_le_bytes());
    bytes.extend((entries.len() as u32).to_le_bytes());
    bytes.extend((comment.len() as u16).to_le_bytes());
    bytes.extend(comment);
    bytes
}

fn archive_hash(bytes: &[u8]) -> ContentHash {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.jar");
    std::fs::write(&path, bytes).unwrap();
    hash_classpath_entry_cached(&path).unwrap()
}

#[test]
fn cached_open_archive_hash_belongs_to_the_open_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.jar");
    std::fs::write(&path, b"original").unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let original = hash_open_archive_cached(&mut file).unwrap();
    std::fs::rename(&path, dir.path().join("old.jar")).unwrap();
    std::fs::write(&path, b"replacement").unwrap();
    assert_eq!(hash_open_archive_cached(&mut file).unwrap(), original);
    assert_ne!(hash_classpath_entry_cached(&path).unwrap(), original);
}

#[test]
fn an_archive_hashes_its_central_directory() {
    let directory = b"PK\x01\x02 entry a crc 1 PK\x01\x02 entry b crc 2";
    let hash = archive_hash(&archive(b"local data", directory, b""));
    assert_eq!(hash, ContentHash::of_bytes(directory));
    assert_eq!(hash, archive_hash(&archive(b"other local", directory, b"")));
    assert_eq!(
        hash,
        archive_hash(&archive(b"local data", directory, b"a comment"))
    );
    assert_ne!(
        hash,
        archive_hash(&archive(b"local data", b"PK\x01\x02 entry a crc 9", b""))
    );
}

#[test]
fn other_files_hash_as_a_whole() {
    for bytes in [b"jimage bytes".to_vec(), b"x".to_vec(), Vec::new()] {
        assert_eq!(archive_hash(&bytes), ContentHash::of_bytes(&bytes));
    }
    let mut zip64 = archive(b"local", b"directory", b"");
    let size_at = zip64.len() - 10;
    zip64[size_at..size_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(archive_hash(&zip64), ContentHash::of_bytes(&zip64));
}

/// A file of this crate that last changed long enough ago for its stamp to
/// tell its content, as an archive in a dependency cache did. A file that was
/// edited just now gets there in a moment.
#[cfg(unix)]
fn settled(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(name);
    let stamp = FileStamp::of(&path.metadata().unwrap()).unwrap();
    while !stamp.settled_before(SystemTime::now()) {
        std::thread::sleep(Duration::from_millis(10));
    }
    path
}

/// The digest of a settled archive is computed once: the next reader gets it
/// without a read, which the untouched position of its file shows.
#[cfg(unix)]
#[test]
fn settled_archive_digest_is_shared_by_the_scan_and_open_readers() {
    let path = settled("Cargo.toml");
    let content = ContentHash::of_bytes(&fs::read(&path).unwrap());
    assert_eq!(hash_classpath_entry_cached(&path).unwrap(), content);
    let mut open = File::open(&path).unwrap();
    assert_eq!(hash_open_archive_cached(&mut open).unwrap(), content);
    assert_eq!(open.stream_position().unwrap(), 0, "no second read");

    let dir = tempfile::tempdir().unwrap();
    let recent = dir.path().join("recent.jar");
    fs::write(&recent, b"a recent archive").unwrap();
    let recent_hash = hash_classpath_entry_cached(&recent).unwrap();
    let mut open = File::open(&recent).unwrap();
    assert_eq!(hash_open_archive_cached(&mut open).unwrap(), recent_hash);
    assert_ne!(
        open.stream_position().unwrap(),
        0,
        "its stamp tells nothing"
    );
}

/// A scan and an authorized scan share the digest as well, in either order.
#[cfg(target_os = "linux")]
#[test]
fn a_known_digest_needs_no_read_by_any_scan() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let path = settled("src/lib.rs");
    let content = ContentHash::of_bytes(&fs::read(&path).unwrap());
    let mut open = File::open(&path).unwrap();
    assert_eq!(hash_open_archive_cached(&mut open).unwrap(), content);
    let unreadable = [Fault::new(libc::SYS_read, libc::ETIMEDOUT)];
    failing(&unreadable, || {
        assert_eq!(hash_classpath_entry_cached(&path).unwrap(), content);
        assert_eq!(
            hash_authorized_classpath_entry_cached(&path).unwrap(),
            content
        );
        let error = hash_file(&path).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut, "nothing can be read");
    });
}

/// A read that fails is reported as what it is, and isn't remembered: the next
/// caller reads the file.
#[cfg(target_os = "linux")]
#[test]
fn a_failed_read_keeps_its_kind_and_is_not_shared() {
    use vlie_runtime_tests::faults::{Fault, failing};

    let dir = tempfile::tempdir().unwrap();
    let recent = dir.path().join("recent.jar");
    fs::write(&recent, b"a recent archive").unwrap();
    let unreadable = [Fault::new(libc::SYS_read, libc::ETIMEDOUT)];
    for path in [settled("src/faults.rs"), recent] {
        let error = failing(&unreadable, || {
            hash_classpath_entry_cached(&path).unwrap_err()
        });
        assert_eq!(error.kind(), ErrorKind::TimedOut, "{}", path.display());
        assert_eq!(
            hash_classpath_entry_cached(&path).unwrap(),
            ContentHash::of_bytes(&fs::read(&path).unwrap())
        );
    }
}

#[test]
fn a_rewritten_archive_gets_the_digest_of_its_new_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.jar");
    for content in [&b"first"[..], b"other", b"first"] {
        fs::write(&path, content).unwrap();
        for hash in [
            hash_classpath_entry_cached,
            hash_authorized_classpath_entry_cached,
            hash_file,
        ] {
            assert_eq!(hash(&path).unwrap(), ContentHash::of_bytes(content));
        }
    }
}

/// An archive that grows while it is read has no digest: the bytes read belong
/// to neither of its contents.
#[cfg(unix)]
#[test]
fn an_archive_that_changes_while_it_is_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("growing.jar");
    fs::write(&path, vec![1; 1 << 20]).unwrap();
    let mut writer = File::options().append(true).open(&path).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                writer.write_all(b"1").unwrap();
            }
        });
        let started = Instant::now();
        let refused = loop {
            match hash_classpath_entry_cached(&path) {
                Ok(_) if started.elapsed() < Duration::from_secs(20) => {}
                result => break result,
            }
        };
        done.store(true, Ordering::Relaxed);
        assert_eq!(refused.unwrap_err().kind(), ErrorKind::InvalidData);
    });
}

/// Writes each named file below `root` with its content.
fn tree(root: &Path, files: &[(&str, &[u8])]) {
    for (name, content) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

fn directory(files: &[(&str, &[u8])]) -> ContentHash {
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), files);
    hash_classpath_entry_cached(dir.path()).unwrap()
}

/// The snapshot names what the class index reads, and nothing else a compiler
/// leaves in its output directory.
#[test]
fn a_class_directory_lists_its_classes_and_direct_services_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    tree(
        root,
        &[
            ("com/acme/B.class", b"class b"),
            ("com/acme/A.class", b"class a"),
            ("META-INF/services/com.acme.Service", b"com.acme.A"),
            ("META-INF/services/nested/com.acme.Other", b"ignored"),
            ("META-INF/MANIFEST.MF", b"ignored"),
            ("com/acme/A.java", b"ignored"),
            ("com/acme/class", b"ignored"),
            ("Z.class", b"class z"),
        ],
    );
    fs::create_dir(root.join("Empty.class")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("Z.class"), root.join("Link.class")).unwrap();

    let (hash, entries) = class_directory_snapshot(root).unwrap();
    let expected: [(&str, &[u8]); 4] = [
        ("META-INF/services/com.acme.Service", b"com.acme.A"),
        ("Z.class", b"class z"),
        ("com/acme/A.class", b"class a"),
        ("com/acme/B.class", b"class b"),
    ];
    assert_eq!(
        entries,
        expected.map(|(name, content)| (name.to_owned(), ContentHash::of_bytes(content)))
    );
    for hash_entry in [
        hash_classpath_entry_cached,
        hash_authorized_classpath_entry_cached,
    ] {
        assert_eq!(hash_entry(root).unwrap(), hash);
    }
    assert_eq!(hash, directory(&expected), "the other files take no part");
}

#[test]
fn a_class_directory_is_known_by_its_names_and_contents() {
    let original = directory(&[("a/A.class", b"1"), ("a/B.class", b"2")]);
    assert_eq!(
        original,
        directory(&[("a/B.class", b"2"), ("a/A.class", b"1")]),
        "whatever wrote it first"
    );
    for (change, files) in [
        ("content", [("a/A.class", &b"1"[..]), ("a/B.class", b"3")]),
        ("swapped", [("a/A.class", b"2"), ("a/B.class", b"1")]),
        ("renamed", [("a/A.class", b"1"), ("a/C.class", b"2")]),
        ("moved", [("a/A.class", b"1"), ("b/B.class", b"2")]),
    ] {
        assert_ne!(original, directory(&files), "{change}");
    }
    assert_ne!(original, directory(&[("a/A.class", b"1")]));
    assert_ne!(original, directory(&[]));
    assert_eq!(directory(&[]), directory(&[("readme", b"no class")]));
}

/// Hashes the classpath entry at a path.
type HashEntry = fn(&Path) -> std::io::Result<ContentHash>;

const ENTRY_HASHES: [HashEntry; 4] = [
    hash_classpath_entry_cached,
    hash_authorized_classpath_entry_cached,
    hash_file,
    |path| class_directory_snapshot(path).map(|(hash, _)| hash),
];

#[test]
fn a_missing_entry_is_reported_as_missing() {
    let dir = tempfile::tempdir().unwrap();
    for hash in ENTRY_HASHES {
        let error = hash(&dir.path().join("absent")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::NotFound);
    }
}

/// A directory that can't be read is no empty one.
#[cfg(unix)]
#[test]
fn an_unreadable_class_directory_is_an_error() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), &[("sub/A.class", b"1")]);
    let closed = dir.path().join("sub");
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    let results = [dir.path(), &closed]
        .map(|path| [ENTRY_HASHES[0], ENTRY_HASHES[1], ENTRY_HASHES[3]].map(|hash| hash(path)));
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    for error in results.into_iter().flatten() {
        assert_eq!(error.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }
}

/// Hashing a classpath is long work, so a stopped call leaves it between two
/// entries.
#[test]
fn a_stopped_call_leaves_the_scan() {
    let dir = tempfile::tempdir().unwrap();
    tree(dir.path(), &[("A.class", b"1")]);
    let file = dir.path().join("A.class");
    for (path, hash) in [
        (&file, ENTRY_HASHES[0]),
        (&file, ENTRY_HASHES[1]),
        (&dir.path().to_path_buf(), ENTRY_HASHES[3]),
    ] {
        let flag = Arc::new(AtomicBool::new(false));
        assert!(scoped(flag.clone(), || hash(path)).is_ok());
        flag.store(true, Ordering::Relaxed);
        let stopped = std::panic::catch_unwind(|| scoped(flag, || hash(path)));
        assert!(is_checkpoint(stopped.unwrap_err().as_ref()));
    }
}

/// A name of a class that isn't Unicode still counts as one.
#[cfg(target_os = "linux")]
#[test]
fn a_class_whose_name_is_not_unicode_takes_part() {
    use std::os::unix::ffi::OsStringExt as _;

    let dir = tempfile::tempdir().unwrap();
    let empty = hash_classpath_entry_cached(dir.path()).unwrap();
    let name = std::ffi::OsString::from_vec(b"A\xff.class".to_vec());
    fs::write(dir.path().join(name), b"1").unwrap();
    let (hash, entries) = class_directory_snapshot(dir.path()).unwrap();
    assert_ne!(hash, empty);
    assert_eq!(entries[0].0, "A\u{fffd}.class");
}
