// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The symbol indexes of real archives (SPC-0270, REQ-1322, REQ-7432).

use std::path::PathBuf;

use vlie_library_index::{
    ANY_RECEIVER, LibraryCallableKind, LibrarySymbolIndex, LibrarySymbolKind, jar_callable_index,
    jar_symbol_index,
};
use vlie_salsa::{JarEntry, VlieDatabase};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn entry_of(name: &str) -> JarEntry {
    let path = fixture(name);
    let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
        .expect("hash the fixture")
        .as_bytes();
    JarEntry::new(path, hash)
}

fn symbols_of(entry: &JarEntry) -> Vec<(String, LibrarySymbolKind)> {
    let db = VlieDatabase::new();
    let index: std::sync::Arc<LibrarySymbolIndex> = jar_symbol_index(&db, entry.jar_id(&db));
    index
        .entries()
        .iter()
        .map(|e| (e.qualified_name().to_string(), e.kind))
        .collect()
}

fn holds(symbols: &[(String, LibrarySymbolKind)], name: &str, kind: LibrarySymbolKind) -> bool {
    symbols.iter().any(|(n, k)| n == name && *k == kind)
}

/// A Java archive offers its types by kind and the public and protected
/// fields and methods of its classes, and no constructor or package-private
/// member.
#[test]
fn a_java_archive_offers_types_fields_and_methods() {
    use LibrarySymbolKind::{Class, Field, Interface, Method};
    let symbols = symbols_of(&entry_of("java-fixtures.jar"));
    assert!(holds(&symbols, "com.example.Gauge", Interface));
    assert!(holds(&symbols, "com.example.Box", Class));
    assert!(holds(&symbols, "com.example.Box.Lid", Class));
    assert!(holds(&symbols, "com.example.Box.items", Field));
    assert!(holds(&symbols, "com.example.Box.run", Method));
    assert!(holds(&symbols, "com.example.Consts.I", Field));
    assert!(holds(&symbols, "com.example.Gauge.builder", Method));
    // Package-private `shared`, and `Box`'s public and protected constructors.
    assert!(symbols.iter().all(|(n, _)| n != "com.example.Box.shared"));
    assert!(symbols.iter().all(|(n, _)| n != "com.example.Box.Box"));
}

/// A Kotlin class offers its properties beside the JVM accessors that
/// implement them.
#[test]
fn a_kotlin_archive_offers_properties() {
    use LibrarySymbolKind::{Class, Method, Property};
    let symbols = symbols_of(&entry_of("kotlin-fixtures.jar"));
    assert!(holds(&symbols, "com.example.DataPoint", Class));
    assert!(holds(&symbols, "com.example.DataPoint.x", Property));
    assert!(holds(&symbols, "com.example.DataPoint.getX", Method));
}

/// An enum offers its constants, an annotation interface its kind, and the
/// top-level functions of a multi-file facade are named through the facade
/// source reaches them by, never through the part class that declares them.
#[test]
fn a_multi_file_facade_names_its_declarations_through_the_facade() {
    use LibrarySymbolKind::{Enum, EnumConstant, Method};
    let symbols = symbols_of(&entry_of("stdlib-slice.jar"));
    assert!(holds(&symbols, "kotlin.annotation.AnnotationTarget", Enum));
    assert!(holds(
        &symbols,
        "kotlin.annotation.AnnotationTarget.ANNOTATION_CLASS",
        EnumConstant
    ));
    assert!(holds(
        &symbols,
        "kotlin.collections.CollectionsKt.listOf",
        Method
    ));
    assert!(holds(&symbols, "kotlin.arrayOf", Method));
    assert!(
        symbols.iter().all(|(n, _)| !n.contains("__")),
        "{:?}",
        symbols
            .iter()
            .filter(|(n, _)| n.contains("__"))
            .collect::<Vec<_>>()
    );
    // The facade and its parts are no types.
    assert!(symbols.iter().all(|(n, _)| !n.ends_with("CollectionsKt")));
}

/// Each source set of a composite metadata archive has an index of its own.
#[test]
fn a_composite_archive_has_an_index_for_each_source_set() {
    let path = fixture("kmplib-metadata-1.0.jar");
    let hash = *vlie_runtime::hash_classpath_entry_cached(&path)
        .expect("hash the fixture")
        .as_bytes();
    let of = |source_set: &str| {
        symbols_of(&JarEntry::source_set_of(
            path.clone(),
            hash,
            source_set.into(),
        ))
        .into_iter()
        .map(|(name, _)| name)
        .collect::<Vec<_>>()
    };
    let common = of("commonMain");
    assert!(
        common.contains(&"fixture.lib.CommonApi".to_string()),
        "{common:?}"
    );
    assert!(!common.contains(&"fixture.lib.NonJvmApi".to_string()));
    assert!(of("nonJvmMain").contains(&"fixture.lib.NonJvmApi".to_string()));
}

