// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public workspace text search, attached source search, and trigram
//! candidate selection tests.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use vlie_core::FileId;
use vlie_ide_declaration_rendering::library::ZipLibrarySourceReader;
use vlie_ide_symbol_queries::scope::SearchScope;
use vlie_ide_text_search::text_search::{
    LibraryTextMatch, TextMatch, TextSearch, TextSearchError, text_search,
};
use vlie_salsa::TestDb;
use vlie_test_mocks::MemoryLibrarySourceReader;
use vlie_test_support as _;

fn search_files(pattern: &str, texts: &[&str]) -> (TextSearch, Vec<FileId>) {
    let mut db = TestDb::new();
    let files = texts.iter().map(|text| db.add_java(text).1).collect();
    db.seal_workspace();
    let search = text_search(
        db.db(),
        pattern,
        usize::MAX,
        &SearchScope::Workspace,
        &MemoryLibrarySourceReader::new(),
    )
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
        let search = text_search(
            db.db(),
            pattern,
            usize::MAX,
            &SearchScope::Workspace,
            &MemoryLibrarySourceReader::new(),
        )
        .unwrap();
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
    let all = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::Workspace,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert_eq!(all.matches.len(), 2);
    let root = SearchScope::SourceRoot(std::path::PathBuf::from("/w/core/src"));
    let scoped = text_search(
        db.db(),
        "Clock",
        10,
        &root,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert_eq!(
        scoped.matches.iter().map(|m| m.file).collect::<Vec<_>>(),
        [core]
    );
    assert_eq!(scoped.files_read, 1);
    let deps = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::WorkspaceAndDeps,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert_eq!(deps, all);
    let one = text_search(
        db.db(),
        "Clock",
        1,
        &SearchScope::WorkspaceAndDeps,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert_eq!(one.len(), 1);
}

/// The sources a classpath archive carries are searched after the
/// workspace, each match naming its class's library document.
#[test]
fn the_dependency_scope_searches_attached_sources() {
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_ide_declaration_rendering::library::{library_document_at, source_reader};
    use vlie_salsa::LibrarySources;

    let sources = std::path::PathBuf::from("virtual/lib-sources.jar");
    let reader = Arc::new(MemoryLibrarySourceReader::new());
    for path in ["module-info.java", "api/Unknown.kt", "../Invalid.java"] {
        reader.insert_entry(&sources, path, "Clock");
    }
    reader.insert_entry(
        &sources,
        "api/Api.java",
        "package api;\npublic class Api { /* Clock */ }\n",
    );
    let mut oversized = b"package api; class Over { /* Clock ".to_vec();
    oversized.resize(16 * 1024 * 1024 + 1, b' ');
    reader.insert_entry_bytes(&sources, "api/Over.java", oversized);
    let mut binaries = vlie_test_mocks::MemoryBinaryArchiveReader::default();
    let entry = binaries.insert_zip("virtual/lib.jar".into(), &[
        ("api/Api.class", include_bytes!("../../vlie-binary-library-tests/tests/fixtures/modules/classes-only/api/Api.class")),
        ("api/Over.class", &vlie_test_mocks::class_file("api/Over", 52)),
    ]).with_sources(Some(sources.clone()));
    let archive: String = entry.hash.iter().map(|b| format!("{b:02x}")).collect();
    let mut db = TestDb::new();
    db.add_java("class A { Clock c; }");
    db.seal_workspace();
    binaries.install(db.db_mut(), vec![entry]);
    let classpath = db.db().classpath().unwrap();
    classpath
        .set_library_sources(db.db_mut())
        .to(Some(LibrarySources::new(reader)));
    let found = text_search(
        db.db(),
        "Clock",
        2,
        &SearchScope::WorkspaceAndDeps,
        source_reader(db.db()),
    )
    .unwrap();
    assert_eq!(found.matches.len(), 1);
    assert_eq!(
        found.library_matches,
        [LibraryTextMatch {
            document: format!("{archive}/api/Api.java"),
            range: TextRange::new(35.into(), 40.into()),
        }]
    );
    // Leave room for the oversized entry to be visited after the valid hit.
    let uncapped = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::WorkspaceAndDeps,
        source_reader(db.db()),
    )
    .unwrap();
    assert_eq!(uncapped.matches, found.matches);
    assert_eq!(uncapped.library_matches, found.library_matches);
    let hit = &found.library_matches[0];
    let doc = library_document_at(db.db(), &hit.document).unwrap();
    assert_eq!(&doc.text[hit.range], "Clock");
    // A replacement host view uses the same classpath but a different
    // source text. Both search and the displayed document follow it.
    let replacement = Arc::new(MemoryLibrarySourceReader::new());
    replacement.insert_entry(
        &sources,
        "api/Api.java",
        "package api;\n/* New */ public class Api { /* Clock Clock */ }\n",
    );
    classpath
        .set_library_sources(db.db_mut())
        .to(Some(LibrarySources::new(replacement)));
    let current = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::WorkspaceAndDeps,
        source_reader(db.db()),
    )
    .unwrap();
    assert_eq!(current.matches, found.matches);
    assert_eq!(current.library_matches.len(), 2);
    for changed in &current.library_matches {
        assert_eq!(changed.document, hit.document);
        let current_doc = library_document_at(db.db(), &changed.document).unwrap();
        assert_eq!(&current_doc.text[changed.range], "Clock");
        assert_ne!(current_doc.text, doc.text);
    }
    let workspace = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::Workspace,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert!(workspace.library_matches.is_empty());
}

