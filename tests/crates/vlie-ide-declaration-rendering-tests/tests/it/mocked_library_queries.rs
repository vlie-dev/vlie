// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Library rendering, documentation and parameter memos share the same source view.

use std::path::Path;
use std::sync::Arc;

use rowan::TextSize;
use salsa::Setter;
use smol_str::SmolStr;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_ide_declaration_rendering::library::{
    class_stub, declaration_symbols, library_document, library_document_at, library_documentation,
    library_hover, library_location_in, library_symbol_at, source_parameter_names, type_in_archive,
};
use vlie_salsa::{JarEntry, LibrarySources, TestDb, VlieDatabase};
use vlie_test_mocks::{MemoryBinaryArchiveReader, MemoryLibrarySourceReader, abstract_class};

/// A fixture database whose binary class files are served through the
/// shared archive reader port, with no files on disk.
pub(super) fn binary_db(reader: MemoryBinaryArchiveReader, entries: Vec<JarEntry>) -> TestDb {
    let mut db = TestDb::new();
    db.add_java("class User {}");
    db.seal_workspace();
    reader.install(db.db_mut(), entries);
    install_sources(&mut db, &[], Path::new("virtual/empty-sources.jar"));
    db
}

/// The nameless `Box` fixture through both isolated archive ports.
pub(super) fn nameless_box(
    text: &str,
    source: Option<&str>,
    language: vlie_core::Language,
) -> (TestDb, vlie_salsa::SourceFile) {
    let mut db = TestDb::new();
    let file = db.add_file_lang(text, language).0;
    db.seal_workspace();
    let mut reader = MemoryBinaryArchiveReader::default();
    let class = vlie_ide_tests::test_jar::nameless_box_class("Box.java");
    let attachment = Path::new("virtual/box-sources.jar");
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(source.map(|_| attachment.into()));
    reader.install(db.db_mut(), vec![entry]);
    let entries: Vec<_> = source
        .into_iter()
        .map(|source| ("p/Box.java", source))
        .collect();
    install_sources(&mut db, &entries, attachment);
    (db, file)
}

pub(super) fn install_sources(db: &mut TestDb, entries: &[(&str, &str)], attachment: &Path) {
    let reader = MemoryLibrarySourceReader::new();
    for (name, text) in entries {
        reader.insert_entry(attachment, *name, *text);
    }
    let classpath = db.db().classpath().unwrap();
    classpath
        .set_library_sources(db.db_mut())
        .to(Some(LibrarySources::new(Arc::new(reader))));
}

fn at(text: &str, name: &str) -> TextSize {
    TextSize::try_from(text.find(name).unwrap() + 1).unwrap()
}

#[test]
fn changing_only_the_source_reader_invalidates_documents_and_memos() {
    let attachment = Path::new("virtual/box-sources.jar");
    let class = abstract_class(
        "p/Box",
        "Box.java",
        &[("put", "(I)V"), ("put", "(J)V"), ("missing", "()V")],
    );
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(attachment.into()));
    let mut db = binary_db(reader, vec![entry]);
    let path = SmolStr::new("p/Box.class");
    let check = |db: &VlieDatabase, word: &str, parameter: &str| {
        let document = library_document(db, 0, "p.Box").unwrap();
        assert!(document.from_source);
        assert_eq!(
            library_document_at(db, &document.path()),
            Some(document.clone())
        );
        let view = ClassViewKey::POOL;
        let owner = type_in_archive(db, 0, "p", &["Box".into()]).unwrap();
        let stub = class_stub(db, 0, &path).unwrap();
        let names = source_parameter_names(db, 0, &path).unwrap();
        assert_eq!(names.len(), stub.members.len());
        for (index, member) in stub.members.iter().enumerate() {
            let symbol = DefKind::Function(MemberId::new(owner, u32::try_from(index).unwrap()));
            match member.jvm_descriptor.as_str() {
                "(I)V" => {
                    assert_eq!(names[index].as_deref().unwrap()[0], parameter);
                    assert_eq!(
                        library_documentation(db, view, &symbol).as_deref(),
                        Some(word)
                    );
                    let location = library_location_in(db, view, &symbol).unwrap();
                    assert_eq!(&document.text[location.focus_range], "put");
                    assert!(document.text[location.full_range].contains(parameter));
                    assert!(
                        library_hover(db, &document, location.focus_range.start())
                            .unwrap()
                            .markdown
                            .contains(word)
                    );
                }
                "(J)V" => {
                    assert_eq!(names[index].as_deref().unwrap()[0], "wide");
                    assert_eq!(
                        library_documentation(db, view, &symbol).as_deref(),
                        Some("Long overload.")
                    );
                }
                _ => {
                    assert!(names[index].is_none());
                    assert!(library_documentation(db, view, &symbol).is_none());
                    assert!(library_location_in(db, view, &symbol).is_none());
                }
            }
        }
        assert_eq!(
            library_documentation(db, view, &DefKind::Type(owner)).as_deref(),
            Some("Class comment.")
        );
    };
    for (word, parameter) in [("Original docs.", "before"), ("Edited docs.", "after")] {
        let source = format!(
            "package p; /** Class comment. */ public abstract class Box {{ /** {word} */ public abstract void put(int {parameter}); /** Long overload. */ public abstract void put(long wide); }}"
        );
        install_sources(&mut db, &[("p/Box.java", &source)], attachment);
        check(db.db(), word, parameter);
    }
    // Rebuilding the database copies the source port with the other inputs.
    let rebuilt = db.db().rebuild_into(VlieDatabase::new());
    check(&rebuilt, "Edited docs.", "after");
}

