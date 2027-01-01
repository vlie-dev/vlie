// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Reading a runtime image, `lib/modules`, in jimage format 1.0 and 1.1
//! (REQ-9470), from synthetic images this file writes and from an installed
//! JDK 27 that `VLIE_TEST_JDK_27` names.

use std::path::PathBuf;

use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use vlie_fixtures::testing::lacks;
use vlie_binary_archives::{JdkSource, list_jdk_entries, read_jdk_class};

use crate::mutation::{apply, edits};

const HASH_MULTIPLIER: i32 = 0x0100_0193;

/// One resource of a synthetic image: its full name, its bytes, and whether
/// the image stores it compressed.
struct Resource {
    name: &'static str,
    bytes: &'static [u8],
    compressed: bool,
}

const fn resource(name: &'static str, bytes: &'static [u8]) -> Resource {
    Resource {
        name,
        bytes,
        compressed: false,
    }
}

/// The jimage name hash, seeded as the image's redirect table needs it.
fn name_hash(name: &str, seed: i32) -> usize {
    let hash = name
        .bytes()
        .fold(seed, |h, b| h.wrapping_mul(HASH_MULTIPLIER) ^ i32::from(b));
    (hash & 0x7FFF_FFFF) as usize
}

/// Strings, deduplicated, with the empty string at offset 0, which a
/// location's attribute 0 means.
#[derive(Default)]
struct Strings {
    bytes: Vec<u8>,
    offsets: rustc_hash::FxHashMap<String, u64>,
}

impl Strings {
    fn add(&mut self, s: &str) -> u64 {
        if self.bytes.is_empty() {
            self.bytes.push(0);
            self.offsets.insert(String::new(), 0);
        }
        if let Some(&offset) = self.offsets.get(s) {
            return offset;
        }
        let offset = self.bytes.len() as u64;
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        self.offsets.insert(s.to_owned(), offset);
        offset
    }
}

fn push_attribute(out: &mut Vec<u8>, kind: u8, value: u64) {
    if value == 0 {
        return;
    }
    let len = (8 - value.leading_zeros() / 8).max(1) as usize;
    out.push((kind << 3) | (len as u8 - 1));
    out.extend_from_slice(&value.to_be_bytes()[8 - len..]);
}

/// The bytes of an image at `major.minor` holding `resources`, in
/// little-endian order unless `big_endian`. A 1.1 image flags each preview
/// resource, under `/<module>/META-INF/preview/`, as the JDK's writer does.
fn image(major: u16, minor: u16, big_endian: bool, resources: &[Resource]) -> Vec<u8> {
    let count = resources.len();
    let mut strings = Strings::default();
    strings.add("");
    let mut locations = vec![0u8];
    let mut location_offsets = Vec::with_capacity(count);
    let mut data = Vec::new();
    for r in resources {
        let rest = r
            .name
            .strip_prefix('/')
            .expect("a resource name starts with /");
        let (module, path) = rest
            .split_once('/')
            .expect("a resource name names its module");
        let (parent, file) = path.rsplit_once('/').unwrap_or(("", path));
        let (base, extension) = file.rsplit_once('.').unwrap_or((file, ""));
        let stored: Vec<u8> = if r.compressed {
            let mut header = vec![0xFA, 0xFA, 0xFE, 0xCA];
            header.extend_from_slice(r.bytes);
            header
        } else {
            r.bytes.to_vec()
        };
        let preview = r.name.contains("/META-INF/preview/");
        location_offsets.push(locations.len() as u32);
        push_attribute(&mut locations, 1, strings.add(module));
        push_attribute(&mut locations, 2, strings.add(parent));
        push_attribute(&mut locations, 3, strings.add(base));
        push_attribute(&mut locations, 4, strings.add(extension));
        push_attribute(&mut locations, 5, data.len() as u64);
        if r.compressed {
            push_attribute(&mut locations, 6, stored.len() as u64);
        }
        push_attribute(&mut locations, 7, r.bytes.len() as u64);
        if minor >= 1 && preview {
            push_attribute(&mut locations, 8, 0x2);
        }
        locations.push(0);
        data.extend_from_slice(&stored);
    }

    // A perfect hash over the names, as the JDK's writer builds one: a
    // bucket of one name points at its slot, a bucket of several at the
    // seed that spreads them over free slots.
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (i, r) in resources.iter().enumerate() {
        buckets[name_hash(r.name, HASH_MULTIPLIER) % count].push(i);
    }
    let mut redirect = vec![0i32; count];
    let mut offsets = vec![u32::MAX; count];
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_key(|&b| std::cmp::Reverse(buckets[b].len()));
    for &b in order.iter().filter(|&&b| buckets[b].len() > 1) {
        let mut seed = 1;
        loop {
            let slots: Vec<usize> = buckets[b]
                .iter()
                .map(|&i| name_hash(resources[i].name, seed) % count)
                .collect();
            let mut distinct = slots.clone();
            distinct.sort_unstable();
            distinct.dedup();
            if distinct.len() == slots.len() && slots.iter().all(|&s| offsets[s] == u32::MAX) {
                for (&i, &slot) in buckets[b].iter().zip(&slots) {
                    offsets[slot] = location_offsets[i];
                }
                redirect[b] = seed;
                break;
            }
            seed += 1;
        }
    }
    for &b in order.iter().filter(|&&b| buckets[b].len() == 1) {
        let slot = offsets
            .iter()
            .position(|&o| o == u32::MAX)
            .expect("a slot is free for each singleton bucket");
        offsets[slot] = location_offsets[buckets[b][0]];
        redirect[b] = -(slot as i32) - 1;
    }

    let word = |v: u32| {
        if big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        }
    };
    let mut out = Vec::new();
    for v in [
        0xCAFE_DADA,
        (u32::from(major) << 16) | u32::from(minor),
        0,
        count as u32,
        count as u32,
        locations.len() as u32,
        strings.bytes.len() as u32,
    ] {
        out.extend_from_slice(&word(v));
    }
    for r in redirect {
        out.extend_from_slice(&word(r as u32));
    }
    for o in offsets {
        out.extend_from_slice(&word(o));
    }
    out.extend_from_slice(&locations);
    out.extend_from_slice(&strings.bytes);
    out.extend_from_slice(&data);
    out
}

