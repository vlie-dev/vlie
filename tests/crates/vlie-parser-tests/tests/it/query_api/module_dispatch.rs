// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The parse queries pick the module entry point by the file's path
//! (REQ-9002, REQ-1682).

use salsa::Setter as _;
use vlie_core::{ContentHash, FileId};
use vlie_salsa::{AvailabilityLevel, Language, SourceFile, VlieDatabase};

use vlie_parse_queries::queries::{diet_cst, edit_open_document, full_cst};
use vlie_parse_queries::{
    AstNode as _, ParseMode, SyntaxNode, TextEdit, parse_java, parse_java_at, parse_java_module,
};

const MODULE: &str = "@Deprecated open module com.example { requires transitive java.base; \
                      exports a.b to c, d; opens e; uses f.G; provides f.G with h.I, j.K; }";

fn db() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    db
}

fn add(db: &mut VlieDatabase, id: u32, path: &str, text: &str, language: Language) -> SourceFile {
    let file_id = FileId::new(id);
    let sf = SourceFile::new(
        db,
        file_id,
        vlie_salsa::SourceText::from(text),
        ContentHash::of(text),
        language,
        path.into(),
    );
    db.insert_file(file_id, sf);
    sf
}

fn dump(node: &SyntaxNode) -> String {
    format!("{node:#?}")
}

/// The module entry point's tree and errors, or the ordinary one's.
fn direct(path: &str, text: &str, mode: ParseMode) -> (String, Vec<String>) {
    let parse = parse_java_at(path, text, mode);
    (
        dump(&parse.tree().syntax().clone()),
        parse.errors().iter().map(|e| e.code().to_owned()).collect(),
    )
}

fn queried(db: &VlieDatabase, sf: SourceFile, mode: ParseMode) -> (String, Vec<String>) {
    let result = match mode {
        ParseMode::Diet => diet_cst(db, sf),
        ParseMode::Full => full_cst(db, sf),
    };
    (
        dump(&result.cst()),
        result.errors.iter().map(|e| e.code().to_owned()).collect(),
    )
}

#[test]
fn a_descriptor_name_is_its_last_segment_exactly() {
    for path in [
        "module-info.java",
        "m/module-info.java",
        "a/b/module-info.java",
    ] {
        assert!(vlie_parse_queries::is_java_module_info_path(path), "{path}");
    }
    for path in [
        "",
        "Module-info.java",
        "module-info.jav",
        "module-info.java.bak",
        "xmodule-info.java",
        "module-info.java/A.java",
        "module_info.java",
        "m/package-info.java",
        "m\\module-info.java",
    ] {
        assert!(
            !vlie_parse_queries::is_java_module_info_path(path),
            "{path}"
        );
    }
}

#[test]
fn non_source_paths_use_the_ordinary_unit_entry_point() {
    let text = "module m { } class A { }";
    let mut db = db();
    // Such paths need explicit language metadata, which the source-fixture
    // loader cannot provide for a non-Java extension or an absent filename.
    for (id, path) in [(1, ""), (2, "module-info.jav"), (3, "module-info.java.bak")] {
        let sf = add(&mut db, id, path, text, Language::Java);
        for mode in [ParseMode::Diet, ParseMode::Full] {
            let ordinary_parse = parse_java(text, mode);
            let ordinary = dump(ordinary_parse.tree().syntax());
            let errors: Vec<_> = ordinary_parse
                .errors()
                .iter()
                .map(|error| error.code().to_owned())
                .collect();
            assert!(ordinary.contains("CLASS_DECL"), "{path:?}, {mode:?}");
            assert_eq!(
                queried(&db, sf, mode),
                (ordinary, errors),
                "{path:?}, {mode:?}"
            );
        }
    }
}

#[test]
fn a_descriptor_only_in_java_takes_the_module_entry_point() {
    let mut db = db();
    let sf = add(
        &mut db,
        1,
        "module-info.java",
        "fun main() {}",
        Language::Kotlin,
    );
    let kotlin = vlie_parse_queries::parse_kotlin("fun main() {}", ParseMode::Full);
    assert_eq!(
        dump(&full_cst(&db, sf).cst()),
        dump(&kotlin.tree().syntax().clone())
    );
}

#[test]
fn a_rename_reparses_the_file_under_its_new_entry_point() {
    let text = "module m { requires a; }";
    let mut db = db();
    let sf = add(&mut db, 1, "A.java", text, Language::Java);
    let as_unit = full_cst(&db, sf);
    sf.set_path(&mut db).to("m/module-info.java".into());
    let as_descriptor = full_cst(&db, sf);
    assert_eq!(
        dump(&as_descriptor.cst()),
        dump(&parse_java_module(text).tree().syntax().clone())
    );
    sf.set_path(&mut db).to("A.java".into());
    assert_eq!(full_cst(&db, sf), as_unit);
}

#[test]
fn a_rename_that_keeps_the_entry_point_keeps_the_parse() {
    let mut db = db();
    let sf = add(&mut db, 1, "a/module-info.java", MODULE, Language::Java);
    let before = full_cst(&db, sf);
    sf.set_path(&mut db).to("b/module-info.java".into());
    assert_eq!(full_cst(&db, sf), before);
}

#[test]
fn an_edit_of_a_descriptor_equals_a_fresh_parse() {
    let edits = [
        ("exports a.b", "exports a.bc"),
        ("requires transitive", "requires"),
        ("{ requires", "{ requires static"),
        ("uses f.G;", "uses f.G"),
        ("@Deprecated ", ""),
        ("com.example", "com."),
    ];
    for (from, to) in edits {
        let mut db = db();
        let sf = add(&mut db, 1, "m/module-info.java", MODULE, Language::Java);
        let _ = (diet_cst(&db, sf), full_cst(&db, sf));
        let start = MODULE.find(from).unwrap();
        let range = rowan::TextRange::at(
            u32::try_from(start).unwrap().into(),
            u32::try_from(from.len()).unwrap().into(),
        );
        edit_open_document(&mut db, sf, &TextEdit::new(range, to));
        let edited = sf.content(&db).to_string();
        for mode in [ParseMode::Diet, ParseMode::Full] {
            assert_eq!(
                queried(&db, sf, mode),
                direct("m/module-info.java", &edited, mode),
                "{from:?} -> {to:?} {mode:?}"
            );
        }
    }
}

#[test]
fn the_module_entry_point_counts_its_parser_checks_like_the_ordinary_one() {
    let kind = vlie_diagnostics::DiagnosticKind::JExpectedModuleDirective;
    let before = vlie_runtime::counters::check_executions(kind);
    let _ = parse_java_module(MODULE);
    assert!(vlie_runtime::counters::check_executions(kind) > before);
}
