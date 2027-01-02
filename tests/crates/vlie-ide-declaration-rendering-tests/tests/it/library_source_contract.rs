// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use vlie_binary_declarations::ClassStub;
use vlie_core::Language;
use vlie_ide_declaration_rendering::library::sources::read_source;
use vlie_ide_declaration_rendering::library::{
    SourceLayout, Sources, attached_sources_with_reader, locate, source_document,
};
use vlie_salsa::{FqName, JarEntry, TestDb};
use vlie_test_mocks::{MemoryBinaryArchiveReader, MemoryLibrarySourceReader};

#[test]
fn attachment_selection_prefers_an_explicit_readable_archive() {
    let reader = MemoryLibrarySourceReader::new();
    let sibling = PathBuf::from("virtual/lib-sources.jar");
    let explicit = PathBuf::from("vendor/attached.jar");
    reader.insert_entry(&sibling, "A.java", "class A {}");
    let entry = JarEntry::new(PathBuf::from("virtual/lib.jar"), [1; 16])
        .with_sources(Some(explicit.clone()));
    assert_eq!(
        attached_sources_with_reader(&entry, &reader),
        Some((sibling, SourceLayout::Packages))
    );
    reader.insert_entry(&explicit, "A.java", "class A {}");
    assert_eq!(
        attached_sources_with_reader(&entry, &reader),
        Some((explicit, SourceLayout::Packages))
    );
    let absent = JarEntry::new(PathBuf::from("virtual/missing.jar"), [2; 16]);
    assert!(attached_sources_with_reader(&absent, &reader).is_none());
}

#[test]
fn platform_sources_follow_jdk_archive_layout() {
    let reader = MemoryLibrarySourceReader::new();
    let modular = PathBuf::from("jdk/lib/src.zip");
    let flat = PathBuf::from("old-jdk/src.zip");
    reader.insert_entry(&modular, "java.base/p/Box.java", "package p; class Box {}");
    reader.insert_entry(&flat, "p/Box.java", "package p; class Box {}");
    for (binary, archive, layout) in [
        ("jdk/lib/modules", modular, SourceLayout::Modules),
        ("old-jdk/jre/lib/rt.jar", flat, SourceLayout::Packages),
    ] {
        let entry = JarEntry::new(binary.into(), [1; 16]);
        assert_eq!(
            attached_sources_with_reader(&entry, &reader),
            Some((archive, layout))
        );
    }
}

#[test]
fn source_entries_filter_non_source_files_and_reuse_the_last_read() {
    let reader = MemoryLibrarySourceReader::new();
    let archive = Path::new("virtual/src.jar");
    reader.insert_entry(archive, "a.txt", "not source");
    reader.insert_entry(archive, "b.java", "class B {}");
    reader.insert_entry(archive, "c.kt", "class C");
    let mut sources = Sources::open_with(archive, &reader).unwrap();
    assert_eq!(sources.len(), 3);
    assert!(!sources.is_empty());
    assert!(sources.read(0).is_none());
    let java = sources.read(1).unwrap();
    assert_eq!(java.text().as_ref(), "class B {}");
    assert!(Rc::ptr_eq(&java, &sources.read(1).unwrap()));
    let kotlin = sources.read(2).unwrap();
    assert_eq!(kotlin.text().as_ref(), "class C");
    assert!(!Rc::ptr_eq(&java, &sources.read(1).unwrap()));
    assert!(sources.read(3).is_none());
    assert!(Sources::open_with(Path::new("missing.jar"), &reader).is_none());
}

