// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use std::fs::File;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use vlie_binary_archives::{JarClassIndex, jar::JarReadError};
use vlie_core::ContentHash;
use vlie_library_index::{disk_cache, queries::*, stub_memo::stub_memo};
use vlie_runtime::archive_memo::ArchiveMemo;
use vlie_salsa::InternedPath;
use vlie_salsa::{JarEntry, VlieDatabase};

#[test]
fn a_class_file_belongs_where_its_path_names_it_exactly() {
    let names = |archive: &str, entry, fqn| path_names_class(Path::new(archive), entry, fqn);
    for (archive, entry, fqn) in [
        ("a.jar", "p/Good.class", "p.Good"),
        ("a.jar", "Good.class", "Good"),
        ("a.jar", "p/Outer$Inner.class", "p.Outer$Inner"),
        ("a.jar", "META-INF/versions/11/p/Good.class", "p.Good"),
        (
            "lib/modules",
            "/java.base/java/lang/Object.class",
            "java.lang.Object",
        ),
        (
            "lib/ct.sym",
            "MNOP/java.base/java/lang/Object.sig",
            "java.lang.Object",
        ),
        ("lib/ct.sym", "678/java/io/File.sig", "java.io.File"),
    ] {
        assert!(names(archive, entry, fqn), "{archive}!{entry} holds {fqn}");
    }
    for (archive, entry, fqn) in [
        ("a.jar", "p/Other.class", "p.Good"),
        // The unnamed package's class under a package directory.
        ("a.jar", "p/Other.class", "Other"),
        // A package whose name ends as the path does.
        ("a.jar", "a/p/Good.class", "p.Good"),
        ("a.jar", "p/Good.class", "a.p.Good"),
        ("a.jar", "META-INF/versions/11/a/p/Good.class", "p.Good"),
        (
            "lib/modules",
            "/java.base/java/lang/Object.class",
            "lang.Object",
        ),
    ] {
        assert!(
            !names(archive, entry, fqn),
            "{archive}!{entry} holds no {fqn}"
        );
    }
}

/// Eviction takes an archive only when nothing has read any of its
/// classes, in whichever shard, for the given time.
/// A class file of the binary name `name` that holds nothing else, so
/// its parses are counted apart from every other test's.
pub(crate) fn minimal_class(name: &str) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 5];
    out.extend(utf8(name));
    out.extend([7, 0, 1]);
    out.extend(utf8("java/lang/Object"));
    out.extend([7, 0, 3]);
    // `public super`, this class, its superclass, and no interface,
    // field, method or attribute.
    out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
    out
}