/// The callables of `kotlin-callables.jar`, whose sources are beside it.
fn callables() -> std::sync::Arc<LibrarySymbolIndex> {
    let db = VlieDatabase::new();
    let entry = entry_of("kotlin-callables.jar");
    jar_callable_index(&db, entry.jar_id(&db)).expect("the archive has file facades")
}

/// Each top-level declaration has an entry of its kind, and an extension
/// the class its receiver erases to. A private declaration has none, and
/// neither has a member of a class.
#[test]
fn an_archive_offers_its_top_level_declarations_with_erased_receivers() {
    use LibraryCallableKind::{Function, Property, TypeAlias};
    let index = callables();
    let any = Some(ANY_RECEIVER);
    for (name, kind, receiver, internal) in [
        ("launch", Function, None, false),
        ("version", Property, None, false),
        ("Names", TypeAlias, None, false),
        ("HiddenNames", TypeAlias, None, true),
        ("internalLaunch", Function, None, true),
        ("shout", Function, Some("kotlin.String"), false),
        ("orDash", Function, Some("kotlin.String"), false),
        ("head", Property, Some("kotlin.String"), false),
        ("also2", Function, any, false),
        ("clampTo", Function, any, false),
        ("describe", Function, any, false),
        ("second", Function, Some("kotlin.collections.List"), false),
        (
            "swapEnds",
            Function,
            Some("kotlin.collections.MutableList"),
            false,
        ),
        (
            "pair",
            Function,
            Some("kotlin.collections.Map.Entry"),
            false,
        ),
        ("open", Function, Some("lib.calls.Box.Lid"), false),
        ("joined", Function, Some("kotlin.collections.List"), false),
        ("twice", Function, Some("kotlin.Function0"), false),
        (
            "begin",
            Function,
            Some("kotlin.coroutines.SuspendFunction0"),
            false,
        ),
        ("first2", Function, Some("kotlin.Array"), false),
        ("stamp", Function, Some("java.util.Date"), false),
        ("partOne", Function, None, false),
        ("partTwo", Function, Some("kotlin.Int"), false),
    ] {
        let found: Vec<_> = index
            .callables()
            .named(name)
            .map(|c| (c.package, c.kind, c.receiver, c.internal))
            .collect();
        assert_eq!(found, [("lib.calls", kind, receiver, internal)], "{name}");
    }
    for absent in ["privateLaunch", "member", "item", "Box", "sumOfInts"] {
        assert_eq!(index.callables().named(absent).count(), 0, "{absent}");
    }
}

/// An entry leads to its declaration: the facade or the part that holds it,
/// and its index there. Overloads keep their Kotlin name whatever JVM names
/// they compile to.
#[test]
fn an_entry_names_the_member_that_declares_it() {
    let index = callables();
    let mut reader =
        vlie_binary_archives::JarReader::from_path(&fixture("kotlin-callables.jar")).expect("open");
    let mut stub_of = |class: &str| {
        reader
            .read_class(&format!("{}.class", class.replace('.', "/")))
            .expect("read the facade")
    };
    let jvm_names: Vec<String> = index
        .callables()
        .named("total")
        .map(|c| {
            assert_eq!(c.facade, "lib.calls.CallablesKt");
            stub_of(c.facade).members[c.index as usize].name.to_string()
        })
        .collect();
    assert_eq!(jvm_names.len(), 3);
    for name in ["total", "sumOfInts", "sumOfDoubles"] {
        assert!(jvm_names.iter().any(|n| n == name), "{jvm_names:?}");
    }
    let part = index.callables().named("partTwo").next().expect("partTwo");
    assert_eq!(part.facade, "lib.calls.Parts__MorePartsKt");
    let alias = index.callables().named("Names").next().expect("Names");
    let info = stub_of(alias.facade).kotlin_info.expect("a Kotlin class");
    assert_eq!(info.type_aliases[alias.index as usize].name, "Names");
}

/// A lookup by receiver gives the extensions on that very class, by name,
/// and the generic ones under `Any`.
#[test]
fn extensions_are_found_by_their_receiver() {
    let index = callables();
    let on = |receiver: &str| -> Vec<&str> {
        index
            .callables()
            .extensions_on(receiver, None)
            .map(|c| c.name)
            .collect()
    };
    assert_eq!(on("kotlin.String"), ["head", "orDash", "shout"]);
    assert_eq!(on(ANY_RECEIVER), ["also2", "clampTo", "describe"]);
    assert_eq!(on("kotlin.collections.List"), ["joined", "second"]);
    assert_eq!(on("kotlin.collections.Iterable"), ["total", "total"]);
    assert_eq!(on("kotlin.IntArray"), ["total"]);
    assert!(on("kotlin.CharSequence").is_empty());
}

