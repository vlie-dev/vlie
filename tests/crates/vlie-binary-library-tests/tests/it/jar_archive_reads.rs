// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{Cursor, Write};
use vlie_binary_archives::jar::{JarReadError, KotlinFacades, read_bounded};
use vlie_binary_archives::{JarClassIndex, JarReader, manifest_class_path};
use zip::ZipArchive;

#[test]
fn a_malformed_module_mapping_requires_class_scanning() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("META-INF/valid.kotlin_module", options)
        .unwrap();
    for word in [3u32, 2, 4, 0, 0] {
        zip.write_all(&word.to_be_bytes()).unwrap();
    }
    zip.start_file("META-INF/broken.kotlin_module", options)
        .unwrap();
    zip.write_all(&[0]).unwrap();
    zip.start_file("p/AKt.class", options).unwrap();
    let archive = zip.finish().unwrap();
    let index = JarClassIndex::build_from_jar(archive, None).unwrap();
    assert!(index.kotlin_module().is_none());
    assert!(matches!(index.kotlin_facades(), KotlinFacades::Unknown));
}

/// A jar holding `a/A.class` at its base and at versions 11 and 17, and
/// `a/B.class` at version 11 only, with `manifest` as its manifest.
fn versioned_jar(manifest: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, body) in [
        ("META-INF/MANIFEST.MF", manifest),
        ("a/A.class", ""),
        ("META-INF/versions/8/a/A.class", ""),
        ("META-INF/versions/11/a/A.class", ""),
        ("META-INF/versions/17/a/A.class", ""),
        ("META-INF/versions/11/a/B.class", ""),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(body.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn served(jar: &[u8], release: Option<u16>) -> Vec<(String, String)> {
    let index = JarClassIndex::build_from_jar(Cursor::new(jar.to_vec()), release).unwrap();
    let mut entries: Vec<(String, String)> = index
        .iter()
        .map(|(fqn, e)| (fqn.to_string(), e.path().to_string()))
        .collect();
    entries.sort();
    entries
}

/// A multi-release jar serves each class from its highest version at or
/// below the release (REQ-3110).
#[test]
fn multi_release_jar_serves_the_highest_version_at_or_below_the_release() {
    let jar = versioned_jar("Manifest-Version: 1.0\r\nmulti-release: TRUE\r\n");
    let pair = |fqn: &str, path: &str| (fqn.to_string(), path.to_string());
    assert_eq!(served(&jar, Some(8)), [pair("a.A", "a/A.class")]);
    assert_eq!(
        served(&jar, Some(11)),
        [
            pair("a.A", "META-INF/versions/11/a/A.class"),
            pair("a.B", "META-INF/versions/11/a/B.class")
        ]
    );
    assert_eq!(
        served(&jar, Some(21))[0],
        pair("a.A", "META-INF/versions/17/a/A.class")
    );
    assert_eq!(served(&jar, None), served(&jar, Some(21)));
}

/// Without `Multi-Release: true`, `META-INF/versions/` is no class
/// directory, so neither its versions nor their paths become classes.
#[test]
fn plain_jar_ignores_versioned_entries() {
    for manifest in [
        "Manifest-Version: 1.0\r\n",
        "Manifest-Version: 1.0\r\n\r\nName: a/A.class\r\nMulti-Release: true\r\n",
    ] {
        assert_eq!(
            served(&versioned_jar(manifest), Some(17)),
            [("a.A".to_string(), "a/A.class".to_string())],
            "{manifest:?}"
        );
    }
}

#[test]
fn class_index_does_not_open_unrelated_zip_entries() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("unused.txt", options).unwrap();
    zip.write_all(b"unused").unwrap();
    zip.start_file("p/Good.class", options).unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    // Damage only the unused entry's local header. The central
    // directory and the class's local header remain intact.
    bytes[0] = 0;
    let index = JarClassIndex::build_from_jar(Cursor::new(bytes), None).unwrap();
    assert_eq!(index.class_path_for("p.Good"), Some("p/Good.class"));
}

#[test]
fn bounded_class_read_rejects_an_oversized_stream() {
    assert_eq!(read_bounded(&b"abc"[..], 3, "class file").unwrap(), b"abc");
    assert!(matches!(
        read_bounded(std::io::repeat(0), 3, "class file"),
        Err(JarReadError::ParseFailed(message)) if message == "class file exceeds size limit"
    ));
}

#[test]
fn jar_class_index_default() {
    let index = JarClassIndex::default();
    assert!(index.is_empty());
    assert!(!index.contains("java.lang.Object"));
}

#[test]
fn jar_class_index_empty() {
    let index = JarClassIndex::default();
    assert_eq!(index.len(), 0);
}

#[test]
fn jar_read_error_display() {
    let err = JarReadError::EntryNotFound("foo/bar.class".to_string());
    assert!(err.to_string().contains("foo/bar.class"));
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
fn stale_unicode_path_field_is_ignored_as_java_util_zip_ignores_it() {
    let bytes = jar_with_stale_unicode_path();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stale.jar");
    std::fs::write(&path, &bytes).unwrap();
    let index = JarClassIndex::build_from_path(&path, None).unwrap();
    assert!(index.contains("a.A"));
    assert!(!index.contains("b.B"));
}

#[test]
fn manifest_class_path_decodes_local_uri_references() {
    let dir = tempfile::tempdir().unwrap();
    let parent = dir.path().join("deps");
    std::fs::create_dir(&parent).unwrap();
    let path = parent.join("library.jar");
    std::fs::write(&path, versioned_jar("Manifest-Version: 1.0\nClass-Path: dep%20one.jar %E6%97%A5.jar ../outside.jar http://127.0.0.1:9/no.jar http://localhost/lib/x.jar foo:/lib/x.jar\n\n")).unwrap();
    assert_eq!(
        manifest_class_path(&path),
        [
            parent.join("dep one.jar"),
            parent.join("日.jar"),
            dir.path().join("outside.jar"),
        ]
    );
}

#[test]
fn duplicate_zip_entries_serve_the_last_class_once() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("p/A.class", options).unwrap();
    zip.write_all(b"old!").unwrap();
    zip.start_file("p/B.class", options).unwrap();
    zip.write_all(b"new!").unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    for i in 0..=bytes.len() - b"p/B.class".len() {
        if bytes[i..].starts_with(b"p/B.class") {
            bytes[i + 2] = b'A';
        }
    }
    let mut reader = JarReader::from_reader(Cursor::new(bytes)).unwrap();
    assert_eq!(
        reader.class_entries(None).unwrap(),
        [("p.A".to_owned(), "p/A.class".to_owned())]
    );
    assert_eq!(reader.read_class_bytes("p/A.class").unwrap(), b"new!");
}

/// A `ct.sym` holding `entries` as empty files.
fn ct_sym(entries: &[&str]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for name in entries {
        zip.start_file(*name, options).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[test]
fn ct_sym_release_views_share_one_open_archive() {
    let archive = ZipArchive::new(Cursor::new(ct_sym(&[
        "89/java.base/java/lang/String.sig",
        "9/java.base/java/lang/Module.sig",
    ])))
    .unwrap();
    let eight = JarClassIndex::build_from_ct_sym_archive(&archive, 8).unwrap();
    let nine = JarClassIndex::build_from_ct_sym_archive(&archive, 9).unwrap();
    assert!(eight.contains("java.lang.String"));
    assert!(nine.contains("java.lang.String"));
    assert!(!eight.contains("java.lang.Module"));
    assert!(nine.contains("java.lang.Module"));
}

/// JDK 9 to 11 write the releases before modules with no module
/// directory, and the later ones under one.
#[test]
fn ct_sym_reads_both_the_moduleless_and_the_module_layout() {
    let bytes = ct_sym(&[
        "678/java/io/File.sig",
        "9A/java.base/module-info.sig",
        "9A/java.base/java/io/File.sig",
        "9A/jdk.unsupported/sun/misc/Unsafe.sig",
    ]);
    let at = |release| JarClassIndex::build_from_ct_sym(Cursor::new(bytes.clone()), release);
    let seven = at(7).unwrap();
    assert_eq!(
        seven.class_path_for("java.io.File"),
        Some("678/java/io/File.sig")
    );
    assert_eq!(seven.len(), 1);
    let ten = at(10).unwrap();
    assert_eq!(
        ten.class_path_for("java.io.File"),
        Some("9A/java.base/java/io/File.sig")
    );
    // A module directory with no `module-info.sig` at the release is
    // known by the dot in its name.
    assert!(ten.contains("sun.misc.Unsafe"));
    assert!(!ten.contains("java.base.java.io.File"));
    assert_eq!(ten.len(), 2);
}

#[test]
fn ct_sym_release_letter_supports_6_and_7() {
    let bytes = ct_sym(&[
        "6/a/Six.sig",
        "7/a/Seven.sig",
        "8/a/Eight.sig",
        "P/a/TwentyFive.sig",
    ]);
    for (release, class) in [
        (6, "a.Six"),
        (7, "a.Seven"),
        (8, "a.Eight"),
        (25, "a.TwentyFive"),
    ] {
        let index = JarClassIndex::build_from_ct_sym(Cursor::new(bytes.clone()), release).unwrap();
        assert!(index.contains(class));
        assert_eq!(index.len(), 1);
    }
}
