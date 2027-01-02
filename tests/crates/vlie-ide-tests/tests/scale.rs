// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The symbol index at the scale its requirements name: a workspace of
//! 50,000 files across 50 modules, which `workspace/symbol` must still
//! serve with its bounded answer, and an edit must leave every other
//! module's index in place (REQ-7434, REQ-8356, REQ-1317, REQ-1318); and a
//! warm start, which answers from the indexes a cold run stored
//! (REQ-1320).
//!
//! The edit also checks the per-file word filter (REQ-1319).

use vlie_test_support as _;

use std::collections::BTreeMap;

use smol_str::{SmolStr, format_smolstr};
use vlie_ide_symbol_queries::callables::{CallableLookup, kotlin_callables};
use vlie_ide_symbol_queries::usages::UsageIndex;
use vlie_ide_symbol_search::workspace_symbols::unit_index;
use vlie_item_tree::SymbolUnit;
use vlie_item_tree::persist::PerFileIndex;
use vlie_salsa::Language;
use vlie_test_mocks::TestDb;
use {
    vlie_ide_symbol_queries::SearchScope,
    vlie_ide_symbol_search::workspace_symbols::{FoundSymbol, workspace_symbols},
};

// Measure indexing and reclamation with the server's allocator. An executable
// has one allocator, so this file is its own binary.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const FILES: usize = 50_000;
const MODULES: usize = 50;

/// Number of modules indexed concurrently per sweep batch so peak transient
/// parse-tree memory stays bounded while saturating a handful of cores.
const INDEX_BATCH: usize = 4;

fn names(found: &[FoundSymbol]) -> Vec<&str> {
    found.iter().map(FoundSymbol::name).collect()
}

/// Build every module's symbol index in bounded parallel batches, sweeping
/// transient parse trees between batches as the server does.
fn build_module_indexes(db: &mut TestDb, modules: usize) {
    let names: Vec<SmolStr> = (0..modules)
        .map(|module| format_smolstr!("m{module}"))
        .collect();
    for batch in names.chunks(INDEX_BATCH) {
        let snapshot = db.db().clone();
        std::thread::scope(|scope| {
            for module in batch {
                let db = snapshot.clone();
                scope.spawn(move || {
                    let unit = SymbolUnit::new(&db, module.clone());
                    let _ = unit_index(&db, unit);
                });
            }
        });
        drop(snapshot);
        db.db_mut().gc_sweep();
    }
}

#[test]
fn a_50k_file_workspace_answers_symbol_queries() {
    let (mut db, files) = workspace(FILES, MODULES);
    build_module_indexes(&mut db, MODULES);
    let scope = SearchScope::Workspace;
    let cold = workspace_symbols(db.db(), "C49999", &scope);
    assert_eq!(names(&cold).first(), Some(&"C49999"));
    // The server sweeps the transient parse trees at the end of indexing.
    db.db_mut().gc_sweep();

    assert_eq!(
        files
            .iter()
            .map(
                |&file| vlie_ide_symbol_search::workspace_symbols::file_symbols(db.db(), file)
                    .len()
            )
            .sum::<usize>(),
        1_000_000
    );

    let warm = workspace_symbols(db.db(), "C49999", &scope);

    assert_eq!(warm, cold);

    // A broad query matches every file's declarations and keeps the best.
    let broad = workspace_symbols(db.db(), "c", &scope);
    assert_eq!(broad.len(), 256);

    // An edit re-indexes its own module; the query after it sees the edit.
    let Some(&file) = files.first() else {
        panic!("the workspace has files");
    };
    assert!(vlie_source_index::word_filter::file_word_filter(db.db(), file).may_contain("C0"));
    db.set_file_text(file, "package p0;\nclass Renamed {}\n");

    let updated = vlie_source_index::word_filter::file_word_filter(db.db(), file);

    assert!(updated.may_contain("Renamed"));
    let unit = SymbolUnit::new(db.db(), SmolStr::new("m0"));

    unit_index(db.db(), unit);

    let after = workspace_symbols(db.db(), "Renamed", &scope);

    assert_eq!(names(&after), ["Renamed"]);
}

