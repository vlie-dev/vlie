// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{BufReader, Cursor, Write};
use std::path::Path;
use vlie_binary_archives::jar::*;
use vlie_binary_archives::verified::{IO_CHUNK_BYTES, VerifiedFile};
use vlie_binary_declarations::ClassStub;
use vlie_core::ContentHash;
use zip::ZipArchive;

fn overwrite_restoring_mtime(path: &Path, bytes: &[u8]) {
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut file = File::options().write(true).open(path).unwrap();
    file.write_all(bytes).unwrap();
    file.set_modified(modified).unwrap();
}

fn check_directory_identity(extended: bool) {
    let jar = |name: &str| {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        if extended {
            writer.set_raw_zip64_extensible_data_sector(Box::default());
        }
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap().into_inner()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("input.jar");
    let original = jar("a/A.class");
    let replacement = jar("b/B.class");
    let identity = ContentHash::of_archive_bytes(&original);
    assert_eq!(identity == ContentHash::of_bytes(&original), extended);
    std::fs::write(&path, &original).unwrap();
    let (archive, hash) = open_archive_identified(&path).unwrap();
    assert_eq!(hash, Some(identity));
    assert!(archive.index_for_name("a/A.class").is_some());

    // Capture the verified reader for `original`, then tamper with the file in
    // place while restoring `mtime`. Reading the central directory through the
    // verified handle must reject the tampered blocks (never exposing `b/B.class`
    // under `original`'s identity).
    let (reader, captured_hash, directory) =
        VerifiedFile::capture(File::open(&path).unwrap()).unwrap();
    assert_eq!(captured_hash, identity);
    assert_eq!(directory.is_some(), !extended);
    overwrite_restoring_mtime(&path, &replacement);
    let parsed = ZipArchive::new(BufReader::with_capacity(IO_CHUNK_BYTES, reader));
    assert!(
        parsed.is_err(),
        "tampered ZIP bytes must be rejected by block verification even with restored mtime"
    );

    // Restoring the original bytes lets a fresh verified capture succeed cleanly.
    overwrite_restoring_mtime(&path, &original);
    let (archive, hash) = open_archive_identified(&path).unwrap();
    assert_eq!(hash, Some(identity));
    assert!(archive.index_for_name("a/A.class").is_some());
    assert!(archive.index_for_name("b/B.class").is_none());
}

#[test]
fn zip_identity_survives_a_restored_rewrite_during_parsing() {
    check_directory_identity(false);
}

#[test]
fn zip64_identity_survives_a_restored_rewrite_during_parsing() {
    check_directory_identity(true);
}

fn klib(unique_name: &str, classes: &[&str]) -> vlie_binary_archives::klib::KlibContents {
    vlie_binary_archives::klib::KlibContents {
        unique_name: Some(unique_name.into()),
        classes: classes
            .iter()
            .map(|fqn| ClassStub::new((*fqn).into()))
            .collect(),
    }
}

fn declares(stubs: &[ClassStub], fqn: &str) -> bool {
    stubs.iter().any(|stub| stub.fqn == fqn)
}

/// The component that declares the built-ins serves the function
/// classes whatever its module name, as the source sets of the
/// standard library's common metadata (`kotlin-stdlib-common`) do; a
/// component without them, even the standard library's, serves none.
#[test]
fn the_component_declaring_the_built_ins_serves_the_function_classes() {
    for name in ["kotlin", "kotlin-stdlib-common"] {
        let stubs = klib_stubs(klib(name, &["kotlin.Function", "kotlin.Any"]));
        assert!(declares(&stubs, "kotlin.Function1"), "{name}");
        assert!(
            declares(&stubs, "kotlin.coroutines.SuspendFunction1"),
            "{name}"
        );
    }
    let stubs = klib_stubs(klib("kotlin", &["kotlin.collections.List"]));
    assert!(!declares(&stubs, "kotlin.Function1"));
}

#[test]
fn metadata_limit_rejects_truncation() {
    let mut budget = MetadataBudget::new(3, 3);
    budget.read(&b"ab"[..]).unwrap();
    assert!(budget.read(&b"cd"[..]).is_err());
    let mut budget = MetadataBudget::new(1, 3);
    budget.read(&b"a"[..]).unwrap();
    assert!(budget.read(&b"b"[..]).is_err());
    assert_eq!(read_entry(&b"abc"[..], 3).unwrap(), b"abc");
    assert!(read_entry(std::io::repeat(0), 3).is_err());
}

/// A small archive can hold an entry that unpacks to any size, so no
/// entry is read past the limit.
#[test]
fn an_entry_that_unpacks_past_the_limit_is_refused() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    let block = vec![0; 1 << 20];
    for name in ["Huge.class", "META-INF/MANIFEST.MF"] {
        zip.start_file(name, options).unwrap();
        for _ in 0..=MAX_ENTRY_BYTES >> 20 {
            std::io::Write::write_all(&mut zip, &block).unwrap();
        }
    }
    let jar = zip.finish().unwrap().into_inner();
    assert!((jar.len() as u64) < MAX_ENTRY_BYTES / 100);
    let mut reader = JarReader::from_reader(Cursor::new(jar.as_slice())).unwrap();
    let read = reader.read_class_bytes("Huge.class");
    let error = read.map(|bytes| bytes.len()).unwrap_err();
    assert!(error.to_string().contains("size limit"), "{error}");
    let mut archive = ZipArchive::new(Cursor::new(jar.as_slice())).unwrap();
    let manifest = archive.by_name("META-INF/MANIFEST.MF").unwrap();
    assert!(read_manifest_unwrapped(manifest).is_err());
}

