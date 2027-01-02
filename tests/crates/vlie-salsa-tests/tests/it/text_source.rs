// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};

use salsa::{Database as _, Durability, Setter as _};
use smol_str::SmolStr;
use vlie_core::{FileId, Language, UndecodableSequence};

use parking_lot::Mutex;
use std::sync::Arc;
use vlie_core::{ContentHash, Undecodable};
use vlie_salsa::{CallCancellation, Db, SourceFile, VfsChange, VlieDatabase, apply_vfs_changes};
use vlie_salsa::{LazyText, LazyTextError, SourceText, TextLoad, TextLoader};
use vlie_test_mocks::{MemoryTextLoader, database_with_logs};

struct CountingLoader {
    calls: AtomicUsize,
    outcome: Box<dyn Fn(ContentHash) -> TextLoad + Send + Sync>,
}

impl CountingLoader {
    fn new(outcome: impl Fn(ContentHash) -> TextLoad + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            outcome: Box::new(outcome),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::Acquire)
    }
}

impl TextLoader for CountingLoader {
    fn load(&self, expected_hash: ContentHash) -> TextLoad {
        self.calls.fetch_add(1, Ordering::AcqRel);
        (self.outcome)(expected_hash)
    }
}

#[salsa::tracked(returns(copy))]
fn hash_only_query(db: &dyn Db, file: SourceFile) -> ContentHash {
    file.content_hash(db)
}

#[salsa::tracked(returns(clone))]
fn text_and_undecodable_query(
    db: &dyn Db,
    file: SourceFile,
) -> (Arc<str>, Option<Arc<Undecodable>>) {
    (Arc::clone(file.content(db)), file.undecodable(db))
}

#[test]
fn lazy_file_loads_once_across_concurrent_readers_and_skips_disk_for_hash_only_queries() {
    let text = "class Lazy { /* \u{FFFD} */ }";
    let hash = ContentHash::of(text);
    let undecodable = Some(Arc::new(Undecodable {
        encoding: SmolStr::new("UTF-8"),
        sequences: Box::from([UndecodableSequence {
            offset: 16,
            bytes: Box::from([0xFF].as_slice()),
        }]),
    }));
    let returned_undecodable = undecodable.clone();
    let loader = CountingLoader::new(move |_| TextLoad::Loaded {
        content: Arc::from(text),
        undecodable: returned_undecodable.clone(),
    });

    assert_eq!(
        LazyText::try_new(ContentHash::UNKNOWN, loader.clone()).unwrap_err(),
        LazyTextError::UnknownHash
    );
    let lazy = LazyText::try_new(hash, loader.clone()).unwrap();

    let mut db = VlieDatabase::new();
    let id = FileId::new(1);
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create_lazy(
            id,
            lazy,
            Language::Java,
            SmolStr::new("src/Lazy.java"),
            Durability::MEDIUM,
        )],
    );
    let sf = db.lookup_file(id).unwrap();

    // Queries that read only content_hash/path/language never load text.
    assert_eq!(hash_only_query(&db, sf), hash);
    assert_eq!(loader.calls(), 0);
    assert!(!sf.is_loaded(&db));

    // `VfsChange::writes` must not trigger a lazy disk read.
    let modify_same = VfsChange::modify(id, Arc::from(text), Durability::MEDIUM);
    assert!(modify_same.writes(&db));
    assert_eq!(loader.calls(), 0);
    assert!(!sf.is_loaded(&db));

    // Rebuilding the database preserves laziness without loading text.
    let rebuilt = db.rebuild_into(VlieDatabase::new());
    assert_eq!(loader.calls(), 0);
    assert!(!rebuilt.lookup_file(id).unwrap().is_loaded(&rebuilt));

    // Concurrent readers across database clones load at most once.
    let start = Arc::new(Barrier::new(4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let snap = db.clone();
            let start = Arc::clone(&start);
            std::thread::spawn(move || {
                start.wait();
                text_and_undecodable_query(&snap, sf)
            })
        })
        .collect();
    for handle in handles {
        let (loaded_text, loaded_undecodable) = handle.join().unwrap();
        assert_eq!(loaded_text.as_ref(), text);
        assert_eq!(loaded_undecodable, undecodable);
    }
    assert_eq!(loader.calls(), 1, "concurrent cold load must run once");
    assert!(sf.is_loaded(&db));

    // Rebuilt database shares the cached slot and pays zero extra loads.
    assert_eq!(
        rebuilt.lookup_file(id).unwrap().content(&rebuilt).as_ref(),
        text
    );
    assert_eq!(loader.calls(), 1);
}

