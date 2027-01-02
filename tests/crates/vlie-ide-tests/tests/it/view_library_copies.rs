// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::TextSize;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use vlie_core::FileId;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_ide_declaration_rendering::library::{
    library_document, library_implementations, library_symbol_at,
};
use vlie_ide_symbol_queries::navigation::Destination;
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, JarEntry, SourceFile, VlieDatabase,
};
use vlie_test_mocks::TestDb;

fn at(text: &str, name: &str) -> TextSize {
    TextSize::try_from(text.find(name).unwrap()).unwrap()
}

fn entry(path: std::path::PathBuf) -> JarEntry {
    let hash = vlie_runtime::hash_classpath_entry_cached(&path).unwrap();
    JarEntry::new(path, *hash.as_bytes())
}

fn install_pair(db: &mut TestDb, files: [FileId; 2], entries: &[JarEntry], shared: &[JarEntry]) {
    let keys = ["a", "b"].map(|module| CompilationId {
        module: module.into(),
        name: "main".into(),
    });
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(files[0], keys[0].clone()), (files[1], keys[1].clone())]),
        keys.into_iter()
            .zip(entries)
            .map(|(key, entry)| {
                (
                    key,
                    Compilation {
                        platform: shared.iter().find(|jar| jar.jdk_platform).map(|jar| {
                            vlie_salsa::PlatformArchive {
                                path: jar.path.clone(),
                                release: jar.release,
                            }
                        }),
                        archives: Some(
                            std::iter::once(entry.path.clone())
                                .chain(shared.iter().map(|jar| jar.path.clone()))
                                .collect::<Vec<_>>()
                                .into(),
                        ),
                        ..Compilation::default()
                    },
                )
            })
            .collect(),
    );
    db.db_mut().set_file_compilations(table);
    let all: Vec<_> = entries.iter().chain(shared).cloned().collect();
    let input = vlie_salsa::ClasspathInput::new(db.db(), all.into());
    db.db_mut().set_classpath(input);
}

// Java 8 class with public native methods, which need no Code attribute.
// Both archives declare hit(int); the second adds a static method, a
// same-arity overload and a virtual method absent from the first.
fn class(extra: bool) -> Vec<u8> {
    let mut bytes = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 16];
    for (i, text) in [
        (1, "p/Lib"),
        (3, "java/lang/Object"),
        (5, "hit"),
        (6, "(I)I"),
        (7, "extra"),
        (8, "()I"),
        (9, "(J)I"),
        (10, "only"),
        (11, "<init>"),
        (12, "()V"),
        (13, "Code"),
    ] {
        bytes.push(1);
        bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
        if i < 5 {
            bytes.extend_from_slice(&[7, 0, i]);
        }
    }
    // NameAndType Object.<init>:()V and Methodref Object.<init>.
    bytes.extend_from_slice(&[12, 0, 11, 0, 12, 10, 0, 4, 0, 14]);
    for word in [0x21_u16, 2, 4, 0, 0, if extra { 5 } else { 2 }] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    if extra {
        for word in [0x109_u16, 7, 8, 0] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
    }
    for word in [0x109_u16, 5, 6, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    if extra {
        for word in [0x109_u16, 5, 9, 0, 0x101, 10, 8, 0] {
            bytes.extend_from_slice(&word.to_be_bytes());
        }
    }
    // A public default constructor with a five-byte Code body that
    // invokes Object.<init>, so a Java caller can subclass either copy.
    for word in [1u16, 11, 12, 1, 13] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes.extend_from_slice(&17u32.to_be_bytes());
    bytes.extend_from_slice(&[0, 1, 0, 1, 0, 0, 0, 5, 0x2a, 0xb7, 0, 15, 0xb1, 0, 0, 0, 0]);
    bytes.extend_from_slice(&0u16.to_be_bytes());
    bytes
}

