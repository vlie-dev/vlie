// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::sync::Arc;

use vlie_core::Language;
use vlie_ide_symbol_queries::archive::{
    LibraryDocument, archive_hex, archive_index, document_archive, document_path, document_view,
    extracted_document_path, parse_document_path, valid_archive_name,
};
use vlie_ide_symbol_queries::{document::SyntaxDocument, document_symbols};
use vlie_salsa::{ClasspathInput, JarEntry};
use vlie_test_mocks::TestDb;

#[test]
fn archive_names_preserve_release_and_metadata_source_set() {
    let mut db = TestDb::new();
    let hash = [0x1a; 16];
    let root = "1a".repeat(16);
    let entries = [
        JarEntry::new(PathBuf::from("lib.jar"), hash),
        JarEntry::at_release(PathBuf::from("lib.jar"), hash, 17),
        JarEntry::source_set_of(PathBuf::from("lib.jar"), hash, "commonMain".into()),
        JarEntry::at_release(PathBuf::from("lib.jar"), hash, 21),
    ];
    let expected = [
        root.clone(),
        format!("{root}-17"),
        format!("{root}.commonMain"),
        format!("{root}-21"),
    ];
    assert!(archive_hex(db.db(), 0).is_none());
    assert!(archive_index(db.db(), &root).is_none());
    for (entry, name) in entries.iter().zip(&expected) {
        assert_eq!(document_archive(entry), *name);
        assert!(valid_archive_name(name));
    }
    let classpath = ClasspathInput::new(db.db(), Arc::from(entries));
    db.db_mut().set_classpath(classpath);
    for (index, name) in expected.iter().enumerate() {
        let index = u32::try_from(index).unwrap();
        assert_eq!(archive_hex(db.db(), index).as_deref(), Some(name.as_str()));
        assert_eq!(archive_index(db.db(), name), Some(index));
    }
    assert!(archive_hex(db.db(), 4).is_none());
    let document = LibraryDocument {
        archive: root,
        binary_name: "p/A".into(),
        language: Language::Java,
        text: "package p; class A {}".into(),
        from_source: true,
    };
    assert!(document_view(db.db(), &document).is_some());
    let stale = LibraryDocument {
        archive: "ffff".into(),
        ..document
    };
    assert!(document_view(db.db(), &stale).is_none());
}

#[test]
fn library_document_path_round_trips_java_and_kotlin() {
    for (language, extension) in [(Language::Java, "java"), (Language::Kotlin, "kt")] {
        for archive in ["1a2b", "1a2b-8", "1a2b.commonMain", "1a2b-21.jsMain"] {
            let path = document_path(archive, "p/Outer$Inner", language);
            assert_eq!(path, format!("{archive}/p/Outer$Inner.{extension}"));
            assert_eq!(
                parse_document_path(&path),
                Some((archive, "p.Outer$Inner".to_owned()))
            );
            let uri_path = format!("/{path}");
            assert_eq!(
                parse_document_path(&uri_path),
                Some((archive, "p.Outer$Inner".to_owned()))
            );
            let doc = LibraryDocument {
                archive: archive.into(),
                binary_name: "p/Outer$Inner".into(),
                language,
                text: "".into(),
                from_source: false,
            };
            assert_eq!(doc.path(), path);
            assert_eq!(doc.relative_path(), Some(PathBuf::from(path)));
        }
    }
}

#[test]
fn malformed_archive_or_class_segments_cannot_name_relative_documents() {
    for archive in [
        "",
        "oops",
        "abcd-",
        "abcd--1",
        "abcd-65536",
        "abcd.",
        "abcd.a.b",
        "abcd.a-b",
        "abcd.a/b",
    ] {
        assert!(!valid_archive_name(archive), "{archive}");
    }
    for path in [
        "no-separator",
        "abcd/",
        "abcd/A.class",
        "abcd/.java",
        "abcd//A.java",
        "abcd/../A.java",
        "abcd/./A.java",
        "abcd/p.A.java",
        "abcd/p\\A.java",
        "abcd/\0.java",
        "nothex/A.java",
    ] {
        assert_eq!(parse_document_path(path), None, "{path}");
    }
    let doc = LibraryDocument {
        archive: "abcd".into(),
        binary_name: "../A".into(),
        language: Language::Java,
        text: "".into(),
        from_source: false,
    };
    assert!(doc.relative_path().is_none());
}

