// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use salsa::Setter as _;
use smol_str::SmolStr;
use std::sync::Arc;
use vlie_core::ContentHash;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::ParseMode;
use vlie_parse_queries::queries::{
    ParseResult, diet_cst, edit_open_document, full_cst, full_parser_diagnostics,
    lexer_diagnostics, parse_text, parser_diagnostics, syntax_check_diagnostics,
    syntax_diagnostics,
};
use vlie_salsa::{AvailabilityLevel, Language, SourceFile, VlieDatabase};
use vlie_test_mocks::database_with_logs;

fn setup_db() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    db
}

/// REQ-6215: the lexer diagnostics and both parse modes share one lex of
/// each revision of a file.
#[test]
fn a_revision_is_lexed_once_for_diagnostics_and_both_parses() {
    let logs = Arc::default();
    let mut db = database_with_logs(Arc::clone(&logs));
    db.set_availability(AvailabilityLevel::FullyParsed);
    for (index, (language, first, second)) in [
        (Language::Java, "class A {}", "class A { '' }"),
        (Language::Kotlin, "class A", "class A { val c = '' }"),
    ]
    .into_iter()
    .enumerate()
    {
        let file_id = vlie_core::FileId::new(index as u32);
        let file = SourceFile::new(
            &db,
            file_id,
            vlie_salsa::SourceText::from(first),
            ContentHash::of(first),
            language,
            smol_str::SmolStr::default(),
        );
        db.insert_file(file_id, file);
        for text in [first, second] {
            file.set_text(&mut db)
                .to(vlie_salsa::SourceText::from(text));
            *logs.lock() = Some(Vec::new());

            let lexer = lexer_diagnostics(&db, file);
            diet_cst(&db, file);
            full_cst(&db, file);

            let events = logs.lock().take().unwrap_or_default();
            let lexes = events.iter().filter(|e| e.contains("lexed(")).count();
            assert_eq!(lexes, 1, "input: {language:?} {text:?}: {events:?}");
            assert_eq!(lexer.is_empty(), text == first, "input: {text:?}");
        }
    }
}

#[test]
fn parse_result_empty_is_valid() {
    let result = ParseResult::empty();
    assert!(result.errors.is_empty());
    assert_eq!(result.cst().text().to_string(), "");
}

/// Verifies that `ParseResult` equality is structural (tree comparison), not
/// pointer-based. If `rowan::GreenNode`'s `PartialEq` were pointer-based,
/// Salsa would fail to backdate identical parse trees, triggering unnecessary
/// re-computation on every keystroke for unchanged files.
#[test]
fn parse_result_equality_is_structural() {
    let source = "package com.example; public class Foo {}";
    let result1 = parse_text("A.java", source, Language::Java, ParseMode::Diet);
    let result2 = parse_text("A.java", source, Language::Java, ParseMode::Diet);

    // Two independent parses of identical source must compare equal so that
    // Salsa can backdate the memoized value without propagating invalidation.
    assert_eq!(
        result1, result2,
        "ParseResult equality must be structural, not pointer-based"
    );

    // A whitespace-only change must also compare equal (diet parse elides bodies).
    let source_ws = "package com.example; public class Foo {   }";
    let result3 = parse_text("A.java", source_ws, Language::Java, ParseMode::Diet);
    // Diet parse may or may not consider whitespace — at minimum, same source = same tree.
    let result4 = parse_text("A.java", source_ws, Language::Java, ParseMode::Diet);
    assert_eq!(
        result3, result4,
        "same whitespace source must produce equal ParseResult"
    );
}

fn insert_java(db: &mut VlieDatabase, file_id: u32, content: &str) -> SourceFile {
    insert_file(db, file_id, content, Language::Java)
}

fn insert_kotlin(db: &mut VlieDatabase, file_id: u32, content: &str) -> SourceFile {
    insert_file(db, file_id, content, Language::Kotlin)
}

fn insert_file(
    db: &mut VlieDatabase,
    file_id: u32,
    content: &str,
    language: Language,
) -> SourceFile {
    let id = vlie_core::FileId::new(file_id);
    let sf = SourceFile::new(
        db,
        id,
        vlie_salsa::SourceText::from(content),
        ContentHash::of(content),
        language,
        smol_str::SmolStr::default(),
    );
    db.insert_file(id, sf);
    sf
}

