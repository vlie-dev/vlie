// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a request's URI names, and the document found for it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gen_lsp_types::{Position, Uri};
use vlie_core::{FileId, Language};
use vlie_ide_declaration_rendering::library::LibraryDocument;
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_lsp_editor_state::document::{Document, Located, locate};
use vlie_lsp_protocol::position::Encoding;
use vlie_lsp_protocol::uri;

use crate::support::Files;

fn library(text: &str) -> Arc<LibraryDocument> {
    Arc::new(LibraryDocument {
        archive: "0a1b".into(),
        binary_name: "p/Gate".into(),
        language: Language::Java,
        text: text.into(),
        from_source: true,
    })
}

/// REQ-9874: a library document has two names, its own URI and the path of
/// the copy the server extracted, and every other path is a workspace file's.
#[test]
fn a_uri_names_a_workspace_file_a_library_document_or_nothing() {
    let mut files = Files::new();
    let file = files.add("src/A B.java", "class A {}");
    let copies = files.path("library");
    let shadow = files.add("library/0a1b/p/Shadow.java", "class Shadow {}");
    let beside = files.add("library-other/A.java", "class A {}");
    let at = |path: &str| uri::from_path(&files.path(path));
    let document = |path: &str| Located::Library(path.to_owned());
    for (uri, expected) in [
        (at("src/A B.java"), Located::File(file)),
        (at("library-other/A.java"), Located::File(beside)),
        (at("src/Absent.java"), Located::Nothing),
        (
            Uri("vlie-lib:///0a1b/p/Gate.java".into()),
            document("/0a1b/p/Gate.java"),
        ),
        (
            Uri("vlie-lib:/0a1b/p/Gate.java".into()),
            document("/0a1b/p/Gate.java"),
        ),
        (at("library/0a1b/p/Gate.java"), document("0a1b/p/Gate.java")),
        (
            at("library/0a1b/p/Shadow.java"),
            document("0a1b/p/Shadow.java"),
        ),
        (at("library"), Located::Nothing),
        (Uri("untitled:Untitled-1".into()), Located::Nothing),
        (Uri("file:A.java".into()), Located::Nothing),
        (Uri("file://host/w/A.java".into()), Located::Nothing),
    ] {
        assert_eq!(locate(&files.vfs, &copies, &uri), expected, "{}", uri.0);
    }
    assert_ne!(shadow, file, "the extracted copy is known as a file too");
}

#[cfg(unix)]
#[test]
fn a_link_to_a_file_names_the_file() {
    let mut files = Files::new();
    let file = files.add("A.java", "class A {}");
    let alias = files.path("Alias.java");
    std::os::unix::fs::symlink(files.path("A.java"), &alias).unwrap();
    assert_eq!(
        locate(&files.vfs, &files.path("library"), &uri::from_path(&alias)),
        Located::File(file)
    );
}

#[test]
fn a_workspace_file_resolves_to_its_source() {
    let mut files = Files::new();
    let file = files.add("A.java", "class A {}");
    let found = Document::resolve(&files.db, &Located::File(file)).unwrap();
    assert!(found.workspace() == Some(files.source(file)));
    assert!(found.syntax() == SyntaxDocument::File(files.source(file)));
}

#[test]
fn what_the_database_does_not_hold_resolves_to_nothing() {
    let mut files = Files::new();
    files.add("A.java", "class A {}");
    let missing = |located: Located| Document::resolve(&files.db, &located).is_none();
    assert!(missing(Located::Nothing));
    assert!(missing(Located::File(FileId::new(99))));
    assert!(missing(Located::Library("0a1b/p/Gate.java".into())));
    assert!(missing(Located::Library("not a document path".into())));
}

/// The class file of `public class p.Gate`, without members.
fn gate_class() -> Vec<u8> {
    let mut class = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 61, 0, 5];
    for (index, name) in [(2, "p/Gate"), (4, "java/lang/Object")] {
        // A class entry, and the text its index names.
        class.extend([7, 0, index, 1, 0, name.len() as u8]);
        class.extend(name.as_bytes());
    }
    // Flags, this and super; no interface, field, method or attribute.
    class.extend([0, 0x21, 0, 1, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
    class
}

/// Both spellings `locate` gives a library document find it, and a class the
/// archive lacks is found under neither.
#[test]
fn a_library_path_resolves_on_the_classpath() {
    let mut files = Files::new();
    let classes = files.path("classes");
    std::fs::create_dir_all(classes.join("p")).unwrap();
    std::fs::write(classes.join("p/Gate.class"), gate_class()).unwrap();
    let archive = vlie_salsa::JarEntry::new(classes, [0x5e; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(&files.db, Arc::from([archive]));
    files.db.set_classpath(classpath);
    let hash = "5e".repeat(16);
    for prefix in ["", "/"] {
        let path = format!("{prefix}{hash}/p/Gate.java");
        let found = Document::resolve(&files.db, &Located::Library(path.clone()))
            .unwrap_or_else(|| panic!("no document at {path}"));
        assert!(found.workspace().is_none(), "{path}");
        let SyntaxDocument::Library(document) = found.syntax() else {
            panic!("{path} is no library document");
        };
        assert_eq!(document.binary_name, "p/Gate", "{path}");
        assert!(document.text.contains("class Gate"), "{}", document.text);
        let absent = format!("{prefix}{hash}/p/Gateway.java");
        assert!(Document::resolve(&files.db, &Located::Library(absent)).is_none());
    }
}

/// A request that edits or analyzes a body finds no workspace file here.
#[test]
fn a_library_document_is_no_workspace_file() {
    let held = library("class Gate {}");
    let document = Document::Library(held.clone());
    assert!(document.workspace().is_none());
    assert!(document.syntax() == SyntaxDocument::Library(held));
}

/// REQ-9815: both kinds of document convert positions in the encoding the
/// client negotiated. The brace follows one emoji, which takes four bytes,
/// two UTF-16 units and one scalar value.
#[test]
fn a_documents_text_counts_in_the_negotiated_encoding() {
    let text = "//\n/*😀*/{";
    let mut files = Files::new();
    let file = files.add("A.java", text);
    let documents = [
        ("workspace", Document::Workspace(files.source(file))),
        ("library", Document::Library(library(text))),
    ];
    let brace = text.find('{').unwrap() as u32;
    for (kind, document) in documents {
        for (encoding, character) in [
            (Encoding::Utf8, 8),
            (Encoding::Utf16, 6),
            (Encoding::Utf32, 5),
        ] {
            let converted = document.text(&files.db, encoding);
            assert_eq!(&*converted.text, text, "{kind}");
            let position = Position { line: 1, character };
            assert_eq!(
                u32::from(converted.offset(position)),
                brace,
                "{kind} in {encoding:?}"
            );
        }
    }
}

/// The copies' root decides alone, so a file table that knows nothing still
/// names a library document.
#[test]
fn an_extracted_copy_needs_no_entry_in_the_file_table() {
    let root = if cfg!(windows) {
        r"C:\cache\library"
    } else {
        "/cache/library"
    };
    let copy = PathBuf::from(root).join("0a1b").join("Gate.kt");
    assert_eq!(
        locate(
            &vlie_vfs::Vfs::new(),
            Path::new(root),
            &uri::from_path(&copy)
        ),
        Located::Library("0a1b/Gate.kt".into())
    );
}
