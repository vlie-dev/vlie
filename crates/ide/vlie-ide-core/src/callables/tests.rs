// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, FileCompilations, JarEntry, KotlincOptions,
    ModuleAssignments, TestDb,
};

use smol_str::SmolStr;
use vlie_declaration_index::TypeAliasLoc;
use vlie_salsa::{FileId, SourceFile};
use vlie_type_model::Type;

use super::*;

fn fixture(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures")
        .join(name)
}

/// Put the slice of the standard library and the archive of top-level
/// declarations on the classpath of `db`.
pub fn use_fixture_archives(db: &mut TestDb) {
    use_archives(
        db,
        ["stdlib-slice.jar", "kotlin-callables.jar"].map(fixture),
    );
}

/// Put the archives at `paths` on the classpath of `db`.
pub fn use_archives(db: &mut TestDb, paths: impl IntoIterator<Item = PathBuf>) {
    let entry = |path: PathBuf| {
        let hash = vlie_runtime::hash_archive(&path).unwrap();
        JarEntry::new(path, *hash.as_bytes())
    };
    let jars: Vec<JarEntry> = paths.into_iter().map(entry).collect();
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
}

/// Give each of `files` the module and the compilation `main` of its
/// name, or the module alone where `assigned` is false, over the given
/// compilations.
fn use_compilations(
    db: &mut TestDb,
    files: &[(FileId, CompilationId, bool)],
    compilations: BTreeMap<CompilationId, Compilation>,
) {
    let assigned = files.iter().filter(|(.., assigned)| *assigned);
    let assigned = assigned.map(|(file, id, _)| (*file, id.clone())).collect();
    let table = FileCompilations::new(db.db(), assigned, compilations);
    vlie_salsa::Db::set_file_compilations(db.db_mut(), table);
    let modules = files.iter().map(|(file, id, _)| (*file, id.module.clone()));
    let modules = ModuleAssignments::new(db.db(), modules.collect(), BTreeMap::new());
    db.db_mut().set_module_assignments(modules);
}

fn compilation(module: &str, name: &str) -> CompilationId {
    CompilationId {
        module: module.into(),
        name: name.into(),
    }
}

/// Each found declaration as `package.name`, a library's marked.
fn shown(db: &TestDb, file: SourceFile, lookup: CallableLookup<'_, '_>) -> Vec<String> {
    kotlin_callables(db.db(), file, lookup)
        .iter()
        .map(|found| {
            let library = match found.target {
                CallableTarget::Function(m) | CallableTarget::Property(m) => {
                    m.owner.origin(db.db()) == vlie_salsa::DeclOrigin::Bytecode
                }
                CallableTarget::TypeAlias(alias) => {
                    matches!(alias, TypeAliasLoc::Library { .. })
                }
            };
            let mark = if library { " (library)" } else { "" };
            format!("{}.{}{mark}", found.package, found.name)
        })
        .collect()
}

/// The declared type of the property `name` of `file`.
fn type_of<'db>(db: &'db TestDb, file: SourceFile, name: &str) -> Type<'db> {
    let db = db.db();
    let declared = vlie_item_tree::queries::item_tree(db, file)
        .items
        .iter()
        .find_map(|item| match item {
            vlie_item_tree::Item::Property(p) if p.name.as_str() == name => p.type_ref.as_ref(),
            _ => None,
        })
        .expect("a property with a declared type");
    let imports = vlie_name_resolution::file_import_map(db, file);
    vlie_inference_bodies::resolve_type_ref_with_owner(db, &imports, declared, None)
}

/// One lookup by name reads the workspace and every archive, in any package,
/// functions, properties and typealiases alike.
#[test]
fn a_name_is_found_in_the_workspace_and_in_archives() {
    let mut db = TestDb::new();
    let (user, _) = db.add_kotlin("package u\n");
    db.add_kotlin("package p\nfun launch() {}\nval Int.version get() = 1\n");
    db.add_kotlin("package q\ntypealias Names = Int\nfun launch(n: Int) {}\n");
    let (java, _) = db.add_java("package u;\nclass J {}\n");
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let by_name = |file, name| shown(&db, file, CallableLookup::Name(name));
    assert_eq!(
        by_name(user, "launch"),
        ["p.launch", "q.launch", "lib.calls.launch (library)"]
    );
    assert_eq!(
        by_name(user, "version"),
        ["p.version", "lib.calls.version (library)"]
    );
    assert_eq!(
        by_name(user, "Names"),
        ["q.Names", "lib.calls.Names (library)"]
    );
    assert_eq!(by_name(user, "missing"), [""; 0]);
    assert_eq!(by_name(java, "launch"), [""; 0]);
}