#[test]
fn a_zero_limit_validates_the_pattern_without_reading_files() {
    let mut db = TestDb::new();
    db.add_java("class Clock {}");
    db.seal_workspace();
    let scope = SearchScope::WorkspaceAndDeps;
    let found = text_search(
        db.db(),
        "Clock",
        0,
        &scope,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert!(found.is_empty());
    assert_eq!(found.files_read, 0);
    assert!(matches!(
        text_search(db.db(), "(", 0, &scope, &MemoryLibrarySourceReader::new()),
        Err(TextSearchError::Pattern(_))
    ));
}

#[test]
fn an_invalid_pattern_reads_no_file() {
    let (db, _) = TestDb::single_java("class A {}");
    assert!(matches!(
        text_search(
            db.db(),
            "(unclosed",
            10,
            &SearchScope::Workspace,
            &MemoryLibrarySourceReader::new()
        ),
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
    let found = text_search(
        db.db(),
        "Clock",
        2,
        &SearchScope::WorkspaceAndDeps,
        &ZipLibrarySourceReader,
    )
    .unwrap();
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
    let found = text_search(
        db.db(),
        "Clock",
        2,
        &SearchScope::WorkspaceAndDeps,
        &ZipLibrarySourceReader,
    )
    .unwrap();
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

    let found = text_search(
        db.db(),
        "Needle",
        10,
        &SearchScope::WorkspaceAndDeps,
        &ZipLibrarySourceReader,
    )
    .unwrap();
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

#[test]
fn trigrams_are_sorted_unique_and_ascii_folded() {
    use vlie_ide_text_search::text_search::TrigramSet;
    for input in [b"".as_slice(), b"a", b"ab"] {
        assert!(TrigramSet::of(input).trigrams().is_empty());
    }
    assert_eq!(
        TrigramSet::of(b"ABCabcABC").trigrams(),
        &[0x616263, 0x626361, 0x636162]
    );
    assert_eq!(TrigramSet::of("éA".as_bytes()).trigrams(), &[0xc3a961]);
    assert_eq!(TrigramSet::of(&[0, 0xff, b'Z']).trigrams(), &[0x00ff7a]);
}

#[test]
fn planner_matches_full_scan_at_exact_class_and_alternation_boundaries() {
    let texts = [
        "ab0x",
        "abFx",
        "abGx",
        "aaxxx",
        "ab12tail",
        "word😀",
        "prefix1aend",
        "prefix2bend",
        "different",
        "",
        "abcabc",
        "123tail",
    ];
    for pattern in [
        "ab[0-9A-F]x",
        "ab[0-9A-G]x",
        "ab(?:[0-9]){1,2}tail",
        "a(?:b){1}",
        "^(?:abc)+$",
        "(?:ab|prefix)[0-9][a-z]end",
        "(?:ab|prefix)[0-9][a-f]end",
        "(?:abc.*|tail$)",
        "(?:a|b)*",
        "(?:word😀|ab0x)",
        "(?-u:[a-z])xx",
        "^$",
        "(?:ab0x|abcabc|different|prefix[0-9][a-z]end)",
    ] {
        let (actual, files) = search_files(pattern, &texts);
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
        assert_eq!(actual.matches, expected, "{pattern}");
    }
}

#[test]
fn editing_one_file_rebuilds_its_trigrams_and_changes_candidates() {
    use vlie_ide_text_search::text_search::{TrigramSet, file_trigrams};
    let mut db = TestDb::new();
    let (java, java_id) = db.add_java("class Clock {} Clock");
    let (kotlin, kotlin_id) = db.add_kotlin("class Timer");
    db.seal_workspace();
    let search = |db: &TestDb| {
        text_search(
            db.db(),
            "Clock",
            10,
            &SearchScope::Workspace,
            &MemoryLibrarySourceReader::new(),
        )
        .unwrap()
    };
    let untouched = file_trigrams(db.db(), java);
    assert_eq!(search(&db).len(), 2);
    assert_eq!(search(&db).files_read, 1);
    assert!(search(&db).matches.iter().all(|hit| hit.file == java_id));
    db.set_file_text(kotlin, "class Clock");
    let updated = search(&db);
    assert_eq!(
        updated
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [java_id, java_id, kotlin_id]
    );
    assert_eq!(updated.files_read, 2);
    assert_eq!(
        *file_trigrams(db.db(), kotlin),
        TrigramSet::of(b"class Clock")
    );
    assert!(std::sync::Arc::ptr_eq(
        &untouched,
        &file_trigrams(db.db(), java)
    ));
    db.set_file_text(java, "class Bell {}");
    let updated = search(&db);
    assert_eq!(updated.files_read, 1);
    assert_eq!(updated.matches.len(), 1);
    assert_eq!(updated.matches[0].file, kotlin_id);
}

#[test]
fn whole_word_search_observes_identifier_boundaries_and_byte_offsets() {
    use vlie_ide_text_search::text_search::whole_word_matches;
    let text = "word word2 _word $word word_ éword wordé (word) word";
    let matches: Vec<_> = whole_word_matches(text, "word").collect();
    assert_eq!(
        matches,
        [
            (0, "word"),
            (text.find("(word)").unwrap() + 1, "word"),
            (text.rfind("word").unwrap(), "word")
        ]
    );
    assert_eq!(
        whole_word_matches("😀élément 😀élémentary", "élément").collect::<Vec<_>>(),
        [(4, "élément")]
    );
    assert!(whole_word_matches("case CASE", "Case").next().is_none());
}

#[test]
fn persisted_trigrams_are_read_only_for_the_matching_content() {
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_core::ContentHash;
    use vlie_ide_text_search::text_search::{TrigramIndex, TrigramSet, file_trigrams};
    use vlie_item_tree::persist::PerFileIndex;
    use vlie_salsa::{Persisted, PersistedReader as _};
    use vlie_store::{Table, content_key};
    use vlie_test_mocks::MemoryPersistedReader;
    let text = "class Clock {}";
    let hash = ContentHash::of(text);
    let stored = TrigramSet::of(b"alternate");
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&stored).unwrap();
    for scenario in 0..4 {
        let (mut db, file) = TestDb::single_java(text);
        let reader = Arc::new(MemoryPersistedReader::new());
        if scenario != 1 {
            let payload = if scenario == 3 {
                vec![1]
            } else {
                bytes.to_vec()
            };
            reader.insert(
                Table::Trigrams.name(),
                content_key(hash.as_bytes(), 2).to_vec(),
                payload,
            );
        }
        file.set_persisted(db.db_mut()).to(Some(Persisted {
            content_hash: if scenario == 2 {
                ContentHash::of("old")
            } else {
                hash
            },
            tables_mask: Table::Trigrams.bit(),
            reader: reader.clone(),
        }));
        let expected = if scenario == 0 {
            stored.clone()
        } else {
            TrigramSet::of(text.as_bytes())
        };
        assert_eq!(*file_trigrams(db.db(), file), expected);
        assert_eq!(*TrigramIndex::current(db.db(), file), expected);
        assert_eq!(reader.is_corrupt(), scenario == 3);
        db.set_file_text(file, "class Changed {}");
        assert_eq!(
            *file_trigrams(db.db(), file),
            TrigramSet::of(b"class Changed {}")
        );
    }
}

#[test]
fn dependency_search_skips_unavailable_source_archives() {
    use std::path::PathBuf;
    use vlie_salsa::{ClasspathInput, JarEntry};
    let mut db = TestDb::new();
    db.add_kotlin("class Clock");
    db.seal_workspace();
    let entries = [
        JarEntry::new(PathBuf::from("/absent/first.jar"), [1; 16]),
        JarEntry::at_release(PathBuf::from("/absent/second.jar"), [2; 16], 17)
            .with_sources(Some(PathBuf::from("/absent/source.jar"))),
    ];
    let classpath = ClasspathInput::new(db.db(), entries.into());
    db.db_mut().set_classpath(classpath);
    let reader = MemoryLibrarySourceReader::new();
    let found = text_search(
        db.db(),
        "Clock",
        usize::MAX,
        &SearchScope::WorkspaceAndDeps,
        &reader,
    )
    .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found.files_read, 1);
    assert!(found.library_matches.is_empty());
    assert_eq!(
        text_search(db.db(), "Clock", 0, &SearchScope::WorkspaceAndDeps, &reader).unwrap(),
        TextSearch::default()
    );
}

#[test]
fn persisted_postings_exclude_closed_files_without_loading_their_text() {
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_core::ContentHash;
    use vlie_ide_text_search::text_search::TrigramSet;
    use vlie_salsa::{Persisted, PersistedReader as _, SourceText};
    use vlie_store::{Table, content_key};
    use vlie_test_mocks::{MemoryPersistedReader, MemoryTextLoader};
    let mut db = TestDb::new();
    let reader = Arc::new(MemoryPersistedReader::new());
    let sources = ["class Clock {}", "class Timer {}", "class Other {}"];
    let files = sources.map(|text| db.add_java(text));
    db.seal_workspace();
    let mut loaders = Vec::new();
    for (text, (file, _)) in sources.into_iter().zip(files) {
        let hash = ContentHash::of(text);
        let bytes =
            rkyv::to_bytes::<rkyv::rancor::Error>(&TrigramSet::of(text.as_bytes())).unwrap();
        reader.insert(
            Table::Trigrams.name(),
            content_key(hash.as_bytes(), 2).to_vec(),
            bytes.to_vec(),
        );
        let (loader, _) = MemoryTextLoader::with_text(text);
        let loader = Arc::new(loader);
        file.set_text(db.db_mut())
            .to(SourceText::try_lazy(hash, loader.clone()).unwrap());
        file.set_persisted(db.db_mut()).to(Some(Persisted {
            content_hash: hash,
            tables_mask: Table::Trigrams.bit(),
            reader: reader.clone(),
        }));
        loaders.push(loader);
    }
    let found = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::Workspace,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert_eq!(
        found.matches,
        [TextMatch {
            file: files[0].1,
            range: TextRange::new(6.into(), 11.into())
        }]
    );
    assert_eq!(found.files_read, 1);
    assert_eq!(
        loaders
            .iter()
            .map(|loader| loader.load_count())
            .collect::<Vec<_>>(),
        [1, 0, 0]
    );
    assert!(!reader.is_corrupt());
}

#[test]
fn result_limits_keep_workspace_order_and_never_split_multibyte_matches() {
    let mut db = TestDb::new();
    let (_, first) = db.add_kotlin("é😀 é😀");
    let (_, second) = db.add_java("é😀");
    db.seal_workspace();
    let reader = MemoryLibrarySourceReader::new();
    let search =
        |limit| text_search(db.db(), "é😀", limit, &SearchScope::Workspace, &reader).unwrap();
    let all = search(usize::MAX);
    assert_eq!(
        all.matches,
        [
            TextMatch {
                file: first,
                range: TextRange::new(0.into(), 6.into())
            },
            TextMatch {
                file: first,
                range: TextRange::new(7.into(), 13.into())
            },
            TextMatch {
                file: second,
                range: TextRange::new(0.into(), 6.into())
            },
        ]
    );
    for limit in 0..=4 {
        let result = search(limit);
        assert_eq!(result.matches, all.matches[..limit.min(3)]);
        assert_eq!(result.len(), limit.min(3));
        assert_eq!(result.is_empty(), limit == 0);
        assert_eq!(
            result.files_read,
            match limit {
                0 => 0,
                1 | 2 => 1,
                _ => 2,
            }
        );
    }
}

#[test]
fn cancellation_is_propagated_instead_of_returning_partial_matches() {
    let mut db = TestDb::new();
    db.add_java("class Clock {} Clock Clock");
    db.add_kotlin("class Clock");
    db.seal_workspace();
    salsa::Database::cancellation_token(db.db()).cancel();
    let found = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        text_search(
            db.db(),
            "Clock",
            usize::MAX,
            &SearchScope::Workspace,
            &MemoryLibrarySourceReader::new(),
        )
    }));
    assert!(matches!(found, Err(salsa::Cancelled::Local)));
}

