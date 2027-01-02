// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use vlie_binary_archives::JarClassIndex;
use vlie_core::ContentHash;
use vlie_library_index::{
    classpath_class_index, classpath_jar_indexes, index_builds, jar_class_index,
    jar_class_references, jar_module, jar_services, lookup_class_stub, prefetch_archives,
};
use vlie_runtime::archive_memo::ArchiveMemo;
use vlie_salsa::{ClasspathInput, InternedPath, JarEntry, VlieDatabase};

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

static DECODE_EVENTS: parking_lot::Mutex<FxHashMap<String, usize>> =
    parking_lot::Mutex::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher));

struct DecodeObserver;

impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for DecodeObserver {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        let field = match event.metadata().target() {
            "vlie_class_file::decode" => "hash",
            "vlie_binary_archives::open" => "path",
            _ => return,
        };
        struct Visitor<'a>(&'a str);
        impl tracing::field::Visit for Visitor<'_> {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                if field.name() == self.0 {
                    *DECODE_EVENTS
                        .lock()
                        .entry(format!("{value:?}"))
                        .or_default() += 1;
                }
            }
        }
        event.record(&mut Visitor(field));
    }
}

fn parse_count(bytes: &[u8]) -> usize {
    install_decode_observer();
    let hash = ContentHash::of_bytes(bytes).to_string();
    DECODE_EVENTS.lock().get(&hash).copied().unwrap_or_default()
}

fn archive_opens(path: &Path) -> usize {
    install_decode_observer();
    DECODE_EVENTS
        .lock()
        .get(path.to_string_lossy().as_ref())
        .copied()
        .unwrap_or_default()
}

/// Eviction takes an archive only when nothing has read any of its
/// classes, in whichever shard, for the given time.
/// A class file of the binary name `name` that holds nothing else, so
/// its parses are counted apart from every other test's.
fn minimal_class(name: &str) -> Vec<u8> {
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
fn jar_of_classes(dir: &Path, classes: &[(&str, &[u8])]) -> (PathBuf, [u8; 16]) {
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
fn runtime_images_skip_zip_metadata_reads() {
    let tmp = TempDir::new().unwrap();
    let image = tmp.path().join("modules");
    std::fs::write(&image, b"runtime image").unwrap();
    let hash = vlie_binary_archives::archive_version_fingerprint(&image);
    let before = archive_opens(&image);
    let jar = JarEntry::new(image.clone(), hash);
    for _ in 0..2 {
        let db = VlieDatabase::new();
        assert!(jar_module(&db, jar.jar_id(&db)).is_none());
        assert!(jar_services(&db, jar.jar_id(&db)).is_empty());
    }
    assert_eq!(archive_opens(&image) - before, 0);
}

#[test]
fn proven_absent_module_uses_one_archive_read() {
    let tmp = TempDir::new().unwrap();
    let (path, hash) = jar_of_classes(
        tmp.path(),
        &[(
            "META-INF/MANIFEST.MF",
            b"Manifest-Version: 1.0\nAutomatic-Module-Name: invalid.name.\n",
        )],
    );
    let before = archive_opens(&path);
    let jar = JarEntry::new(path.clone(), hash);
    for _ in 0..2 {
        let db = VlieDatabase::new();
        assert!(jar_module(&db, jar.jar_id(&db)).is_none());
    }
    assert_eq!(archive_opens(&path) - before, 1);
}

#[test]
fn unreadable_inputs_do_not_invent_external_references() {
    let tmp = TempDir::new().unwrap();
    let db = VlieDatabase::new();
    let key = vlie_class_file::top_level_class_key("external/Other");
    let missing = JarEntry::new(tmp.path().join("missing.jar"), [1; 16]);
    assert!(!jar_class_references(&db, missing.jar_id(&db)).may_name(key));
    let (path, hash) = jar_of_classes(tmp.path(), &[("Bad.class", b"bad")]);
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] = 0; // unreadable local header, unchanged directory
    std::fs::write(&path, bytes).unwrap();
    let bad = JarEntry::new(path, hash);
    assert!(!jar_class_references(&db, bad.jar_id(&db)).may_name(key));
}

/// Two isolated Salsa databases share the process's immutable stub memo.
#[test]
fn separate_databases_share_jar_and_jdk_stubs() {
    install_decode_observer();
    let tmp = TempDir::new().unwrap();
    let bytes = minimal_class("shared/SessionStub");
    let (path, hash) = jar_of_classes(tmp.path(), &[("shared/SessionStub.class", &bytes)]);
    let jar = JarEntry::new(path, hash);
    let first = VlieDatabase::new();
    let second = VlieDatabase::new();
    let lookup = |db: &VlieDatabase, entry: &JarEntry, path: &str| {
        lookup_class_stub(
            db,
            entry.jar_id(db),
            InternedPath::new(db, SmolStr::from(path)),
        )
        .unwrap()
    };
    let barrier = std::sync::Barrier::new(2);
    let (first_stub, second_stub) = std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            let db = VlieDatabase::new();
            barrier.wait();
            lookup(&db, &jar, "shared/SessionStub.class")
        });
        let second = scope.spawn(|| {
            let db = VlieDatabase::new();
            barrier.wait();
            lookup(&db, &jar, "shared/SessionStub.class")
        });
        (first.join().unwrap(), second.join().unwrap())
    });
    assert!(Arc::ptr_eq(&first_stub, &second_stub));
    assert_eq!(parse_count(&bytes), 1);
    let jdk = vlie_binary_archives::jdk_jar_entry();
    if vlie_test_support::lacks("JDK", jdk.is_some()) {
        return;
    }
    if let Some(jdk) = jdk {
        let index = jar_class_index(&first, jdk.jar_id(&first));
        // Use the entry path of a platform class from the platform's own index.
        let class_path = index.class_path_for("java.lang.CharSequence").unwrap();
        let bytes =
            vlie_binary_archives::read_jdk_class(&vlie_binary_archives::detect_jdk(), class_path)
                .unwrap();
        let before = parse_count(&bytes);
        let first_stub = lookup(&first, jdk, class_path);
        let parsed = parse_count(&bytes);
        let second_stub = lookup(&second, jdk, class_path);
        assert!(parsed <= before + 1);
        assert_eq!(parse_count(&bytes), parsed);
        assert!(Arc::ptr_eq(&first_stub, &second_stub));
    }
}