/// `bytes` written as `lib/modules` under a fresh directory, which the
/// returned guard keeps.
fn write_image(bytes: &[u8]) -> (tempfile::TempDir, JdkSource) {
    let dir = tempfile::TempDir::new().expect("a temporary directory");
    let lib = dir.path().join("lib");
    std::fs::create_dir(&lib).expect("create lib");
    let path = lib.join("modules");
    std::fs::write(&path, bytes).expect("write the image");
    (dir, JdkSource::JImage { path })
}

const OBJECT: &[u8] = b"\xCA\xFE\xBA\xBEobject";
const LIST: &[u8] = b"\xCA\xFE\xBA\xBElist";
const FEATURE: &[u8] = b"\xCA\xFE\xBA\xBEfeature";
const FEATURE_PREVIEW: &[u8] = b"\xCA\xFE\xBA\xBEfeature-preview";
const PREVIEW_ONLY: &[u8] = b"\xCA\xFE\xBA\xBEpreview-only";

fn platform_resources() -> Vec<Resource> {
    vec![
        resource("/java.base/java/lang/Object.class", OBJECT),
        resource("/java.base/java/util/List.class", LIST),
        resource("/java.base/java/lang/Feature.class", FEATURE),
        resource("/java.base/module-info.class", b"\xCA\xFE\xBA\xBEinfo"),
    ]
}

fn sorted_entries(source: &JdkSource) -> Vec<(String, String)> {
    let mut entries = list_jdk_entries(source).expect("list the image's entries");
    entries.sort();
    entries
}

fn expected_platform_entries() -> Vec<(String, String)> {
    let mut expected: Vec<(String, String)> = [
        ("java.lang.Object", "/java.base/java/lang/Object.class"),
        ("java.util.List", "/java.base/java/util/List.class"),
        ("java.lang.Feature", "/java.base/java/lang/Feature.class"),
        ("module-info", "/java.base/module-info.class"),
    ]
    .into_iter()
    .map(|(fqn, path)| (fqn.to_owned(), path.to_owned()))
    .collect();
    expected.sort();
    expected
}

#[test]
fn a_format_1_0_image_lists_and_reads_its_classes() {
    let (_dir, source) = write_image(&image(1, 0, false, &platform_resources()));
    assert_eq!(sorted_entries(&source), expected_platform_entries());
    assert_eq!(
        read_jdk_class(&source, "/java.base/java/lang/Object.class").unwrap(),
        OBJECT
    );
    assert_eq!(
        read_jdk_class(&source, "/java.base/java/util/List.class").unwrap(),
        LIST
    );
}

