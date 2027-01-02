// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public workspace text search, attached source search, and trigram
//! candidate selection tests.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_ide_symbol_queries::scope::SearchScope;
use vlie_ide_text_search::text_search::{
    LibraryTextMatch, TextMatch, TextSearch, TextSearchError, text_search,
};
use vlie_test_mocks::TestDb;
use vlie_test_support as _;

fn search_files(pattern: &str, texts: &[&str]) -> (TextSearch, Vec<FileId>) {
    let mut db = TestDb::new();
    let files = texts.iter().map(|text| db.add_java(text).1).collect();
    db.seal_workspace();
    let search = text_search(db.db(), pattern, usize::MAX, &SearchScope::Workspace)
        .expect("a valid search pattern");
    (search, files)
}

/// Every trigram of a literal must occur in a candidate file. The index may
/// admit a file with those grams in separate words, but the regex rejects it.
#[test]
fn a_literal_requires_each_of_its_trigrams() {
    let (search, files) = search_files("Clock", &["Clock", "clo", "loc", "ock", "clo loc ock"]);
    assert_eq!(search.files_read, 2);
    assert_eq!(
        search
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [files[0]]
    );
}

#[test]
fn an_alternation_requires_one_branch() {
    let (search, files) = search_files("abcd|wxyz", &["abcd", "wxyz", "abc", "xyz", "abc bcd"]);
    assert_eq!(search.files_read, 3);
    assert_eq!(
        search
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [files[0], files[1]]
    );
}

#[test]
fn an_optional_part_or_a_short_literal_requires_nothing() {
    for pattern in ["ab", "(abc)?", ".*", "abc|x"] {
        let texts = ["abc", "x", "unrelated"];
        let (search, files) = search_files(pattern, &texts);
        assert_eq!(search.files_read, texts.len(), "{pattern}");
        let regex = regex::Regex::new(pattern).unwrap();
        let expected = files
            .iter()
            .zip(texts)
            .flat_map(|(&file, text)| {
                regex.find_iter(text).map(move |hit| TextMatch {
                    file,
                    range: TextRange::new((hit.start() as u32).into(), (hit.end() as u32).into()),
                })
            })
            .collect::<Vec<_>>();
        assert_eq!(search.matches, expected, "{pattern}");
    }
}

/// ASCII case folds to the index's lower case. Kelvin sign is a Unicode
/// alternate spelling of k, whose UTF-8 bytes must also be considered.
#[test]
fn a_case_insensitive_literal_still_requires_trigrams() {
    let texts = ["clue", "CLUE", "clu", "lue", "unrelated"];
    for pattern in ["clue", "(?i)clue"] {
        let (search, _) = search_files(pattern, &texts);
        assert_eq!(search.files_read, 2, "{pattern}");
        assert_eq!(search.matches.len(), if pattern == "clue" { 1 } else { 2 });
    }
    let (search, files) = search_files(
        "(?i)clock",
        &["Clock", "CLOCK", "ClocK", "cloc", "unrelated"],
    );
    assert_eq!(search.files_read, 3);
    assert_eq!(
        search
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [files[0], files[1], files[2]]
    );
}

#[test]
fn a_wildcard_between_literals_requires_both() {
    let (search, files) = search_files("abc.*xyz", &["abc and xyz", "abc", "xyz", "xyz and abc"]);
    assert_eq!(search.files_read, 2);
    assert_eq!(
        search
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [files[0]]
    );
}

/// SPC-0270: a search returns exactly what a scan of every file finds,
/// and reads only the files its trigrams select.
#[test]
fn a_search_equals_a_scan_and_reads_only_selected_files() {
    let texts = [
        "class Clock { int tick() { return 1; } }",
        "class Timer { Clock clock; }",
        "class Other { int unrelated; }",
        "class Third { String label = \"tock\"; }",
    ];
    let mut db = TestDb::new();
    let ids: Vec<FileId> = texts.iter().map(|t| db.add_java(t).1).collect();
    db.seal_workspace();

    for pattern in [
        "Clock",
        "(?i)clock",
        "t[io]ck",
        "class \\w+ \\{",
        "nothing here",
    ] {
        let regex = regex::Regex::new(pattern).unwrap();
        let scanned: Vec<TextMatch> = ids
            .iter()
            .zip(texts)
            .flat_map(|(&file, text)| {
                regex.find_iter(text).map(move |m| TextMatch {
                    file,
                    range: TextRange::new((m.start() as u32).into(), (m.end() as u32).into()),
                })
            })
            .collect();
        let search = text_search(db.db(), pattern, usize::MAX, &SearchScope::Workspace).unwrap();
        assert_eq!(search.matches, scanned, "pattern {pattern}");
        let holding: FxHashSet<FileId> = scanned.iter().map(|m| m.file).collect();
        assert!(search.files_read >= holding.len());
        if pattern == "Clock" {
            assert_eq!(search.files_read, 2, "only the two files that spell it");
        }
        if pattern == "nothing here" {
            assert_eq!(search.files_read, 0);
        }
    }
}

