// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;
use vlie_binary_archives::ModuleDescriptor;
use vlie_library_index::jdk_modules::*;

/// A descriptor list standing for one JDK's, told apart by `name`.
fn sentinel(name: &str) -> Vec<ModuleDescriptor> {
    vec![ModuleDescriptor {
        name: SmolStr::new(name),
        requires: Vec::new(),
        exports: Vec::new(),
        opens: Vec::new(),
        uses: Vec::new(),
        provides: Vec::new(),
        packages: vec![SmolStr::new(name)],
        deprecation: vlie_binary_declarations::Deprecation::None,
        not_resolved_by_default: false,
    }]
}

/// Two JDKs at one path with an equal size and mtime differ only in the
/// content hash of their pool entries, and the hash keys both the store
/// and the process memo: a cold memo reads each JDK's own descriptors
/// from the store, and a warm one keeps serving each its own.
#[test]
fn the_content_hash_keys_the_memo_and_the_store() {
    let tmp = tempfile::TempDir::new().unwrap();
    // Queries read only a cache that someone holds open.
    let _lease = vlie_library_index::open_stub_cache_at(tmp.path()).unwrap();
    let path = Path::new("/replaced-in-place/lib/modules");
    let first = DescriptorSource {
        path,
        hash: [1; 16],
        release: None,
    };
    let second = DescriptorSource {
        path,
        hash: [2; 16],
        release: None,
    };
    assert_ne!(
        jdk_modules_fingerprint(&first),
        jdk_modules_fingerprint(&second)
    );
    for (source, name) in [(&first, "first.jdk"), (&second, "second.jdk")] {
        vlie_library_index::disk_cache::write_jdk_module_descriptors(
            jdk_modules_fingerprint(source),
            &sentinel(name),
            tmp.path(),
        )
        .unwrap();
    }

    let memo = DescriptorMemo::new(64);
    for _ in 0..2 {
        assert_eq!(
            &*load_jdk_module_descriptors(&first, &memo, tmp.path()),
            sentinel("first.jdk").as_slice()
        );
        assert_eq!(
            &*load_jdk_module_descriptors(&second, &memo, tmp.path()),
            sentinel("second.jdk").as_slice()
        );
    }
}

#[test]
fn incomplete_ct_sym_descriptor_list_is_not_cached() {
    use std::io::Write;
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("ct.sym");
    let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("P/api/module-info.sig", options).unwrap();
    zip.write_all(include_bytes!(
        "../../../../tests/crates/vlie-binary-library-tests/tests/fixtures/modules/api/module-info.class"
    ))
    .unwrap();
    zip.start_file("P/broken/module-info.sig", options).unwrap();
    zip.write_all(b"broken module descriptor").unwrap();
    zip.finish().unwrap();
    let source = DescriptorSource {
        path: &path,
        hash: vlie_binary_archives::archive_version_fingerprint(&path),
        release: Some(25),
    };
    let memo = DescriptorMemo::new(64);
    let decoded = load_jdk_module_descriptors(&source, &memo, tmp.path());
    assert_eq!(decoded.len(), 1);
    assert_eq!(decoded[0].name, "api");
    let (stored, _) =
        memo.get_or_init(jdk_modules_fingerprint(&source), || (Arc::default(), false));
    assert!(
        stored.is_empty(),
        "a partial descriptor list must not occupy the cache slot"
    );
}

/// The production path: a cold load decodes the JDK and queues the list
/// for the stub cache's writer thread, whose flush puts it in the store,
/// and a later process, with a cold memo, reads it from the store rather
/// than decoding the archive again.
#[test]
fn a_cold_load_is_written_off_thread_and_reloaded_from_the_store() {
    let vlie_binary_archives::JdkSource::JImage { path } = vlie_binary_archives::detect_jdk()
    else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let tmp = tempfile::TempDir::new().unwrap();
    // Queries read only a cache that someone holds open.
    let _lease = vlie_library_index::open_stub_cache_at(tmp.path()).unwrap();
    let source = DescriptorSource {
        path: &path,
        hash: vlie_binary_archives::archive_version_fingerprint(&path),
        release: None,
    };
    let fingerprint = jdk_modules_fingerprint(&source);

    let decoded = load_jdk_module_descriptors(&source, &DescriptorMemo::new(64), tmp.path());
    assert!(decoded.iter().any(|d| d.name == "java.base"));
    vlie_library_index::drain_stub_cache();
    let stored =
        vlie_library_index::disk_cache::read_jdk_module_descriptors(fingerprint, tmp.path())
            .expect("the writer thread persists the decoded descriptors");
    assert_eq!(stored.as_slice(), &*decoded);

    // The store's entry, not the archive, serves a cold memo: replace it
    // and the next process sees the replacement.
    vlie_library_index::disk_cache::write_jdk_module_descriptors(
        fingerprint,
        &sentinel("from.the.store"),
        tmp.path(),
    )
    .unwrap();
    let reloaded = load_jdk_module_descriptors(&source, &DescriptorMemo::new(64), tmp.path());
    assert_eq!(&*reloaded, sentinel("from.the.store").as_slice());
}