#[test]
fn exact_product_limit_drops_only_cross_boundary_trigram_constraints() {
    let texts = [
        "prefix0asuffix",
        "prefix8hsuffix",
        "prefix8 suffix",
        "prefix",
        "suffix",
        "unrelated",
    ];
    let (exact, files) = search_files("prefix[0-7][a-h]suffix", &texts);
    assert_eq!(exact.files_read, 1);
    assert_eq!(
        exact.matches.iter().map(|hit| hit.file).collect::<Vec<_>>(),
        [files[0]]
    );
    let (bounded, files) = search_files("prefix[0-8][a-h]suffix", &texts);
    assert_eq!(bounded.files_read, 3);
    assert_eq!(
        bounded
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [files[0], files[1]]
    );
}

#[test]
fn class_size_limit_applies_to_unicode_and_byte_classes_without_losing_matches() {
    for unicode in [true, false] {
        let small = if unicode {
            "abc[0-9A-F]xyz"
        } else {
            "abc(?-u:[0-9A-F])xyz"
        };
        let large = if unicode {
            "abc[0-9A-G]xyz"
        } else {
            "abc(?-u:[0-9A-G])xyz"
        };
        let texts = ["abc0xyz", "abcFxyz", "abcGxyz", "abc xyz", "abc", "xyz"];
        let (exact, files) = search_files(small, &texts);
        assert_eq!(exact.files_read, 2, "{small}");
        assert_eq!(
            exact.matches.iter().map(|hit| hit.file).collect::<Vec<_>>(),
            [files[0], files[1]]
        );
        let (bounded, files) = search_files(large, &texts);
        assert_eq!(bounded.files_read, 4, "{large}");
        assert_eq!(
            bounded
                .matches
                .iter()
                .map(|hit| hit.file)
                .collect::<Vec<_>>(),
            [files[0], files[1], files[2]]
        );
    }
}