#[test]
fn absence_of_source_keeps_member_slots_and_a_rendered_document() {
    let attachment = Path::new("virtual/box-sources.jar");
    let class = abstract_class("p/Box", "Box.java", &[("first", "(I)V"), ("second", "()V")]);
    let mut reader = MemoryBinaryArchiveReader::default();
    let local = vlie_test_mocks::class_with_inner_classes(
        "p/Box$1Local",
        &[("p/Box$1Local", None, Some("Local"))],
        Some("p/Box"),
    );
    let entry = reader
        .insert_zip(
            "virtual/box.jar".into(),
            &[("p/Box.class", &class), ("p/Box$1Local.class", &local)],
        )
        .with_sources(Some(attachment.into()));
    let mut db = binary_db(reader, vec![entry]);
    install_sources(&mut db, &[], attachment);
    let path = SmolStr::new("p/Box.class");
    let stub = class_stub(db.db(), 0, &path).unwrap();
    let names = source_parameter_names(db.db(), 0, &path).unwrap();
    assert_eq!(names.len(), stub.members.len());
    assert!(names.iter().all(Option::is_none));
    assert!(source_parameter_names(db.db(), 0, &SmolStr::new("p/Missing.class")).is_none());
    assert!(source_parameter_names(db.db(), 1, &path).is_none());
    let local_names = source_parameter_names(db.db(), 0, &"p/Box$1Local.class".into()).unwrap();
    assert!(local_names.is_empty());
    let rendered = library_document(db.db(), 0, "p.Box").unwrap();
    assert!(!rendered.from_source);
    assert!(rendered.text.contains("void first(int arg0)"));
    assert!(rendered.text.contains("void second()"));
    let symbol = library_symbol_at(db.db(), &rendered, at(&rendered.text, "first"))
        .unwrap()
        .0;
    assert!(library_documentation(db.db(), ClassViewKey::POOL, &symbol).is_none());
    let DefKind::Function(mut member) = symbol else {
        panic!("expected a method")
    };
    member.index = u32::MAX;
    assert!(
        library_documentation(db.db(), ClassViewKey::POOL, &DefKind::Function(member)).is_none()
    );
    assert!(library_location_in(db.db(), ClassViewKey::POOL, &DefKind::Function(member)).is_none());
}