#[test]
fn source_document_selects_the_file_that_declares_the_class() {
    let mut db = TestDb::new();
    db.seal_workspace();
    for (extension, language, fallback, expected) in [
        (
            "java",
            Language::Java,
            "package p; class Other {}",
            "package p; class Box {}",
        ),
        (
            "kt",
            Language::Kotlin,
            "package p\nclass Other",
            "package p\nclass Box",
        ),
    ] {
        let reader = MemoryLibrarySourceReader::new();
        let entry = JarEntry::new("virtual/lib.jar".into(), [1; 16]);
        let archive = Path::new("virtual/lib-sources.jar");
        let named = format!("Box.{extension}");
        let source_file = format!("Combined.{extension}");
        let stub = ClassStub {
            fqn: "p.Box".into(),
            source_file: Some(source_file.clone()),
            ..Default::default()
        };
        reader.insert_entry(archive, format!("p/{named}"), fallback);
        reader.insert_entry(
            archive,
            format!("q/{source_file}"),
            "package q; class Box {}",
        );
        assert!(source_document(db.db(), &entry, "p/Box.class", "p.Box", &stub, &reader).is_none());
        // Kotlin source trees need not put the package in the directory.
        reader.insert_entry(archive, format!("other/{source_file}"), expected);
        let (document, parsed) =
            source_document(db.db(), &entry, "p/Box.class", "p.Box", &stub, &reader).unwrap();
        assert_eq!(document.text.as_ref(), expected);
        assert_eq!(document.binary_name, "p/Box");
        assert_eq!(document.language, language);
        assert!(document.from_source);
        let fqn = FqName::new("p".into(), ["Box".into()].into());
        let (full, focus) = locate(&parsed, &fqn, None).unwrap();
        assert!(full.contains_range(focus));
        assert_eq!(&document.text[focus], "Box");
        // The conventional path wins when it actually contains the class.
        let direct = format!("{expected}\n");
        reader.insert_entry(archive, format!("p/{named}"), &direct);
        let (document, _) =
            source_document(db.db(), &entry, "p/Box.class", "p.Box", &stub, &reader).unwrap();
        assert_eq!(document.text.as_ref(), direct);
    }
}

#[test]
fn source_read_preserves_valid_text_and_rejects_io_errors() {
    assert_eq!(
        read_source("line\r\nα".as_bytes()).as_deref(),
        Some("line\r\nα")
    );
    assert_eq!(read_source(&b"a\xffb"[..]).as_deref(), Some("a\u{fffd}b"));
    assert_eq!(read_source(io::empty()).as_deref(), Some(""));
    struct Failed;
    impl io::Read for Failed {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("failed"))
        }
    }
    assert!(read_source(Failed).is_none());
}

#[test]
fn stale_library_documents_have_no_symbols_or_destinations() {
    use rowan::TextSize;
    use vlie_ide_declaration_rendering::library::*;

    let mut db = TestDb::new();
    db.seal_workspace();
    assert!(source_archives(db.db(), &MemoryLibrarySourceReader::new()).is_empty());
    assert!(library_document(db.db(), 0, "p.Box").is_none());
    assert!(library_document_at(db.db(), "bad path").is_none());
    assert!(source_parameter_names(db.db(), 0, &"p/Box.class".into()).is_none());
    for (language, text) in [
        (Language::Java, "package p; class Box {}"),
        (Language::Kotlin, "package p\nclass Box"),
    ] {
        let document = LibraryDocument {
            archive: "01".into(),
            binary_name: "p/Box".into(),
            language,
            text: text.into(),
            from_source: true,
        };
        let offset = TextSize::try_from(text.find("Box").unwrap()).unwrap();
        assert!(library_document_at(db.db(), &document.path()).is_none());
        assert!(declaration_symbols(db.db(), &document).is_empty());
        assert!(library_symbol_at(db.db(), &document, offset).is_none());
        assert!(library_definition(db.db(), &document, offset).is_empty());
        assert!(library_type_definition(db.db(), &document, offset).is_empty());
        assert!(library_implementations(db.db(), &document, offset).is_empty());
        assert!(library_hover(db.db(), &document, offset).is_none());
    }
}