/// A jar whose `a/A.class` carries an Info-ZIP Unicode Path field with a
/// stale CRC, as JNA 5.6.0's jar does, naming `b/B.class` so a reader
/// that applied the field would read another class. The writer refuses
/// that field id, so it is written under a placeholder id and patched
/// afterwards.
fn jar_with_stale_unicode_path() -> Vec<u8> {
    const PLACEHOLDER: u16 = 0x4242;
    let mut field = vec![1u8, 0, 0, 0, 0];
    field.extend_from_slice(b"b/B.class");
    let mut options =
        zip::write::FullFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    options.add_extra_field(PLACEHOLDER, &field, false).unwrap();
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("a/A.class", options).unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    let size = u16::try_from(field.len()).unwrap().to_le_bytes();
    let marker = [
        PLACEHOLDER.to_le_bytes()[0],
        PLACEHOLDER.to_le_bytes()[1],
        size[0],
        size[1],
    ];
    let mut patched = 0;
    for at in 0..bytes.len() - 3 {
        if bytes[at..at + 4] == marker {
            bytes[at..at + 2].copy_from_slice(&0x7075u16.to_le_bytes());
            patched += 1;
        }
    }
    assert!(patched > 0, "the placeholder field was written");
    bytes
}

#[test]
fn unicode_path_repair_handles_prefixes_and_zip_like_comment_bytes() {
    let mut bytes = jar_with_stale_unicode_path();
    let comment = b"ignored PK\x05\x06 fake footer followed by padding bytes";
    let size = bytes.len();
    bytes[size - 2..size].copy_from_slice(&(comment.len() as u16).to_le_bytes());
    bytes.extend(comment);
    let mut prefixed = b"#!/bin/sh\nexit 0\n".to_vec();
    prefixed.extend(&bytes);
    let dir = tempfile::tempdir().unwrap();
    for (i, mut data) in [bytes, prefixed].into_iter().enumerate() {
        let original = ContentHash::of_archive_bytes(&data);
        let mut recorded = None;
        assert!(retag_unicode_extra_fields(&mut data, |bytes| {
            recorded = Some(ContentHash::of_archive_bytes(bytes));
        }));
        assert_eq!(recorded, Some(original));
        let path = dir.path().join(format!("repair-{i}.jar"));
        std::fs::write(&path, data).unwrap();
        let index = JarClassIndex::build_from_path(&path, None).unwrap();
        assert!(index.contains("a.A"));
        assert!(!index.contains("b.B"));
    }
}

/// Each continuation form the JAR specification allows joins its line,
/// and a UTF-8 code point split across a line break survives.
#[test]
fn manifest_continuation_lines_unwrap_at_the_byte_level() {
    let unwrap = |bytes: &[u8]| read_manifest_unwrapped(bytes).unwrap();
    assert_eq!(
        unwrap(b"Class-Path: a.jar\r\n  b.jar\r\n"),
        "Class-Path: a.jar b.jar\r\n"
    );
    assert_eq!(
        unwrap(b"Class-Path: a.jar\n  b.jar\n"),
        "Class-Path: a.jar b.jar\n"
    );
    assert_eq!(
        unwrap(b"Class-Path: a.jar\r  b.jar\r"),
        "Class-Path: a.jar b.jar\r"
    );
    assert_eq!(
        main_manifest_attribute(&unwrap(b"X: a\r b\rY: c\r"), "X"),
        Some("ab")
    );
    // `é` is 0xC3 0xA9, split across the break.
    assert_eq!(unwrap(b"Name: caf\xC3\r\n \xA9\r\n"), "Name: café\r\n");
}