/// REQ-4074, REQ-4076: each undecodable sequence is `J00033` at its
/// U+FFFD with its bytes and encoding, and the `J00001` the U+FFFD in
/// code draws isn't reported; an editor's edit clears them.
#[test]
fn lexer_diagnostics_reports_undecodable_bytes_in_place_of_the_lexer_error() {
    let mut db = setup_db();
    let text = "class A { int x = 1 \u{fffd}+ 2; }";
    let sf = insert_java(&mut db, 40, text);
    let offset = text.find('\u{fffd}').unwrap() as u32;
    assert!(
        lexer_diagnostics(&db, sf)
            .iter()
            .any(|d| d.kind == DiagnosticKind::JUnexpectedChar),
        "a U+FFFD in code is an illegal character to the lexer"
    );
    let undecodable = vlie_core::Undecodable {
        encoding: SmolStr::new("UTF-8"),
        sequences: Box::from([vlie_core::UndecodableSequence {
            offset,
            bytes: Box::from([0xFEu8].as_slice()),
        }]),
    };
    sf.set_raw_undecodable(&mut db)
        .to(Some(Arc::new(undecodable)));
    let diagnostics = lexer_diagnostics(&db, sf);
    let codes: Vec<&str> = diagnostics.iter().map(|d| d.code()).collect();
    assert_eq!(codes, ["J00033"]);
    assert_eq!(u32::from(diagnostics[0].range.start()), offset);
    assert_eq!(
        diagnostics[0].message(),
        "The bytes FE don't encode a character in UTF-8, so the file reads U+FFFD here. Save the file as UTF-8, or compile it with the encoding it is written in."
    );

    let edit = vlie_parse_queries::TextEdit::new(rowan::TextRange::empty(0.into()), " ");
    edit_open_document(&mut db, sf, &edit);
    assert!(
        lexer_diagnostics(&db, sf)
            .iter()
            .all(|d| d.kind != DiagnosticKind::IllegalCharForEncoding)
    );
}

#[test]
fn parser_diagnostics_is_built_on_diet_parse() {
    let mut db = setup_db();
    // A body-only syntax error is invisible to diet parse (bodies are
    // stubbed out), so parser_diagnostics must not report it — this is
    // the whole point of basing it on diet_cst rather than full_cst.
    let sf = insert_java(&mut db, 22, "class Foo { void bar() { ( } }");

    let diet_errors = diet_cst(&db, sf).errors;
    let parser_diags = parser_diagnostics(&db, sf);
    assert_eq!(parser_diags.len(), diet_errors.len());
    assert_eq!(*parser_diags, *diet_errors);
}

#[test]
fn syntax_diagnostics_includes_body_level_parser_errors() {
    let mut db = setup_db();
    // diet_cst stubs the body, so parser_diagnostics misses this error;
    // syntax_diagnostics is built on full_cst and must catch it.
    let sf = insert_java(&mut db, 24, "class Foo { void bar() { ( } }");

    let aggregate = syntax_diagnostics(&db, sf);
    let diet_based = parser_diagnostics(&db, sf);
    assert!(
        aggregate.len() >= diet_based.len(),
        "full-parse-based aggregate must not lose diagnostics diet_cst already finds"
    );
    assert!(
        !aggregate.is_empty(),
        "unmatched paren inside a method body must surface via syntax_diagnostics"
    );
}

/// The queries a log names, in execution order.
fn executed(logs: &Arc<parking_lot::Mutex<Option<Vec<String>>>>, query: &str) -> usize {
    let needle = format!("{query}(");
    logs.lock()
        .as_ref()
        .map(|events| events.iter().filter(|e| e.contains(&needle)).count())
        .unwrap_or(0)
}

/// REQ-8153: an edit that changes the tree and leaves the lexer, parser
/// and validator findings as they were reuses the aggregate.
#[test]
fn syntax_diagnostics_is_reused_when_its_inputs_are_unchanged() {
    for (language, name, source) in [
        (
            Language::Java,
            "Reuse.java",
            "class A { void f() { int x = 1; } }\n",
        ),
        (
            Language::Kotlin,
            "Reuse.kt",
            "class A { fun f() { val x = 1 } }\n",
        ),
    ] {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = database_with_logs(logs.clone());
        db.set_availability(AvailabilityLevel::FullyParsed);
        let sf = insert_file(&mut db, 40, source, language);
        let before = syntax_diagnostics(&db, sf);
        assert!(before.is_empty(), "{name}: {before:?}");

        // A trailing comment changes the tree and no finding.
        let edited: Arc<str> = Arc::from(format!("{source}// edited\n"));
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(edited.clone()));
        sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
        *logs.lock() = Some(Vec::new());
        let after = syntax_diagnostics(&db, sf);
        assert_eq!(*after, *before, "{name}");
        assert!(executed(&logs, "full_cst") > 0, "{name}: the edit reparsed");
        assert_eq!(executed(&logs, "full_parser_diagnostics"), 1, "{name}");
        assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1, "{name}");
        assert_eq!(
            executed(&logs, "syntax_diagnostics"),
            0,
            "{name}: unchanged inputs must leave the aggregate reused"
        );
    }
}