#[test]
fn a_format_1_1_image_lists_and_reads_its_classes() {
    let (_dir, source) = write_image(&image(1, 1, false, &platform_resources()));
    assert_eq!(sorted_entries(&source), expected_platform_entries());
    assert_eq!(
        read_jdk_class(&source, "/java.base/java/util/List.class").unwrap(),
        LIST
    );
}

#[test]
fn a_big_endian_image_reads_as_a_little_endian_one() {
    let (_dir, source) = write_image(&image(1, 1, true, &platform_resources()));
    assert_eq!(sorted_entries(&source), expected_platform_entries());
    assert_eq!(
        read_jdk_class(&source, "/java.base/java/lang/Object.class").unwrap(),
        OBJECT
    );
}

#[test]
fn preview_entries_are_neither_listed_nor_read() {
    let mut resources = platform_resources();
    resources.push(resource(
        "/java.base/META-INF/preview/java/lang/Feature.class",
        FEATURE_PREVIEW,
    ));
    resources.push(resource(
        "/java.base/META-INF/preview/java/lang/PreviewOnly.class",
        PREVIEW_ONLY,
    ));
    let (_dir, source) = write_image(&image(1, 1, false, &resources));
    assert_eq!(sorted_entries(&source), expected_platform_entries());
    assert_eq!(
        read_jdk_class(&source, "/java.base/java/lang/Feature.class").unwrap(),
        FEATURE
    );
    assert!(
        read_jdk_class(
            &source,
            "/java.base/META-INF/preview/java/lang/PreviewOnly.class"
        )
        .is_err()
    );
}

#[test]
fn an_image_of_an_unknown_version_is_refused() {
    let (_dir, source) = write_image(&image(2, 0, false, &platform_resources()));
    assert!(list_jdk_entries(&source).is_err());
}

#[test]
fn a_compressed_resource_fails_its_read() {
    let mut resources = platform_resources();
    resources.push(Resource {
        name: "/java.base/java/lang/Packed.class",
        bytes: b"packed",
        compressed: true,
    });
    let (_dir, source) = write_image(&image(1, 1, false, &resources));
    assert!(read_jdk_class(&source, "/java.base/java/lang/Packed.class").is_err());
    assert_eq!(
        read_jdk_class(&source, "/java.base/java/lang/Object.class").unwrap(),
        OBJECT
    );
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: RngSeed::Fixed(9470),
        ..ProptestConfig::default()
    })]

    /// The tables of an image hold offsets into one another, so a corrupted
    /// one lists and reads what still holds or fails, and never panics.
    #[test]
    fn a_damaged_image_reads_or_fails(
        minor in 0u16..2,
        big_endian in any::<bool>(),
        edits in edits(),
    ) {
        let bytes = apply(&image(1, minor, big_endian, &platform_resources()), &edits);
        let (_dir, source) = write_image(&bytes);
        if let Ok(entries) = list_jdk_entries(&source) {
            for (_, path) in entries {
                let _ = read_jdk_class(&source, &path);
            }
        }
        for resource in platform_resources() {
            let _ = read_jdk_class(&source, resource.name);
        }
    }
}

/// The installed JDK 27's image, whose home `VLIE_TEST_JDK_27` names.
fn jdk_27_image() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("VLIE_TEST_JDK_27")?);
    let image = home.join("lib").join("modules");
    image.is_file().then_some(image)
}

#[test]
fn an_installed_jdk_27_image_reads() {
    let image = jdk_27_image();
    if lacks("JDK 27 image (VLIE_TEST_JDK_27)", image.is_some()) {
        return;
    }
    let source = JdkSource::JImage {
        path: image.unwrap(),
    };
    let entries = list_jdk_entries(&source).expect("list the JDK 27 image's entries");
    assert!(entries.len() > 10_000, "{} entries", entries.len());
    assert!(
        entries
            .iter()
            .all(|(_, path)| !path.contains("/META-INF/preview/"))
    );
    let (_, object) = entries
        .iter()
        .find(|(fqn, _)| fqn == "java.lang.Object")
        .expect("java.lang.Object is listed");
    let bytes = read_jdk_class(&source, object).expect("read java.lang.Object");
    assert_eq!(&bytes[..4], b"\xCA\xFE\xBA\xBE");
    // Class file major version 71 is Java 27.
    assert_eq!(u16::from_be_bytes([bytes[6], bytes[7]]), 71);
}