#[test]
fn kotlin_metadata_selects_constructor_overload_and_property_accessor_docs() {
    let fixture = include_bytes!("../../../vlie-ide-tests/tests/fixtures/documented-library.jar");
    let source = include_str!("../../../vlie-ide-tests/tests/fixtures/DocumentedLibrary.kt");
    let attachment = Path::new("virtual/kotlin-sources.jar");
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader
        .insert_archive("virtual/documented-library.jar".into(), fixture)
        .with_sources(Some(attachment.into()));
    let mut db = binary_db(reader, vec![entry]);
    install_sources(
        &mut db,
        &[("jvmMain/documented/DocumentedLibrary.kt", source)],
        attachment,
    );
    for (class, name, descriptor, expected) in [
        ("Library", "<init>", "(I)V", "Integer constructor."),
        ("Library", "<init>", "(J)V", "Long constructor."),
        (
            "Library$Inner",
            "<init>",
            "(Ldocumented/Library;I)V",
            "Inner integer constructor.",
        ),
        (
            "Library$Inner",
            "<init>",
            "(Ldocumented/Library;J)V",
            "Inner long constructor.",
        ),
        (
            "Library",
            "apply",
            "(ILkotlin/jvm/functions/Function1;)I",
            "Integer lambda overload.",
        ),
        (
            "Library",
            "apply",
            "(JLkotlin/jvm/functions/Function1;)I",
            "Long lambda overload.",
        ),
        (
            "Library",
            "suspended",
            "(ILkotlin/jvm/functions/Function2;)I",
            "Integer suspend lambda overload.",
        ),
        (
            "Library",
            "suspended",
            "(JLkotlin/jvm/functions/Function2;)J",
            "Long suspend lambda overload.",
        ),
        (
            "Library",
            "nonNull",
            "(ILjava/lang/Object;)Ljava/lang/Object;",
            "Integer definitely non-null overload.",
        ),
        (
            "Library",
            "nonNull",
            "(JLjava/lang/Object;)Ljava/lang/Object;",
            "Long definitely non-null overload.",
        ),
        (
            "Library",
            "getName",
            "()Ljava/lang/String;",
            "Name of the library.",
        ),
        (
            "DocumentedLibraryKt",
            "getScore",
            "(Ljava/lang/String;)I",
            "String extension property.",
        ),
        (
            "DocumentedLibraryKt",
            "getScore",
            "([I)I",
            "Integer array extension property.",
        ),
    ] {
        let path: Vec<SmolStr> = class.split('$').map(SmolStr::new).collect();
        let owner = type_in_archive(db.db(), 0, "documented", &path).unwrap();
        let stub = class_stub(
            db.db(),
            0,
            &smol_str::format_smolstr!("documented/{class}.class"),
        )
        .unwrap();
        let (index, member) = stub
            .members
            .iter()
            .enumerate()
            .find(|(_, member)| member.name == name && member.jvm_descriptor == descriptor)
            .unwrap();
        let id = MemberId::new(owner, u32::try_from(index).unwrap());
        let symbol = if name == "<init>" {
            DefKind::Constructor(id)
        } else {
            DefKind::Function(id)
        };
        let doc = library_documentation(db.db(), ClassViewKey::POOL, &symbol);
        assert_eq!(
            doc.as_deref(),
            Some(expected),
            "{class}.{name}{descriptor}: {member:?}"
        );
        let completion = vlie_ide_declaration_rendering::hover::symbol_documentation(
            db.db(),
            ClassViewKey::POOL,
            &symbol,
            vlie_core::Language::Kotlin,
        )
        .unwrap();
        assert!(completion.contains(expected), "{completion}");
    }
    let document = library_document(db.db(), 0, "documented.Library").unwrap();
    assert!(document.from_source);
    let declarations = declaration_symbols(db.db(), &document);
    assert!(!declarations.is_empty());
    assert!(declarations.is_sorted_by_key(|(_, range)| range.start()));
    for (symbol, range) in declarations {
        assert!(
            library_symbol_at(db.db(), &document, range.start())
                .is_some_and(|(resolved, _)| resolved == symbol)
        );
    }
}