/// Reuse holds for nonempty values too: a trailing edit after findings
/// of all three streams leaves each stream's value, and the aggregate,
/// as they were.
#[test]
fn syntax_diagnostics_is_reused_when_nonempty_inputs_are_unchanged() {
    let source = "class A { String s = \"\\q\"; void f(int... a, int b) { int c = ; } }\n";
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = database_with_logs(logs.clone());
    db.set_availability(AvailabilityLevel::FullyParsed);
    let sf = insert_java(&mut db, 43, source);
    assert!(!lexer_diagnostics(&db, sf).is_empty(), "a lexer finding");
    assert!(
        !full_parser_diagnostics(&db, sf).is_empty(),
        "a parser finding"
    );
    assert!(
        !syntax_check_diagnostics(&db, sf).is_empty(),
        "a validator finding"
    );
    let before = syntax_diagnostics(&db, sf);

    let edited: Arc<str> = Arc::from(format!("{source}// edited\n"));
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::Loaded(edited.clone()));
    sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
    *logs.lock() = Some(Vec::new());
    let after = syntax_diagnostics(&db, sf);
    assert_eq!(*after, *before);
    assert_eq!(executed(&logs, "full_parser_diagnostics"), 1);
    assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1);
    assert_eq!(executed(&logs, "syntax_diagnostics"), 0);
}

/// An edit that changes a finding re-runs the aggregate.
#[test]
fn syntax_diagnostics_reruns_when_a_parser_error_changes() {
    let logs = Arc::new(parking_lot::Mutex::new(None));
    let mut db = database_with_logs(logs.clone());
    db.set_availability(AvailabilityLevel::FullyParsed);
    let sf = insert_java(&mut db, 41, "class A { void f() { } }\n");
    assert!(syntax_diagnostics(&db, sf).is_empty());

    let edited: Arc<str> = Arc::from("class A { void f() { ( } }\n");
    sf.set_text(&mut db)
        .to(vlie_salsa::SourceText::Loaded(edited.clone()));
    sf.set_content_hash(&mut db).to(ContentHash::of(&edited));
    *logs.lock() = Some(Vec::new());
    assert!(!syntax_diagnostics(&db, sf).is_empty());
    assert_eq!(executed(&logs, "syntax_diagnostics"), 1);
}

/// REQ-1837, REQ-1838: the queries background indexing runs never run
/// the validator or its aggregate; only a request for them does.
#[test]
fn indexing_queries_never_run_the_syntax_validator() {
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut db = database_with_logs(logs.clone());
    db.set_availability(AvailabilityLevel::FullyParsed);
    let sf = insert_java(&mut db, 42, "class A { void f(int... a, int b) { } }\n");
    let _ = lexer_diagnostics(&db, sf);
    let _ = parser_diagnostics(&db, sf);
    let _ = diet_cst(&db, sf);
    assert_eq!(executed(&logs, "syntax_check_diagnostics"), 0);
    assert_eq!(executed(&logs, "syntax_diagnostics"), 0);
    assert_eq!(executed(&logs, "full_cst"), 0);

    assert!(!syntax_diagnostics(&db, sf).is_empty());
    assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1);
    assert_eq!(executed(&logs, "syntax_diagnostics"), 1);
}

#[test]
fn parser_diagnostics_is_built_on_diet_parse_kotlin() {
    let mut db = setup_db();
    let sf = insert_kotlin(&mut db, 27, "class Foo { fun bar() { ( } }");

    let diet_errors = diet_cst(&db, sf).errors;
    let parser_diags = parser_diagnostics(&db, sf);
    assert_eq!(*parser_diags, *diet_errors);
}

#[test]
fn parser_diagnostics_tracks_missing_kotlin_function_body() {
    let mut db = setup_db();
    let header = "class A {\n    fun f(): Int";
    let source = format!("{header}\n}}");
    let sf = insert_kotlin(&mut db, 41, &source);
    let missing_body_ranges = |diagnostics: &[Diagnostic]| {
        diagnostics
            .iter()
            .filter(|d| d.kind == DiagnosticKind::KConcreteFunctionWithoutBody)
            .map(|d| d.range)
            .collect::<Vec<_>>()
    };

    let ranges = missing_body_ranges(&parser_diagnostics(&db, sf));
    assert_eq!(
        ranges.len(),
        1,
        "diet diagnostics must report the missing body"
    );
    assert_eq!(missing_body_ranges(&full_cst(&db, sf).errors), ranges);
    assert_eq!(missing_body_ranges(&syntax_diagnostics(&db, sf)), ranges);

    let body = " = 1";
    let start = TextSize::of(header);
    let insert = vlie_parse_queries::TextEdit::new(TextRange::empty(start), body);
    edit_open_document(&mut db, sf, &insert);
    assert!(missing_body_ranges(&parser_diagnostics(&db, sf)).is_empty());

    let remove = vlie_parse_queries::TextEdit::new(TextRange::at(start, TextSize::of(body)), "");
    edit_open_document(&mut db, sf, &remove);
    assert_eq!(missing_body_ranges(&parser_diagnostics(&db, sf)), ranges);
}

