// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions, ModuleAssignments};

use vlie_declaration_index::TypeAliasLoc;
use vlie_salsa::{FileId, SourceFile};
use vlie_type_model::Type;

use std::path::PathBuf;
use vlie_ide_symbol_queries::callables::{CallableLookup, CallableTarget, kotlin_callables};
use vlie_test_mocks::{MemoryBinaryArchiveReader, TestDb};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from("memory-fixtures").join(name)
}

/// Checked-in compiler fixtures are embedded at compile time. The shared
/// archive port serves the encoded bytes without opening an OS file.
fn archive_bytes(name: &str) -> &'static [u8] {
    macro_rules! fixture_bytes {
        ($file:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../vlie-binary-library-tests/tests/fixtures/",
                $file
            ))
        };
    }
    match name {
        "stdlib-slice.jar" => fixture_bytes!("stdlib-slice.jar"),
        "kotlin-callables.jar" | "copy.jar" => fixture_bytes!("kotlin-callables.jar"),
        "coroutines-slice.jar" => fixture_bytes!("coroutines-slice.jar"),
        "kotlin-renamed-facade.jar" => fixture_bytes!("kotlin-renamed-facade.jar"),
        _ => panic!("unknown binary fixture {name}"),
    }
}

fn use_archives(db: &mut TestDb, paths: impl IntoIterator<Item = PathBuf>) {
    let mut reader = MemoryBinaryArchiveReader::default();
    let entries = paths
        .into_iter()
        .map(|path| {
            let bytes = archive_bytes(path.file_name().unwrap().to_str().unwrap());
            reader.insert_archive(path, bytes)
        })
        .collect();
    reader.install(db.db_mut(), entries);
}