/// References and calls through both compilation-selected copies of a method
/// are found even when an extra declaration shifts the member indices.
#[test]
fn navigation_across_library_copies() {
    let dir = tempfile::tempdir().unwrap();
    let mut entries = Vec::new();
    for (n, extra) in [(93, false), (94, true)] {
        let path = dir.path().join(format!("{n}.jar"));
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file("p/Lib.class", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&class(extra)).unwrap();
        zip.finish().unwrap();
        let hash = vlie_runtime::hash_classpath_entry_cached(&path).unwrap();
        entries.push(vlie_salsa::JarEntry::new(path, *hash.as_bytes()));
    }
    let mut db = TestDb::new();
    let java = concat!(
        "package q; class A { int first() { return p.Lib.hit(1); } } ",
        "class Unrelated extends p.Lib { public int only() { return 0; } ",
        "int own() { return only(); } }"
    );
    let kotlin = concat!(
        "package q\nfun second(): Int = p.Lib.hit(2) + p.Lib.extra() + p.Lib.hit(2L)\n",
        "fun use(lib: p.Lib): Int = lib.only()\n",
        "class Impl: p.Lib() { override fun only(): Int = 1 }"
    );
    let (a, aid) = db.add_file_at("a/A.java", java, Language::Java);
    let (b, bid) = db.add_file_at("b/B.kt", kotlin, Language::Kotlin);
    db.seal_workspace();
    install_pair(&mut db, [aid, bid], &entries, &[]);
    let db = db.db();
    let symbol = vlie_ide_symbol_queries::symbol_at(db, a, at(java, "hit")).unwrap();
    let expected = [(aid, at(java, "hit")), (bid, at(kotlin, "hit"))];
    assert_eq!(
        vlie_ide_symbol_queries::find_references(db, &symbol, false)
            .iter()
            .map(|r| (r.file, r.range.start()))
            .collect::<Vec<_>>(),
        expected
    );
    let owner = vlie_ide_symbol_queries::symbol_at(db, a, at(java, "Lib")).unwrap();
    let type_references = vlie_ide_symbol_queries::find_references(db, &owner, false);
    assert!(type_references.iter().any(|r| r.file == aid));
    assert!(type_references.iter().any(|r| r.file == bid));
    let id = vlie_ide_symbol_queries::symbol::SymbolId::of(db, &symbol).unwrap();
    assert!(id.resolve(db) == Some(symbol));
    assert_eq!(
        vlie_ide_symbol_queries::symbol::SymbolId::of_in(
            db,
            vlie_ide_symbol_queries::navigation::symbol_view(db, a),
            &symbol
        ),
        Some(id.clone())
    );
    assert_eq!(
        vlie_ide_symbol_queries::usages::usage_counts_for(db, |_| true)
            .overall
            .get(&id.index_key()),
        Some(&2)
    );
    assert_eq!(
        vlie_ide_decorations::lenses::lens_targets(
            db,
            &id,
            vlie_ide_decorations::lenses::LensKind::References
        )
        .len(),
        2
    );
    assert_eq!(
        vlie_ide_navigation_targets::hierarchy_calls::incoming_calls(db, &symbol)
            .iter()
            .map(|call| call.item.name.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    let view = vlie_ide_symbol_queries::navigation::symbol_view(db, b);
    let other = vlie_ide_symbol_queries::symbol_at(db, b, at(kotlin, "hit")).unwrap();
    assert!(other != symbol);
    let other_id = vlie_ide_symbol_queries::symbol::SymbolId::of_in(db, view, &other).unwrap();
    assert_eq!(id.key, "p/Lib#hit:(I)I");
    assert_eq!(other_id.key, id.key);
    assert_ne!(other_id.archive, id.archive);
    assert!(other_id.resolve(db) == Some(other));
    assert_eq!(
        vlie_ide_symbol_queries::references::find_references_in(db, view, &other, false)
            .iter()
            .map(|r| (r.file, r.range.start()))
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        vlie_ide_decorations::lenses::lens_targets(
            db,
            &other_id,
            vlie_ide_decorations::lenses::LensKind::References
        )
        .len(),
        2
    );
    assert_eq!(
        vlie_ide_navigation_targets::hierarchy_calls::incoming_calls_in(db, view, &other)
            .iter()
            .map(|call| call.item.name.as_str())
            .collect::<Vec<_>>(),
        ["first", "second"]
    );
    let extra = vlie_ide_symbol_queries::symbol_at(db, b, at(kotlin, "extra")).unwrap();
    assert_eq!(
        vlie_ide_symbol_queries::references::find_references_in(db, view, &extra, false)
            .iter()
            .map(|r| (r.file, r.range.start()))
            .collect::<Vec<_>>(),
        [(bid, at(kotlin, "extra"))]
    );
    let only = vlie_ide_symbol_queries::symbol_at(db, b, at(kotlin, "only")).unwrap();
    assert_eq!(
        vlie_ide_symbol_queries::references::find_references_in(db, view, &only, false)
            .iter()
            .map(|r| (r.file, r.range.start()))
            .collect::<Vec<_>>(),
        [(bid, at(kotlin, "only"))]
    );
    let unrelated = vlie_ide_symbol_queries::symbol_at(db, a, at(java, "only")).unwrap();
    assert_eq!(
        vlie_ide_symbol_queries::references::find_references_in(
            db,
            vlie_ide_symbol_queries::navigation::symbol_view(db, a),
            &unrelated,
            false
        )
        .iter()
        .map(|r| (r.file, r.range.start()))
        .collect::<Vec<_>>(),
        [(aid, at(java, "only();"))]
    );
    let document = library_document(db, 1, "p.Lib").unwrap();
    let implementations = library_implementations(db, &document, at(&document.text, "only("));
    let [Destination::Workspace(implementation)] = implementations.as_slice() else {
        panic!("{implementations:?}");
    };
    assert_eq!(implementation.file, bid);
    assert_eq!(implementation.focus_range.start(), at(kotlin, "only():"));
    assert_copy_lenses(db, (b, kotlin, bid), expected, [id, other_id], other);
}

fn assert_copy_lenses<'db>(
    db: &'db VlieDatabase,
    (b, kotlin, bid): (SourceFile, &str, FileId),
    expected: [(FileId, TextSize); 2],
    [id, other_id]: [vlie_ide_symbol_queries::symbol::SymbolId; 2],
    other: DefKind<'db>,
) {
    let view = vlie_ide_symbol_queries::navigation::symbol_view(db, b);
    let item =
        vlie_ide_navigation_targets::navigation_ext::callable_item_in(db, view, &other).unwrap();
    let Destination::Library(location) = item.target else {
        panic!("library target");
    };
    assert_eq!(location.symbol.as_ref(), Some(&other_id));
    assert_eq!(&location.document.text[location.focus_range], "hit");
    let long_at = at(kotlin, "hit(2L)");
    let long = vlie_ide_symbol_queries::symbol_at(db, b, long_at).unwrap();
    let long_id = vlie_ide_symbol_queries::symbol::SymbolId::of_in(db, view, &long).unwrap();
    assert_eq!(long_id.key, "p/Lib#hit:(J)I");
    assert_eq!(
        vlie_ide_symbol_queries::references::find_references_in(db, view, &long, false)
            .iter()
            .map(|r| (r.file, r.range.start()))
            .collect::<Vec<_>>(),
        [(bid, long_at)]
    );
    for (jar, expected_id) in [(0, id), (1, other_id)] {
        let document = library_document(db, jar, "p.Lib").unwrap();
        let lenses = vlie_ide_decorations::lenses::library_code_lenses(db, &document);
        if jar == 1 {
            let overload = lenses
                .iter()
                .find(|lens| lens.symbol == long_id)
                .expect("long overload lens");
            assert_eq!(
                vlie_ide_decorations::lenses::lens_targets(db, &overload.symbol, overload.kind)
                    .iter()
                    .map(|(file, range)| (*file, range.start()))
                    .collect::<Vec<_>>(),
                [(bid, long_at)]
            );
        }
        let lens = lenses
            .into_iter()
            .find(|lens| lens.symbol == expected_id)
            .unwrap();
        assert_eq!(lens.symbol, expected_id);
        assert_eq!(
            vlie_ide_decorations::lenses::lens_targets(db, &lens.symbol, lens.kind)
                .iter()
                .map(|(file, range)| (*file, range.start()))
                .collect::<Vec<_>>(),
            expected
        );
        let (symbol, _) = library_symbol_at(db, &document, lens.range.start()).unwrap();
        assert!(lens.symbol.resolve(db) == Some(symbol));
    }
}

fn require_stdlib() -> Option<std::path::PathBuf> {
    let found = vlie_binary_archives::detect_kotlin_stdlib();
    assert!(
        found.is_some() || std::env::var_os("CI").is_none(),
        "Kotlin stdlib required"
    );
    found
}

fn kotlin_copies(root: &Path) -> [JarEntry; 2] {
    [
        (
            "first.jar",
            &include_bytes!("../fixtures/library-copies/first.jar")[..],
        ),
        (
            "second.jar",
            &include_bytes!("../fixtures/library-copies/second.jar")[..],
        ),
    ]
    .map(|(name, bytes)| {
        let path = root.join(name);
        std::fs::write(&path, bytes).unwrap();
        entry(path)
    })
}

fn check_uses(db: &VlieDatabase, files: [(SourceFile, &str, &str); 2], expected: usize) {
    for (file, text, name) in files {
        let symbol = vlie_ide_symbol_queries::symbol_at(db, file, at(text, name))
            .expect("resolved library member");
        let view = vlie_ide_symbol_queries::navigation::symbol_view(db, file);
        let id = vlie_ide_symbol_queries::symbol::SymbolId::of_in(db, view, &symbol).unwrap();
        assert!(id.resolve(db) == Some(symbol), "{id:?}");
        let refs =
            vlie_ide_symbol_queries::references::find_references_in(db, view, &symbol, false);
        assert_eq!(refs.len(), expected, "{id:?}: {refs:?}");
        assert_eq!(
            vlie_ide_decorations::lenses::lens_targets(
                db,
                &id,
                vlie_ide_decorations::lenses::LensKind::References
            )
            .len(),
            expected,
            "{id:?}"
        );
        assert_eq!(
            vlie_ide_navigation_targets::hierarchy_calls::incoming_calls_in(db, view, &symbol)
                .len(),
            expected,
            "{id:?}"
        );
    }
}

/// The property and JVM-renamed function keep their identity after member slots shift.
#[test]
fn kotlin_library_members_across_copies() {
    let Some(stdlib) = require_stdlib() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let [first, second] = kotlin_copies(dir.path());
    let mut db = TestDb::new();
    let a_text = concat!(
        "package q\nfun first(box: p.Box): Int = box.size + box.ping(1)\n",
        "fun mangled(box: p.Box): Int = box.take(p.Token(1))\n",
        "fun write(box: p.Box) { box.count = 1 }\n",
        "fun field(box: p.Box): Int = box.flag\n",
        "fun overload(box: p.Box): Int = box.nextBytes(1) + box.nextBytes(byteArrayOf(1))"
    );
    let b_text = concat!(
        "package q\nfun second(box: p.Box): Int = box.size + box.ping(2)\n",
        "fun mangled2(box: p.Box): Int = box.take(p.Token(2))\n",
        "fun write2(box: p.Box) { box.count = 2 }\n",
        "fun field2(box: p.Box): Int = box.flag\n",
        "fun overload2(box: p.Box): Int = box.nextBytes(2) + box.nextBytes(byteArrayOf(2))"
    );
    let (a, aid) = db.add_file_at("a/A.kt", a_text, Language::Kotlin);
    let (b, bid) = db.add_file_at("b/B.kt", b_text, Language::Kotlin);
    let java = concat!(
        "package q; class J { int get(p.Box box) { return box.getSize(); } ",
        "int call(p.Box box) { return box.renamed(3); } ",
        "void write(p.Box box) { box.setCount(3); } ",
        "int field(p.Box box) { return box.flag; } }"
    );
    db.add_file_at("J.java", java, Language::Java);
    db.seal_workspace();
    install_pair(&mut db, [aid, bid], &[first, second], &[entry(stdlib)]);
    check_uses(db.db(), [(a, a_text, "size"), (b, b_text, "size")], 3);
    check_uses(db.db(), [(a, a_text, "ping"), (b, b_text, "ping")], 3);
    check_uses(db.db(), [(a, a_text, "take"), (b, b_text, "take")], 2);
    check_uses(db.db(), [(a, a_text, "count"), (b, b_text, "count")], 3);
    check_uses(db.db(), [(a, a_text, "flag"), (b, b_text, "flag")], 3);
    let db = db.db();
    let mut ids = Vec::new();
    for (jar, file, text) in [(0, a, a_text), (1, b, b_text)] {
        let property = vlie_ide_symbol_queries::symbol_at(db, file, at(text, "size")).unwrap();
        assert!(
            matches!(property, DefKind::Property(_)),
            "expected metadata property"
        );
        let id = vlie_ide_symbol_queries::symbol::SymbolId::of_in(
            db,
            vlie_ide_symbol_queries::navigation::symbol_view(db, file),
            &property,
        )
        .unwrap();
        let document = library_document(db, jar, "p.Box").unwrap();
        let lenses = vlie_ide_decorations::lenses::library_code_lenses(db, &document);
        for name in ["nextBytes(", "nextBytes(byteArrayOf"] {
            let overload = vlie_ide_symbol_queries::symbol_at(db, file, at(text, name)).unwrap();
            let view = vlie_ide_symbol_queries::navigation::symbol_view(db, file);
            let overload_id =
                vlie_ide_symbol_queries::symbol::SymbolId::of_in(db, view, &overload).unwrap();
            let lens = lenses
                .iter()
                .find(|lens| lens.symbol == overload_id)
                .unwrap_or_else(|| panic!("missing lens for {overload_id:?}"));
            assert_eq!(
                vlie_ide_decorations::lenses::lens_targets(db, &lens.symbol, lens.kind).len(),
                2
            );
            let (declared, _) = library_symbol_at(db, &document, lens.range.start()).unwrap();
            assert!(overload == declared);
        }
        let lens = lenses
            .iter()
            .find(|lens| lens.symbol == id)
            .expect("property lens");
        assert_eq!(
            vlie_ide_decorations::lenses::lens_targets(db, &lens.symbol, lens.kind).len(),
            3
        );
        ids.push(id);
    }
    assert_ne!(ids[0].archive, ids[1].archive);
    assert_eq!(ids[0].index_key(), ids[1].index_key());
}

/// Distinct stdlib archives share mapped built-in uses, including Java calls.
#[test]
fn mapped_builtins_across_stdlib_copies() {
    let Some(stdlib) = require_stdlib() else {
        return;
    };
    let Some(image) = vlie_binary_archives::detect_jdk()
        .path()
        .map(Path::to_path_buf)
    else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let Some(ct_sym) = vlie_library_index::jdk_release_view(&image, 17) else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("stdlib-copy.jar");
    std::fs::copy(&stdlib, &other).unwrap();
    let out = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&other)
        .unwrap();
    let mut zip = zip::ZipWriter::new_append(out).unwrap();
    zip.start_file("copy-marker", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"second archive").unwrap();
    zip.finish().unwrap();
    let mut db = TestDb::new();
    let a_text = concat!(
        "package q\nfun first(xs: MutableList<String>): Boolean = xs.add(\"a\")\n",
        "fun measure(xs: List<String>): Int = xs.size\n",
        "fun total(n: Int): Int = n.plus(1)\n",
        "fun length1(s: String): Int = s.length\n",
        "fun equal1(a: Any, b: Any): Boolean = a.equals(b)\n",
        "fun subseq1(s: CharSequence): CharSequence = s.subSequence(0, 1)"
    );
    let b_text = concat!(
        "package q\nfun second(xs: MutableList<String>): Boolean = xs.add(\"b\")\n",
        "fun count(xs: List<String>): Int = xs.size\n",
        "fun total2(n: Int): Int = n.plus(2)\n",
        "fun length2(s: String): Int = s.length\n",
        "fun equal2(a: Any, b: Any): Boolean = a.equals(b)\n",
        "fun subseq2(s: CharSequence): CharSequence = s.subSequence(0, 1)"
    );
    let java = concat!(
        "package q; class J { boolean third(java.util.List<String> xs) { return xs.add(\"c\"); } ",
        "int count(java.util.List<String> xs) { return xs.size(); } ",
        "int measured(String s) { return s.length(); } ",
        "boolean equal(Object a, Object b) { return a.equals(b); } ",
        "CharSequence subseq(CharSequence s) { return s.subSequence(0, 1); } }"
    );
    let (a, aid) = db.add_file_at("a/A.kt", a_text, Language::Kotlin);
    let (b, bid) = db.add_file_at("b/B.kt", b_text, Language::Kotlin);
    let (j, _) = db.add_file_at("J.java", java, Language::Java);
    db.seal_workspace();
    let hash = vlie_runtime::hash_classpath_entry_cached(&ct_sym).unwrap();
    install_pair(
        &mut db,
        [aid, bid],
        &[entry(stdlib), entry(other)],
        &[JarEntry::at_release(ct_sym, *hash.as_bytes(), 17)],
    );
    check_uses(db.db(), [(a, a_text, "add"), (b, b_text, "add")], 3);
    for name in ["size", "equals", "subSequence"] {
        check_uses(db.db(), [(a, a_text, name), (b, b_text, name)], 3);
    }
    check_uses(
        db.db(),
        [(a, a_text, "length\n"), (b, b_text, "length\n")],
        3,
    );
    check_uses(db.db(), [(a, a_text, "plus(1)"), (b, b_text, "plus(2)")], 2);
    let db = db.db();
    let symbol = vlie_ide_symbol_queries::symbol_at(db, j, at(java, "add")).unwrap();
    assert_eq!(
        vlie_ide_symbol_queries::find_references(db, &symbol, false).len(),
        3
    );
}