/// A database over `count` files of `modules` modules, sealed, with the
/// files' handles.
fn workspace(count: usize, modules: usize) -> (TestDb, Vec<vlie_salsa::SourceFile>) {
    let mut db = TestDb::new();
    let mut by_file = BTreeMap::new();
    let mut files = Vec::with_capacity(count);
    for n in 0..count {
        let module = n % modules;
        let path = format!("/w/m{module}/src/p{module}/C{n}.java");
        let extra = if count == FILES {
            "int a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q;"
        } else {
            ""
        };
        let text =
            format!("package p{module};\nclass C{n} {{ int f{n}; void m{n}() {{}} {extra} }}\n");
        let (source, id) = db.add_file_at(&path, &text, Language::Java);
        files.push(source);
        by_file.insert(id, format_smolstr!("m{module}"));
    }
    db.seal_workspace();
    let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    (db, files)
}

/// A warm start loads the content indexes a cold run stored and answers
/// the same query the cold run did, from the stored outlines.
#[test]
fn a_warm_start_answers_from_the_stored_indexes() {
    const COUNT: usize = 10_000;
    let Ok(dir) = tempfile::tempdir() else {
        panic!("a temporary directory");
    };
    let Ok(store) = vlie_store::Store::shared(dir.path()) else {
        panic!("a store in the temporary directory");
    };
    let store = vlie_item_tree::persist::CheckoutStore::new(store, dir.path());
    let indexes = vlie_ide_workspace_indexes::content_indexes();
    let scope = SearchScope::Workspace;

    let (mut cold, files) = workspace(COUNT, 10);
    build_module_indexes(&mut cold, 10);
    let expected = workspace_symbols(cold.db(), "m9999", &scope);
    assert_eq!(names(&expected).first(), Some(&"m9999"));
    let persisted = vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes);
    assert_eq!(persisted.ok(), Some(COUNT * indexes.len()));

    let (mut warm, files) = workspace(COUNT, 10);

    let loaded = vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);
    let answered = workspace_symbols(warm.db(), "m9999", &scope);

    assert_eq!(loaded, COUNT);
    assert_eq!(answered, expected);
}

/// A usage list is validated by a lookup of each name its file spells in one
/// declaration graph, which one pass builds, so the work follows the size of
/// the workspace and not of the closures, which here grow to all of it
/// (REQ-8305).
#[test]
fn stored_usages_are_validated_without_a_walk_per_file() {
    use vlie_ide_invalidation::dependencies::graph::work_probe;

    const COUNT: usize = 10_000;
    let open = |changed: Option<usize>| {
        let mut db = TestDb::new();
        let files: Vec<_> = (0..COUNT)
            .map(|n| {
                let before = n.saturating_sub(1);
                let member = if changed == Some(n) { "long" } else { "int" };
                let text =
                    format!("package p; public class C{n} {{ C{before} before; {member} f{n}; }}");
                db.add_file_at(&format!("p/C{n}.java"), &text, Language::Java)
                    .0
            })
            .collect();
        db.seal_workspace();
        (db, files)
    };
    let dir = tempfile::tempdir().unwrap();
    let store = vlie_item_tree::persist::CheckoutStore::new(
        vlie_store::Store::shared(dir.path()).unwrap(),
        dir.path(),
    );
    let indexes = vlie_ide_workspace_indexes::workspace_indexes();
    let (cold, files) = open(None);
    vlie_item_tree::persist::persist(cold.db(), &store, &files, &indexes).unwrap();
    // The chain's last file reaches every other one, and its first none.
    for (changed, fresh) in [(None, COUNT), (Some(COUNT - 1), COUNT - 1), (Some(1), 1)] {
        let (mut warm, files) = open(changed);
        work_probe::take();
        vlie_item_tree::persist::load(warm.db_mut(), &store, &files, &indexes);

        let own = store.checkout().id();
        let current = files
            .iter()
            .filter(|&&file| UsageIndex::is_current(warm.db(), file, &own))
            .count();

        assert_eq!(current, fresh, "after a change to {changed:?}");
        let work = work_probe::take();
        assert_eq!(work.builds, 1, "after a change to {changed:?}: {work:?}");
        // The graph holds two nodes per file and at most three edges per
        // file (own name, preceding name, and declaring file). Tarjan's
        // pass visits each node four times plus once per outgoing edge,
        // and each edge three times. No per-file closure walk is needed.
        assert!(
            (2 * COUNT..=11 * COUNT).contains(&work.nodes),
            "after a change to {changed:?}: {work:?}"
        );
        assert!(
            (COUNT..=9 * COUNT).contains(&work.edges),
            "after a change to {changed:?}: {work:?}"
        );
        // The first file spells its own class twice, every other file
        // spells two distinct classes. A changed file has no stored list
        // for its new content, so only its two lookups are skipped.
        let expected_lookups = 2 * COUNT - 1 - 2 * usize::from(changed.is_some());
        assert_eq!(
            work.lookups, expected_lookups,
            "after a change to {changed:?}: {work:?}"
        );
    }
}

