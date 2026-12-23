// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The symbol indexes of real archives (SPC-0270, REQ-1322, REQ-7432).

use std::path::PathBuf;

use vlie_salsa::{JarEntry, VlieDatabase};
use vlie_stubs::{LibrarySymbolIndex, LibrarySymbolKind, jar_symbol_index};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn entry_of(name: &str) -> JarEntry {
    let path = fixture(name);
    let hash = *vlie_common::ContentHash::of_archive(&path)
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
    let hash = *vlie_common::ContentHash::of_archive(&path)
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
