// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::ContentHash;
use vlie_runtime::archive_hash::{
    hash_classpath_entry, hash_classpath_entry_cached, hash_open_archive_cached,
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
    hash_classpath_entry(&path).unwrap()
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