/// REQ-3125: indexing an archive, by a `jar_class_index` query or by the
/// classpath prefetch, reads entry names and parses no class file; a
/// lookup parses exactly the one class it names.
#[test]
fn untouched_class_entries_are_never_parsed() {
    install_decode_observer();
    let parses = parse_count;
    // Parses are counted by content, so no other test may hold these names.
    let classes: Vec<(String, Vec<u8>)> = ["A", "B", "C"]
        .iter()
        .map(|name| {
            (
                format!("lazy/Counted{name}.class"),
                minimal_class(&format!("lazy/Counted{name}")),
            )
        })
        .collect();
    let jar_classes: Vec<(&str, &[u8])> = classes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let total = |classes: &[(String, Vec<u8>)]| {
        classes
            .iter()
            .map(|(_, bytes)| parses(bytes))
            .sum::<usize>()
    };

    let tmp = TempDir::new().unwrap();
    let (path, hash) = jar_of_classes(tmp.path(), &jar_classes);
    let db = VlieDatabase::new();
    let jar = JarEntry::new(path, hash).jar_id(&db);
    let index = jar_class_index(&db, jar);
    assert!(index.contains("lazy.CountedA") && index.contains("lazy.CountedC"));
    assert_eq!(total(&classes), 0);

    let looked_up = lookup_class_stub(
        &db,
        jar,
        InternedPath::new(&db, SmolStr::from("lazy/CountedB.class")),
    );
    assert!(looked_up.is_some());
    assert_eq!(parses(&classes[1].1), 1);
    assert_eq!(total(&classes), 1);
}

/// REQ-3125: the classpath prefetch indexes an archive and parses no
/// class file of it.
#[test]
fn the_prefetch_parses_no_class_entry() {
    install_decode_observer();
    let parses = parse_count;
    let classes: Vec<Vec<u8>> = ["A", "B"]
        .iter()
        .map(|name| minimal_class(&format!("prefetched/Counted{name}")))
        .collect();
    let tmp = TempDir::new().unwrap();
    let (path, hash) = jar_of_classes(
        tmp.path(),
        &[
            ("prefetched/A.class", &classes[0]),
            ("prefetched/B.class", &classes[1]),
        ],
    );
    let builds = index_builds().class_indexes;
    prefetch_archives(vec![JarEntry::new(path, hash)], 2).join();
    assert!(index_builds().class_indexes > builds);
    assert_eq!(classes.iter().map(|bytes| parses(bytes)).sum::<usize>(), 0);
}

fn make_test_jar() -> Vec<u8> {
    let buf = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buf);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);

    // Add a minimal class file (just the magic number and version)
    let class_bytes = b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34";
    zip.start_file("Test.class", options).unwrap();
    zip.write_all(class_bytes).unwrap();

    zip.finish().unwrap().into_inner()
}

#[test]
fn class_stub_cache_miss_reads_from_jar() {
    let db = VlieDatabase::new();
    let jar_bytes = make_test_jar();
    let tmp = TempDir::new().unwrap();
    let jar_path = tmp.path().join("test.jar");
    std::fs::write(&jar_path, &jar_bytes).unwrap();

    let jar = JarEntry::new(
        jar_path,
        *vlie_core::ContentHash::of_archive_bytes(&jar_bytes).as_bytes(),
    )
    .jar_id(&db);
    let class_path = InternedPath::new(&db, SmolStr::from("Test.class"));

    let result = lookup_class_stub(&db, jar, class_path)
        .expect("an incomplete class file has a named unreadable stub");
    assert_eq!(result.fqn, "Test");
    assert!(result.parse_failed());
    assert!(
        result
            .rejected_at(&vlie_core::TargetVersions::default())
            .is_some()
    );
}