fn use_fixture_archives(db: &mut TestDb) {
    use_archives(
        db,
        ["stdlib-slice.jar", "kotlin-callables.jar"].map(fixture),
    );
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
    let copy = fixture("copy.jar");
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

#[test]
fn package_and_top_level_binary_queries_preserve_alias_and_extension_contracts() {
    use rustc_hash::FxHashSet;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::callables::kotlin_top_levels;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::symbol::SymbolId;

    let mut db = TestDb::new();
    let (reader, _) = db.add_kotlin("package u\n");
    let (java, _) = db.add_java("package u; class JavaReader {}");
    db.seal_workspace();
    use_fixture_archives(&mut db);
    let salsa = db.db();
    let view = symbol_view(salsa, reader);
    let packages = FxHashSet::from_iter(["lib.calls".into()]);
    let members = kotlin_callables(salsa, reader, CallableLookup::Packages(&packages));
    assert!(members.iter().all(|member| member.package == "lib.calls"
        && !matches!(member.target, CallableTarget::TypeAlias(_))));
    for (name, extension, property) in [
        ("launch", false, false),
        ("version", false, true),
        ("partOne", false, false),
        ("partTwo", true, false),
        ("head", true, true),
    ] {
        let found = members
            .iter()
            .find(|member| member.name == name)
            .unwrap_or_else(|| panic!("missing {name}"));
        assert_eq!(found.is_extension, extension);
        assert_eq!(
            matches!(found.target, CallableTarget::Property(_)),
            property
        );
    }
    assert!(!members.iter().any(|member| matches!(
        member.name.as_str(),
        "internalLaunch" | "privateLaunch" | "HiddenNames"
    )));
    let top = kotlin_top_levels(salsa, reader, &|name| {
        matches!(
            name,
            "Names" | "head" | "launch" | "partOne" | "partTwo" | "version"
        )
    });
    assert_eq!(top.len(), 4);
    assert!(top.iter().all(|member| !member.is_extension));
    let alias = top.iter().find(|member| member.name == "Names").unwrap();
    let CallableTarget::TypeAlias(loc) = alias.target else {
        panic!("expected a library typealias");
    };
    assert!(matches!(loc, TypeAliasLoc::Library { .. }));
    let symbol = DefKind::TypeAlias(loc);
    let id = SymbolId::of_in(salsa, view, &symbol).unwrap();
    assert_eq!(
        id.archive,
        vlie_ide_symbol_queries::archive::archive_hex(salsa, 1)
    );
    assert!(id.key.ends_with("#alias:Names"));
    assert!(id.resolve(salsa) == Some(symbol));
    assert!(id.usage.is_none());
    let restored: SymbolId = serde_json::from_str(&serde_json::to_string(&id).unwrap()).unwrap();
    assert!(restored.resolve(salsa) == Some(symbol));
    assert!(kotlin_top_levels(salsa, java, &|_| true).is_empty());
    assert!(kotlin_callables(salsa, java, CallableLookup::Packages(&packages)).is_empty());
}

#[test]
fn a_nested_library_alias_has_its_own_archive_identity_and_expanded_type() {
    use rowan::TextSize;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::archive::{archive_hex, source_alias_name};
    use vlie_ide_symbol_queries::navigation::{alias_class, symbol_view};
    use vlie_ide_symbol_queries::symbol::SymbolId;
    use vlie_ide_symbol_queries::symbol_at;

    let mut db = TestDb::new();
    db.add_java("package java.lang; public class String {}");
    let source = "package u\nimport lib.aliases.Owner.Text\nfun use(value: Text) = value\nfun ordinary(value: String) = value";
    let (reader, _) = db.add_kotlin(source);
    db.seal_workspace();
    let mut archive = MemoryBinaryArchiveReader::default();
    let stdlib = archive.insert_archive(
        fixture("stdlib-slice.jar"),
        archive_bytes("stdlib-slice.jar"),
    );
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../vlie-binary-library-tests/tests/fixtures/kotlin-nested-alias.jar"
    ));
    let alias_archive = archive.insert_archive(fixture("nested.jar"), bytes);
    archive.install(db.db_mut(), vec![stdlib, alias_archive]);
    let salsa = db.db();
    let offset = TextSize::of(&source[..source.rfind("Text").unwrap()]);
    let symbol = symbol_at(salsa, reader, offset).expect("nested library alias use");
    let DefKind::TypeAlias(loc) = symbol else {
        panic!("expected a library alias");
    };
    assert!(matches!(loc, TypeAliasLoc::Library { .. }));
    assert!(source_alias_name(salsa, loc).is_none());
    let view = symbol_view(salsa, reader);
    let id = SymbolId::of_in(salsa, view, &symbol).unwrap();
    assert_eq!(id.key, "lib/aliases/Owner#alias:Text");
    assert_eq!(id.archive, archive_hex(salsa, 1));
    assert!(id.resolve(salsa) == Some(symbol));
    let expanded = alias_class(salsa, reader, loc).expect("expanded String type");
    let fqn = expanded.fqn(salsa);
    assert_eq!(fqn.class_path.as_ref(), ["String"]);
    assert!(fqn.package == "kotlin" || fqn.package == "java.lang");
    let references = vlie_ide_symbol_queries::find_references(salsa, &symbol, false);
    assert!(
        references
            .iter()
            .any(|reference| reference.range.start() == offset)
    );
    let direct = TextSize::of(&source[..source.rfind("String").unwrap()]);
    assert!(
        !references
            .iter()
            .any(|reference| reference.range.start() == direct)
    );
    let mut replacement = MemoryBinaryArchiveReader::default();
    let only_stdlib = replacement.insert_archive(
        fixture("stdlib-slice.jar"),
        archive_bytes("stdlib-slice.jar"),
    );
    replacement.install(db.db_mut(), vec![only_stdlib]);
    assert!(id.resolve(db.db()).is_none());
}
#[test]
fn composite_metadata_callables_follow_the_compilations_selected_source_sets() {
    use smol_str::SmolStr;
    use vlie_core::TargetPlatform;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::symbol::SymbolId;
    use vlie_salsa::JarEntry;

    let mut db = TestDb::new();
    let (reader, reader_id) = db.add_kotlin("package use\n");
    db.seal_workspace();
    let archive_path = fixture("kmplib-metadata-1.0.jar");
    let mut archives = MemoryBinaryArchiveReader::default();
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../vlie-binary-library-tests/tests/fixtures/kmplib-metadata-1.0.jar"
    ));
    let entry = archives.insert_archive(archive_path.clone(), bytes);
    let sets = ["nonJvmMain", "commonMain"];
    archives.install(
        db.db_mut(),
        sets.map(|set| JarEntry::source_set_of(archive_path.clone(), entry.hash, set.into()))
            .to_vec(),
    );
    let id = compilation("app", "commonMain");
    let assign = |db: &mut TestDb, sets: &[&str]| {
        let source_sets: Arc<[SmolStr]> = sets
            .iter()
            .map(|set| (*set).into())
            .collect::<Vec<_>>()
            .into();
        let table = BTreeMap::from([(
            id.clone(),
            Compilation {
                target_platform: TargetPlatform::Common,
                archives: Some(Arc::from([archive_path.clone()])),
                kmp_source_sets: Arc::new([(archive_path.clone(), source_sets)].into()),
                ..Compilation::default()
            },
        )]);
        use_compilations(db, &[(reader_id, id.clone(), true)], table);
    };
    assign(&mut db, &sets);
    let find_id = |db: &TestDb, name: &str| {
        let salsa = db.db();
        let found = kotlin_callables(salsa, reader, CallableLookup::Name(name));
        assert_eq!(found.len(), 1, "{name}");
        let CallableTarget::Function(member) = found[0].target else {
            panic!("expected a metadata function");
        };
        let symbol = DefKind::Function(member);
        let id = SymbolId::of_in(salsa, symbol_view(salsa, reader), &symbol).unwrap();
        assert!(id.resolve(salsa) == Some(symbol));
        id
    };
    let common = find_id(&db, "commonFun");
    let non_jvm = find_id(&db, "nonJvmFun");
    assert!(common.archive.as_ref().unwrap().ends_with(".commonMain"));
    assert!(non_jvm.archive.as_ref().unwrap().ends_with(".nonJvmMain"));
    assign(&mut db, &["commonMain"]);
    assert_eq!(find_id(&db, "commonFun"), common);
    assert!(kotlin_callables(db.db(), reader, CallableLookup::Name("nonJvmFun")).is_empty());
    assert!(non_jvm.resolve(db.db()).is_some());
}