#[test]
fn empty_and_zero_width_regexes_report_only_utf8_boundaries() {
    let texts = ["é😀\nabc", "", "Ω\n", "word word"];
    for pattern in ["", "^|$", "(?m)^", "(?m)$", "\\b", "\\B", "(?:a?)*"] {
        let (actual, files) = search_files(pattern, &texts);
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
        assert_eq!(actual.matches, expected, "{pattern}");
        for hit in actual.matches {
            let text = texts[files.iter().position(|file| *file == hit.file).unwrap()];
            assert!(text.is_char_boundary(u32::from(hit.range.start()) as usize));
            assert!(text.is_char_boundary(u32::from(hit.range.end()) as usize));
        }
    }
}

#[test]
fn multi_compilation_source_views_are_read_once_in_workspace_order() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Language, ModuleAssignments};

    let mut db = TestDb::new();
    let text = "class Shared { /* needle needle */ }";
    let (_, first) = db.add_file_at("src/Shared.java", text, Language::Java);
    let (_, other) = db.add_file_at("other/Other.kt", "class Other // needle", Language::Kotlin);
    let (_, second) = db.add_file_at("src/Shared.java", text, Language::Java);
    db.add_file_at("src-other/Excluded.kt", "// needle", Language::Kotlin);
    db.seal_workspace();
    let modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([
            (first, "z".into()),
            (other, "b".into()),
            (second, "a".into()),
        ]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(modules);
    let reader = MemoryLibrarySourceReader::new();
    let all = text_search(
        db.db(),
        "needle",
        usize::MAX,
        &SearchScope::Workspace,
        &reader,
    )
    .unwrap();
    assert_eq!(all.files_read, 3);
    assert_eq!(all.matches.len(), 4);
    assert_eq!(
        all.matches[..3]
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [first, first, other]
    );
    let root = SearchScope::SourceRoot("src".into());
    let scoped = text_search(db.db(), "needle", usize::MAX, &root, &reader).unwrap();
    assert_eq!(scoped.files_read, 1);
    assert_eq!(scoped.matches, all.matches[..2]);
}