#[test]
fn replacing_binary_archive_bytes_refreshes_source_members_and_destinations() {
    use std::sync::atomic::Ordering;
    use vlie_ide_declaration_rendering::library::{
        library_definition, library_implementations, library_type_definition,
    };

    let source = "package p; public abstract class Box { /** Old comment. */ public abstract int old(int before); /** New comment. */ public abstract long current(long after); }";
    let attachment = Path::new("virtual/box-sources.jar");
    let mut reader = MemoryBinaryArchiveReader::default();
    let class = abstract_class("p/Box", "Box.java", &[("old", "(I)I")]);
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(attachment.into()));
    let first_reads = reader.read_counter();
    let mut db = binary_db(reader, vec![entry]);
    install_sources(&mut db, &[("p/Box.java", source)], attachment);
    let check = |db: &VlieDatabase, method: &str, parameter: &str, comment: &str| {
        let document = library_document(db, 0, "p.Box").unwrap();
        assert_eq!(document.text.as_ref(), source);
        assert!(document.from_source);
        let view = ClassViewKey::POOL;
        let (symbol, range) = library_symbol_at(db, &document, at(source, method)).unwrap();
        assert!(matches!(symbol, DefKind::Function(_)));
        assert_eq!(&document.text[range], method);
        assert_eq!(
            library_documentation(db, view, &symbol).as_deref(),
            Some(comment)
        );
        let names = source_parameter_names(db, 0, &SmolStr::new("p/Box.class")).unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].as_deref().unwrap()[0], parameter);
        assert_eq!(
            declaration_symbols(db, &document)
                .into_iter()
                .map(|(_, range)| &document.text[range])
                .collect::<Vec<_>>(),
            ["Box", method]
        );
        let location = library_location_in(db, view, &symbol).unwrap();
        assert_eq!(location.document.path(), document.path());
        assert_eq!(location.focus_range, range);
        document
    };
    let old = check(db.db(), "old", "before", "Old comment.");
    assert!(first_reads.load(Ordering::Relaxed) > 0);
    assert!(library_symbol_at(db.db(), &old, at(source, "current")).is_none());

    let mut reader = MemoryBinaryArchiveReader::default();
    let class = abstract_class("p/Box", "Box.java", &[("current", "(J)J")]);
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(attachment.into()));
    let second_reads = reader.read_counter();
    // Replacing only the binary port and classpath entries preserves the
    // immutable attached source view, while old document URLs go stale.
    reader.install(db.db_mut(), vec![entry]);
    assert!(library_document_at(db.db(), &old.path()).is_none());
    assert!(declaration_symbols(db.db(), &old).is_empty());
    let old_offset = at(source, "old");
    assert!(library_symbol_at(db.db(), &old, old_offset).is_none());
    assert!(library_hover(db.db(), &old, old_offset).is_none());
    assert!(library_definition(db.db(), &old, old_offset).is_empty());
    assert!(library_type_definition(db.db(), &old, old_offset).is_empty());
    assert!(library_implementations(db.db(), &old, old_offset).is_empty());
    let current = check(db.db(), "current", "after", "New comment.");
    assert_ne!(current.archive, old.archive);
    assert!(library_document_at(db.db(), &current.path()).is_some());
    assert!(library_symbol_at(db.db(), &current, old_offset).is_none());
    assert!(second_reads.load(Ordering::Relaxed) > 0);
}