#[test]
fn klib_callables_preserve_aliases_receivers_and_hidden_declarations() {
    use rustc_hash::FxHashSet;
    use vlie_core::TargetPlatform;
    use vlie_hir_queries::DefKind;
    use vlie_ide_symbol_queries::callables::kotlin_top_levels;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_ide_symbol_queries::symbol::SymbolId;

    let mut db = TestDb::new();
    let (reader, reader_id) =
        db.add_kotlin("package use\nimport fixture.ktor.Routing\nval route: Routing = TODO()\n");
    db.seal_workspace();
    let archive_path = fixture("ktor-receivers.klib");
    let mut archives = MemoryBinaryArchiveReader::default();
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../vlie-binary-library-tests/tests/fixtures/ktor-receivers.klib"
    ));
    let entry = archives.insert_archive(archive_path.clone(), bytes);
    archives.install(db.db_mut(), vec![entry]);
    let id = compilation("app", "commonMain");
    let table = BTreeMap::from([(
        id.clone(),
        Compilation {
            target_platform: TargetPlatform::Common,
            archives: Some(Arc::from([archive_path])),
            ..Compilation::default()
        },
    )]);
    use_compilations(&mut db, &[(reader_id, id, true)], table);
    let salsa = db.db();
    let view = symbol_view(salsa, reader);
    let aliases = kotlin_top_levels(salsa, reader, &|name| name == "Handler");
    assert_eq!(aliases.len(), 1);
    let CallableTarget::TypeAlias(alias) = aliases[0].target else {
        panic!("expected a metadata alias");
    };
    let symbol = DefKind::TypeAlias(alias);
    let identity = SymbolId::of_in(salsa, view, &symbol).unwrap();
    assert!(identity.key.ends_with("#alias:Handler"));
    assert!(identity.resolve(salsa) == Some(symbol));
    assert!(kotlin_callables(salsa, reader, CallableLookup::Name("hiddenTopLevel")).is_empty());
    assert_eq!(
        kotlin_callables(salsa, reader, CallableLookup::Name("embeddedServer")).len(),
        1
    );
    let packages = FxHashSet::from_iter(["fixture.ktor".into()]);
    assert!(
        kotlin_callables(salsa, reader, CallableLookup::Packages(&packages))
            .iter()
            .all(|member| member.package == "fixture.ktor"
                && !matches!(member.target, CallableTarget::TypeAlias(_)))
    );
    let receiver = type_of(&db, reader, "route");
    let extensions = kotlin_callables(
        salsa,
        reader,
        CallableLookup::Extension {
            receiver,
            name: "post",
        },
    );
    assert_eq!(extensions.len(), 2);
    assert!(
        extensions
            .iter()
            .all(|found| found.is_extension && matches!(found.target, CallableTarget::Function(_)))
    );
}