/// A private declaration is its own file's, an internal one its module's
/// and that of the modules that have it as a friend.
#[test]
fn a_name_is_found_only_where_it_is_visible() {
    let compilation = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let text = "package p\nprivate fun own() {}\ninternal fun ours() {}\nfun everyones() {}\n";
    let mut db = TestDb::new();
    let (lib, lib_id) = db.add_kotlin(text);
    let (app, app_id) = db.add_kotlin("package a\n");
    let (friend, friend_id) = db.add_kotlin("package f\n");
    let (apart, apart_id) = db.add_kotlin("package x\n");
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let archives = |names: &[&str]| Some(names.iter().map(|n| fixture(n)).collect());
    let modules = [
        (lib_id, "lib"),
        (app_id, "app"),
        (friend_id, "friend"),
        (apart_id, "apart"),
    ];
    let both = archives(&["stdlib-slice.jar", "kotlin-callables.jar"]);
    let table = BTreeMap::from([
        (
            compilation("lib"),
            Compilation {
                archives: both.clone(),
                ..Compilation::default()
            },
        ),
        (
            compilation("app"),
            Compilation {
                archives: both.clone(),
                depends_on: vec![compilation("lib")],
                ..Compilation::default()
            },
        ),
        (
            compilation("friend"),
            Compilation {
                archives: both,
                depends_on: vec![compilation("lib")],
                friend_compilations: vec![compilation("lib")],
                kotlinc: Some(Arc::new(KotlincOptions {
                    friend_paths: vec![fixture("kotlin-callables.jar")],
                    ..KotlincOptions::default()
                })),
                ..Compilation::default()
            },
        ),
        (
            compilation("apart"),
            Compilation {
                archives: archives(&["stdlib-slice.jar"]),
                ..Compilation::default()
            },
        ),
    ]);
    let by_file = modules.map(|(file, module)| (file, compilation(module)));
    let table = FileCompilations::new(db.db(), BTreeMap::from(by_file), table);
    vlie_salsa::Db::set_file_compilations(db.db_mut(), table);
    let by_file = modules.map(|(file, module)| (file, module.into()));
    let depends = [
        ("lib".into(), vec![]),
        ("app".into(), vec!["lib".into()]),
        ("friend".into(), vec!["lib".into()]),
        ("apart".into(), vec![]),
    ];
    let assignments =
        ModuleAssignments::new(db.db(), BTreeMap::from(by_file), BTreeMap::from(depends));
    db.db_mut().set_module_assignments(assignments);

    let sees = |file| {
        let names = [
            "own",
            "ours",
            "everyones",
            "launch",
            "internalLaunch",
            "HiddenNames",
        ];
        names.map(|name| !shown(&db, file, CallableLookup::Name(name)).is_empty())
    };
    assert_eq!(sees(lib), [true, true, true, true, false, false]);
    assert_eq!(sees(app), [false, false, true, true, false, false]);
    assert_eq!(sees(friend), [false, true, true, true, true, true]);
    assert_eq!(sees(apart), [false; 6]);
}