/// A jar of `classes` and a manifest unique to `dir`, so no earlier run
/// cached it, with its content hash.
pub(crate) fn jar_of_classes(dir: &Path, classes: &[(&str, &[u8])]) -> (PathBuf, [u8; 16]) {
    let path = dir.join("lib.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in classes {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.start_file("META-INF/unique", options).unwrap();
    zip.write_all(dir.as_os_str().as_encoded_bytes()).unwrap();
    zip.finish().unwrap();
    let hash = *vlie_runtime::hash_archive(&path).unwrap().as_bytes();
    (path, hash)
}

#[test]
fn generated_class_hash_skips_directory_snapshot_and_caches_the_stub() {
    let tmp = TempDir::new().unwrap();
    let name = format!(
        "Generated{}",
        tmp.path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .trim_start_matches('.')
    );
    let class = format!("{name}.class");
    let bytes = minimal_class(&name);
    std::fs::write(tmp.path().join(&class), &bytes).unwrap();
    let hash = *ContentHash::of_bytes(&bytes).as_bytes();
    let path = tmp.path().to_string_lossy();
    let io = vlie_test_mocks::CountingClasspathIo::new();
    let mut direct_reader = ClassReader::new_with_io(tmp.path(), hash, &io);
    assert_eq!(direct_reader.read(&class).unwrap(), bytes);
    assert!(direct_reader.is_current());
    assert_eq!(
        io.snapshot_calls(),
        0,
        "generated class hash must verify via file digest without scanning the directory"
    );
    let stub = load_class_stub_cached(&path, hash, &class).unwrap();
    // Adding an unrelated file in the directory does not invalidate the
    // generated class's individual content digest or trigger a directory scan.
    std::fs::write(tmp.path().join("Unrelated.class"), b"corrupt bytes").unwrap();
    let mut second_reader = ClassReader::new_with_io(tmp.path(), hash, &io);
    assert_eq!(second_reader.read(&class).unwrap(), bytes);
    assert!(second_reader.is_current());
    assert_eq!(io.snapshot_calls(), 0);
    let again = load_class_stub_cached(&path, hash, &class).unwrap();
    assert!(Arc::ptr_eq(&stub, &again));
}

#[test]
fn stale_directory_reads_verify_one_tree_without_publishing() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let names = ["A.class", "B.class"];
    for name in names {
        std::fs::write(root.join(name), root.as_os_str().as_encoded_bytes()).unwrap();
    }
    let hash = *vlie_runtime::hash_classpath_entry(root).unwrap().as_bytes();
    std::fs::write(root.join(names[0]), b"replacement").unwrap();
    let io = vlie_test_mocks::CountingClasspathIo::new();
    for name in names {
        let mut reader = ClassReader::new_with_io(root, hash, &io);
        reader.read(name).unwrap();
        assert!(!reader.is_current());
    }
    assert_eq!(
        io.snapshot_calls(),
        1,
        "stale directory reads of unchanged replacement files must share one tree verification"
    );
    std::fs::write(root.join(names[0]), root.as_os_str().as_encoded_bytes()).unwrap();
    let mut reader = ClassReader::new_with_io(root, hash, &io);
    reader.read(names[0]).unwrap();
    assert!(reader.is_current());
    assert_eq!(
        io.snapshot_calls(),
        2,
        "restored probe hash must trigger a fresh directory verification"
    );
}

// Observe the decoder and archive-reader events across the worker threads
// used by the shared library index. Each class and archive is identified
// by its content or unique fixture path.
fn install_decode_observer() {
    use tracing_subscriber::prelude::*;

    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        tracing::subscriber::set_global_default(
            tracing_subscriber::registry().with(DecodeObserver),
        )
        .expect("install decoder observer");
    });
}

static DECODE_EVENTS: parking_lot::Mutex<FxHashMap<(&'static str, String), usize>> =
    parking_lot::Mutex::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher));

struct DecodeObserver;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for DecodeObserver {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        if event.metadata().target() != "vlie_class_file::decode" {
            return;
        }
        struct Visitor;
        impl tracing::field::Visit for Visitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == "hash" {
                    *DECODE_EVENTS
                        .lock()
                        .entry(("vlie_class_file::decode", format!("{value:?}")))
                        .or_default() += 1;
                }
            }
        }
        event.record(&mut Visitor);
    }
}

fn parse_count(bytes: &[u8]) -> usize {
    install_decode_observer();
    let hash = ContentHash::of_bytes(bytes).to_string();
    DECODE_EVENTS
        .lock()
        .get(&("vlie_class_file::decode", hash))
        .copied()
        .unwrap_or_default()
}

#[test]
fn transient_index_failures_share_the_warning_for_one_path() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("unreadable.jar");
    let first = build_archive_index(&path, [1; 16], None);
    let second = build_archive_index(&path, [1; 16], None);
    assert!(!first.current && !second.current);
    let first = first.failure.unwrap();
    let second = second.failure.unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert!(first.told.is_first());
    assert!(!second.told.is_first());
}

#[test]
fn replacement_bytes_never_fill_the_stub_cache_for_the_old_archive() {
    let tmp = TempDir::new().unwrap();
    let class_path = "replacement/CacheIdentity.class";
    let original = minimal_class("replacement/CacheIdentity");
    let (archive, old_hash) = jar_of_classes(tmp.path(), &[(class_path, &original)]);
    let old_archive = std::fs::read(&archive).unwrap();
    let mut replacement = original;
    replacement[7] = 66;
    let (_, new_hash) = jar_of_classes(tmp.path(), &[(class_path, &replacement)]);
    assert_ne!(old_hash, new_hash);

    // Even a missing first entry establishes the open JAR's identity.
    let mut reader = ClassReader::new(&archive, old_hash);
    assert!(matches!(
        reader.read("Missing.class"),
        Err(ReadError::Jar(JarReadError::EntryNotFound(_)))
    ));
    assert!(!reader.is_current());
    assert_eq!(reader.read(class_path).unwrap(), replacement);
    assert!(!reader.is_current());
    drop(reader);

    let path = archive.to_string_lossy();
    let observed = load_class_stub_cached(&path, old_hash, class_path).unwrap();
    assert_eq!(observed.read_notes.major, 66);
    assert!(stub_memo().get(old_hash, class_path).is_none());

    std::fs::write(&archive, old_archive).unwrap();
    let restored = load_class_stub_cached(&path, old_hash, class_path).unwrap();
    assert_eq!(restored.read_notes.major, 65);
}