#[test]
fn extracted_library_paths_do_not_escape_the_cache_root() {
    let root = Path::new("/cache/library");
    assert_eq!(
        extracted_document_path(root, &root.join("abcd/p/A.kt")).as_deref(),
        Some("abcd/p/A.kt")
    );
    assert!(extracted_document_path(root, root).is_none());
    assert!(extracted_document_path(root, Path::new("/cache/library2/abcd/A.kt")).is_none());
    assert!(extracted_document_path(root, &root.join("../project/A.java")).is_none());
    assert!(extracted_document_path(root, &root.join("abcd/../../project/A.java")).is_none());
}

#[test]
fn syntax_documents_share_outline_and_text_without_registering_library_sources() {
    for (language, text) in [
        (Language::Java, "class A { int f() { return 1; } }"),
        (Language::Kotlin, "class A { fun f(): Int { return 1 } }"),
    ] {
        let mut db = TestDb::new();
        let (file, id) = db.add_file_lang(text, language);
        db.seal_workspace();
        let workspace = SyntaxDocument::File(file);
        let library = SyntaxDocument::Library(Arc::new(LibraryDocument {
            archive: "abcd".into(),
            binary_name: "A".into(),
            language,
            text: text.into(),
            from_source: true,
        }));
        for document in [&workspace, &library] {
            assert_eq!(document.language(db.db()), language);
            assert_eq!(&*document.text(db.db()), text);
            assert_eq!(document.root(db.db()).text().to_string(), text);
            let (_, root) = document.declarations(db.db());
            assert_eq!(u32::from(root.text_range().len()) as usize, text.len());
            let symbols = document_symbols(db.db(), document);
            assert_eq!(symbols.len(), 1);
            assert_eq!(symbols[0].name, "A");
            assert!(symbols[0].children.iter().any(|child| child.name == "f"));
        }
        assert!(db.db().lookup_file(id) == Some(file));
    }
}

#[test]
fn archive_view_memo_follows_hash_release_and_source_set_replacements() {
    use salsa::Setter as _;

    let mut fixture = TestDb::new();
    let original = JarEntry::new(PathBuf::from("lib.jar"), [1; 16]);
    let pool = ClasspathInput::new(fixture.db(), Arc::from([original.clone()]));
    fixture.db_mut().set_classpath(pool);
    let doc = |archive: String| LibraryDocument {
        archive,
        binary_name: "p/A".into(),
        language: Language::Java,
        text: "class A {}".into(),
        from_source: true,
    };
    let original_doc = doc(document_archive(&original));
    assert!(document_view(fixture.db(), &original_doc).is_some());
    for next in [
        JarEntry::new(PathBuf::from("lib.jar"), [2; 16]),
        JarEntry::at_release(PathBuf::from("lib.jar"), [1; 16], 17),
        JarEntry::source_set_of(PathBuf::from("lib.jar"), [1; 16], "commonMain".into()),
    ] {
        let next_doc = doc(document_archive(&next));
        pool.set_jars(fixture.db_mut()).to(Arc::from([next]));
        assert!(document_view(fixture.db(), &original_doc).is_none());
        assert!(document_view(fixture.db(), &next_doc).is_some());
        assert_eq!(
            archive_hex(fixture.db(), 0).as_deref(),
            Some(next_doc.archive.as_str())
        );
        assert!(archive_index(fixture.db(), original_doc.archive.as_str()).is_none());
    }
    pool.set_jars(fixture.db_mut()).to(Arc::from([]));
    assert!(archive_hex(fixture.db(), 0).is_none());
    pool.set_jars(fixture.db_mut()).to(Arc::from([original]));
    assert!(document_view(fixture.db(), &original_doc).is_some());
}
