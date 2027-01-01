// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::path::{Path, PathBuf};
use vlie_core::ContentHash;
use vlie_binary_archives::jimage::*;
use vlie_binary_archives::verified::{BlockDigests, IO_CHUNK_BYTES};

#[test]
fn a_location_cannot_repeat_an_attribute() {
    assert!(decode_location(&[8, 1, 8, 2, 0], 0).is_err());
    assert!(decode_location(&[8, 0, 8, 0, 0], 0).is_err());
    assert_eq!(decode_location(&[8, 1, 16, 2, 0], 0).unwrap()[2], 2);
}

/// One uncompressed class resource, using a single offset-table slot.
fn single_resource_image(bytes: &[u8], big_endian: bool) -> Vec<u8> {
    let locations = [0, 8, 1, 24, 3, 32, 5, 56, bytes.len() as u8, 0];
    let strings = b"\0m\0A\0class\0";
    let mut image = Vec::new();
    for word in [
        MAGIC,
        1 << 16,
        0,
        1,
        1,
        locations.len() as u32,
        strings.len() as u32,
        0,
        1,
    ] {
        image.extend_from_slice(&if big_endian {
            word.to_be_bytes()
        } else {
            word.to_le_bytes()
        });
    }
    image.extend_from_slice(&locations);
    image.extend_from_slice(strings);
    image.extend_from_slice(bytes);
    image
}

fn rewrite_image(path: &Path, bytes: &[u8]) {
    use std::io::Write;
    let modified = std::fs::metadata(path).unwrap().modified().unwrap();
    let mut file = File::options()
        .write(true)
        .truncate(true)
        .open(path)
        .unwrap();
    file.write_all(bytes).unwrap();
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

#[test]
fn untrusted_stamp_cannot_admit_changed_resource_bytes() {
    FORCE_UNRELIABLE_STAMP.set(true);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    let old = single_resource_image(b"old!", false);
    std::fs::write(&path, &old).unwrap();
    let image = JImage::open_for_hash(&path, *ContentHash::of_bytes(&old).as_bytes()).unwrap();
    assert_eq!(image.read("/m/A.class").unwrap(), b"old!");
    rewrite_image(&path, &single_resource_image(b"new!", false));
    assert!(image.read("/m/A.class").is_err());
    FORCE_UNRELIABLE_STAMP.set(false);
}

#[test]
fn untrusted_stamp_with_no_expected_hash_observes_current_image() {
    FORCE_UNRELIABLE_STAMP.set(true);
    for big_endian in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules");
        let old = single_resource_image(b"old!", big_endian);
        std::fs::write(&path, &old).unwrap();
        let image = JImage::open(&path).unwrap();
        let new = single_resource_image(b"new!", big_endian);
        rewrite_image(&path, &new);
        let current = JImage::open(&path).unwrap();
        assert_ne!(image.identity(), current.identity());
        assert_eq!(current.identity(), ContentHash::of_bytes(&new));
        assert_eq!(current.read("/m/A.class").unwrap(), b"new!");
    }
    FORCE_UNRELIABLE_STAMP.set(false);
}

#[test]
fn verified_image_ranges_cross_block_boundaries() {
    use std::io::{Seek, SeekFrom, Write};
    let mut file = tempfile::tempfile().unwrap();
    let bytes: Vec<u8> = (0..IO_CHUNK_BYTES * 2 + 17)
        .map(|i| (i % 251) as u8)
        .collect();
    file.write_all(&bytes).unwrap();
    let (identity, digests) =
        BlockDigests::capture(&file, bytes.len() as u64, 0..bytes.len() as u64).unwrap();
    assert_eq!(identity, ContentHash::of_bytes(&bytes));
    let start = IO_CHUNK_BYTES - 3;
    let mut read = [0; 11];
    digests.read(&file, start as u64, &mut read).unwrap();
    assert_eq!(&read, &bytes[start..start + read.len()]);
    // A changed byte outside the requested range in its second block
    // must still refuse that block. The third block is unaffected.
    file.seek(SeekFrom::Start(IO_CHUNK_BYTES as u64 + 20))
        .unwrap();
    file.write_all(&[255]).unwrap();
    assert!(digests.read(&file, start as u64, &mut read).is_err());
    digests
        .read(&file, (2 * IO_CHUNK_BYTES) as u64, &mut read)
        .unwrap();
    assert_eq!(
        &read,
        &bytes[2 * IO_CHUNK_BYTES..2 * IO_CHUNK_BYTES + read.len()]
    );
}

#[test]
fn recent_image_indexes_have_a_bound() {
    let mut opened = Opened::default();
    let stamp = (0, None, None);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    std::fs::write(&path, single_resource_image(b"old!", false)).unwrap();
    let image = JImage::open(&path).unwrap();
    for i in 0..OPENED_LIMIT {
        opened.insert(PathBuf::from(i.to_string()), stamp.clone(), image.clone());
    }
    assert!(opened.get(Path::new("0"), &stamp).is_some());
    // A stamp mismatch must not refresh the oldest image.
    assert!(opened.get(Path::new("1"), &(1, None, None)).is_none());
    opened.insert(PathBuf::from("new"), stamp.clone(), image);
    assert_eq!(opened.len(), OPENED_LIMIT);
    assert!(opened.get(Path::new("0"), &stamp).is_some());
    assert!(opened.get(Path::new("1"), &stamp).is_none());
}
