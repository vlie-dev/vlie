// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use rowan::TextSize;
use vlie_hir_queries::DefKind;
use vlie_ide_declaration_rendering::library::{
    declaration_symbols, library_document, library_hover, library_location_in, library_symbol_at,
    type_in_archive,
};
use vlie_ide_tests::library_jar::jar_of;
use vlie_test_mocks::{MemoryBinaryArchiveReader, class_with_inner_classes, field_class};

use super::mocked_library_queries::{binary_db, install_sources};

/// A document rendered from class files holds every member class, whatever
/// its depth, so each has a location in it, and none of an anonymous class
/// or of one that no source name can spell.
#[test]
fn a_rendered_document_holds_classes_nested_at_any_depth() {
    let names = [
        "p/A", "p/A$B", "p/A$B$C", "p/A$B2", "p/A$1", "p/A$1$D", "p/A$", "p/A$-E",
    ];
    let members = [
        ("p/A$B", Some("p/A"), Some("B")),
        ("p/A$B$C", Some("p/A$B"), Some("C")),
        ("p/A$B2", Some("p/A"), Some("B2")),
        ("p/A$1", None, None),
        ("p/A$1$D", Some("p/A$1"), Some("D")),
        ("p/A$", Some("p/A"), Some("")),
        ("p/A$-E", Some("p/A"), Some("-E")),
    ];
    let classes = names.map(|name| {
        let enclosing = (name == "p/A$1").then_some("p/A");
        (
            format!("{name}.class"),
            class_with_inner_classes(name, &members, enclosing),
        )
    });
    let entries: Vec<(&str, &[u8])> = classes
        .iter()
        .map(|(name, bytes)| (name.as_str(), bytes.as_slice()))
        .collect();
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader.insert_zip("virtual/deep.jar".into(), &entries);
    let db = binary_db(reader, vec![entry]);
    let document = library_document(db.db(), 0, "p.A").unwrap();
    let headers: Vec<&str> = document
        .text
        .lines()
        .filter(|line| line.contains("class ") && !line.starts_with("//"))
        .collect();
    assert_eq!(
        headers,
        [
            "public class A {",
            "    public static class B {",
            "        public static class C {",
            "    public static class B2 {",
        ],
        "{}",
        document.text
    );
    let deep = type_in_archive(db.db(), 0, "p", &["A".into(), "B".into(), "C".into()]).unwrap();
    let symbol = DefKind::Type(deep);
    let found =
        library_location_in(db.db(), vlie_declaration_index::ClassViewKey::POOL, &symbol).unwrap();
    assert_eq!(&found.document.text[found.focus_range], "C");
    let at = library_symbol_at(db.db(), &found.document, found.focus_range.start());
    assert!(at.is_some_and(|(there, _)| there == symbol));
}

/// The source file named after a class is its document only when it declares
/// the class, as a file the class file names is.
#[test]
fn a_source_file_that_declares_another_class_is_passed_over() {
    let class = vlie_ide_tests::test_jar::nameless_box_class("Boxes.java");
    let attachment = Path::new("virtual/box-sources.jar");
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(attachment.into()));
    let mut db = binary_db(reader, vec![entry]);
    install_sources(
        &mut db,
        &[
            ("p/Box.java", "package p; class Other {}"),
            ("p/Boxes.java", vlie_ide_tests::test_jar::BOX_SOURCE),
        ],
        attachment,
    );
    let document = library_document(db.db(), 0, "p.Box").unwrap();
    assert_eq!(&*document.text, vlie_ide_tests::test_jar::BOX_SOURCE);
    let owner = type_in_archive(db.db(), 0, "p", &["Box".into()]).unwrap();
    let view = vlie_declaration_index::ClassViewKey::POOL;
    assert!(library_location_in(db.db(), view, &DefKind::Type(owner)).is_some());
}

/// A source file that isn't UTF-8 is still the class's document, and its
/// comments are still its documentation.
#[test]
fn a_source_file_in_another_encoding_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let class = vlie_ide_tests::test_jar::nameless_box_class("Box.java");
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(dir.path().join("box-sources.jar")));
    let mut source = b"package p;\n/** Caf\xe9 box. */\n".to_vec();
    source.extend_from_slice(b"public abstract class Box {}\n");
    jar_of(
        dir.path().join("box-sources.jar"),
        &[("p/Box.java", &source)],
    );
    let mut db = binary_db(reader, vec![entry]);
    use salsa::Setter;
    let cp = db.db().classpath().unwrap();
    cp.set_library_sources(db.db_mut()).to(None);
    let document = library_document(db.db(), 0, "p.Box").unwrap();
    assert!(document.from_source, "{}", document.text);
    let at = TextSize::from(document.text.find("Box {").unwrap() as u32);
    let hover = library_hover(db.db(), &document, at).unwrap();
    assert!(hover.markdown.contains("box."), "{}", hover.markdown);
}

/// The fields of one Java declaration each have their own name in a library
/// source, for a location and for the symbol at it.
#[test]
fn a_later_java_declarator_has_its_own_place() {
    let class = field_class("p/Box", "Lp/First;");
    let attachment = Path::new("virtual/box-sources.jar");
    let mut reader = MemoryBinaryArchiveReader::default();
    let entry = reader
        .insert_zip("virtual/box.jar".into(), &[("p/Box.class", &class)])
        .with_sources(Some(attachment.into()));
    let source = "package p;\npublic class Box { public First other, value; }\n";
    let mut db = binary_db(reader, vec![entry]);
    install_sources(&mut db, &[("p/Box.java", source)], attachment);
    let owner = type_in_archive(db.db(), 0, "p", &["Box".into()]).unwrap();
    let field = DefKind::Field(vlie_hir_queries::MemberId::new(owner, 0));
    let view = vlie_declaration_index::ClassViewKey::POOL;
    let found = library_location_in(db.db(), view, &field).unwrap();
    assert_eq!(&source[found.focus_range], "value");
    let at = |name: &str| TextSize::from(source.find(name).unwrap() as u32);
    let named = library_symbol_at(db.db(), &found.document, at("value"));
    assert!(named.is_some_and(|(symbol, _)| symbol == field));
    assert!(library_symbol_at(db.db(), &found.document, at("other")).is_none());
    let declared = declaration_symbols(db.db(), &found.document);
    assert!(declared.contains(&(field, found.focus_range)));
}
