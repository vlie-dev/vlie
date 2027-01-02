// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_semantic_tokens::{TokenType, modifier, semantic_tokens};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{AvailabilityLevel, TestDb};

#[test]
fn each_stage_keeps_token_ranges_sorted_and_on_character_boundaries() {
    for (language, text) in [
        (
            Language::Java,
            "package p; /** hi */ class Café<T> { int n = 12; String s = \"é\"; char c = 'x'; }",
        ),
        (
            Language::Kotlin,
            "package p\n/** hi */ class Café<T> { val n = 12; val s = \"é\"; val c = 'x' }",
        ),
    ] {
        let mut db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
        let file = db.add_file_lang(text, language).0;
        db.seal_workspace();
        let document = SyntaxDocument::File(file);
        for availability in [
            AvailabilityLevel::OpenFilesParsed,
            AvailabilityLevel::FullyParsed,
            AvailabilityLevel::FullSemantic,
        ] {
            db.set_availability(availability);
            let tokens = semantic_tokens(db.db(), &document, None);
            assert!(
                tokens
                    .windows(2)
                    .all(|pair| pair[0].range.end() <= pair[1].range.start())
            );
            assert!(tokens.iter().all(|token| !token.range.is_empty()
                && text.is_char_boundary(token.range.start().into())
                && text.is_char_boundary(token.range.end().into())));
            for (snippet, kind) in [
                ("12", TokenType::Number),
                ("\"é\"", TokenType::String),
                ("'x'", TokenType::String),
                ("/** hi */", TokenType::Comment),
                ("T", TokenType::TypeParameter),
            ] {
                // Kotlin string literals can be split into several string tokens.
                let offset = TextSize::of(&text[..text.find(snippet).unwrap()]);
                assert!(
                    tokens
                        .iter()
                        .any(|token| token.range.contains(offset) && token.kind == kind),
                    "{language:?} {availability:?} {snippet}"
                );
            }
            for token in &tokens {
                let range = TextRange::at(token.range.start(), TextSize::from(1));
                let selected = semantic_tokens(db.db(), &document, Some(range));
                assert_eq!(selected, [*token]);
            }
        }
    }
}

#[test]
fn both_index_brackets_receive_the_resolved_operator_class() {
    let text = "class Box { operator fun get(i: Int) = i; operator fun set(i: Int, v: Int) {} }\nfun f(b: Box) { b[1] = 2; val n = b[2] }";
    let (mut db, file) = TestDb::single_kotlin(text);
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    let brackets = tokens
        .iter()
        .filter(|token| matches!(&text[token.range], "[" | "]"))
        .collect::<Vec<_>>();
    assert_eq!(brackets.len(), 4);
    assert!(
        brackets
            .iter()
            .all(|token| token.kind == TokenType::Operator)
    );
    assert_eq!(brackets[0].modifiers, brackets[1].modifiers);
    assert_eq!(brackets[2].modifiers, brackets[3].modifiers);
}

#[test]
fn changing_a_kotlin_local_from_val_to_var_reclassifies_its_uses() {
    let text = "fun f() { val local = 1; println(local) }";
    let (mut db, file) = TestDb::single_kotlin(text);
    db.seal_workspace();
    let document = SyntaxDocument::File(file);
    let tokens_for = |db: &TestDb, text: &str| {
        semantic_tokens(db.db(), &document, None)
            .into_iter()
            .filter(|token| &text[token.range] == "local")
            .collect::<Vec<_>>()
    };
    let before = tokens_for(&db, text);
    assert_eq!(before.len(), 2);
    assert!(
        before
            .iter()
            .all(|token| token.modifiers & modifier::READONLY != 0)
    );
    let edited = text.replace("val", "var");
    db.set_file_text(file, &edited);
    let after = tokens_for(&db, &edited);
    assert_eq!(after.len(), 2);
    assert!(after.iter().all(|token| token.kind == TokenType::Variable
        && token.modifiers & modifier::MUTABLE != 0
        && token.modifiers & modifier::READONLY == 0));
}