/// Replacing a lazy input with a new lazy slot or transitioning an
/// equal-hash lazy input to eager `Loaded` text both invalidate tracked
/// queries reading `content` / `undecodable`.
#[test]
fn new_lazy_slot_and_equal_hash_lazy_to_loaded_replacement_invalidate_queries() {
    let text = "class Same { /* \u{FFFD} */ }";
    let hash = ContentHash::of(text);
    let first_undec = Some(Arc::new(Undecodable {
        encoding: SmolStr::new("UTF-8"),
        sequences: Box::from([UndecodableSequence {
            offset: 16,
            bytes: Box::from([0xFF].as_slice()),
        }]),
    }));
    let second_undec = Some(Arc::new(Undecodable {
        encoding: SmolStr::new("UTF-8"),
        sequences: Box::from([UndecodableSequence {
            offset: 16,
            bytes: Box::from([0xFE].as_slice()),
        }]),
    }));
    let logs = Arc::new(Mutex::new(None::<Vec<String>>));
    let mut db = database_with_logs(Arc::clone(&logs));
    let id = FileId::new(10);

    let u1 = first_undec.clone();
    let loader1 = CountingLoader::new(move |_| TextLoad::Loaded {
        content: Arc::from(text),
        undecodable: u1.clone(),
    });
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create_lazy(
            id,
            LazyText::try_new(hash, loader1).unwrap(),
            Language::Java,
            SmolStr::new("src/Same.java"),
            Durability::MEDIUM,
        )],
    );
    let sf = db.lookup_file(id).unwrap();
    assert_eq!(text_and_undecodable_query(&db, sf).1, first_undec);

    // Replacing with a new LazyText slot (same hash) must re-execute.
    let u2 = second_undec.clone();
    let loader2 = CountingLoader::new(move |_| TextLoad::Loaded {
        content: Arc::from(text),
        undecodable: u2.clone(),
    });
    *logs.lock() = Some(Vec::new());
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create_lazy(
            id,
            LazyText::try_new(hash, loader2).unwrap(),
            Language::Java,
            SmolStr::new("src/Same.java"),
            Durability::MEDIUM,
        )],
    );
    assert_eq!(text_and_undecodable_query(&db, sf).1, second_undec);
    assert!(
        logs.lock()
            .take()
            .unwrap()
            .iter()
            .any(|e| e.contains("text_and_undecodable_query"))
    );

    // Transitioning Lazy -> Loaded with the exact same text hash and None
    // undecodable must also re-execute and clear undecodable.
    *logs.lock() = Some(Vec::new());
    apply_vfs_changes(
        &mut db,
        &[VfsChange::modify(id, Arc::from(text), Durability::LOW)],
    );
    assert_eq!(text_and_undecodable_query(&db, sf).1, None);
    assert!(
        logs.lock()
            .take()
            .unwrap()
            .iter()
            .any(|e| e.contains("text_and_undecodable_query"))
    );
}