/// An archive without a file facade is not read for callables: a Java
/// archive, a Kotlin one whose module file lists none, and a JDK. An archive
/// with a facade is, whichever way it is known: from a module file, from
/// Kotlin metadata in a class file, and in the built-ins and each source set
/// of a composite archive.
#[test]
fn only_an_archive_that_holds_a_facade_is_read_for_callables() {
    let db = VlieDatabase::new();
    let of = |entry: &JarEntry| jar_callable_index(&db, entry.jar_id(&db));
    let builds = || vlie_library_index::index_builds().symbol_indexes;
    let before = builds();
    assert!(of(&entry_of("java-fixtures.jar")).is_none());
    assert!(of(&entry_of("kotlin-fixtures.jar")).is_none());
    match vlie_binary_archives::jdk_jar_entry() {
        Some(jdk) => assert!(of(jdk).is_none()),
        None => {
            vlie_test_support::lacks("a JDK (JAVA_HOME)", false);
        }
    }
    assert_eq!(builds(), before);
    let unmapped = of(&entry_of("coroutines-slice.jar")).expect("DelayKt is a facade");
    let delay = unmapped.callables().named("delay").next().expect("delay");
    assert_eq!(delay.package, "kotlinx.coroutines");
    let stdlib = of(&entry_of("stdlib-slice.jar")).expect("the standard library has facades");
    let named = |name: &str| {
        stdlib
            .callables()
            .named(name)
            .map(|c| (c.package, c.receiver))
            .collect::<Vec<_>>()
    };
    assert_eq!(named("arrayOfNulls"), [("kotlin", None)]);
    assert!(named("let").contains(&("kotlin", Some(ANY_RECEIVER))));
    assert!(named("toList").contains(&("kotlin.collections", Some("kotlin.collections.Iterable"))));
    let path = fixture("kmplib-metadata-1.0.jar");
    let hash = entry_of("kmplib-metadata-1.0.jar").hash;
    let common = of(&JarEntry::source_set_of(path, hash, "commonMain".into()))
        .expect("commonMain declares a function");
    assert_eq!(common.callables().named("commonFun").count(), 1);
    assert_eq!(common.callables().named("nonJvmFun").count(), 0);
}

/// `kotlin-renamed-facade.jar` has no module file, and `@file:JvmName` gives
/// its one facade a name of its own. Its declarations are found all the same,
/// each JVM class its receivers name under the Kotlin key.
#[test]
fn a_renamed_facade_without_a_module_file_is_found() {
    let db = VlieDatabase::new();
    let entry = entry_of("kotlin-renamed-facade.jar");
    let index = jar_callable_index(&db, entry.jar_id(&db)).expect("Tools is a facade");
    let renamed = index.callables().named("renamed").next().expect("renamed");
    assert_eq!(
        (renamed.package, renamed.facade),
        ("lib.tools", "lib.tools.Tools")
    );
    assert_eq!(index.callables().named("Row").count(), 1);
    let on = |receiver| -> Vec<&str> {
        let found = index.callables().extensions_on(receiver, None);
        found.map(|c| c.name).collect()
    };
    assert_eq!(on("kotlin.Int"), ["plain", "wrapped"]);
    assert_eq!(on("kotlin.collections.List"), ["platform"]);
    assert_eq!(on("kotlin.Cloneable"), ["copied"]);
    assert_eq!(on("java.io.Serializable"), ["saved"]);
    assert_eq!(on("java.lang.Integer"), [""; 0]);
}

/// A real archive's class files name the platform classes they use and not
/// the archive's own classes, and a second database reads the stored set.
#[test]
fn an_archives_class_files_name_outside_classes() {
    // Queries read only a cache that someone holds open.
    let _lease = vlie_library_index::open_stub_cache();
    let entry = entry_of("java-fixtures.jar");
    let read = || {
        let db = VlieDatabase::new();
        vlie_library_index::jar_class_references(&db, entry.jar_id(&db))
    };
    let references = read();
    let names = |binary| references.may_name(vlie_class_file::top_level_class_key(binary));
    assert!(names("java/lang/Object"));
    assert!(!names("com/example/Box"));
    assert!(!names("com/example/Absent"));
    vlie_library_index::flush_stub_cache();
    assert_eq!(read(), references);
}