#[test]
fn shared_source_archive_exposes_only_documents_that_show_each_file() {
    use vlie_ide_declaration_rendering::library::{parse_document_path, source_archives};
    let fixture =
        include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
    let mut binaries = MemoryBinaryArchiveReader::default();
    let reader = MemoryLibrarySourceReader::new();
    let attachment = PathBuf::from("virtual/shared-sources.jar");
    reader.insert_entry(
        &attachment,
        "com/example/Box.java",
        "package com.example; class Box {}",
    );
    reader.insert_entry(
        &attachment,
        "com/example/Missing.java",
        "package com.example; class Missing {}",
    );
    let entry = binaries
        .insert_archive("virtual/java-fixtures.jar".into(), fixture)
        .with_sources(Some(attachment));
    let mut db = TestDb::new();
    db.seal_workspace();
    binaries.install(db.db_mut(), vec![entry.clone(), entry]);
    let archives = source_archives(db.db(), &reader);
    assert_eq!(archives.len(), 1);
    let archive = &archives[0];
    let mut sources = archive.open(&reader).unwrap();
    assert_eq!(sources.len(), 2);
    let box_source = sources.read(0).unwrap();
    let document = archive
        .document_of(db.db(), &mut sources, &box_source)
        .unwrap();
    let (_, binary_name) = parse_document_path(&document).unwrap();
    assert_eq!(binary_name, "com.example.Box");
    let missing = sources.read(1).unwrap();
    assert!(
        archive
            .document_of(db.db(), &mut sources, &missing)
            .is_none()
    );
    assert!(archive.open(&MemoryLibrarySourceReader::new()).is_none());
}

#[test]
fn library_documentation_rejects_source_and_nonmember_symbols() {
    use rowan::TextSize;
    use vlie_declaration_index::ClassViewKey;
    use vlie_ide_declaration_rendering::hover::{source_documentation, symbol_documentation};
    use vlie_ide_declaration_rendering::library::library_documentation;
    use vlie_ide_symbol_queries::{DefKind, symbol_at};

    for (language, text) in [
        (Language::Java, "/** Present. */ class Sample {}"),
        (Language::Kotlin, "/** Present. */ class Sample"),
    ] {
        let mut db = TestDb::new();
        let (file, _) = db.add_file_lang(text, language);
        db.seal_workspace();
        let at = TextSize::try_from(text.find("Sample").unwrap() + 1).unwrap();
        let symbol = symbol_at(db.db(), file, at).unwrap();
        let view = ClassViewKey::of_file(db.db(), file.file_id(db.db()));
        assert_eq!(
            source_documentation(db.db(), &symbol).as_deref(),
            Some("Present.")
        );
        let documentation = symbol_documentation(db.db(), view, &symbol, language).unwrap();
        assert!(documentation.contains("class Sample"));
        assert!(documentation.ends_with("Present."));
        assert!(library_documentation(db.db(), view, &symbol).is_none());
        let package = DefKind::Package(vlie_salsa::Name::new(db.db(), smol_str::SmolStr::new("p")));
        assert!(library_documentation(db.db(), view, &package).is_none());
    }
}

#[test]
fn modular_source_lookup_respects_the_class_files_module_prefix() {
    let reader = MemoryLibrarySourceReader::new();
    let archive = Path::new("jdk/lib/src.zip");
    reader.insert_entry(
        archive,
        "java.base/p/Box.java",
        "package p; class Box { int base; }",
    );
    reader.insert_entry(
        archive,
        "java.logging/p/Box.java",
        "package p; class Box { int logger; }",
    );
    reader.insert_entry(
        archive,
        "java.base/p/Fallback.java",
        "package p; class Other {}",
    );
    let stub = ClassStub {
        fqn: "p.Box".into(),
        source_file: Some("Fallback.java".into()),
        ..Default::default()
    };
    let db = TestDb::new();
    for (binary, entry, expected) in [
        ("jdk/lib/modules", "/java.base/p/Box.class", "base"),
        ("jdk/lib/modules", "/java.logging/p/Box.class", "logger"),
        ("jdk/lib/ct.sym", "H/java.base/p/Box.sig", "base"),
        ("jdk/lib/ct.sym", "H/java.logging/p/Box.sig", "logger"),
    ] {
        let jar = JarEntry::new(binary.into(), [1; 16]);
        let (document, _) = source_document(db.db(), &jar, entry, "p.Box", &stub, &reader).unwrap();
        assert!(
            document.text.contains(expected),
            "{entry}: {}",
            document.text
        );
    }
}

