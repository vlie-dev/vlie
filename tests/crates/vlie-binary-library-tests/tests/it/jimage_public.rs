// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use vlie_core::ContentHash;
use vlie_binary_archives::{JImageError};
use vlie_binary_archives::jimage::JImage;

/// One uncompressed class resource, using a single offset-table slot.
fn single_resource_image(bytes: &[u8], big_endian: bool) -> Vec<u8> {
    let locations = [0, 8, 1, 24, 3, 32, 5, 56, bytes.len() as u8, 0];
    let strings = b"\0m\0A\0class\0";
    let mut image = Vec::new();
    for word in [
        0xCAFE_DADA,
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

#[test]
fn stale_image_request_reuses_the_observed_image() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    let bytes = single_resource_image(b"current", false);
    std::fs::write(&path, &bytes).unwrap();
    let stale = [3; 16];
    let first = JImage::open_for_hash(&path, stale).unwrap();
    let again = JImage::open_for_hash(&path, stale).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
    assert_ne!(again.identity().as_bytes(), &stale);
    assert_eq!(again.read("/m/A.class").unwrap(), b"current");
}

#[test]
fn image_rejects_resource_count_disagreement_and_duplicate_names() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    let valid = single_resource_image(b"old!", false);
    let mut too_many = valid.clone();
    too_many[12..16].copy_from_slice(&0u32.to_le_bytes());
    std::fs::write(&path, too_many).unwrap();
    let too_many_rejected = JImage::open_for_hash(&path, [0; 16]).is_err();

    let mut duplicate = valid;
    duplicate[12..16].copy_from_slice(&2u32.to_le_bytes());
    duplicate[16..20].copy_from_slice(&2u32.to_le_bytes());
    // Two redirect slots, then two offsets naming the same location.
    duplicate.splice(32..32, 0u32.to_le_bytes());
    duplicate.splice(40..40, 1u32.to_le_bytes());
    std::fs::write(&path, &duplicate).unwrap();
    let duplicate_rejected = JImage::open_for_hash(&path, [0; 16]).is_err();

    // The header instead claims the second slot is another resource.
    duplicate[40..44].copy_from_slice(&0u32.to_le_bytes());
    std::fs::write(&path, &duplicate).unwrap();
    let too_few_rejected = JImage::open_for_hash(&path, [0; 16]).is_err();
    assert_eq!(
        [too_many_rejected, duplicate_rejected, too_few_rejected],
        [true; 3]
    );
}

#[test]
fn an_open_image_never_reads_a_replacement_files_resources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("modules");
    let old = single_resource_image(b"old!", false);
    std::fs::write(&path, &old).unwrap();
    let image = JImage::open_for_hash(&path, *ContentHash::of_bytes(&old).as_bytes()).unwrap();
    std::fs::rename(&path, dir.path().join("old-modules")).unwrap();
    std::fs::write(&path, single_resource_image(b"new!", false)).unwrap();
    match image.read("/m/A.class") {
        Ok(bytes) => assert_eq!(bytes, b"old!"),
        Err(JImageError::Malformed("the open image changed")) => {}
        Err(other) => panic!("unexpected image error: {other}"),
    }
}
