// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `readonly` modifier of locals and parameters (REQ-9943), over the
//! public semantic token service.

use std::sync::Arc;

use parking_lot::Mutex;
use rowan::{TextRange, TextSize};
use vlie_ide_semantic_tokens::{SemanticToken, TokenType, semantic_tokens};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::SourceFile;
use vlie_test_mocks::TestDb;

fn tokens(db: &TestDb, file: SourceFile, within: Option<TextRange>) -> Vec<SemanticToken> {
    semantic_tokens(db.db(), &SyntaxDocument::File(file), within)
}

/// `text` with every parameter and variable token written as `«name|flags»`:
/// `p` or `v`, then `d` for a declaration, `r` for read-only and `m` for a
/// write.
fn marked(text: &str, tokens: &[SemanticToken]) -> String {
    let mut out = String::new();
    let mut end = 0;
    for token in tokens {
        let kind = match token.kind {
            TokenType::Parameter => 'p',
            TokenType::Variable => 'v',
            _ => continue,
        };
        let range = usize::from(token.range.start())..usize::from(token.range.end());
        let mut flags = String::from(kind);
        for (bit, flag) in [(1 << 0, 'd'), (1 << 2, 'r'), (1 << 7, 'm')] {
            if token.modifiers & bit != 0 {
                flags.push(flag);
            }
        }
        out.push_str(&text[end..range.start]);
        out.push_str(&format!("«{}|{flags}»", &text[range.clone()]));
        end = range.end;
    }
    out.push_str(&text[end..]);
    out
}

/// Asserts that the marked text of `expected`, with its marks taken off,
/// gets exactly those marks.
fn check(language: vlie_core::Language, expected: &str) {
    let mut text = String::new();
    let mut rest = expected;
    while let Some((before, mark)) = rest.split_once('«') {
        let (name, after) = mark.split_once('|').expect("a mark names its token");
        let (_, after) = after.split_once('»').expect("a mark ends");
        text.push_str(before);
        text.push_str(name);
        rest = after;
    }
    text.push_str(rest);
    let mut db = TestDb::new();
    let file = db.add_file_lang(&text, language).0;
    db.seal_workspace();
    assert_eq!(marked(&text, &tokens(&db, file, None)), expected);
}

#[test]
fn every_java_local_form_is_marked_at_its_declaration_and_uses() {
    check(
        vlie_core::Language::Java,
        r#"class A {
  interface F { void on(int «x|pdr»); }
  void use(Object «any|pdr») {}
  void forms(int[] «xs|pdr», Object «o|pdr») throws Exception {
    for (int «each|vd» : «xs|pr») «each|vm» = 0;
    for (int «same|vdr» : «xs|pr») use(«same|vr»);
    for (int «i|vd» = 0; «i|v» < 1; «i|vm»++) {}
    try {} catch (RuntimeException «bad|vd») { «bad|vm» = null; }
    try {} catch (RuntimeException «good|vdr») { use(«good|vr»); }
    try {} catch (final RuntimeException «fixed|vdr») { «fixed|vrm» = null; }
    try {} catch (IllegalStateException | ArithmeticException «either|vdr») { use(«either|vr»); }
    try (AutoCloseable «held|vdr» = null) { use(«held|vr»); }
    try (AutoCloseable «unused|vdr» = null) {}
    if («o|pr» instanceof String «s|vd») «s|vm» = "";
    if («o|pr» instanceof Integer «t|vdr») use(«t|vr»);
    F «first|vdr» = «p|pd» -> «p|pm» = 1;
    F «second|vdr» = «q|pdr» -> use(«q|pr»);
    F «third|vdr» = (int «r|pdr») -> use(«r|pr»);
    final int «done|vdr» = 1; use(«done|vr»);
  }
}
"#,
    );
}

#[test]
fn a_captured_java_local_is_judged_by_every_body_that_writes_it() {
    check(
        vlie_core::Language::Java,
        r#"class A {
  void use(Object «any|pdr») {}
  void run() {
    int «seen|vdr» = 0; new Object() { void m() { use(«seen|vr»); } };
    int «anon|vd» = 0; new Object() { void m() { «anon|vm» = 1; } };
    int «named|vd» = 0;
    Runnable «r|vdr» = () -> use(«named|v»);
    class C { void m() { «named|vm» = 1; use(«named|v»); } }
  }
}
"#,
    );
}

#[test]
fn kotlin_val_and_var_uses_keep_their_modifiers() {
    check(
        vlie_core::Language::Kotlin,
        r#"fun consume(«block|pdr»: (Pair<Int, Int>) -> Unit) {}

fun run() {
    val «a|vdr» = 1
    var «b|vd» = «a|vr»
    «b|vm» = «a|vr»
    println(«b|v»)
    consume { («c|vdr», «d|vdr») -> println(«c|vr» + «d|vr») }
}
"#,
    );
}

/// How often the finality query has run since the log was last taken.
fn finality_queries(logs: &Mutex<Option<Vec<String>>>) -> usize {
    let taken = logs.lock().replace(Vec::new()).unwrap_or_default();
    taken
        .iter()
        .filter(|event| event.contains("not_effectively_final_locals"))
        .count()
}

fn logged(text: &str) -> (TestDb, SourceFile, Arc<Mutex<Option<Vec<String>>>>) {
    let logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = TestDb::with_logs(Arc::clone(&logs));
    let file = db.add_java(text).0;
    db.seal_workspace();
    (db, file, logs)
}

fn range_of(text: &str, needle: &str) -> TextRange {
    let start = text.find(needle).expect("the needle is in the text");
    TextRange::at(TextSize::of(&text[..start]), TextSize::of(needle))
}

#[test]
fn a_range_judges_only_the_bodies_with_a_local_in_it() {
    let text = "class A {\n  int field;\n  void one() { int x = 1; }\n  \
                void two() { int y = 1; }\n}\n";
    let (db, file, logs) = logged(text);

    let none = tokens(&db, file, Some(range_of(text, "int field;")));
    assert_eq!(finality_queries(&logs), 0);
    assert_eq!(marked(text, &none), text);

    let second = tokens(&db, file, Some(range_of(text, "int y = 1;")));
    assert_eq!(finality_queries(&logs), 1);
    assert_eq!(marked(text, &second), text.replace("y =", "«y|vdr» ="));
}

#[test]
fn an_edit_that_adds_a_write_drops_readonly() {
    let before = "class A { void m() { int n = 1; n++; } void k() { int q = 1; } }";
    let after = "class A { void m() { int n = 1; n++; } void k() { int q = 1; q = 2; } }";
    let (mut db, file, logs) = logged(before);
    let first = tokens(&db, file, None);
    assert!(marked(before, &first).contains("int «q|vdr» = 1;"));
    finality_queries(&logs);

    db.set_file_text(file, after);
    let second = tokens(&db, file, None);
    assert!(
        marked(after, &second).contains("int «q|vd» = 1; «q|vm» = 2;"),
        "{}",
        marked(after, &second)
    );
    assert!(finality_queries(&logs) >= 1);
}