#[test]
fn jar_class_index_builds_from_jar() {
    let db = VlieDatabase::new();
    let jar_bytes = make_test_jar();
    let tmp = TempDir::new().unwrap();
    let jar_path = tmp.path().join("test.jar");
    std::fs::write(&jar_path, &jar_bytes).unwrap();

    let jar = JarEntry::new(
        jar_path,
        *vlie_core::ContentHash::of_archive_bytes(&jar_bytes).as_bytes(),
    )
    .jar_id(&db);

    let index = jar_class_index(&db, jar);
    assert!(!index.is_empty());
    assert!(index.contains("Test"));
}

/// Concurrent misses for one archive must build it once and share the
/// result. Before the memo handed out an `Arc<OnceLock>` slot, the build ran
/// *outside* the map lock, so N simultaneous misses each indexed the same
/// archive independently — N times the CPU and transient memory for the
/// ~30k-class JDK image, and N racing writers of the same on-disk index.
///
/// `Arc::ptr_eq` across every thread is the observable form of "built once":
/// each independent build would have produced its own allocation.
#[test]
fn concurrent_index_misses_build_once() {
    let tmp = TempDir::new().unwrap();
    let jar_path = tmp.path().join("single-flight.jar");
    std::fs::write(&jar_path, make_test_jar()).unwrap();

    const THREADS: usize = 8;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));
    let indexes: Vec<Arc<JarClassIndex>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let barrier = barrier.clone();
                let path = jar_path.clone();
                scope.spawn(move || {
                    // Release every thread into the miss at once, so the old
                    // build-outside-the-lock path really does race.
                    barrier.wait();
                    {
                        let db = VlieDatabase::new();
                        let hash = *vlie_runtime::hash_archive(&path).unwrap().as_bytes();
                        jar_class_index(&db, JarEntry::new(path, hash).jar_id(&db))
                    }
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let first = &indexes[0];
    for (i, idx) in indexes.iter().enumerate() {
        assert!(
            Arc::ptr_eq(first, idx),
            "thread {i} got a separately built index — the build is not single-flight"
        );
    }
    // Guard against the assertion above passing on a shared *empty* index.
    assert!(first.contains("Test"));
}

/// REQ-3120: a cancelled prefetch leaves demand lookups building on
/// their own, and the results match a joined one's.
#[test]
fn a_cancelled_prefetch_leaves_demand_lookups_authoritative() {
    let tmp = TempDir::new().unwrap();
    let archives: Vec<JarEntry> = (0..3)
        .map(|i| {
            let path = tmp.path().join(format!("cancelled-{i}.jar"));
            std::fs::write(&path, make_test_jar()).unwrap();
            JarEntry::new(path, [0; 16])
        })
        .collect();
    let prefetch = prefetch_archives(archives.clone(), 4);
    prefetch.cancel();
    prefetch.join();

    let db = VlieDatabase::new();
    for archive in &archives {
        assert!(jar_class_index(&db, archive.jar_id(&db)).contains("Test"));
    }
}

/// REQ-3117: a build that unwinds leaves its key's slot empty and the map
/// lock usable, so the next caller builds again and every later caller
/// shares that build.
#[test]
fn an_unwound_build_is_retried_by_the_next_caller() {
    let memo = ArchiveMemo::new(2);
    let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memo.get_or_init(7, || -> Arc<u32> { panic!("the index build failed") })
    }));
    assert!(unwound.is_err());

    let built = memo.get_or_init(7, || Arc::new(1));
    assert_eq!(*built, 1);
    let shared = memo.get_or_init(7, || -> Arc<u32> {
        panic!("a built slot must not build again")
    });
    assert!(Arc::ptr_eq(&built, &shared));
}

/// Verifies that changing `ClasspathInput` (via Salsa setter) triggers
/// A jar containing one class named `fqn`, so two jars can be given the
/// same class name to exercise classpath shadowing.
fn make_jar_with(fqn: &str) -> Vec<u8> {
    let buf = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buf);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file(format!("{}.class", fqn.replace('.', "/")), options)
        .unwrap();
    zip.write_all(b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34").unwrap();
    zip.finish().unwrap().into_inner()
}