#[test]
fn replacement_directory_bytes_never_fill_the_stub_cache_for_the_old_tree() {
    let tmp = TempDir::new().unwrap();
    let class_path = "DirectoryCacheIdentity.class";
    let original = minimal_class("DirectoryCacheIdentity");
    let class = tmp.path().join(class_path);
    std::fs::write(&class, &original).unwrap();
    let old_hash = *vlie_runtime::hash_classpath_entry(tmp.path())
        .unwrap()
        .as_bytes();
    let mut replacement = original.clone();
    replacement[7] = 66;
    std::fs::write(&class, &replacement).unwrap();
    let path = tmp.path().to_string_lossy();
    assert_eq!(
        load_class_stub_cached(&path, old_hash, class_path)
            .unwrap()
            .read_notes
            .major,
        66
    );
    assert!(stub_memo().get(old_hash, class_path).is_none());
    std::fs::write(&class, &original).unwrap();
    assert_eq!(
        load_class_stub_cached(&path, old_hash, class_path)
            .unwrap()
            .read_notes
            .major,
        65
    );
}

#[test]
fn source_set_keys_keep_their_archive_index_alive_and_distinct() {
    let memo = ArchiveMemo::new(3);
    let index = Arc::new(JarClassIndex::default());
    let retained = Arc::downgrade(&index);
    let key = |index, name: &str| (IndexIdentity(index), SmolStr::new(name));
    let common = key(index.clone(), "commonMain");
    assert_eq!(memo.get_or_init(common.clone(), || 1), 1);
    assert_eq!(memo.get_or_init(common, || 2), 1);
    assert_eq!(memo.get_or_init(key(index, "jvmMain"), || 3), 3);

    // Equal contents in a new allocation must not reuse a transient view.
    let other = key(Arc::new(JarClassIndex::default()), "commonMain");
    assert_eq!(memo.get_or_init(other, || 4), 4);
    assert!(retained.upgrade().is_some());
    drop(memo);
    assert!(retained.upgrade().is_none());
}

#[test]
fn release_lookups_reuse_the_classpath_or_fallback_hash() {
    let db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("ct.sym");
    let image = JarEntry::new(tmp.path().join("modules"), [1; 16]);
    let write = |name| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            format!("78/p/{name}.sig"),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        std::fs::write(&path, &bytes).unwrap();
        *vlie_core::ContentHash::of_archive_bytes(&bytes).as_bytes()
    };
    let io = vlie_test_mocks::CountingClasspathIo::new();
    let entry = JarEntry::at_release(path.clone(), write("One"), 8);
    for release in [7, 8] {
        assert_eq!(
            jdk_has_class_at_with_io(&db, &entry, &[], release, "p.One", &io),
            Some(true)
        );
        assert_eq!(
            jdk_has_class_at_with_io(
                &db,
                &image,
                std::slice::from_ref(&entry),
                release,
                "p.One",
                &io
            ),
            Some(true)
        );
    }
    assert_eq!(
        io.hash_calls(),
        0,
        "classpath-provided ct.sym hash must bypass fallback open-archive hashing"
    );
    assert_eq!(
        jdk_release_view_with_io(&image.path, 7, &io).as_ref(),
        Some(&path)
    );
    assert_eq!(
        jdk_has_class_at_with_io(&db, &image, &[], 8, "p.One", &io),
        Some(true)
    );
    assert_eq!(io.hash_calls(), 2);
    let modified = path.metadata().unwrap().modified().unwrap();
    let size = path.metadata().unwrap().len();
    write("Two");
    assert_eq!(path.metadata().unwrap().len(), size);
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified + std::time::Duration::from_secs(10))
        .unwrap();
    assert_eq!(
        jdk_has_class_at_with_io(&db, &image, &[], 8, "p.Two", &io),
        Some(true)
    );
    assert_eq!(io.hash_calls(), 3);
    // Equal size and restored mtime: only the change time moves, within
    // one clock tick of the previous write.
    write("Six");
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified + std::time::Duration::from_secs(10))
        .unwrap();
    assert_eq!(path.metadata().unwrap().len(), size);
    assert_eq!(
        jdk_has_class_at_with_io(&db, &image, &[], 8, "p.Two", &io),
        Some(false)
    );
    assert_eq!(
        jdk_has_class_at_with_io(&db, &image, &[], 8, "p.Six", &io),
        Some(true)
    );
    write("Replacement");
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified + std::time::Duration::from_secs(10))
        .unwrap();
    assert_eq!(
        jdk_has_class_at_with_io(&db, &image, &[], 8, "p.One", &io),
        Some(false)
    );
    assert_eq!(
        jdk_has_class_at_with_io(&db, &image, &[], 8, "p.Replacement", &io),
        Some(true)
    );
}