#[test]
fn hash_mismatch_and_failures_unwind_without_caching_and_mark_stale_load() {
    for (name, make_outcome) in [
        (
            "hash_mismatch",
            Box::new(|_| TextLoad::HashMismatch {
                actual: ContentHash::of("class New {}"),
            }) as Box<dyn Fn(ContentHash) -> TextLoad + Send + Sync>,
        ),
        ("deleted", Box::new(|_| TextLoad::Deleted)),
        ("too_large", Box::new(|_| TextLoad::TooLarge)),
        ("unreadable", Box::new(|_| TextLoad::Unreadable)),
        (
            "mismatched_loaded_payload",
            Box::new(|_| TextLoad::Loaded {
                content: Arc::from("class Wrong {}"),
                undecodable: None,
            }),
        ),
    ] {
        let hash = ContentHash::of("class Expected {}");
        let loader = CountingLoader::new(make_outcome);
        let mut db = VlieDatabase::new();
        let id = FileId::new(2);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::create_lazy(
                id,
                LazyText::try_new(hash, loader.clone()).unwrap(),
                Language::Java,
                SmolStr::new("src/A.java"),
                Durability::MEDIUM,
            )],
        );
        let sf = db.lookup_file(id).unwrap();
        assert!(!db.has_stale_load(), "{name}");
        let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            let _ = text_and_undecodable_query(&db, sf);
        }));
        assert!(
            matches!(caught, Err(salsa::Cancelled::Local)),
            "{name}: expected Cancelled::Local, got {caught:?}"
        );
        assert!(db.has_stale_load(), "{name}: stale load recorded");
        assert!(!sf.is_loaded(&db), "{name}: must not cache mismatched text");
        assert_eq!(loader.calls(), 1, "{name}: loader must be invoked");

        // Applying the disk change clears the stale-load revision and lets
        // subsequent queries see the updated text.
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(
                id,
                Arc::from("class Updated {}"),
                Durability::MEDIUM,
            )],
        );
        assert!(
            !db.has_stale_load(),
            "{name}: new revision clears stale flag"
        );
        assert_eq!(sf.content(&db).as_ref(), "class Updated {}");
    }

    // A mismatched `SourceFile::content_hash` vs `LazyText::expected_hash`
    // must still invoke the loader so the repair event is reported.
    let slot_hash = ContentHash::of("class Slot {}");
    let loader = CountingLoader::new(|_| TextLoad::HashMismatch {
        actual: ContentHash::UNKNOWN,
    });
    let mut db = VlieDatabase::new();
    let id = FileId::new(9);
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create_lazy(
            id,
            LazyText::try_new(slot_hash, loader.clone()).unwrap(),
            Language::Java,
            SmolStr::new("src/Diverged.java"),
            Durability::MEDIUM,
        )],
    );
    let sf = db.lookup_file(id).unwrap();
    sf.set_content_hash(&mut db)
        .to(ContentHash::of("class Other {}"));
    let caught = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        let _ = sf.content(&db);
    }));
    assert!(matches!(caught, Err(salsa::Cancelled::Local)));
    assert_eq!(
        loader.calls(),
        1,
        "diverged input hash must still report through loader"
    );
}