/// How many classes the restart test's class directory holds.
const LIBRARY_CLASSES: usize = 20_000;

/// Fresh processes cannot reuse the in-memory archive memo. Give both the
/// same isolated cache and require the first to build the archive's class
/// index and symbol index, and the second to build neither and read both
/// from the store (REQ-7432, REQ-1322). The same holds for the search that
/// tells whether an archive has top-level Kotlin declarations.
#[test]
fn library_index_survives_a_restart() {
    const PHASE: &str = "VLIE_TEST_LIBRARY_PHASE";
    if let Ok(phase) = std::env::var(PHASE) {
        let cache = vlie_library_index::default_cache_dir(None);
        assert_eq!(cache.exists(), phase == "warm");
        let _library_cache = vlie_library_index::open_stub_cache();
        let mut db = TestDb::new();
        let (kotlin, _) = db.add_kotlin("package u\n");
        db.seal_workspace();
        let fixture = |name: &str| {
            let archive = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../vlie-binary-library-tests/tests/fixtures")
                .join(name);
            let bytes = std::fs::read(&archive).unwrap();
            let fingerprint = vlie_core::ContentHash::of_archive_bytes(&bytes);
            vlie_salsa::JarEntry::new(archive, *fingerprint.as_bytes())
        };
        // A class directory of `LIBRARY_CLASSES` classes stands for the rest
        // of a large classpath.
        let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
        let directory = |name: &str| {
            let path = home.join(name);
            let hash = vlie_runtime::hash_classpath_entry_cached(&path).unwrap();
            vlie_salsa::JarEntry::new(path, *hash.as_bytes())
        };
        // The archives that offer nothing, with no class and with the JDK's
        // internal packages alone, are stored as the empty indexes they are.
        let classpath = vec![
            fixture("java-fixtures.jar"),
            fixture("kotlin-renamed-facade.jar"),
            directory("classes"),
            directory("classless"),
            directory("internal"),
        ];
        let input = vlie_salsa::ClasspathInput::new(db.db(), classpath.into());
        db.db_mut().set_classpath(input);
        let matches = workspace_symbols(db.db(), "Gauge", &SearchScope::WorkspaceAndDeps);
        assert!(
            matches
                .iter()
                .any(|m| matches!(m, FoundSymbol::Library(_) if m.name() == "Gauge"))
        );
        let bulk = workspace_symbols(db.db(), "Library19999", &SearchScope::WorkspaceAndDeps);
        assert!(
            bulk.iter()
                .any(|m| matches!(m, FoundSymbol::Library(s) if s.fqn == "lib99.Library19999"))
        );
        // A member of the archive's classes is found as well as the class.
        assert!(
            workspace_symbols(db.db(), "builder", &SearchScope::WorkspaceAndDeps)
                .iter()
                .any(
                    |m| matches!(m, FoundSymbol::Library(s) if s.fqn == "com.example.Gauge.builder")
                )
        );
        // No archive here has a Kotlin module file, so each one with a class
        // is searched for Kotlin metadata, once for all processes.
        let named = CallableLookup::Name("renamed");
        assert_eq!(kotlin_callables(db.db(), kotlin, named).len(), 1);
        let builds = vlie_library_index::index_builds();
        if phase == "cold" {
            assert!(
                builds.class_indexes > 0 && builds.symbol_indexes > 0,
                "{builds:?}"
            );
            assert_eq!(builds.kotlin_searches, 4, "{builds:?}");
        } else {
            assert_eq!(builds, vlie_library_index::IndexBuilds::default());
        }
        vlie_library_index::flush_stub_cache();
        assert!(cache.exists());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for n in 0..LIBRARY_CLASSES {
        let package = dir.path().join(format!("classes/lib{}", n % 100));
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join(format!("Library{n}.class")), []).unwrap();
    }
    std::fs::create_dir_all(dir.path().join("classless")).unwrap();
    std::fs::create_dir_all(dir.path().join("internal/sun")).unwrap();
    std::fs::write(dir.path().join("internal/sun/Hidden.class"), []).unwrap();
    for phase in ["cold", "warm"] {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "library_index_survives_a_restart"])
            .env(PHASE, phase)
            .env("HOME", dir.path())
            .env("LOCALAPPDATA", dir.path())
            .env("XDG_CACHE_HOME", dir.path())
            .status()
            .unwrap();
        assert!(status.success(), "{phase}");
    }
}