/// REQ-3108, REQ-3114: an archive replaced between the scan that hashed
/// it and the first lookup serves its current classes, and that index is
/// neither cached nor memoized under the earlier digest.
#[test]
fn an_archive_replaced_after_its_scan_is_not_filed_under_the_old_hash() {
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("lib.jar");
    let jar = |class: &str| {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(class, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34").unwrap();
        // A previous run can hold a valid index of the scanned archive.
        // Give this run its own content so it exercises a cold build.
        zip.write_all(tmp.path().as_os_str().as_encoded_bytes())
            .unwrap();
        zip.finish().unwrap().into_inner()
    };
    let scanned = jar("a/Scanned.class");
    let hash = *vlie_core::ContentHash::of_archive_bytes(&scanned).as_bytes();
    std::fs::write(&path, jar("a/Replaced.class")).unwrap();

    let index = cached_jar_class_index(&path, hash, None);
    assert!(index.contains("a.Replaced") && !index.contains("a.Scanned"));
    vlie_library_index::drain_stub_cache();
    assert!(disk_cache::read_archive_index(&hash, None).is_none());

    // The scanned bytes return: the old digest now indexes them.
    std::fs::write(&path, &scanned).unwrap();
    let index = cached_jar_class_index(&path, hash, None);
    assert!(index.contains("a.Scanned") && !index.contains("a.Replaced"));
}

/// A jar with `entries` unique to this run, so no cache an earlier run
/// filled answers for it, written to `dir`; its content hash comes back.
fn unique_jar(dir: &Path, entries: &[&str]) -> (PathBuf, [u8; 16]) {
    let path = dir.join("lib.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for entry in entries {
        zip.start_file(*entry, options).unwrap();
        zip.write_all(b"class").unwrap();
    }
    zip.start_file("META-INF/unique", options).unwrap();
    zip.write_all(dir.as_os_str().as_encoded_bytes()).unwrap();
    zip.finish().unwrap();
    let hash = *vlie_runtime::hash_archive(&path).unwrap().as_bytes();
    (path, hash)
}

/// REQ-7432: an archive that read without a nameable class, a jar with
/// a manifest alone or with the JDK's internal packages alone, is stored
/// as the empty index it is, so a restart builds nothing for it.
#[test]
fn an_archive_without_nameable_classes_is_stored_empty() {
    let _lease = vlie_library_index::open_stub_cache();
    let db = VlieDatabase::new();
    for entries in [&[][..], &["sun/internal/Hidden.class"][..]] {
        let tmp = TempDir::new().unwrap();
        let (path, hash) = unique_jar(tmp.path(), entries);
        let entry = JarEntry::new(path, hash);
        assert!(disk_cache::read_archive_index(&hash, None).is_none());
        assert!(jar_symbol_index(&db, entry.jar_id(&db)).is_empty());
        vlie_library_index::drain_stub_cache();
        assert!(disk_cache::read_archive_index(&hash, None).is_some());
        let stored = vlie_library_index::symbol_cache::read_archive_symbols(&hash, None, None);
        assert!(stored.is_some_and(|index| index.is_empty()));
    }
}

/// REQ-8624, REQ-7432: a symbol index build decodes class ownership and
/// each nameable class not already parsed, and stores the index alone. A
/// lookup then stores the stub the build left in the memo, and does not
/// parse its class again.
#[test]
fn a_symbol_index_build_stores_no_stub_until_a_lookup_asks_for_it() {
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    // The last one is anonymous, as its InnerClasses metadata records.
    let names = ["bulk/Early", "bulk/Later", "bulk/Never", "bulk/Never$1"];
    let mut classes = names.map(minimal_class);
    classes[3] = vlie_test_mocks::class_with_inner_classes(
        names[3],
        &[(names[3], None, None)],
        Some(names[2]),
    );
    let paths = names.map(|name| format!("{name}.class"));
    let entries: Vec<_> = paths
        .iter()
        .zip(&classes)
        .map(|(path, class)| (path.as_str(), class.as_slice()))
        .collect();
    let (path, hash) = jar_of_classes(tmp.path(), &entries);
    let cache_dir = disk_cache::default_cache_dir(None);
    let stored = || {
        vlie_library_index::drain_stub_cache();
        paths.each_ref().map(|path| {
            disk_cache::read_class_stub_from_cache(hash, path, &cache_dir)
                .unwrap()
                .is_some()
        })
    };
    let db = VlieDatabase::new();
    let jar = JarEntry::new(path, hash).jar_id(&db);
    let look_up = |path: &str| {
        lookup_class_stub(&db, jar, InternedPath::new(&db, SmolStr::from(path)))
            .expect("the class parses")
    };
    let parses = || classes.each_ref().map(|class| parse_count(class));

    assert_eq!(parses(), [0, 0, 0, 0]);
    look_up(&paths[0]);
    assert_eq!(parses(), [1, 0, 0, 0]);
    assert_eq!(stored(), [true, false, false, false]);
    assert_eq!(jar_symbol_index(&db, jar).entries().len(), 3);
    assert_eq!(parses(), [1, 1, 1, 1]);
    assert_eq!(stored(), [true, false, false, false]);
    assert!(vlie_library_index::symbol_cache::read_archive_symbols(&hash, None, None).is_some());
    let built = stub_memo().get(hash, &paths[1]).unwrap();
    assert!(!built.stored);
    assert!(Arc::ptr_eq(&look_up(&paths[1]), &built.stub));
    assert_eq!(parses(), [1, 1, 1, 1]);
    assert_eq!(stored(), [true, true, false, false]);
}

/// A class that cannot be read is not a class without members: the index
/// built around it is served but neither stored nor kept in the memo, so
/// the next lookup builds again.
#[test]
fn an_index_built_around_an_unreadable_class_is_not_stored() {
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    let (path, hash) = unique_jar(tmp.path(), &["p/Gone.class"]);
    let classes = JarClassIndex::build_from_path(&path, None).unwrap();
    std::fs::remove_file(&path).unwrap();
    let index = cached_jar_symbol_index(&path, hash, None, None, &classes, &|| {});
    assert_eq!(
        index
            .entries()
            .iter()
            .map(|e| e.qualified_name())
            .collect::<Vec<_>>(),
        ["p.Gone"]
    );
    vlie_library_index::drain_stub_cache();
    assert!(vlie_library_index::symbol_cache::read_archive_symbols(&hash, None, None).is_none());
    // The memo gave the slot up, so a rebuilt archive is read afresh.
    let restored = tmp.path().join("restored");
    std::fs::create_dir(&restored).unwrap();
    let (restored_path, _) = unique_jar(&restored, &["p/Gone.class"]);
    let again = cached_jar_symbol_index(&restored_path, hash, None, None, &classes, &|| {});
    assert!(!std::sync::Arc::ptr_eq(&index, &again));
}

/// A cancelled revision stops a cold build between classes.
#[test]
fn a_cold_symbol_build_checks_for_cancellation_between_classes() {
    let tmp = TempDir::new().unwrap();
    let (path, hash) = unique_jar(tmp.path(), &["p/A.class", "p/B.class"]);
    let classes = JarClassIndex::build_from_path(&path, None).unwrap();
    let outcome = std::panic::catch_unwind(|| {
        cached_jar_symbol_index(&path, hash, None, None, &classes, &|| panic!("cancelled"))
    });
    assert!(outcome.is_err());
}

/// Serializes unit tests that deliberately hold the store's write lock
/// for several seconds when run inside a single test process.
static WRITE_LOCK_TEST_MUTEX: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

/// REQ-3114: a cold index lookup builds the index without waiting for
/// the store's writer, which another thread or process can hold for as
/// long as it likes; the index reaches the store once the writer frees.
#[test]
fn a_cold_index_lookup_waits_for_no_writer() {
    let _guard = WRITE_LOCK_TEST_MUTEX.lock();
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("lib.jar");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    // A class name no other run filed, so the lookup misses the store.
    let class = format!("contended/C{}.class", std::process::id());
    zip.start_file(class.as_str(), zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(tmp.path().as_os_str().as_encoded_bytes())
        .unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    std::fs::write(&path, &bytes).unwrap();
    let hash = *vlie_core::ContentHash::of_archive_bytes(&bytes).as_bytes();
    assert!(disk_cache::read_archive_index(&hash, None).is_none());

    let store = vlie_store::Store::shared(&disk_cache::default_cache_dir(None)).unwrap();
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let hang_guard = std::time::Duration::from_secs(60);
    let holder = std::thread::spawn(move || {
        store.write(|_| {
            held.send(()).unwrap();
            released
                .recv_timeout(hang_guard)
                .expect("lookup did not release its holder");
            Ok(())
        })
    });
    holding.recv().unwrap();
    let index = cached_jar_class_index(&path, hash, None);
    release.send(()).unwrap();
    holder.join().unwrap().unwrap();
    assert!(index.contains(&format!("contended.C{}", std::process::id())));
    vlie_library_index::drain_stub_cache();
    assert!(disk_cache::read_archive_index(&hash, None).is_some());
}

/// REQ-1155, REQ-3108: retiring an archive with no publisher active and
/// pruning its marker still prevents a stale `JarId` from storing replaced
/// bytes under the old hash, because the queued write carries the archive's
/// location identity and commit checks `archive:<location>`.
#[test]
fn stale_jar_id_lookup_after_retirement_and_pruning_stores_nothing_under_old_hash() {
    let _guard = WRITE_LOCK_TEST_MUTEX.lock();
    let lease = vlie_library_index::open_stub_cache().expect("shared stub cache opens");
    let cache_dir = shared_cache_dir();
    let tmp = TempDir::new().unwrap();
    let (jar_path, old_hash) = jar_of_classes(
        tmp.path(),
        &[("stale/Target.class", &minimal_class("stale/Target"))],
    );
    let old_entry = JarEntry::new(jar_path.clone(), old_hash);
    disk_cache::record_archives(&cache_dir, std::slice::from_ref(&old_entry)).unwrap();

    // Replace the archive on disk at the exact same path with different bytes
    // and retire `old_hash` with no publisher active, then prune the marker.
    let replacement_bytes = minimal_class("stale/Target");
    {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("stale/Target.class", opts).unwrap();
        std::io::Write::write_all(&mut zip, &replacement_bytes).unwrap();
        zip.start_file("stale/Extra.class", opts).unwrap();
        std::io::Write::write_all(&mut zip, &minimal_class("stale/Extra")).unwrap();
        zip.finish().unwrap();
    }
    let new_hash = *vlie_runtime::hash_classpath_entry(&jar_path)
        .unwrap()
        .as_bytes();
    assert_ne!(new_hash, old_hash);
    disk_cache::record_archives(&cache_dir, &[JarEntry::new(jar_path, new_hash)]).unwrap();
    // Prune the marker in a subsequent write transaction with no publisher active.
    assert!(lease.store().prune_retired_archives().unwrap() >= 1);
    assert!(
        !lease
            .store()
            .write(|w| w.archive_retired(&old_hash))
            .unwrap(),
        "retirement marker must be pruned before stale JarId lookup"
    );

    // An older database snapshot still holding `JarId(jar_path, old_hash)`
    // runs `lookup_class_stub`; nothing may be stored under `old_hash`.
    let db = VlieDatabase::new();
    let stale_jar = old_entry.jar_id(&db);
    let class_path = InternedPath::new(&db, SmolStr::from("stale/Target.class"));
    let _ = lookup_class_stub(&db, stale_jar, class_path);
    vlie_library_index::drain_stub_cache();

    assert!(
        disk_cache::read_class_stub_from_cache(old_hash, "stale/Target.class", &cache_dir)
            .unwrap()
            .is_none(),
        "stale JarId lookup must never persist replaced bytes under the retired hash"
    );
}

/// REQ-3114: while another writer holds the store, `jar_class_index` and
/// `lookup_class_stub` build and return their results without waiting
/// for it and leave the store untouched, so neither query writes the
/// disk cache. Both results reach the store only through the cache
/// writer, once the store frees and the writer flushes.
#[test]
fn the_stub_queries_write_no_disk_cache_inside_a_query() {
    let _guard = WRITE_LOCK_TEST_MUTEX.lock();
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    let (path, hash) = jar_of_classes(
        tmp.path(),
        &[("pure/Plain.class", &minimal_class("pure/Plain"))],
    );
    let cache_dir = disk_cache::default_cache_dir(None);
    assert!(disk_cache::read_archive_index(&hash, None).is_none());
    assert!(
        disk_cache::read_class_stub_from_cache(hash, "pure/Plain.class", &cache_dir)
            .unwrap()
            .is_none()
    );

    let store = vlie_store::Store::shared(&cache_dir).unwrap();
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let hang_guard = std::time::Duration::from_secs(60);
    let holder = std::thread::spawn(move || {
        store.write(|_| {
            held.send(()).unwrap();
            released
                .recv_timeout(hang_guard)
                .expect("lookup did not release its holder");
            Ok(())
        })
    });
    holding.recv().unwrap();

    let db = VlieDatabase::new();
    let jar = JarEntry::new(path, hash).jar_id(&db);
    let index = jar_class_index(&db, jar);
    let stub = lookup_class_stub(
        &db,
        jar,
        InternedPath::new(&db, SmolStr::from("pure/Plain.class")),
    );
    let on_disk = (
        disk_cache::read_archive_index(&hash, None).is_some(),
        disk_cache::read_class_stub_from_cache(hash, "pure/Plain.class", &cache_dir)
            .unwrap()
            .is_some(),
    );
    // A query that wrote would have timed out the holder, whose receiver
    // is gone: the assertions below then name the failure.
    release
        .send(())
        .expect("the lookup finished while its writer was still held");
    holder.join().unwrap().unwrap();

    assert!(index.contains("pure.Plain"));
    assert!(stub.is_some_and(|stub| stub.fqn.ends_with("Plain")));
    assert_eq!(on_disk, (false, false), "a query wrote the disk cache");

    // Waits without a deadline: the store is shared with every test process.
    vlie_library_index::cache_writer::flush(None);
    assert!(disk_cache::read_archive_index(&hash, None).is_some());
    assert!(
        disk_cache::read_class_stub_from_cache(hash, "pure/Plain.class", &cache_dir)
            .unwrap()
            .is_some()
    );
}

#[test]
fn archive_entry_binary_names_preserve_class_identity() {
    for (archive, entry, name) in [
        ("lib.jar", "pkg/Broken.class", "pkg.Broken"),
        ("lib.jar", "Broken.class", "Broken"),
        ("lib.jar", "pkg/Outer$Broken.class", "pkg.Outer$Broken"),
        (
            "lib.jar",
            "META-INF/versions/17/pkg/Broken.class",
            "pkg.Broken",
        ),
        (
            "lib/modules",
            "/java.base/java/lang/Broken.class",
            "java.lang.Broken",
        ),
        (
            "lib/ct.sym",
            "89/java.base/java/lang/Broken.sig",
            "java.lang.Broken",
        ),
        (
            "lib/ct.sym",
            "8/java/lang/Outer$Broken.sig",
            "java.lang.Outer$Broken",
        ),
        ("classes/modules", "pkg/Broken.class", "pkg.Broken"),
        ("classes/ct.sym", "pkg/Broken.class", "pkg.Broken"),
    ] {
        assert_eq!(archive_entry_binary_name(Path::new(archive), entry), name);
    }
}