#[test]
fn length_and_limit_count_matches_instead_of_candidate_files() {
    let texts = ["abc bcd", "abcd abcd", "abcd", "ab", "abcd"];
    let mut db = TestDb::new();
    let ids = texts.iter().map(|t| db.add_java(t).1).collect::<Vec<_>>();
    db.seal_workspace();
    let reader = MemoryLibrarySourceReader::new();
    let read =
        |limit| text_search(db.db(), "abcd", limit, &SearchScope::Workspace, &reader).unwrap();
    let one = read(1);
    assert_eq!(one.files_read, 2);
    assert_eq!(one.matches[0].file, ids[1]);
    let two = read(2);
    assert_eq!(two.files_read, 2);
    assert_eq!(
        two.matches.iter().map(|hit| hit.file).collect::<Vec<_>>(),
        [ids[1], ids[1]]
    );
    let three = read(3);
    assert_eq!(three.files_read, 3);
    assert_eq!(three.matches[2].file, ids[2]);
    let all = read(usize::MAX);
    assert_eq!(all.files_read, 4);
    assert_eq!(all.len(), 4);
    assert_eq!(all.matches[3].file, ids[4]);
    assert_eq!(one.matches, all.matches[..1]);
    assert_eq!(two.matches, all.matches[..2]);
    assert_eq!(three.matches, all.matches[..3]);
}