/// A receiver finds the extensions on its class, then those on its
/// supertypes and at last the generic ones, from both kinds of table.
#[test]
fn a_receiver_finds_the_extensions_on_its_supertypes() {
    let mut db = TestDb::new();
    let text = "package u\nopen class Base\nclass Derived : Base()\nclass Other\n\
        val derived: Derived? = null\nval other: Other = Other()\nval text: String = \"\"\n\
        val list: MutableList<String> = TODO()\nval ints: IntArray = TODO()\n\
        val number: Int = 1\nval action: () -> Int = TODO()\n\
        val later: suspend () -> Int = TODO()\nval unknown: Missing = TODO()\n\
        fun <T> T.any() {}\nfun Base.base() {}\nval Derived.own get() = 1\n\
        fun Number.numeric() {}\nfun <T : Base> T.bounded() {}\n";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let on = |name| {
        let mut found = shown(
            &db,
            file,
            CallableLookup::Receiver(type_of(&db, file, name)),
        );
        // The standard library's are many; the fixture's are enough.
        found.retain(|name| !name.starts_with("kotlin"));
        found
    };
    let any = [
        "u.any",
        "u.bounded",
        "lib.calls.also2 (library)",
        "lib.calls.clampTo (library)",
        "lib.calls.describe (library)",
    ];
    let with_any =
        |own: &[&str]| -> Vec<String> { own.iter().chain(&any).map(ToString::to_string).collect() };
    assert_eq!(on("derived"), with_any(&["u.own", "u.base"]));
    assert_eq!(on("other"), with_any(&[]));
    assert_eq!(
        on("text"),
        with_any(&[
            "lib.calls.head (library)",
            "lib.calls.orDash (library)",
            "lib.calls.shout (library)"
        ])
    );
    let list = on("list");
    for name in ["swapEnds", "second", "joined", "total"] {
        let shown = format!("lib.calls.{name} (library)");
        assert!(list.contains(&shown), "{name}: {list:?}");
    }
    assert_eq!(list[0], "lib.calls.swapEnds (library)");
    assert_eq!(on("ints"), with_any(&["lib.calls.total (library)"]));
    assert_eq!(
        on("number"),
        with_any(&["lib.calls.partTwo (library)", "u.numeric"])
    );
    assert_eq!(on("action"), with_any(&["lib.calls.twice (library)"]));
    assert_eq!(on("later"), with_any(&["lib.calls.begin (library)"]));
    assert_eq!(on("unknown"), [""; 0]);
}

/// A file of no compilation reads as its module's `main`, so it finds no
/// declaration that only the module's tests compile.
#[test]
fn a_file_outside_every_compilation_finds_what_its_modules_main_does() {
    let mut db = TestDb::new();
    let (_, main) = db.add_kotlin("package p\nfun shared() {}\n");
    let (_, test) = db.add_kotlin("package p\nfun onlyTests() {}\nfun Int.onInt() {}\n");
    let (loose, loose_id) = db.add_kotlin("package p\nfun own() {}\nval n: Int = 1\n");
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let (of_main, of_test) = (compilation("m", "main"), compilation("m", "test"));
    let with = |depends_on| Compilation {
        depends_on,
        ..Compilation::default()
    };
    use_compilations(
        &mut db,
        &[
            (main, of_main.clone(), true),
            (test, of_test.clone(), true),
            (loose_id, of_main.clone(), false),
        ],
        BTreeMap::from([
            (of_main.clone(), with(Vec::new())),
            (of_test, with(vec![of_main])),
        ]),
    );
    let found = |name| shown(&db, loose, CallableLookup::Name(name));
    assert_eq!(found("shared"), ["p.shared"]);
    assert_eq!(found("own"), ["p.own"]);
    assert_eq!(found("onlyTests"), [""; 0]);
    let receiver = type_of(&db, loose, "n");
    let name = "onInt";
    let lookup = CallableLookup::Extension { receiver, name };
    assert_eq!(shown(&db, loose, lookup), [""; 0]);
}

/// REQ-1478: a lookup opens the archives its compilation reads and no
/// other, however many the classpath holds.
#[test]
fn an_archive_another_compilation_reads_is_not_opened() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (file, id) = db.add_kotlin("package u\n");
    db.seal_workspace();
    use_archives(
        &mut db,
        [
            "stdlib-slice.jar",
            "kotlin-callables.jar",
            "coroutines-slice.jar",
            "kotlin-renamed-facade.jar",
        ]
        .map(fixture),
    );
    let main = compilation("m", "main");
    let archives = Compilation {
        archives: Some([fixture("kotlin-callables.jar")].into()),
        ..Compilation::default()
    };
    use_compilations(
        &mut db,
        &[(id, main.clone(), true)],
        BTreeMap::from([(main, archives)]),
    );
    *logs.lock() = Some(Vec::new());
    assert_eq!(
        shown(&db, file, CallableLookup::Name("launch")),
        ["lib.calls.launch (library)"]
    );
    assert_eq!(shown(&db, file, CallableLookup::Name("renamed")), [""; 0]);
    let ran = logs.lock().take().unwrap();
    let count = |query: &str| ran.iter().filter(|q| q.contains(query)).count();
    assert_eq!(count("jar_may_hold_callables"), 1, "{ran:#?}");
    assert_eq!(count("jar_symbol_index"), 1, "{ran:#?}");
}

