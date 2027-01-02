// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_archives::JarClassIndex;
use vlie_library_index::queries::*;

/// The fingerprint reports a path's kind from the metadata it reads, so a
/// caller needs no second `stat` to tell a class directory from a JAR.
#[test]
fn the_fingerprint_reports_the_entry_kind() {
    let tmp = tempfile::TempDir::new().unwrap();
    let jar = tmp.path().join("a.jar");
    std::fs::write(&jar, b"PK\x05\x06").unwrap();
    assert!(!entry_fingerprint(&jar, None).1);
    assert!(entry_fingerprint(tmp.path(), None).1);
    assert!(!entry_fingerprint(&tmp.path().join("missing"), None).1);
}

#[test]
fn service_providers_keep_first_occurrence_order() {
    let mut services = Services::default();
    add_providers(&mut services, "p.Svc", "p.B # comment\np.A\np.B\n");
    add_providers(&mut services, "p.Svc", "p.A\np.C\n");
    assert_eq!(
        services["p.Svc"],
        [
            SmolStr::new("p.B"),
            SmolStr::new("p.A"),
            SmolStr::new("p.C")
        ]
    );
}

/// A class directory's services and class bytes are read although the
/// archive reader is tried first.
#[test]
fn a_class_directory_is_read_after_the_archive_reader_declines_it() {
    let tmp = tempfile::TempDir::new().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("META-INF/services")).unwrap();
    std::fs::write(root.join("META-INF/services/p.Svc"), "q.Impl # c\n").unwrap();
    std::fs::write(root.join("A.class"), b"\xca\xfe").unwrap();
    assert_eq!(
        archive_service_providers(root, "p.Svc"),
        vec![SmolStr::new("q.Impl")]
    );
    assert_eq!(
        ClassReader::new(root, [0; 16]).read("A.class").unwrap(),
        b"\xca\xfe"
    );
    assert!(
        ClassReader::new(&root.join("none.jar"), [0; 16])
            .read("A.class")
            .is_err()
    );
}

/// REQ-3107: a directory is a class directory although its name is the
/// one a runtime image or a `ct.sym` has, as the output of a source set
/// named `modules` is.
#[test]
fn a_class_directory_named_as_a_jdk_archive_is_read_as_a_directory() {
    let tmp = tempfile::TempDir::new().unwrap();
    for (name, release) in [("modules", None), ("ct.sym", Some(17))] {
        let root = tmp.path().join(name);
        std::fs::create_dir_all(root.join("p")).unwrap();
        std::fs::write(root.join("p/A.class"), b"\xca\xfe").unwrap();
        let built = build_archive_index(&root, [0; 16], release);
        assert!(built.index.contains("p.A"), "{name}");
        assert_eq!(
            ClassReader::new(&root, [0; 16]).read("p/A.class").unwrap(),
            b"\xca\xfe",
            "{name}"
        );
    }
}

/// An archive index embeds the Kotlin built-ins' `ClassStub`s, so an index
/// written by a build with an older stub format is never read back:
/// postcard has no field names to reject it with.
#[test]
fn an_index_of_an_older_stub_format_misses() {
    let tmp = tempfile::TempDir::new().unwrap();
    let jar = tmp.path().join("kotlin-stdlib.jar");
    std::fs::write(&jar, b"PK\x05\x06").unwrap();
    let current = vlie_library_index::disk_cache::CACHE_FORMAT_VERSION;
    assert_eq!(
        entry_fingerprint(&jar, None).0,
        archive_fingerprint_with(&jar, None, INDEX_SCHEMA_VERSION, current)
    );
    assert_ne!(
        archive_fingerprint_with(&jar, None, INDEX_SCHEMA_VERSION, current - 1),
        entry_fingerprint(&jar, None).0,
    );
}

/// REQ-3526, REQ-8304: an index a build of the previous schema wrote at
/// release 8, which served `META-INF/versions/8/a/A.class`, is never read
/// back, and the index a warm run reads equals the one a cold run builds.
#[test]
fn a_multi_release_index_reads_the_same_warm_and_cold() {
    use std::io::Write as _;

    let tmp = tempfile::TempDir::new().unwrap();
    let jar = tmp.path().join("versioned.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for name in [
        "META-INF/MANIFEST.MF",
        "a/A.class",
        "META-INF/versions/8/a/A.class",
        "META-INF/versions/11/a/A.class",
    ] {
        zip.start_file(name, options).unwrap();
        if name.ends_with(".MF") {
            zip.write_all(b"Manifest-Version: 1.0\r\nMulti-Release: true\r\n")
                .unwrap();
        }
    }
    zip.finish().unwrap();

    let format = vlie_library_index::disk_cache::CACHE_FORMAT_VERSION;
    let older = archive_fingerprint_with(&jar, Some(8), INDEX_SCHEMA_VERSION - 1, format);
    assert_ne!(older, entry_fingerprint(&jar, Some(8)).0);

    let cold = JarClassIndex::build_from_path(&jar, Some(8)).unwrap();
    assert_eq!(cold.class_path_for("a.A"), Some("a/A.class"));
    let hash = *vlie_runtime::hash_classpath_entry_cached(&jar)
        .unwrap()
        .as_bytes();
    let warm = warm_archive_index(&jar, hash, Some(8));
    assert!(*warm == cold);
    let persisted = vlie_library_index::disk_cache::read_archive_index(&hash, Some(8));
    assert!(persisted.is_none_or(|index| index == cold));
}