/// A jar containing one class per name in `fqns`, for tests that need
/// several classes indexed together (e.g. checking a package-level
/// scan sees only the direct ones).
fn make_jar_with_many(fqns: &[&str]) -> Vec<u8> {
    let buf = Cursor::new(Vec::new());
    let mut zip = zip::ZipWriter::new(buf);
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for fqn in fqns {
        zip.start_file(format!("{}.class", fqn.replace('.', "/")), options)
            .unwrap();
        zip.write_all(b"\xCA\xFE\xBA\xBE\x00\x00\x00\x34").unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn classpath_of(db: &VlieDatabase, jars: &[std::path::PathBuf]) -> ClasspathInput {
    let entries: Vec<JarEntry> = jars
        .iter()
        .map(|p| {
            JarEntry::new(
                p.clone(),
                *vlie_runtime::hash_archive(p).unwrap().as_bytes(),
            )
        })
        .collect();
    ClasspathInput::new(db, Arc::from(entries.as_slice()))
}

/// The merged map answers with the *first* archive that carries a class,
/// which is what the JVM does: an earlier classpath entry shadows a
/// same-named class in a later one. The per-archive scan this replaced got
/// that from iteration order; the merged map has to get it from insertion
/// order, so it is worth pinning.
#[test]
fn merged_index_resolves_to_the_first_archive_that_has_the_class() {
    let db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let first = tmp.path().join("first.jar");
    let second = tmp.path().join("second.jar");
    std::fs::write(&first, make_jar_with("com.example.Dup")).unwrap();
    std::fs::write(&second, make_jar_with("com.example.Dup")).unwrap();

    let classpath = classpath_of(&db, &[first, second]);
    let index = classpath_class_index(&db, classpath);

    let location = index
        .location("com.example.Dup")
        .expect("the class is on the classpath");
    assert_eq!(location.jar_index, 0, "the earlier jar must win");
    assert_eq!(location.class_path, "com/example/Dup.class");
}

/// Absence from the merged map is a complete answer — the negative caching
/// the per-archive scan could not provide, since it had to consult every
/// archive before concluding "no".
#[test]
fn relocated_facade_is_imported_from_its_kotlin_package() {
    let db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let jar = tmp.path().join("relocated.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("jvm/Top.class", options).unwrap();
    zip.start_file("META-INF/test.kotlin_module", options)
        .unwrap();
    for word in [3u32, 2, 4, 0, 0] {
        zip.write_all(&word.to_be_bytes()).unwrap();
    }
    // Package "src", JVM short name "Top", JVM package table index 0.
    zip.write_all(b"\x0a\x0c\x0a\x03src\x2a\x03Top\x30\x00\x1a\x03jvm")
        .unwrap();
    zip.finish().unwrap();
    let index = classpath_class_index(&db, classpath_of(&db, &[jar]));
    assert_eq!(index.kotlin_facade_candidates("src"), ["jvm.Top"]);
    assert!(index.kotlin_facade_candidates("jvm").is_empty());
    assert!(index.may_have_kotlin_facades("src"));
    assert!(!index.may_have_kotlin_facades("jvm"));
}

/// `classes_in_package` is the candidate-scan `classpath_package_member`
/// (in `vlie-declaration-index`) needs to find a Kotlin top-level function's
/// synthetic file-facade class — Kotlin source never names it, so it
/// can't be found by exact-name lookup the way an ordinary type is.
/// Must return only *direct* children of the package (never a
/// subpackage's class, and never a class from an unrelated package that
/// merely shares a prefix).
#[test]
fn classes_in_package_lists_only_direct_children() {
    let db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let jar = tmp.path().join("lib.jar");
    std::fs::write(
        &jar,
        make_jar_with_many(&[
            "kotlinx.coroutines.BuildersKt",
            "kotlinx.coroutines.channels.ChannelsKt",
            "kotlinx.coroutinesx.Unrelated",
        ]),
    )
    .unwrap();

    let index = classpath_class_index(&db, classpath_of(&db, &[jar]));
    let mut direct = index.classes_in_package("kotlinx.coroutines");
    direct.sort_unstable();

    assert_eq!(direct, vec!["BuildersKt"]);
}

/// REQ-8541, issue #508: `classpath_package_member` takes the first match
/// from `classes_in_package`, so the list must come back in the same
/// order on every run, whatever order the archive's index iterates in.
#[test]
fn classes_in_package_returns_names_sorted() {
    let db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let jar = tmp.path().join("lib.jar");
    let names: Vec<String> = (0..12).map(|i| format!("Facade{i:02}Kt")).collect();
    let fqns: Vec<String> = names.iter().rev().map(|n| format!("p.{n}")).collect();
    let fqn_refs: Vec<&str> = fqns.iter().map(String::as_str).collect();
    std::fs::write(&jar, make_jar_with_many(&fqn_refs)).unwrap();

    let index = classpath_class_index(&db, classpath_of(&db, &[jar]));

    assert_eq!(index.classes_in_package("p"), names);
}

/// The merged map is derived per classpath, so changing the classpath must
/// rebuild it. A batch run never mutates an input, so this is invisible to
/// every benchmark and only surfaces in the LSP as a wrong answer.
#[test]
fn classpath_change_invalidates_the_merged_index() {
    let mut db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let first = tmp.path().join("first.jar");
    let second = tmp.path().join("second.jar");
    std::fs::write(&first, make_jar_with("com.example.Only")).unwrap();
    std::fs::write(&second, make_jar_with("com.example.Added")).unwrap();

    let classpath = classpath_of(&db, std::slice::from_ref(&first));
    db.set_classpath(classpath);
    let before = classpath_class_index(&db, classpath);
    assert!(before.location("com.example.Added").is_none());
    assert_eq!(
        before.kotlin_facade_candidates("com.example"),
        ["com.example.Only"]
    );

    let entries = vec![
        JarEntry::new(
            first.clone(),
            *vlie_runtime::hash_archive(&first).unwrap().as_bytes(),
        ),
        JarEntry::new(
            second.clone(),
            *vlie_runtime::hash_archive(&second).unwrap().as_bytes(),
        ),
    ];
    use salsa::Setter;
    classpath
        .set_jars(&mut db)
        .to(Arc::from(entries.as_slice()));

    let after = classpath_class_index(&db, classpath);
    assert!(
        after.location("com.example.Added").is_some(),
        "the merged index served a stale answer after the classpath changed"
    );
    assert!(after.location("com.example.Only").is_some());

    let fresh = VlieDatabase::new();
    let fresh_classpath = classpath_of(&fresh, &[first, second]);
    let fresh_index = classpath_class_index(&fresh, fresh_classpath);
    assert_eq!(
        after.kotlin_facade_candidates("com.example"),
        fresh_index.kotlin_facade_candidates("com.example")
    );
}

/// re-computation of `classpath_jar_indexes`.
#[test]
fn classpath_change_invalidates_jar_indexes() {
    let mut db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let jar_path = tmp.path().join("lib.jar");
    let jar_bytes = make_test_jar();
    std::fs::write(&jar_path, &jar_bytes).unwrap();

    let entry = JarEntry::new(
        jar_path,
        *vlie_core::ContentHash::of_archive_bytes(&jar_bytes).as_bytes(),
    );
    let jars1: Arc<[JarEntry]> = Arc::from(vec![entry].as_slice());
    let classpath = ClasspathInput::new(&db, jars1);
    db.set_classpath(classpath);

    let indexes1 = classpath_jar_indexes(&db, classpath);
    assert_eq!(indexes1.len(), 1, "one jar in classpath");

    // Extend classpath with a second (non-existent) JAR.
    let extra = JarEntry::new(tmp.path().join("extra.jar"), [3u8; 16]);
    let jars2: Arc<[JarEntry]> = Arc::from(vec![classpath.jars(&db)[0].clone(), extra].as_slice());
    use salsa::Setter;
    classpath.set_jars(&mut db).to(jars2);

    let indexes2 = classpath_jar_indexes(&db, classpath);
    assert_eq!(
        indexes2.len(),
        2,
        "classpath change must invalidate and re-run the query"
    );
}

fn unique_jar(dir: &Path, entries: &[&str]) -> (PathBuf, [u8; 16]) {
    let classes: Vec<_> = entries
        .iter()
        .map(|&name| (name, b"class".as_slice()))
        .collect();
    jar_of_classes(dir, &classes)
}

#[test]
fn replacement_index_keeps_class_reference_facts_conservative() {
    let tmp = TempDir::new().unwrap();
    let (archive, old_hash) = unique_jar(tmp.path(), &["replacement/Original.class"]);
    unique_jar(tmp.path(), &["replacement/Changed.class"]);
    let db = VlieDatabase::new();
    let entry = JarEntry::new(archive, old_hash);
    let references = jar_class_references(&db, entry.jar_id(&db));
    assert!(references.may_name(vlie_class_file::top_level_class_key("external/Other")));
}

#[test]
fn replacement_index_never_fills_the_merged_cache_for_the_old_archive() {
    let tmp = TempDir::new().unwrap();
    let (archive, old_hash) = unique_jar(tmp.path(), &["replacement/Original.class"]);
    let old_archive = std::fs::read(&archive).unwrap();
    let (_, new_hash) = unique_jar(tmp.path(), &["replacement/Changed.class"]);
    assert_ne!(old_hash, new_hash);
    let entry = JarEntry::new(archive.clone(), old_hash);
    let first = VlieDatabase::new();
    let classpath = ClasspathInput::new(&first, Arc::from([entry.clone()]));
    let index = classpath_class_index(&first, classpath);
    assert!(index.location("replacement.Changed").is_some());
    assert!(index.location("replacement.Original").is_none());

    std::fs::write(&archive, old_archive).unwrap();
    let second = VlieDatabase::new();
    let classpath = ClasspathInput::new(&second, Arc::from([entry]));
    let index = classpath_class_index(&second, classpath);
    assert!(index.location("replacement.Original").is_some());
    assert!(index.location("replacement.Changed").is_none());
}

#[test]
fn kotlin_presence_in_a_multi_release_jar_is_keyed_by_release() {
    let _lease = vlie_library_index::open_stub_cache();
    let tmp = TempDir::new().unwrap();
    let base = minimal_class("release/Presence");
    let mut kotlin = base.clone();
    kotlin.extend_from_slice(b"Lkotlin/Metadata;");
    let (path, hash) = jar_of_classes(
        tmp.path(),
        &[
            (
                "META-INF/MANIFEST.MF",
                b"Manifest-Version: 1.0\nMulti-Release: true\n",
            ),
            ("release/Presence.class", &base),
            ("META-INF/versions/11/release/Presence.class", &kotlin),
        ],
    );
    let db = VlieDatabase::new();
    let at_eight = JarEntry::at_release(path.clone(), hash, 8).jar_id(&db);
    let at_eleven = JarEntry::at_release(path, hash, 11).jar_id(&db);
    assert!(vlie_library_index::jar_callable_index(&db, at_eight).is_none());
    vlie_library_index::drain_stub_cache();
    assert!(vlie_library_index::jar_callable_index(&db, at_eleven).is_some());
}

/// REQ-3120: the public prefetch and demand query share one class index per
/// archive and release, even when they start together.
#[test]
fn warming_and_demand_share_one_index_per_archive_and_release() {
    let tmp = TempDir::new().unwrap();
    let (path, hash) = jar_of_classes(tmp.path(), &[("Test.class", &minimal_class("Test"))]);
    let entry = JarEntry::new(path.clone(), hash);
    let released = JarEntry::at_release(path.clone(), hash, 8);
    let db = VlieDatabase::new();
    let barrier = std::sync::Barrier::new(2);
    let before = archive_opens(&path);
    let demanded = std::thread::scope(|scope| {
        let warm = scope.spawn(|| {
            barrier.wait();
            prefetch_archives(vec![entry.clone()], 1).join();
        });
        barrier.wait();
        let demanded = jar_class_index(&db, entry.jar_id(&db));
        warm.join().unwrap();
        demanded
    });
    let another_db = VlieDatabase::new();
    let reused = jar_class_index(&another_db, entry.jar_id(&another_db));
    assert!(Arc::ptr_eq(&demanded, &reused));
    assert!(demanded.contains("Test"));
    assert_eq!(
        archive_opens(&path) - before,
        1,
        "one build serves prefetch and demand"
    );

    let before = archive_opens(&path);
    prefetch_archives(vec![released.clone()], 1).join();
    assert_eq!(
        archive_opens(&path) - before,
        1,
        "the release is warmed before demand"
    );
    let demanded_release = jar_class_index(&db, released.jar_id(&db));
    let reused_release = jar_class_index(&another_db, released.jar_id(&another_db));
    assert!(Arc::ptr_eq(&demanded_release, &reused_release));
    assert_eq!(archive_opens(&path) - before, 1);
    assert!(
        !Arc::ptr_eq(&demanded, &demanded_release),
        "a release view is a separate slot"
    );
}

#[test]
fn is_jimage_path_detects_modules() {
    let tmp = TempDir::new().unwrap();
    let (fixture, _) = jar_of_classes(tmp.path(), &[("META-INF/services/p.Svc", b"p.Impl\n")]);
    let image = tmp.path().join("java/lib/modules");
    let jar = tmp.path().join("java/jre/lib/rt.jar");
    for path in [&image, &jar] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(&fixture, path).unwrap();
    }
    assert!(vlie_library_index::archive_service_providers(&image, "p.Svc").is_empty());
    assert_eq!(
        vlie_library_index::archive_service_providers(&jar, "p.Svc"),
        ["p.Impl"]
    );
}

#[test]
fn merged_index_reports_absent_classes_and_packages() {
    let db = VlieDatabase::new();
    let tmp = TempDir::new().unwrap();
    let jar = tmp.path().join("lib.jar");
    std::fs::write(&jar, make_jar_with("com.example.deep.Thing")).unwrap();
    let classpath = classpath_of(&db, &[jar]);
    let archive = jar_class_index(&db, classpath.jars(&db)[0].jar_id(&db));
    assert!(archive.module_facades().is_none());
    assert_eq!(archive.builtin_facades().count(), 0);
    let index = classpath_class_index(&db, classpath);
    assert_eq!(
        index.kotlin_facade_candidates("com.example.deep"),
        ["com.example.deep.Thing"]
    );
    assert!(index.may_have_kotlin_facades("com.example.deep"));
    assert!(!index.may_have_kotlin_facades("com.example"));
    assert!(!index.may_have_kotlin_facades("org.other"));
    assert!(index.location("com.example.deep.Nope").is_none());
    assert!(index.location("org.other.Thing").is_none());
    assert!(index.has_package("com.example.deep"));
    assert!(index.has_package("com.example"));
    assert!(index.has_package("com"));
    assert!(!index.has_package("com.example.shallow"));
    assert!(!index.has_package("org"));
    assert!(index.has_package(""));
    assert!(!vlie_library_index::MergedClassIndex::default().has_package(""));
}

#[test]
fn facade_fallback_uses_qualified_names_indexed_by_package() {
    let tmp = TempDir::new().unwrap();
    let mapped_dir = tmp.path().join("mapped");
    let unmapped_dir = tmp.path().join("unmapped");
    std::fs::create_dir_all(&mapped_dir).unwrap();
    std::fs::create_dir_all(&unmapped_dir).unwrap();
    // An empty module mapping (version 2.4.0, flags zero) is complete and
    // deliberately declares no file facades in the first archive.
    let module: Vec<u8> = [3u32, 2, 4, 0, 0]
        .into_iter()
        .flat_map(u32::to_be_bytes)
        .collect();
    let (mapped, _) = jar_of_classes(
        &mapped_dir,
        &[
            ("p/Shadowed.class", &minimal_class("p/Shadowed")),
            ("META-INF/first.kotlin_module", &module),
        ],
    );
    let (unmapped, _) = jar_of_classes(
        &unmapped_dir,
        &[
            ("p/Shadowed.class", &minimal_class("p/Shadowed")),
            ("p/Facade.class", &minimal_class("p/Facade")),
            ("p/child/Nested.class", &minimal_class("p/child/Nested")),
            ("other/Unrelated.class", &minimal_class("other/Unrelated")),
            ("DefaultFacade.class", &minimal_class("DefaultFacade")),
        ],
    );
    let db = VlieDatabase::new();
    let classpath = classpath_of(&db, &[mapped, unmapped]);
    let first = jar_class_index(&db, classpath.jars(&db)[0].jar_id(&db));
    let other = jar_class_index(&db, classpath.jars(&db)[1].jar_id(&db));
    assert!(first.module_facades().unwrap().is_empty());
    assert!(other.module_facades().is_none());
    let index = classpath_class_index(&db, classpath);
    assert_eq!(index.classes_in_package("p"), ["Facade", "Shadowed"]);
    assert_eq!(index.copies("p.Shadowed").count(), 2);
    assert_eq!(index.location("p.Shadowed").unwrap().jar_index, 0);
    assert_eq!(index.kotlin_facade_candidates("p"), ["p.Facade"]);
    assert_eq!(index.kotlin_facade_candidates(""), ["DefaultFacade"]);
    assert!(index.kotlin_facade_candidates("absent").is_empty());
}

#[test]
fn memory_archives_supply_indexes_stubs_symbols_and_metadata_after_replacement() {
    use vlie_class_file::class_references::top_level_class_key;
    use vlie_library_index::jar_symbol_index;
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
    };

    let mut db = TestDb::new();
    let first = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/First",
        super_internal: "other/Base",
        methods: &[ClassMemberSpec {
            name: "answer",
            descriptor: "()I",
            ..Default::default()
        }],
        ..Default::default()
    });
    let manifest = b"Manifest-Version: 1.0\nAutomatic-Module-Name: lib.memory\n\n";
    install_class_archive(
        &mut db,
        "lib-memory.jar",
        &[
            ("lib/First.class", &first),
            ("META-INF/MANIFEST.MF", manifest),
            (
                "META-INF/services/lib.Service",
                b"lib.First\n# comment\nlib.First\n",
            ),
        ],
    );
    let cp = db.db().classpath().unwrap();
    let jar = cp.jars(db.db())[0].jar_id(db.db());
    let first_hash = jar.hash(db.db());
    let index = jar_class_index(db.db(), jar);
    assert!(index.contains("lib.First"));
    let path = InternedPath::new(db.db(), SmolStr::new("lib/First.class"));
    let stub = lookup_class_stub(db.db(), jar, path).unwrap();
    assert_eq!(stub.fqn, "lib.First");
    assert_eq!(jar_module(db.db(), jar).unwrap().name, "lib.memory");
    assert_eq!(
        jar_services(db.db(), jar)["lib.Service"],
        [SmolStr::new("lib.First")]
    );
    assert!(jar_class_references(db.db(), jar).may_name(top_level_class_key("other/Base")));
    assert!(
        jar_symbol_index(db.db(), jar)
            .search(fst::automaton::Str::new("answer"))
            .any(|entry| entry.name == "answer")
    );

    let second = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/Second",
        ..Default::default()
    });
    install_class_archive(&mut db, "lib-memory.jar", &[("lib/Second.class", &second)]);
    let cp = db.db().classpath().unwrap();
    assert_eq!(cp.jars(db.db()).len(), 1);
    let jar = cp.jars(db.db())[0].jar_id(db.db());
    assert_ne!(jar.hash(db.db()), first_hash);
    let index = jar_class_index(db.db(), jar);
    assert!(index.contains("lib.Second"));
    assert!(!index.contains("lib.First"));
    assert!(jar_services(db.db(), jar).is_empty());
    assert!(
        !jar_symbol_index(db.db(), jar)
            .search(fst::automaton::Str::new("answer"))
            .any(|entry| entry.name == "answer")
    );
    assert_eq!(stub.fqn, "lib.First");
}