#[test]
fn compilation_views_render_their_own_binary_members_and_attached_sources() {
    use std::collections::BTreeMap;
    use vlie_ide_declaration_rendering::render::library_signature;
    use vlie_ide_symbol_queries::navigation::symbol_view;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let mut db = TestDb::new();
    let (a, a_id) = db.add_java("package usea; class First {}");
    let (b, b_id) = db.add_kotlin("package useb\nclass Second");
    db.seal_workspace();
    let mut binary = MemoryBinaryArchiveReader::default();
    let sources = MemoryLibrarySourceReader::new();
    let paths = ["virtual/first.jar", "virtual/second.jar"];
    let attachments = ["virtual/first-sources.jar", "virtual/second-sources.jar"];
    let classes = [
        abstract_class("p/Api", "Api.java", &[("read", "(I)I")]),
        abstract_class("p/Api", "Api.java", &[("other", "()V"), ("read", "(J)J")]),
    ];
    let entries = (0..2)
        .map(|i| {
            binary
                .insert_zip(paths[i].into(), &[("p/Api.class", &classes[i])])
                .with_sources(Some(attachments[i].into()))
        })
        .collect();
    binary.install(db.db_mut(), entries);
    for (attachment, text) in [
        (
            attachments[0],
            "package p; public abstract class Api { /** First documentation. */ public abstract int read(int first); }",
        ),
        (
            attachments[1],
            "package p; public abstract class Api { public abstract void other(); /** Second documentation. */ public abstract long read(long second); }",
        ),
    ] {
        sources.insert_entry(Path::new(attachment), "p/Api.java", text);
    }
    let classpath = db.db().classpath().unwrap();
    classpath
        .set_library_sources(db.db_mut())
        .to(Some(LibrarySources::new(Arc::new(sources))));
    let id = |module: &str| CompilationId {
        module: module.into(),
        name: "main".into(),
    };
    let table = FileCompilations::new(
        db.db(),
        BTreeMap::from([(a_id, id("first")), (b_id, id("second"))]),
        BTreeMap::from([
            (
                id("first"),
                Compilation {
                    archives: Some(vec![paths[0].into()].into()),
                    ..Default::default()
                },
            ),
            (
                id("second"),
                Compilation {
                    archives: Some(vec![paths[1].into()].into()),
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(table);

    let database = db.db();
    let owner = type_in_archive(database, 0, "p", &["Api".into()]).unwrap();
    for (file, archive, parameter, ty, doc) in [
        (a, 0, "first", "int", "First documentation."),
        (b, 1, "second", "long", "Second documentation."),
    ] {
        let view = symbol_view(database, file);
        let stub = class_stub(database, archive, &SmolStr::new("p/Api.class")).unwrap();
        let slot = stub
            .members
            .iter()
            .position(|member| member.name == "read")
            .unwrap();
        let symbol = DefKind::Function(MemberId::new(owner, slot as u32));
        assert_eq!(
            library_documentation(database, view, &symbol).as_deref(),
            Some(doc)
        );
        let signature = library_signature(database, view, &symbol, false).unwrap();
        assert!(
            signature.contains(&format!("{ty} read({ty} {parameter})")),
            "{signature}"
        );
        let names = source_parameter_names(database, archive, &"p/Api.class".into()).unwrap();
        assert_eq!(names[slot].as_deref().unwrap()[0], parameter);
        let location = library_location_in(database, view, &symbol).unwrap();
        assert!(location.document.from_source);
        assert!(location.document.text[location.full_range].contains(parameter));
        assert_eq!(&location.document.text[location.focus_range], "read");
        let hover =
            library_hover(database, &location.document, location.focus_range.start()).unwrap();
        assert!(hover.markdown.contains(doc));
        assert!(hover.markdown.contains(parameter));
    }
}

#[test]
fn literal_dollar_classes_render_and_match_attached_source_parameters() {
    let source = include_str!("../../../vlie-test-mocks/fixtures/owner-contracts/Cost$Gross.java");
    let mut reader = MemoryBinaryArchiveReader::default();
    let jar = reader.insert_archive(
        "virtual/dollars.jar".into(),
        include_bytes!("../../../vlie-test-mocks/fixtures/owner-contracts.jar"),
    );
    let mut db = binary_db(reader, vec![jar.clone()]);
    let document = library_document(db.db(), 0, "fixture.Cost$Gross").unwrap();
    assert!(!document.from_source);
    assert!(
        document.text.contains("class Cost$Gross"),
        "{}",
        document.text
    );
    assert!(document.text.contains("class Net$Tax"), "{}", document.text);
    for (segments, method) in [
        (&["Cost$Gross"][..], "pay"),
        (&["Cost$Gross", "Net$Tax"][..], "add"),
    ] {
        let owner = type_in_archive(
            db.db(),
            0,
            "fixture",
            &segments
                .iter()
                .map(|name| (*name).into())
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let path = SmolStr::from(format!("fixture/{}.class", segments.join("$")));
        let stub = class_stub(db.db(), 0, &path).unwrap();
        let slot = stub.members.iter().position(|m| m.name == method).unwrap();
        let symbol = DefKind::Function(MemberId::new(owner, slot as u32));
        let location = library_location_in(db.db(), ClassViewKey::POOL, &symbol).unwrap();
        assert_eq!(&location.document.text[location.focus_range], method);
    }
    let attachment = Path::new("virtual/dollars-sources.jar");
    let mut reader = MemoryBinaryArchiveReader::default();
    reader.insert_archive(
        jar.path.clone(),
        include_bytes!("../../../vlie-test-mocks/fixtures/owner-contracts.jar"),
    );
    reader.install(db.db_mut(), vec![jar.with_sources(Some(attachment.into()))]);
    install_sources(&mut db, &[("fixture/Cost$Gross.java", source)], attachment);
    for (binary, method, parameter) in [
        ("Cost$Gross", "pay", "amount"),
        ("Cost$Gross$Net$Tax", "add", "tax"),
    ] {
        let path = SmolStr::from(format!("fixture/{binary}.class"));
        let stub = class_stub(db.db(), 0, &path).unwrap();
        let slot = stub.members.iter().position(|m| m.name == method).unwrap();
        let names = source_parameter_names(db.db(), 0, &path).unwrap();
        assert_eq!(names[slot].as_deref().unwrap()[0], parameter);
    }
    assert!(
        library_document(db.db(), 0, "fixture.Cost$Gross")
            .unwrap()
            .from_source
    );
}