#[test]
fn cancellation_during_lazy_load_leaves_input_consistent() {
    let text = "class CancelledLoad {}";
    let hash = ContentHash::of(text);

    struct BlockingLoader {
        text: &'static str,
        calls: AtomicUsize,
        entered: Arc<Barrier>,
        release: Arc<Barrier>,
    }

    impl TextLoader for BlockingLoader {
        fn load(&self, _expected_hash: ContentHash) -> TextLoad {
            let n = self.calls.fetch_add(1, Ordering::AcqRel);
            if n == 0 {
                self.entered.wait();
                self.release.wait();
            }
            TextLoad::Loaded {
                content: Arc::from(self.text),
                undecodable: None,
            }
        }
    }

    // Case 1: Salsa revision cancellation (`PendingWrite`) observed while
    // the loader is blocked mid-load.
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let loader = Arc::new(BlockingLoader {
        text,
        calls: AtomicUsize::new(0),
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
    });
    let mut db = VlieDatabase::new();
    let id = FileId::new(3);
    apply_vfs_changes(
        &mut db,
        &[VfsChange::create_lazy(
            id,
            LazyText::try_new(hash, loader.clone()).unwrap(),
            Language::Java,
            SmolStr::new("src/CancelledLoad.java"),
            Durability::MEDIUM,
        )],
    );
    let sf = db.lookup_file(id).unwrap();

    let reader_db = db.clone();
    let probe_db = db.clone();
    let reader = std::thread::spawn(move || {
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            let _ = sf.content(&reader_db);
        }))
    });
    entered.wait();
    let writer = std::thread::spawn(move || {
        db.trigger_cancellation();
        db
    });
    // Deterministically wait until the pending write is visible on the
    // current revision before releasing the loader barrier.
    while salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        probe_db.unwind_if_revision_cancelled();
    }))
    .is_ok()
    {
        std::thread::yield_now();
    }
    drop(probe_db);
    release.wait();
    let outcome = reader.join().unwrap();
    let db = writer.join().unwrap();
    assert!(
        matches!(outcome, Err(salsa::Cancelled::PendingWrite)),
        "mid-load pending write must unwind with PendingWrite, got {outcome:?}"
    );
    assert!(!sf.is_loaded(&db), "cancelled load must leave slot empty");
    assert_eq!(sf.content(&db).as_ref(), text);
    assert!(sf.is_loaded(&db));
    assert_eq!(loader.calls.load(Ordering::Acquire), 2);

    // Case 2: Finite-call cancellation (`CallCancellation`) triggered while
    // the loader is blocked mid-load.
    let entered2 = Arc::new(Barrier::new(2));
    let release2 = Arc::new(Barrier::new(2));
    let loader2 = Arc::new(BlockingLoader {
        text,
        calls: AtomicUsize::new(0),
        entered: Arc::clone(&entered2),
        release: Arc::clone(&release2),
    });
    let call = Arc::new(CallCancellation::default());
    let mut db2 = VlieDatabase::new();
    let id2 = FileId::new(4);
    apply_vfs_changes(
        &mut db2,
        &[VfsChange::create_lazy(
            id2,
            LazyText::try_new(hash, loader2.clone()).unwrap(),
            Language::Java,
            SmolStr::new("src/CallCancel.java"),
            Durability::MEDIUM,
        )],
    );
    let sf2 = db2.lookup_file(id2).unwrap();
    db2.set_call(Some(Arc::clone(&call)));
    let reader2_db = db2.clone();
    let reader2 = std::thread::spawn(move || {
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            let _ = sf2.content(&reader2_db);
        }))
    });
    entered2.wait();
    call.cancel();
    release2.wait();
    let outcome2 = reader2.join().unwrap();
    assert!(
        matches!(outcome2, Err(salsa::Cancelled::Local)),
        "mid-load call cancellation must unwind with Cancelled::Local, got {outcome2:?}"
    );
    assert!(!sf2.is_loaded(&db2), "cancelled load must leave slot empty");
    assert_eq!(loader2.calls.load(Ordering::Acquire), 1);

    // A fresh uncancelled handle loads the same input cleanly.
    db2.set_call(None);
    let fresh = db2.rebuild_into(VlieDatabase::new());
    assert_eq!(
        fresh.lookup_file(id2).unwrap().content(&fresh).as_ref(),
        text
    );
    assert!(fresh.lookup_file(id2).unwrap().is_loaded(&fresh));
}

#[test]
fn source_text_and_lazy_text_constructors_and_debug_redact_content() {
    let hash = ContentHash::of("class X {}");
    let loader = CountingLoader::new(|_| TextLoad::Loaded {
        content: Arc::from("class X {}"),
        undecodable: None,
    });
    assert_eq!(
        LazyText::try_new(ContentHash::UNKNOWN, loader.clone()).unwrap_err(),
        LazyTextError::UnknownHash
    );
    assert_eq!(
        LazyTextError::UnknownHash.to_string(),
        "lazy source file requires a known content hash"
    );

    let lazy = LazyText::try_new(hash, loader).unwrap();
    assert_eq!(lazy.expected_hash(), hash);
    assert_eq!(
        format!("{lazy:?}"),
        format!("LazyText {{ expected_hash: {hash:?}, loaded: false, .. }}")
    );
    let lazy_text = SourceText::Lazy(lazy);
    assert!(lazy_text.is_lazy());
    assert!(!lazy_text.is_loaded());

    let loaded = SourceText::from("class Y {}");
    assert!(!loaded.is_lazy());
    assert!(loaded.is_loaded());
    assert_eq!(SourceText::from(String::from("class Y {}")), loaded);
}

