// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cancellation probes for library class and source archive scans.

use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_salsa::{JarEntry, TestDb};

use std::sync::Arc;
use vlie_core::Language;
use vlie_ide_declaration_rendering::library::*;
use vlie_ide_symbol_queries::SearchScope;
use vlie_ide_text_search::text_search::text_search;
use vlie_salsa::Db;
use vlie_test_mocks::MemoryLibrarySourceReader;
use vlie_test_mocks::{MemoryBinaryArchiveReader, abstract_class, class_file};

/// How many entries of the archives of [`Unfit`] a lookup passes over.
const ENTRIES: usize = 200;

/// A class whose archive holds many others, and whose source archive holds
/// many files of its source file's name, none of which declares it.
struct Unfit {
    db: TestDb,
    entry: JarEntry,
    reader: MemoryLibrarySourceReader,
    /// How often the database asked whether its request is cancelled.
    probes: Arc<AtomicUsize>,
}

impl Unfit {
    fn new() -> Self {
        let class = abstract_class("p/Box", "Missing.java", &[]);
        let files: Vec<(String, Vec<u8>)> = (0..ENTRIES)
            .map(|i| (format!("r/C{i}.class"), class_file(&format!("r/C{i}"), 52)))
            .collect();
        let mut classes: Vec<(&str, &[u8])> = vec![("p/Box.class", &class)];
        classes.extend(
            files
                .iter()
                .map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
        );
        let attachment = std::path::PathBuf::from("virtual/box-sources.jar");
        let mut binaries = MemoryBinaryArchiveReader::default();
        let entry = binaries
            .insert_zip("virtual/box.jar".into(), &classes)
            .with_sources(Some(attachment.clone()));
        let reader = MemoryLibrarySourceReader::new();
        for i in 0..ENTRIES {
            reader.insert_entry(&attachment, format!("q{i}/Missing.java"), "package q;");
        }

        let probes = Arc::new(AtomicUsize::new(0));
        let counted = probes.clone();
        let mut db = TestDb::with_event_hook(move |event| {
            if matches!(event.kind, salsa::EventKind::WillCheckCancellation) {
                counted.fetch_add(1, Ordering::Relaxed);
            }
        });
        db.add_java("class User {}");
        db.seal_workspace();
        binaries.install(db.db_mut(), vec![entry.clone()]);
        Self {
            db,
            entry,
            reader,
            probes,
        }
    }

    /// Checks that `run` asks at least `expected` times whether its request is
    /// cancelled, and stops when it is.
    #[track_caller]
    fn stops(&self, expected: usize, run: impl Fn(&dyn Db)) {
        let before = self.probes.load(Ordering::Relaxed);
        run(self.db.db());
        let probes = self.probes.load(Ordering::Relaxed) - before;
        assert!(probes >= expected, "{probes} probes of {expected}");
        salsa::Database::cancellation_token(self.db.db()).cancel();
        let run = std::panic::AssertUnwindSafe(|| run(self.db.db()));
        assert!(salsa::Cancelled::catch(run).is_err());
    }
}

/// The search for member classes asks at each class of an archive whether
/// the request is cancelled, also when none is one.
#[test]
fn a_cancelled_search_for_nested_classes_stops() {
    let unfit = Unfit::new();
    let db = unfit.db.db();
    let index = vlie_library_index::jar_class_index(db, unfit.entry.jar_id(db));
    unfit.stops(ENTRIES, |db| {
        assert!(nested_classes(db, 0, &index, "p.Box", Language::Java).is_empty());
    });
}

/// The search for a class's source file asks at each name of the archive and
/// then at each file of the name looked for.
#[test]
fn a_cancelled_search_for_a_source_file_stops() {
    let unfit = Unfit::new();
    let stub = class_stub(unfit.db.db(), 0, &"p/Box.class".into()).unwrap();
    unfit.stops(2 * ENTRIES, |db| {
        assert!(
            source_document(
                db,
                &unfit.entry,
                "p/Box.class",
                "p.Box",
                &stub,
                &unfit.reader
            )
            .is_none()
        );
    });
}

/// The text search asks at each file of a source archive.
#[test]
fn a_cancelled_text_search_in_library_sources_stops() {
    let unfit = Unfit::new();
    unfit.stops(ENTRIES, |db| {
        let found = text_search(
            db,
            "Missing",
            1,
            &SearchScope::WorkspaceAndDeps,
            &unfit.reader,
        )
        .unwrap();
        assert!(found.library_matches.is_empty());
    });
}

#[test]
fn a_source_scan_cancels_after_reads_start_and_before_the_archive_is_exhausted() {
    use std::path::Path;
    use std::sync::OnceLock;
    use vlie_binary_declarations::ClassStub;

    let archive = Path::new("virtual/box-sources.jar");
    let reader = Arc::new(MemoryLibrarySourceReader::new());
    for index in 0..ENTRIES {
        reader.insert_entry(
            archive,
            format!("root{index:03}/Missing.java"),
            "package p; class Other {}",
        );
    }
    let entry = JarEntry::new("virtual/box.jar".into(), [1; 16]).with_sources(Some(archive.into()));
    let stub = ClassStub {
        fqn: "p.Box".into(),
        source_file: Some("Missing.java".into()),
        ..Default::default()
    };
    let token = Arc::new(OnceLock::<salsa::CancellationToken>::new());
    let hook_token = token.clone();
    let hook_reader = reader.clone();
    let db = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillCheckCancellation)
            && hook_reader.read_index_count() >= 3
            && let Some(token) = hook_token.get()
        {
            token.cancel();
        }
    });
    assert!(
        token
            .set(salsa::Database::cancellation_token(db.db()))
            .is_ok()
    );
    let result = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        source_document(
            db.db(),
            &entry,
            "p/Box.class",
            "p.Box",
            &stub,
            reader.as_ref(),
        )
    }));
    assert!(result.is_err());
    assert_eq!(reader.open_archive_count(), 1);
    assert!(reader.read_index_count() >= 3);
    assert!(
        reader.read_index_count() <= 4,
        "read {} entries",
        reader.read_index_count()
    );
}