/// Of two archives with one facade, the declarations are those of the
/// copy the compilation reads, once each.
#[test]
fn a_facade_two_archives_hold_is_found_in_the_copy_that_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy.jar");
    std::fs::copy(fixture("kotlin-callables.jar"), &copy).unwrap();
    for paths in [
        [fixture("kotlin-callables.jar"), copy.clone()],
        [copy, fixture("kotlin-callables.jar")],
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin("package u\nval text: String = \"\"\n");
        db.seal_workspace();
        use_archives(
            &mut db,
            std::iter::once(fixture("stdlib-slice.jar")).chain(paths),
        );
        assert_eq!(
            shown(&db, file, CallableLookup::Name("launch")),
            ["lib.calls.launch (library)"]
        );
        let receiver = type_of(&db, file, "text");
        let name = "shout";
        let lookup = CallableLookup::Extension { receiver, name };
        assert_eq!(shown(&db, file, lookup), ["lib.calls.shout (library)"]);
    }
}

/// An extension is found whichever name of the receiver's class its
/// declaration writes, in source and in an archive, and on the interfaces
/// only the JVM class of a builtin has.
#[test]
fn a_receiver_finds_the_extensions_on_its_jvm_names() {
    let Some(jdk) = vlie_binary_archives::jdk_jar_entry().cloned() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let mut db = TestDb::new();
    let text = "package u\nval ints: IntArray = TODO()\nval names: Array<String> = TODO()\n\
        val number: Int = 1\nval text: String = \"\"\nval list: List<String> = TODO()\n\
        val boxed: java.lang.Integer = TODO()\n\
        fun java.lang.Integer.ofInteger() {}\nfun Int.ofInt() {}\n\
        fun java.io.Serializable.ofSerializable() {}\nfun Cloneable.ofCloneable() {}\n";
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    use_archives(
        &mut db,
        [
            fixture("stdlib-slice.jar"),
            fixture("kotlin-renamed-facade.jar"),
        ],
    );
    let mut jars = db.db().classpath().unwrap().jars(db.db()).to_vec();
    jars.push(jdk);
    let classpath = ClasspathInput::new(db.db(), jars.into());
    db.db_mut().set_classpath(classpath);
    for (property, expected) in [
        (
            "ints",
            vec!["ofSerializable", "saved", "ofCloneable", "copied"],
        ),
        (
            "names",
            vec!["ofSerializable", "saved", "ofCloneable", "copied"],
        ),
        ("text", vec!["ofSerializable", "saved"]),
        (
            "number",
            vec![
                "ofInt",
                "ofInteger",
                "plain",
                "wrapped",
                "ofSerializable",
                "saved",
            ],
        ),
        (
            "boxed",
            vec![
                "ofInt",
                "ofInteger",
                "plain",
                "wrapped",
                "ofSerializable",
                "saved",
            ],
        ),
        ("list", vec!["platform"]),
    ] {
        let receiver = type_of(&db, file, property);
        let found: Vec<SmolStr> =
            kotlin_callables(db.db(), file, CallableLookup::Receiver(receiver))
                .into_iter()
                .filter(|c| matches!(&*c.package, "u" | "lib.tools"))
                .map(|c| c.name)
                .filter(|name| name != "present")
                .collect();
        assert_eq!(found, expected, "{property}");
        // One name alone finds the same declaration.
        for name in expected {
            let lookup = CallableLookup::Extension { receiver, name };
            let found = kotlin_callables(db.db(), file, lookup);
            assert_eq!(found.len(), 1, "{property}: {name}");
        }
    }
}