/// Two handles are equal when they share one slot, so a second handle for the
/// same text is another input, as its own load may find other bytes.
#[test]
fn a_lazy_handle_equals_its_clones_alone() {
    let (loader, hash) = MemoryTextLoader::with_text("class A {}");
    let loader = Arc::new(loader);
    let first = LazyText::try_new(hash, loader.clone()).unwrap();
    let second = LazyText::try_new(hash, loader.clone()).unwrap();
    assert_eq!(first, first.clone());
    assert_ne!(first, second);
    let other = LazyText::try_new(ContentHash::of("class B {}"), loader).unwrap();
    assert_ne!(first, other);
}

/// The database with a lazy file behind `loader`, and the file.
fn lazy_file(
    mut db: VlieDatabase,
    hash: ContentHash,
    loader: Arc<dyn TextLoader>,
) -> (VlieDatabase, SourceFile) {
    let id = FileId::new(1);
    let lazy = LazyText::try_new(hash, loader).unwrap();
    let create = VfsChange::create_lazy(
        id,
        lazy,
        Language::Java,
        SmolStr::new("A.java"),
        Durability::MEDIUM,
    );
    apply_vfs_changes(&mut db, &[create]);
    let file = db.lookup_file(id).unwrap();
    (db, file)
}

/// A reader that finds another one loading waits for it and takes its text.
/// The first load ends only once the second reader has found the text
/// missing, which its check for a cancellation tells.
#[test]
fn a_reader_that_waited_for_a_load_takes_its_text() {
    let text = "class Shared {}";
    let (waiting, second_waits) = std::sync::mpsc::channel();
    let second_waits = Mutex::new(second_waits);
    let loading = Arc::new(Barrier::new(2));
    let entered = Arc::clone(&loading);
    let loader = CountingLoader::new(move |_| {
        entered.wait();
        second_waits.lock().recv().unwrap();
        TextLoad::Loaded {
            content: Arc::from(text),
            undecodable: None,
        }
    });
    let second_reader = Arc::new(Mutex::new(None));
    let listened = Arc::clone(&second_reader);
    let db = VlieDatabase::with_event_hook(move |event: salsa::Event| {
        if matches!(event.kind, salsa::EventKind::WillCheckCancellation)
            && *listened.lock() == Some(std::thread::current().id())
        {
            // The first loader may be gone by a later check.
            let _ = waiting.send(());
        }
    });
    let (db, file) = lazy_file(db, ContentHash::of(text), loader.clone());

    let snapshot = db.clone();
    let first = std::thread::spawn(move || Arc::clone(file.content(&snapshot)));
    loading.wait();
    *second_reader.lock() = Some(std::thread::current().id());
    let second = Arc::clone(file.content(&db));
    assert_eq!(second.as_ref(), text);
    assert!(Arc::ptr_eq(&first.join().unwrap(), &second));
    assert_eq!(loader.calls(), 1);
}

/// A call that was stopped after it gave its handles back reads no file
/// through one it left behind, while text that is in memory stays readable.
#[test]
fn a_stopped_call_starts_no_load() {
    let (loader, hash) = MemoryTextLoader::with_text("class A {}");
    let loader = Arc::new(loader);
    let (mut db, file) = lazy_file(VlieDatabase::new(), hash, loader.clone());
    let call = Arc::new(CallCancellation::default());
    db.set_call(Some(Arc::clone(&call)));
    assert!(!call.finish());
    call.cancel();

    let read = |db: &VlieDatabase| {
        salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
            file.content(db).to_string()
        }))
    };
    assert!(matches!(read(&db), Err(salsa::Cancelled::Local)));
    assert_eq!(loader.load_count(), 0);
    assert!(!db.has_stale_load(), "the file on disk wasn't looked at");

    let other = db.clone();
    db.set_call(None);
    assert_eq!(read(&db).unwrap(), "class A {}");
    assert_eq!(loader.load_count(), 1);
    assert_eq!(read(&other).unwrap(), "class A {}");
}