#[test]
fn memory_archive_distinguishes_unreadable_wrong_class_and_missing_entries() {
    use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};
    let mut db = TestDb::new();
    let class = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Other",
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        "memory-errors.jar",
        &[
            ("p/Broken.class", b"not a class"),
            ("p/Wrong.class", &class),
        ],
    );
    let cp = db.db().classpath().unwrap();
    let jar = cp.jars(db.db())[0].jar_id(db.db());
    let index = jar_class_index(db.db(), jar);
    assert!(index.contains("p.Broken"));
    assert!(index.contains("p.Wrong"));
    let read =
        |name| lookup_class_stub(db.db(), jar, InternedPath::new(db.db(), SmolStr::new(name)));
    assert!(read("p/Broken.class").unwrap().parse_failed());
    assert!(read("p/Wrong.class").is_none());
    assert!(read("p/Missing.class").is_none());
}

#[test]
fn memory_archives_with_jdk_basenames_never_read_host_disk_and_revalidate_in_place() {
    use tempfile::TempDir;
    use vlie_class_file::class_references::top_level_class_key;
    use vlie_library_index::{
        classpath_class_references, jdk_has_class_at, jdk_module_archive_for_platform,
        jdk_module_archive_for_release, jdk_module_descriptors_for_archive,
        jdk_proprietary_packages,
    };
    use vlie_salsa::PlatformArchive;
    use vlie_test_mocks::{ClassFileSpec, TestDb, class_file_bytes, install_class_archive};

    let temp = TempDir::new().unwrap();
    let modules_path = temp.path().join("modules");
    let ct_sym_path = temp.path().join("ct.sym");
    let rt_jar_path = temp.path().join("rt.jar");
    let disk_only = class_file_bytes(&ClassFileSpec {
        internal_name: "disk/Poison",
        ..Default::default()
    });
    let disk_zip = {
        use std::io::{Cursor, Write as _};
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "disk/Poison.class",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&disk_only).unwrap();
        zip.finish().unwrap().into_inner()
    };
    std::fs::write(&modules_path, b"not-a-jimage-on-disk").unwrap();
    std::fs::write(&ct_sym_path, &disk_zip).unwrap();
    std::fs::write(&rt_jar_path, &disk_zip).unwrap();

    let first = class_file_bytes(&ClassFileSpec {
        internal_name: "mem/Alpha",
        super_internal: "ext/SuperAlpha",
        ..Default::default()
    });
    let second = class_file_bytes(&ClassFileSpec {
        internal_name: "mem/Beta",
        super_internal: "ext/SuperBeta",
        ..Default::default()
    });
    let third = class_file_bytes(&ClassFileSpec {
        internal_name: "mem/Gamma",
        ..Default::default()
    });

    let mut db = TestDb::new();
    let modules_name = modules_path.to_string_lossy().into_owned();
    let ct_sym_name = ct_sym_path.to_string_lossy().into_owned();
    let rt_jar_name = rt_jar_path.to_string_lossy().into_owned();
    install_class_archive(&mut db, &modules_name, &[("mem/Alpha.class", &first)]);
    install_class_archive(&mut db, &ct_sym_name, &[("mem/Beta.class", &second)]);
    install_class_archive(&mut db, &rt_jar_name, &[("mem/Gamma.class", &third)]);

    let cp = db.db().classpath().unwrap();
    let entries = cp.jars(db.db()).clone();
    for entry in entries.iter() {
        assert!(entry.is_in_memory());
        assert!(!entry.jdk_platform);
        assert!(!entry.is_jdk_runtime_image());
        assert!(!entry.is_jdk_ct_sym());
        assert_eq!(jdk_has_class_at(entry, &entries, 17, "mem.Alpha"), None);
        assert_eq!(jdk_has_class_at(entry, &entries, 17, "disk.Poison"), None);
    }

    assert!(jdk_proprietary_packages(db.db()).is_empty());
    assert!(jdk_module_archive_for_release(db.db(), None).is_none());
    assert!(jdk_module_archive_for_release(db.db(), Some(17)).is_none());
    assert!(
        jdk_module_archive_for_platform(
            db.db(),
            &PlatformArchive {
                path: modules_path,
                release: None,
            },
            Some(17),
        )
        .is_none()
    );
    assert!(
        jdk_module_archive_for_platform(
            db.db(),
            &PlatformArchive {
                path: ct_sym_path,
                release: Some(17),
            },
            Some(17),
        )
        .is_none()
    );

    let modules_jar = entries[0].jar_id(db.db());
    let ct_sym_jar = entries[1].jar_id_at_release(db.db(), Some(17));
    assert!(jdk_module_descriptors_for_archive(db.db(), modules_jar).is_empty());
    assert!(jdk_module_descriptors_for_archive(db.db(), ct_sym_jar).is_empty());
    assert!(jar_class_index(db.db(), modules_jar).contains("mem.Alpha"));
    assert!(!jar_class_index(db.db(), modules_jar).contains("disk.Poison"));
    assert!(jar_class_index(db.db(), ct_sym_jar).contains("mem.Beta"));
    assert!(!jar_class_index(db.db(), ct_sym_jar).contains("disk.Poison"));

    let refs = classpath_class_references(db.db(), cp);
    assert!(refs.may_name(top_level_class_key("ext/SuperAlpha")));
    assert!(refs.may_name(top_level_class_key("ext/SuperBeta")));

    // Replace the `modules` and `ct.sym` memory entries under the exact same logical paths.
    let replaced_class = class_file_bytes(&ClassFileSpec {
        internal_name: "mem/Replaced",
        super_internal: "ext/SuperReplaced",
        ..Default::default()
    });
    install_class_archive(
        &mut db,
        &modules_name,
        &[("mem/Replaced.class", &replaced_class)],
    );
    install_class_archive(
        &mut db,
        &ct_sym_name,
        &[("mem/Replaced.class", &replaced_class)],
    );
    let replaced_cp = db.db().classpath().unwrap();
    let replaced_entries = replaced_cp.jars(db.db()).clone();

    let new_modules_jar = replaced_entries[0].jar_id(db.db());
    let new_ct_sym_jar = replaced_entries[1].jar_id(db.db());
    assert!(jar_class_index(db.db(), new_modules_jar).contains("mem.Replaced"));
    assert!(!jar_class_index(db.db(), new_modules_jar).contains("mem.Alpha"));
    assert!(jar_class_index(db.db(), new_ct_sym_jar).contains("mem.Replaced"));
    assert!(!jar_class_index(db.db(), new_ct_sym_jar).contains("mem.Beta"));
    let new_refs = classpath_class_references(db.db(), replaced_cp);
    assert!(new_refs.may_name(top_level_class_key("ext/SuperReplaced")));
    assert!(!new_refs.may_name(top_level_class_key("ext/SuperAlpha")));
}
