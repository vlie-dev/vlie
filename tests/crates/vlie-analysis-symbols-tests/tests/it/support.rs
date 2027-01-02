// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared fixture builders and syntax-positioning helpers for
//! `vlie-analysis-symbols` unit tests.

use std::path::PathBuf;
use std::sync::Arc;

use rowan::TextSize;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{ClasspathInput, Db, JarEntry, SourceFile, TestDb};
use vlie_test_mocks::MemoryArchiveReader;

const KOTLIN_FIXTURES_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-fixtures.jar");
const JAVA_FIXTURES_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/java-fixtures.jar");
const KOTLIN_LEGACY_1_3_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-legacy-1.3.jar");
const KOTLIN_JAVA_OVERLOADS_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-java-overloads.jar");
const STDLIB_SLICE_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
const KOTLIN_CALLABLES_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/kotlin-callables.jar");
const RELOCATED_ANNOTATIONS_JAR: &[u8] =
    include_bytes!("../../../vlie-binary-library-tests/tests/fixtures/relocated-annotations.jar");

/// Returns the embedded bytes of a committed binary test fixture JAR.
pub fn fixture_jar_bytes(name: &str) -> &'static [u8] {
    match name {
        "kotlin-fixtures.jar" => KOTLIN_FIXTURES_JAR,
        "java-fixtures.jar" => JAVA_FIXTURES_JAR,
        "kotlin-legacy-1.3.jar" => KOTLIN_LEGACY_1_3_JAR,
        "kotlin-java-overloads.jar" => KOTLIN_JAVA_OVERLOADS_JAR,
        "stdlib-slice.jar" => STDLIB_SLICE_JAR,
        "kotlin-callables.jar" => KOTLIN_CALLABLES_JAR,
        "relocated-annotations.jar" => RELOCATED_ANNOTATIONS_JAR,
        other => panic!("unknown embedded fixture jar {other:?}"),
    }
}

/// Virtual path for an in-memory fixture archive served by [`MemoryArchiveReader`].
pub fn memory_fixture_path(name: &str) -> PathBuf {
    PathBuf::from(format!("memory://fixtures/{name}"))
}

/// Attaches the named embedded fixture JARs to `db` through [`MemoryArchiveReader`].
pub fn attach_memory_fixture_jars(db: &mut TestDb, names: &[&str]) -> Vec<JarEntry> {
    let archives = MemoryArchiveReader::new();
    let jars: Vec<JarEntry> = names
        .iter()
        .map(|&name| archives.add_zip_bytes(memory_fixture_path(name), fixture_jar_bytes(name)))
        .collect();
    db.db_mut().set_archive_reader(Arc::new(archives));
    let cp = ClasspathInput::new(db.db(), Arc::from(jars.as_slice()));
    db.db_mut().set_classpath(cp);
    jars
}

pub fn single_java_sealed(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_java(source);
    db.seal_workspace();
    (db, file)
}

pub fn single_kotlin_sealed(source: &str) -> (TestDb, SourceFile) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    (db, file)
}

pub fn full_root(db: &dyn Db, file: SourceFile) -> SyntaxNode {
    vlie_parse_queries::queries::full_cst(db, file).cst()
}

pub fn offset_of(source: &str, needle: &str) -> TextSize {
    let byte = source
        .find(needle)
        .unwrap_or_else(|| panic!("needle {needle:?} not found in:\n{source}"));
    TextSize::try_from(byte).expect("offset fits in TextSize")
}

pub fn nth_offset(source: &str, needle: &str, n: usize) -> TextSize {
    let byte = source
        .match_indices(needle)
        .nth(n)
        .unwrap_or_else(|| panic!("occurrence #{n} of {needle:?} not found in:\n{source}"))
        .0;
    TextSize::try_from(byte).expect("offset fits in TextSize")
}

pub fn token_at_offset(root: &SyntaxNode, offset: TextSize) -> SyntaxToken {
    vlie_parse_queries::positioning::token_at_offset(root, offset)
        .right_biased()
        .unwrap_or_else(|| panic!("no token at offset {offset:?}"))
}

pub fn token_at_needle(db: &dyn Db, file: SourceFile, source: &str, needle: &str) -> SyntaxToken {
    let root = full_root(db, file);
    token_at_offset(&root, offset_of(source, needle))
}

pub fn token_with_text(root: &SyntaxNode, text: &str) -> SyntaxToken {
    root.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.text() == text)
        .unwrap_or_else(|| panic!("token {text:?} not found"))
}

pub fn db_with_fixture_jars(source: &str, kotlin: bool) -> (TestDb, SourceFile) {
    let (mut db, sf) = if kotlin {
        TestDb::single_kotlin(source)
    } else {
        TestDb::single_java(source)
    };
    attach_memory_fixture_jars(
        &mut db,
        &[
            "kotlin-fixtures.jar",
            "java-fixtures.jar",
            "kotlin-legacy-1.3.jar",
            "kotlin-java-overloads.jar",
        ],
    );
    db.seal_workspace();
    (db, sf)
}