#[test]
fn source_file_metadata_cannot_supply_an_archive_relative_path() {
    let reader = MemoryLibrarySourceReader::new();
    let jar = JarEntry::new("virtual/lib.jar".into(), [1; 16]);
    let archive = Path::new("virtual/lib-sources.jar");
    reader.insert_entry(archive, "p/../Other.java", "package p; class Box {}");
    let stub = ClassStub {
        fqn: "p.Box".into(),
        source_file: Some("../Other.java".into()),
        ..Default::default()
    };
    let db = TestDb::new();
    assert!(source_document(db.db(), &jar, "p/Box.class", "p.Box", &stub, &reader).is_none());
}

#[test]
fn source_archive_grouping_keeps_distinct_binary_views_of_one_attachment() {
    use vlie_ide_declaration_rendering::library::{
        document_archive, parse_document_path, source_archives,
    };
    let mut binaries = MemoryBinaryArchiveReader::default();
    let attachment = Path::new("virtual/shared.jar");
    let reader = MemoryLibrarySourceReader::new();
    reader.insert_entry(
        attachment,
        "com/example/Box.java",
        "package com.example; class Box {}",
    );
    reader.insert_entry(
        attachment,
        "lib/calls/Box.kt",
        "package lib.calls\nclass Box<T>",
    );
    let entries = [
        (
            "virtual/java-fixtures.jar",
            include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar")
                .as_slice(),
        ),
        (
            "virtual/kotlin-callables.jar",
            include_bytes!(
                "../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar"
            )
            .as_slice(),
        ),
    ]
    .map(|(path, bytes)| {
        binaries
            .insert_archive(path.into(), bytes)
            .with_sources(Some(attachment.into()))
    });
    let names = entries.each_ref().map(document_archive);
    let mut db = TestDb::new();
    db.seal_workspace();
    binaries.install(db.db_mut(), Vec::from(entries));
    let archives = source_archives(db.db(), &reader);
    assert_eq!(archives.len(), 1);
    let archive = &archives[0];
    let mut sources = archive.open(&reader).unwrap();
    for (index, binary_name) in ["com.example.Box", "lib.calls.Box"].into_iter().enumerate() {
        let source = sources.read(index).unwrap();
        let path = archive.document_of(db.db(), &mut sources, &source).unwrap();
        let (view, binary) = parse_document_path(&path).unwrap();
        assert_eq!(view, names[index]);
        assert_eq!(binary, binary_name);
    }
}

#[test]
fn source_archives_handle_empty_malformed_and_unreadable_entries() {
    let reader = MemoryLibrarySourceReader::new();
    let empty = Path::new("virtual/empty.jar");
    reader.insert_empty_archive(empty);
    let mut sources = Sources::open_with(empty, &reader).unwrap();
    assert!(sources.is_empty());
    assert_eq!(sources.len(), 0);
    assert!(sources.read(0).is_none());

    let malformed = Path::new("virtual/malformed.jar");
    reader.insert_malformed_archive(malformed);
    assert!(Sources::open_with(malformed, &reader).is_none());
    let jar = JarEntry::new("virtual/box.jar".into(), [1; 16]).with_sources(Some(malformed.into()));
    let stub = ClassStub {
        fqn: "p.Box".into(),
        source_file: Some("Box.java".into()),
        ..Default::default()
    };
    let db = TestDb::new();
    assert!(source_document(db.db(), &jar, "p/Box.class", "p.Box", &stub, &reader).is_none());

    let archive = Path::new("virtual/broken-entry.jar");
    reader.insert_unreadable_entry(archive, "p/Box.java");
    reader.insert_entry(archive, "p/Other.java", "package p; class Other {}");
    let mut sources = Sources::open_with(archive, &reader).unwrap();
    assert_eq!(sources.len(), 2);
    assert!(sources.read(0).is_none());
    assert_eq!(
        sources.read(1).unwrap().text().as_ref(),
        "package p; class Other {}"
    );
    assert!(sources.read(0).is_none());
}