/// A source root scope reads only the files under it, and the
/// dependency scope adds nothing where the classpath carries no
/// sources.
#[test]
fn a_scope_selects_the_files_searched() {
    let mut db = TestDb::new();
    let (_, core) = db.add_file_at(
        "/w/core/src/A.java",
        "class A { Clock c; }",
        vlie_salsa::Language::Java,
    );
    db.add_file_at(
        "/w/app/src/B.java",
        "class B { Clock c; }",
        vlie_salsa::Language::Java,
    );
    db.seal_workspace();
    let all = text_search(db.db(), "Clock", 10, &SearchScope::Workspace).unwrap();
    assert_eq!(all.matches.len(), 2);
    let root = SearchScope::SourceRoot(std::path::PathBuf::from("/w/core/src"));
    let scoped = text_search(db.db(), "Clock", 10, &root).unwrap();
    assert_eq!(
        scoped.matches.iter().map(|m| m.file).collect::<Vec<_>>(),
        [core]
    );
    assert_eq!(scoped.files_read, 1);
    let deps = text_search(db.db(), "Clock", 10, &SearchScope::WorkspaceAndDeps).unwrap();
    assert_eq!(deps, all);
    let one = text_search(db.db(), "Clock", 1, &SearchScope::WorkspaceAndDeps).unwrap();
    assert_eq!(one.len(), 1);
}

/// The sources a classpath archive carries are searched after the
/// workspace, each match naming its class's library document.
#[test]
fn the_dependency_scope_searches_attached_sources() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("lib.jar");
    let sources = dir.path().join("lib-sources.jar");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for path in ["module-info.java", "api/Unknown.kt", "../Invalid.java"] {
        zip.start_file(path, options).unwrap();
        zip.write_all(b"Clock").unwrap();
    }
    zip.start_file("api/Api.java", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"package api;\npublic class Api { /* Clock */ }\n")
        .unwrap();
    zip.finish().unwrap();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file("api/Api.class", options).unwrap();
    zip.write_all(include_bytes!(
        "../../vlie-binary-library-tests/tests/fixtures/modules/classes-only/api/Api.class"
    ))
    .unwrap();
    zip.finish().unwrap();
    let mut db = TestDb::new();
    db.add_java("class A { Clock c; }");
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(jar, [0xab; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    let found = text_search(db.db(), "Clock", 2, &SearchScope::WorkspaceAndDeps).unwrap();
    assert_eq!(found.matches.len(), 1);
    let archive = "ab".repeat(16);
    assert_eq!(
        found.library_matches,
        [LibraryTextMatch {
            document: format!("{archive}/api/Api.java"),
            range: TextRange::new(35.into(), 40.into()),
        }]
    );
    let hit = &found.library_matches[0];
    let doc = vlie_ide_declaration_rendering::library::library_document_at(db.db(), &hit.document)
        .unwrap();
    assert_eq!(&doc.text[hit.range], "Clock");
    let workspace = text_search(db.db(), "Clock", 10, &SearchScope::Workspace).unwrap();
    assert!(workspace.library_matches.is_empty());
}

#[test]
fn a_zero_limit_validates_the_pattern_without_reading_files() {
    let mut db = TestDb::new();
    db.add_java("class Clock {}");
    db.seal_workspace();
    let scope = SearchScope::WorkspaceAndDeps;
    let found = text_search(db.db(), "Clock", 0, &scope).unwrap();
    assert!(found.is_empty());
    assert_eq!(found.files_read, 0);
    assert!(matches!(
        text_search(db.db(), "(", 0, &scope),
        Err(TextSearchError::Pattern(_))
    ));
}

#[test]
fn an_invalid_pattern_reads_no_file() {
    let (db, _) = TestDb::single_java("class A {}");
    assert!(matches!(
        text_search(db.db(), "(unclosed", 10, &SearchScope::Workspace),
        Err(TextSearchError::Pattern(_))
    ));
}

#[test]
fn release_scoped_library_source_match_keeps_release_in_document_path() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("lib.jar");
    let sources = dir.path().join("lib-sources.jar");
    let options = zip::write::SimpleFileOptions::default();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
    zip.start_file("api/Api.java", options).unwrap();
    zip.write_all(b"package api;\npublic class Api { /* Clock */ }\n")
        .unwrap();
    zip.finish().unwrap();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file("api/Api.class", options).unwrap();
    zip.write_all(include_bytes!(
        "../../vlie-binary-library-tests/tests/fixtures/modules/classes-only/api/Api.class"
    ))
    .unwrap();
    zip.finish().unwrap();

    let mut db = TestDb::new();
    db.add_java("class A {}");
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::at_release(jar, [0xcd; 16], 17);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    let found = text_search(db.db(), "Clock", 2, &SearchScope::WorkspaceAndDeps).unwrap();
    assert_eq!(found.library_matches.len(), 1);
    let hit = &found.library_matches[0];
    let expected_prefix = format!("{}-17/", "cd".repeat(16));
    assert!(
        hit.document.starts_with(&expected_prefix),
        "expected release suffix in document path: {}",
        hit.document
    );
    let doc = vlie_ide_declaration_rendering::library::library_document_at(db.db(), &hit.document)
        .unwrap();
    assert_eq!(&doc.text[hit.range], "Clock");
}