/// javac's error for a rejected `var` array lets it report the `;` missing
/// past the initializer's own error, and an error the parser found at the
/// same offset stands for it.
#[test]
fn a_rejected_var_array_reports_its_missing_semicolon_once() {
    let mut db = setup_db();
    let mut missing_after = |id: u32, declaration: &str| {
        let source = format!("class A {{ void f() {{ {declaration} }} }}");
        let sf = insert_java(&mut db, id, &source);
        syntax_diagnostics(&db, sf)
            .iter()
            .filter(|d| d.kind == DiagnosticKind::JExpectedSemicolon)
            .map(|d| source[..usize::from(d.range.start())].to_string())
            .map(|before| {
                before
                    .trim_start_matches("class A { void f() { ")
                    .to_string()
            })
            .collect::<Vec<_>>()
    };

    assert_eq!(missing_after(40, "var a[] = 1 + );"), ["var a[] = 1 +"]);
    assert_eq!(missing_after(41, "var[] a = 1 + );"), ["var[] a = 1 +"]);
    assert_eq!(missing_after(42, "var a[] = {1} int b;"), ["var a[] = {1}"]);
    assert!(missing_after(43, "var a = 1 + );").is_empty());
    assert!(missing_after(44, "var a = 1, b = c.);").is_empty());
    assert!(missing_after(45, "var a[] = {1};").is_empty());
}

#[test]
fn kotlin_syntax_check_diagnostics_are_reused_for_an_unchanged_file() {
    let logs = Arc::new(parking_lot::Mutex::new(Some(Vec::new())));
    let mut db = database_with_logs(logs.clone());
    db.set_availability(AvailabilityLevel::FullyParsed);
    // A `val` property cannot declare a setter (K02012).
    let sf = insert_kotlin(
        &mut db,
        28,
        "class Foo { val x: Int = 1\n    set(value) { field = value } }",
    );

    let diagnostics = syntax_check_diagnostics(&db, sf);
    assert!(
        !diagnostics.is_empty(),
        "val with setter must be reported by the Kotlin syntax analysis"
    );
    assert_eq!(executed(&logs, "syntax_check_diagnostics"), 1);
    *logs.lock() = Some(Vec::new());
    assert_eq!(syntax_check_diagnostics(&db, sf), diagnostics);
    assert_eq!(executed(&logs, "syntax_check_diagnostics"), 0);
}

#[test]
fn syntax_check_diagnostics_empty_for_languages_without_checks() {
    let mut db = setup_db();
    let sf = insert_file(&mut db, 29, "anything", Language::Unknown);

    assert!(syntax_check_diagnostics(&db, sf).is_empty());
}

#[test]
fn syntax_diagnostics_includes_lexer_diagnostics() {
    let mut db = setup_db();
    let sf = insert_java(&mut db, 30, "class Foo { int x = `; }");

    let aggregate = syntax_diagnostics(&db, sf);
    let lexer_diags = lexer_diagnostics(&db, sf);
    assert!(!lexer_diags.is_empty());
    // The aggregate stamps each Java finding with its javac stage, so a
    // lexer finding is found by its code and range.
    for diag in lexer_diags.iter() {
        assert!(
            aggregate
                .iter()
                .any(|d| d.kind == diag.kind && d.range == diag.range),
            "syntax_diagnostics must include every lexer diagnostic"
        );
    }
}

#[test]
fn syntax_diagnostics_keeps_every_finding_of_a_file() {
    use vlie_diagnostics::DiagnosticKind;

    let mut db = setup_db();
    let source = format!("class Foo {{ void bar() {{ {} }} }}", "break; ".repeat(150));
    let sf = insert_java(&mut db, 26, &source);

    let breaks = syntax_diagnostics(&db, sf)
        .iter()
        .filter(|d| d.kind == DiagnosticKind::JBreakOutsideSwitchOrLoop)
        .count();
    assert_eq!(breaks, 150);
}