#[test]
fn malformed_empty_and_unreadable_source_entries_leave_workspace_results_intact() {
    use vlie_salsa::{ClasspathInput, JarEntry};
    let mut db = TestDb::new();
    let (_, file) = db.add_java("class Clock {} Clock");
    db.seal_workspace();
    let reader = MemoryLibrarySourceReader::new();
    let paths = [
        "/host/empty.jar",
        "/host/malformed.jar",
        "/host/unreadable.jar",
    ];
    reader.insert_empty_archive(paths[0]);
    reader.insert_malformed_archive(paths[1]);
    reader.insert_unreadable_entry(paths[2], "p/Unreadable.java");
    reader.insert_entry(paths[2], "p/Other.txt", "Clock");
    reader.insert_entry(paths[2], "../Escape.java", "Clock");
    let entries = paths
        .into_iter()
        .enumerate()
        .map(|(i, source)| {
            JarEntry::new(format!("/host/library{i}.jar").into(), [(i + 1) as u8; 16])
                .with_sources(Some(source.into()))
        })
        .collect::<Vec<_>>();
    let classpath = ClasspathInput::new(db.db(), entries.into());
    db.db_mut().set_classpath(classpath);
    let workspace = text_search(
        db.db(),
        "Clock",
        usize::MAX,
        &SearchScope::Workspace,
        &reader,
    )
    .unwrap();
    let with_libraries = text_search(
        db.db(),
        "Clock",
        usize::MAX,
        &SearchScope::WorkspaceAndDeps,
        &reader,
    )
    .unwrap();
    assert_eq!(
        workspace
            .matches
            .iter()
            .map(|hit| hit.file)
            .collect::<Vec<_>>(),
        [file, file]
    );
    assert_eq!(with_libraries.matches, workspace.matches);
    // The readable source whose path provides no document is still read
    // and considered. The empty archive, failed open, unreadable entry
    // and non-source extension contribute no reads.
    assert_eq!(with_libraries.files_read, workspace.files_read + 1);
    assert!(with_libraries.library_matches.is_empty());
}