#[test]
fn a_library_source_in_another_encoding_is_searched() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let jar = dir.path().join("lib.jar");
    let options = zip::write::SimpleFileOptions::default();
    let sources = std::fs::File::create(dir.path().join("lib-sources.jar")).unwrap();
    let mut zip = zip::ZipWriter::new(sources);
    zip.start_file("api/Api.java", options).unwrap();
    // `é` as ISO 8859-1 writes it.
    zip.write_all(b"package api;\n/* caf\xe9 */ public class Api { /* Clock */ }\n")
        .unwrap();
    zip.finish().unwrap();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
    zip.start_file("api/Api.class", options).unwrap();
    zip.write_all(include_bytes!(
        "../../vlie-binary-library-tests/tests/fixtures/modules/classes-only/api/Api.class"
    ))
    .unwrap();
    zip.finish().unwrap();

    let mut db = TestDb::new();
    db.add_java("class A {}");
    db.seal_workspace();
    let entry = vlie_salsa::JarEntry::new(jar, [0xce; 16]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    let found = text_search(db.db(), "Clock", 2, &SearchScope::WorkspaceAndDeps).unwrap();
    assert_eq!(found.library_matches.len(), 1);
    // The match lies in the document the library serves.
    let hit = &found.library_matches[0];
    let document =
        vlie_ide_declaration_rendering::library::library_document_at(db.db(), &hit.document)
            .unwrap();
    assert_eq!(&document.text[hit.range], "Clock");
}

#[test]
fn shared_source_zip_with_disjoint_classpath_views_preserves_both_prefixes() {
    use std::io::Write;

    let dir = tempfile::tempdir().unwrap();
    let sources = dir.path().join("shared-sources.jar");
    let jar11 = dir.path().join("lib-11.jar");
    let jar17 = dir.path().join("lib-17.jar");
    let options = zip::write::SimpleFileOptions::default();

    let mut src_zip = zip::ZipWriter::new(std::fs::File::create(&sources).unwrap());
    src_zip.start_file("p/Early.java", options).unwrap();
    src_zip
        .write_all(b"package p;\npublic abstract class Early { /* Needle */ }\n")
        .unwrap();
    src_zip.start_file("p/Late.java", options).unwrap();
    src_zip
        .write_all(b"package p;\npublic abstract class Late { /* Needle */ }\n")
        .unwrap();
    src_zip.finish().unwrap();

    let mut zip11 = zip::ZipWriter::new(std::fs::File::create(&jar11).unwrap());
    zip11.start_file("p/Early.class", options).unwrap();
    zip11
        .write_all(&vlie_ide_tests::library_jar::abstract_class(
            "p/Early",
            "Early.java",
            &[],
        ))
        .unwrap();
    zip11.finish().unwrap();

    let mut zip17 = zip::ZipWriter::new(std::fs::File::create(&jar17).unwrap());
    zip17.start_file("p/Late.class", options).unwrap();
    zip17
        .write_all(&vlie_ide_tests::library_jar::abstract_class(
            "p/Late",
            "Late.java",
            &[],
        ))
        .unwrap();
    zip17.finish().unwrap();

    let mut db = TestDb::new();
    db.add_java("class A {}");
    db.seal_workspace();
    let mut entry11 = vlie_salsa::JarEntry::at_release(jar11, [0x11; 16], 11);
    entry11.sources = Some(sources.clone());
    let mut entry17 = vlie_salsa::JarEntry::at_release(jar17, [0x17; 16], 17);
    entry17.sources = Some(sources);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), vec![entry11, entry17].into());
    db.db_mut().set_classpath(classpath);

    let found = text_search(db.db(), "Needle", 10, &SearchScope::WorkspaceAndDeps).unwrap();
    assert_eq!(found.files_read, 2);
    let docs: Vec<&str> = found
        .library_matches
        .iter()
        .map(|hit| hit.document.as_str())
        .collect();
    let early = format!("{}-11/p/Early.java", "11".repeat(16));
    let late = format!("{}-17/p/Late.java", "17".repeat(16));
    assert!(docs.contains(&early.as_str()), "{docs:?}");
    assert!(docs.contains(&late.as_str()), "{docs:?}");
    for hit in &found.library_matches {
        let doc =
            vlie_ide_declaration_rendering::library::library_document_at(db.db(), &hit.document)
                .unwrap();
        assert_eq!(&doc.text[hit.range], "Needle");
    }
}
