// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The key a Kotlin extension's written receiver type gives it, resolved
//! through the imports and typealiases of its file (REQ-8357, REQ-6216).

use std::collections::BTreeMap;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_declaration_index::{source_callables_named, source_extensions_on};
use vlie_library_index::ANY_RECEIVER;
use vlie_salsa::{ClasspathInput, JarEntry, Language, ModuleAssignments, SourceFile, VlieDatabase};
use vlie_test_mocks::TestDb;

// The receivers resolve through the entry this crate submits.
use vlie_name_resolution as _;

/// The queries a database runs, recorded while it holds a list.
type Logs = Arc<Mutex<Option<Vec<String>>>>;

fn on(db: &VlieDatabase, receiver: &str) -> Vec<String> {
    source_extensions_on(db, receiver, None)
        .into_iter()
        .map(|(name, _)| name.to_owned())
        .collect()
}

/// A database over `files`, each a module, a path and its text, whose
/// classpath is the fixture library and the slice of the standard
/// library.
fn workspace(files: &[(&str, &str, &str)]) -> (TestDb, Vec<SourceFile>, Logs) {
    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let mut sources = Vec::new();
    let mut modules = BTreeMap::new();
    for (module, path, text) in files {
        let (source, file) = db.add_file_at(path, text, Language::Kotlin);
        sources.push(source);
        modules.insert(file, SmolStr::new(module));
    }
    db.seal_workspace();
    let assignments = ModuleAssignments::new(db.db(), modules, BTreeMap::new());
    db.db_mut().set_module_assignments(assignments);
    let jars = ["stdlib-slice.jar", "kotlin-callables.jar"].map(|name| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../vlie-binary-library-tests/tests/fixtures")
            .join(name);
        let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
            .expect("a readable fixture jar")
            .as_bytes();
        JarEntry::new(path, hash)
    });
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    (db, sources, logs)
}

/// A source receiver erases to the key the archive tables give the same
/// type: through typealiases and imports, without its arguments and
/// nullability.
#[test]
fn a_receiver_erases_to_its_class() {
    let text = "package p\nimport lib.calls.Box as Crate\nimport lib.calls.Names\n\
        typealias Text = String\ntypealias Action = () -> Unit\n\
        class Outer { class Inner }\n\
        fun String.a() {}\nval String?.b: Int get() = 1\nfun Text.c() {}\n\
        fun <T> T.e() {}\nfun <T : Comparable<T>> T.f() {}\nfun <T> (T & Any).g() {}\n\
        fun Any?.h() {}\nfun Outer.Inner.i() {}\nfun p.Outer.j() {}\n\
        fun Crate<Int>.k() {}\nfun Names.l() {}\nfun Action.m() {}\n\
        fun (Int.(Int) -> Int).n() {}\nfun (suspend (Int) -> Int).o() {}\n\
        fun <K, V> Map.Entry<K, V>.q() {}\nfun Missing.r() {}\n";
    let (db, ..) = workspace(&[("a", "a/A.kt", text)]);
    let db = db.db();
    for (receiver, names) in [
        ("kotlin.String", vec!["a", "b", "c"]),
        (ANY_RECEIVER, vec!["e", "f", "g", "h"]),
        ("p.Outer.Inner", vec!["i"]),
        ("p.Outer", vec!["j"]),
        ("lib.calls.Box", vec!["k"]),
        ("kotlin.collections.List", vec!["l"]),
        ("kotlin.Function0", vec!["m"]),
        ("kotlin.Function2", vec!["n"]),
        ("kotlin.coroutines.SuspendFunction1", vec!["o"]),
        ("kotlin.collections.Map.Entry", vec!["q"]),
        ("Missing", vec![]),
    ] {
        assert_eq!(on(db, receiver), names, "{receiver}");
    }
    let named = |name| source_extensions_on(db, "kotlin.String", Some(name)).len();
    assert_eq!(["a", "b", "c", "d", ""].map(named), [1, 1, 1, 0, 0]);
    assert_eq!(source_callables_named(db, "r").len(), 1);
}

/// A JVM class Kotlin maps has the key of the Kotlin type, whether the
/// receiver spells it or `String` resolves to it for want of a standard
/// library. Any other class keeps its own name.
#[test]
fn a_mapped_jvm_receiver_has_the_kotlin_key() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry().cloned() else {
        vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    db.add_kotlin(
        "fun java.lang.String.a() {}\nfun String.d() {}\nfun java.util.List<Int>.b() {}\n\
         fun java.util.Date.c() {}\nfun java.lang.Integer.e() {}\n\
         fun java.io.Serializable.f() {}\n",
    );
    db.seal_workspace();
    let classpath = ClasspathInput::new(db.db(), Arc::from([jdk]));
    db.db_mut().set_classpath(classpath);
    for (receiver, names) in [
        ("kotlin.String", vec!["a", "d"]),
        ("kotlin.collections.List", vec!["b"]),
        ("java.util.Date", vec!["c"]),
        ("kotlin.Int", vec!["e"]),
        ("java.lang.Integer", vec![]),
        ("java.io.Serializable", vec!["f"]),
    ] {
        assert_eq!(on(db.db(), receiver), names, "{receiver}");
    }
}

/// REQ-8357, REQ-8601: a body edit recomputes neither the module's
/// tables nor an archive's index, and a declaration edit rebuilds the
/// tables of its own module alone.
#[test]
fn an_edit_rebuilds_the_tables_of_its_own_module_alone() {
    let before = "package p\nfun String.a(): Int { return 1 }\n";
    let (mut db, sources, logs) = workspace(&[
        ("a", "a/A.kt", before),
        ("b", "b/B.kt", "package q\nfun String.b() {}\n"),
    ]);
    let ask = |db: &TestDb| {
        let db = db.db();
        let archives = db.classpath().unwrap().jars(db);
        let library: usize = archives
            .iter()
            .filter_map(|jar| vlie_library_index::jar_callable_index(db, jar.jar_id(db)))
            .map(|index| index.callables().named("shout").count())
            .sum();
        assert_eq!(library, 1);
        (
            source_callables_named(db, "c").len(),
            on(db, "kotlin.String"),
        )
    };
    assert_eq!(ask(&db), (0, vec!["a".to_owned(), "b".to_owned()]));

    let reran = |db: &TestDb| {
        *logs.lock() = Some(Vec::new());
        let answer = ask(db);
        let ran = logs.lock().take().unwrap();
        let count = |query: &str| ran.iter().filter(|q| q.contains(query)).count();
        assert_eq!(count("jar_symbol_index"), 0, "{ran:#?}");
        assert_eq!(count("indexed_archive"), 0, "{ran:#?}");
        let tables = (count("unit_top_levels"), count("unit_extensions"));
        assert!(count("item_tree") > 0, "the edit was seen: {ran:#?}");
        (answer, tables)
    };
    db.set_file_text(
        sources[0],
        "package p\nfun String.a(): Int { return 2 + 3 }\n",
    );
    let (answer, tables) = reran(&db);
    assert_eq!(answer, (0, vec!["a".to_owned(), "b".to_owned()]));
    assert_eq!(tables, (0, 0));

    db.set_file_text(
        sources[0],
        "package p\nfun String.a(): Int { return 2 }\nval String.c: Int get() = 1\n",
    );
    let (answer, tables) = reran(&db);
    assert_eq!(
        answer,
        (1, vec!["a".to_owned(), "c".to_owned(), "b".to_owned()])
    );
    assert_eq!(tables, (1, 1));
}