#[test]
fn a_scoped_text_search_reuses_its_postings_after_an_unrelated_module_edit() {
    use parking_lot::Mutex;
    use std::{collections::BTreeMap, sync::Arc};
    use vlie_salsa::{Language, ModuleAssignments};

    let logs = Arc::new(Mutex::new(None));
    let mut db = TestDb::with_logs(logs.clone());
    let (a, a_id) = db.add_file_at("a/A.java", "class Clock {}", Language::Java);
    let (b, b_id) = db.add_file_at("b/B.kt", "class Clock", Language::Kotlin);
    db.seal_workspace();
    let units = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(a_id, "a".into()), (b_id, "b".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(units);
    let reader = MemoryLibrarySourceReader::new();
    let scope = SearchScope::SourceRoot("a".into());
    let query = |db: &TestDb| text_search(db.db(), "Clock", 10, &scope, &reader).unwrap();
    let before = query(&db);
    assert_eq!(before.files_read, 1);
    assert_eq!(before.matches[0].file, a_id);
    db.set_file_text(b, "class Other");
    *logs.lock() = Some(Vec::new());
    assert_eq!(query(&db), before);
    assert!(
        !logs
            .lock()
            .take()
            .unwrap()
            .iter()
            .any(|entry| entry.contains("unit_trigrams("))
    );
    db.set_file_text(a, "class Timer {}");
    *logs.lock() = Some(Vec::new());
    let after = query(&db);
    assert!(after.is_empty());
    assert_eq!(after.files_read, 0);
    let rebuilt = logs
        .lock()
        .take()
        .unwrap()
        .into_iter()
        .filter(|entry| entry.contains("unit_trigrams("))
        .count();
    assert_eq!(rebuilt, 1);
}

#[test]
fn a_generated_small_regex_matrix_matches_an_unfiltered_scan() {
    let mut texts = Vec::new();
    for first in ["abc", "aBc", "ab", "é", ""] {
        for middle in ["0", "1", "xyz", "Ω", ""] {
            for last in ["end", "eNd", "tail", ""] {
                texts.push(format!("{first}{middle}{last}"));
            }
        }
    }
    let mut db = TestDb::new();
    let files = texts
        .iter()
        .enumerate()
        .map(|(i, text)| {
            db.add_file_at(&format!("p/File{i}.java"), text, vlie_salsa::Language::Java)
                .1
        })
        .collect::<Vec<_>>();
    db.seal_workspace();
    let reader = MemoryLibrarySourceReader::new();
    for first in ["abc", "(?i:abc)", "(?:abc|é)", "(?:abc)?", "[aA]bc"] {
        for middle in ["[01]", "(?:xyz|Ω)", "(?:xyz){1,2}", "(?s:.)*", "(?:)"] {
            for last in ["end", "(?i:end)", "(?:end|tail)"] {
                let pattern = format!("{first}{middle}{last}");
                let regex = regex::Regex::new(&pattern).unwrap();
                let expected = files
                    .iter()
                    .zip(&texts)
                    .flat_map(|(&file, text)| {
                        regex.find_iter(text).map(move |hit| TextMatch {
                            file,
                            range: TextRange::new(
                                (hit.start() as u32).into(),
                                (hit.end() as u32).into(),
                            ),
                        })
                    })
                    .collect::<Vec<_>>();
                let actual = text_search(
                    db.db(),
                    &pattern,
                    usize::MAX,
                    &SearchScope::Workspace,
                    &reader,
                )
                .unwrap();
                assert_eq!(actual.matches, expected, "{pattern}");
                assert!(
                    actual.files_read
                        >= expected
                            .iter()
                            .map(|hit| hit.file)
                            .collect::<FxHashSet<_>>()
                            .len()
                );
            }
        }
    }
}

#[test]
fn limits_and_workspace_scopes_do_not_touch_the_source_reader() {
    use vlie_salsa::{ClasspathInput, JarEntry};
    let mut db = TestDb::new();
    db.add_java("class Clock {} Clock");
    db.seal_workspace();
    let reader = MemoryLibrarySourceReader::new();
    reader.insert_empty_archive("/host/empty-sources.jar");
    let entry = JarEntry::new("/host/empty.jar".into(), [1; 16]);
    let classpath = ClasspathInput::new(db.db(), vec![entry].into());
    db.db_mut().set_classpath(classpath);
    for (scope, limit) in [
        (SearchScope::WorkspaceAndDeps, 0),
        (SearchScope::WorkspaceAndDeps, 1),
        (SearchScope::Workspace, usize::MAX),
        (SearchScope::SourceRoot("none".into()), usize::MAX),
    ] {
        let found = text_search(db.db(), "Clock", limit, &scope, &reader).unwrap();
        assert!(found.library_matches.is_empty());
        assert_eq!(reader.archive_exists_count(), 0);
        assert_eq!(reader.open_archive_count(), 0);
        assert_eq!(reader.read_index_count(), 0);
    }
    let found = text_search(db.db(), "Clock", 3, &SearchScope::WorkspaceAndDeps, &reader).unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(reader.archive_exists_count(), 1);
    assert_eq!(reader.open_archive_count(), 1);
    assert_eq!(reader.read_index_count(), 0);
}

#[test]
fn a_closed_candidate_that_disappears_cancels_the_whole_search() {
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_core::ContentHash;
    use vlie_ide_text_search::text_search::TrigramSet;
    use vlie_salsa::{Persisted, SourceText};
    use vlie_store::{Table, content_key};
    use vlie_test_mocks::{MemoryPersistedReader, MemoryTextLoader};

    let mut db = TestDb::new();
    db.add_java("class Clock {} Clock");
    let source = "class Clock {}";
    let (closed, _) = db.add_java(source);
    db.seal_workspace();
    let hash = ContentHash::of(source);
    let persisted = Arc::new(MemoryPersistedReader::new());
    let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&TrigramSet::of(source.as_bytes())).unwrap();
    persisted.insert(
        Table::Trigrams.name(),
        content_key(hash.as_bytes(), 2).to_vec(),
        bytes.to_vec(),
    );
    let missing = Arc::new(MemoryTextLoader::missing());
    closed
        .set_text(db.db_mut())
        .to(SourceText::try_lazy(hash, missing.clone()).unwrap());
    closed.set_persisted(db.db_mut()).to(Some(Persisted {
        content_hash: hash,
        tables_mask: Table::Trigrams.bit(),
        reader: persisted,
    }));
    let reader = MemoryLibrarySourceReader::new();
    let scope = SearchScope::Workspace;
    let early = text_search(db.db(), "Clock", 1, &scope, &reader).unwrap();
    assert_eq!(early.len(), 1);
    assert_eq!(missing.load_count(), 0);
    let outcome = salsa::Cancelled::catch(std::panic::AssertUnwindSafe(|| {
        text_search(db.db(), "Clock", usize::MAX, &scope, &reader)
    }));
    assert!(matches!(outcome, Err(salsa::Cancelled::Local)));
    assert_eq!(missing.load_count(), 1);
}

