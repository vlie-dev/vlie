// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cancellation probes for library class and source archive scans.

use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_salsa::JarEntry;
use vlie_test_mocks::TestDb;

use std::sync::Arc;
use vlie_core::Language;
use vlie_ide_declaration_rendering::library::*;
use vlie_ide_symbol_queries::SearchScope;
use vlie_ide_tests::library_jar::abstract_class;
use vlie_ide_tests::library_jar::{class_file, jar_of};
use vlie_ide_text_search::text_search::text_search;
use vlie_salsa::Db;

/// How many entries of the archives of [`Unfit`] a lookup passes over.
const ENTRIES: usize = 200;

/// A class whose archive holds many others, and whose source archive holds
/// many files of its source file's name, none of which declares it.
struct Unfit {
    db: TestDb,
    entry: JarEntry,
    /// How often the database asked whether its request is cancelled.
    probes: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

impl Unfit {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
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
        let entry = jar_of(dir.path().join("box.jar"), &classes);
        let names: Vec<String> = (0..ENTRIES).map(|i| format!("q{i}/Missing.java")).collect();
        let sources: Vec<(&str, &[u8])> = names
            .iter()
            .map(|name| (name.as_str(), b"package q;".as_slice()))
            .collect();
        jar_of(dir.path().join("box-sources.jar"), &sources);

        let probes = Arc::new(AtomicUsize::new(0));
        let counted = probes.clone();
        let mut db = TestDb::with_event_hook(move |event| {
            if matches!(event.kind, salsa::EventKind::WillCheckCancellation) {
                counted.fetch_add(1, Ordering::Relaxed);
            }
        });
        db.add_java("class User {}");
        db.seal_workspace();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry.clone()].into());
        db.db_mut().set_classpath(classpath);
        Self {
            db,
            entry,
            probes,
            _dir: dir,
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
        assert!(source_document(db, &unfit.entry, "p/Box.class", "p.Box", &stub).is_none());
    });
}

/// The text search asks at each file of a source archive.
#[test]
fn a_cancelled_text_search_in_library_sources_stops() {
    let unfit = Unfit::new();
    unfit.stops(ENTRIES, |db| {
        let found = text_search(db, "Missing", 1, &SearchScope::WorkspaceAndDeps).unwrap();
        assert!(found.library_matches.is_empty());
    });
}