#[test]
fn large_literal_alternations_keep_every_branch_without_admitting_unrelated_files() {
    let alternatives = (0..65)
        .map(|i| format!("head{i:03}tail"))
        .collect::<Vec<_>>();
    let mut db = TestDb::new();
    let files = alternatives
        .iter()
        .map(|text| db.add_java(text).1)
        .collect::<Vec<_>>();
    db.add_java("head700tail");
    db.add_java("head000 tail");
    db.add_java("unrelated");
    db.seal_workspace();
    let reader = MemoryLibrarySourceReader::new();
    let scope = SearchScope::Workspace;
    for len in [64, 65] {
        let pattern = alternatives[..len].join("|");
        let result = text_search(db.db(), &pattern, usize::MAX, &scope, &reader).unwrap();
        assert_eq!(
            result
                .matches
                .iter()
                .map(|hit| hit.file)
                .collect::<Vec<_>>(),
            files[..len]
        );
        assert_eq!(result.files_read, len);
    }
}

#[test]
fn an_unadvertised_trigram_table_is_ignored_even_when_matching_bytes_are_present() {
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_core::ContentHash;
    use vlie_ide_text_search::text_search::{TrigramSet, file_trigrams};
    use vlie_salsa::{Persisted, PersistedReader as _};
    use vlie_store::{Table, content_key};
    use vlie_test_mocks::MemoryPersistedReader;
    let text = "class Clock {}";
    let (mut db, file) = TestDb::single_java(text);
    db.seal_workspace();
    let hash = ContentHash::of(text);
    let persisted = Arc::new(MemoryPersistedReader::new());
    let wrong = rkyv::to_bytes::<rkyv::rancor::Error>(&TrigramSet::of(b"different")).unwrap();
    persisted.insert(
        Table::Trigrams.name(),
        content_key(hash.as_bytes(), 2).to_vec(),
        wrong.to_vec(),
    );
    file.set_persisted(db.db_mut()).to(Some(Persisted {
        content_hash: hash,
        tables_mask: 0,
        reader: persisted.clone(),
    }));
    assert_eq!(
        *file_trigrams(db.db(), file),
        TrigramSet::of(text.as_bytes())
    );
    let actual = text_search(
        db.db(),
        "Clock",
        10,
        &SearchScope::Workspace,
        &MemoryLibrarySourceReader::new(),
    )
    .unwrap();
    assert_eq!(actual.matches[0].file, file.file_id(db.db()));
    assert_eq!(actual.files_read, 1);
    assert!(!persisted.is_corrupt());
}

#[test]
fn invalid_regexes_and_zero_limits_perform_no_lazy_source_or_archive_reads() {
    use salsa::Setter as _;
    use std::sync::Arc;
    use vlie_salsa::{ClasspathInput, JarEntry, SourceText};
    use vlie_test_mocks::MemoryTextLoader;

    let (mut db, file) = TestDb::single_java("class Clock {} Clock");
    db.seal_workspace();
    let (loader, hash) = MemoryTextLoader::with_text("class Clock {} Clock");
    let loader = Arc::new(loader);
    file.set_text(db.db_mut())
        .to(SourceText::try_lazy(hash, loader.clone()).unwrap());
    let reader = MemoryLibrarySourceReader::new();
    reader.insert_empty_archive("/libs/test-sources.jar");
    let classpath = ClasspathInput::new(
        db.db(),
        vec![JarEntry::new("/libs/test.jar".into(), [1; 16])].into(),
    );
    db.db_mut().set_classpath(classpath);
    for pattern in ["[", "(?-u:\\xFF)", "\\k"] {
        let error =
            text_search(db.db(), pattern, 0, &SearchScope::WorkspaceAndDeps, &reader).unwrap_err();
        assert!(matches!(error, TextSearchError::Pattern(message) if !message.is_empty()));
    }
    assert!(
        text_search(db.db(), "Clock", 0, &SearchScope::WorkspaceAndDeps, &reader)
            .unwrap()
            .is_empty()
    );
    assert_eq!(loader.load_count(), 0);
    assert_eq!(reader.archive_exists_count(), 0);
    let result = text_search(db.db(), "Clock", 1, &SearchScope::WorkspaceAndDeps, &reader).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(loader.load_count(), 1);
    assert_eq!(reader.archive_exists_count(), 0);
}
