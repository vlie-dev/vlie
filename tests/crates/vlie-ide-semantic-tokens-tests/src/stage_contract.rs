// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_semantic_tokens::{SemanticToken, TokenType, modifier, semantic_tokens};
use vlie_ide_symbol_queries::{archive::LibraryDocument, document::SyntaxDocument};
use vlie_salsa::{AvailabilityLevel, CallCancellation, Cancelled, TestDb};

fn tokens_of<'a>(source: &str, tokens: &'a [SemanticToken], name: &str) -> Vec<&'a SemanticToken> {
    tokens
        .iter()
        .filter(|token| &source[token.range] == name)
        .collect()
}

#[test]
fn lexical_type_parameter_references_are_single_segment_and_scoped_to_the_owner() {
    for (language, source) in [
        (
            Language::Java,
            "class Owner<T> { T field; p.T other; <U> U method(U input) { return input; } } class Stranger { T missing; U absent; }",
        ),
        (
            Language::Kotlin,
            "class Owner<T>(val field: T, val other: p.T) { fun <U> method(input: U): U = input }\nclass Stranger(val missing: T, val absent: U)",
        ),
    ] {
        let mut db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        let t = tokens_of(source, &tokens, "T");
        assert_eq!(t.len(), 2, "{language:?}: {tokens:?}");
        assert_eq!(t[0].kind, TokenType::TypeParameter);
        assert_eq!(t[0].modifiers, modifier::DECLARATION | modifier::DEFINITION);
        assert_eq!(t[1].kind, TokenType::TypeParameter);
        assert_eq!(t[1].modifiers, 0);
        let u = tokens_of(source, &tokens, "U");
        assert_eq!(u.len(), 3, "{language:?}: {tokens:?}");
        assert!(u.iter().all(|token| token.kind == TokenType::TypeParameter));
        assert_eq!(u[0].modifiers, modifier::DECLARATION | modifier::DEFINITION);
        assert!(u[1..].iter().all(|token| token.modifiers == 0));
    }
}

#[test]
fn contextual_modifiers_become_local_names_outside_modifier_lists() {
    let source = "data class Sample(val data: Int)\nsuspend fun f() { val suspend = 1; val inline = suspend; val data = inline }";
    let mut db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let document = SyntaxDocument::File(file);
    let lexical = semantic_tokens(db.db(), &document, None);
    for name in ["data", "suspend"] {
        let found = tokens_of(source, &lexical, name);
        assert_eq!(found[0].kind, TokenType::Keyword);
        assert_eq!(found[0].modifiers, 0);
        assert!(
            found[1..]
                .iter()
                .all(|token| token.kind != TokenType::Keyword)
        );
    }
    db.set_availability(AvailabilityLevel::FullSemantic);
    let resolved = semantic_tokens(db.db(), &document, None);
    let suspension = tokens_of(source, &resolved, "suspend");
    assert_eq!(suspension.len(), 3);
    assert_eq!(suspension[0].kind, TokenType::Keyword);
    assert!(suspension[1..].iter().all(
        |token| token.kind == TokenType::Variable && token.modifiers & modifier::READONLY != 0
    ));
    let inline = tokens_of(source, &resolved, "inline");
    assert_eq!(inline.len(), 2);
    assert!(inline.iter().all(|token| token.kind == TokenType::Variable));
    let f = tokens_of(source, &resolved, "f");
    assert_eq!(f[0].kind, TokenType::Function);
    assert_ne!(f[0].modifiers & modifier::ASYNC, 0);
}

#[test]
fn library_documents_stop_at_the_outline_even_at_full_semantics() {
    for (language, source) in [
        (
            Language::Java,
            "class Box { int value; int f() { return value; } }",
        ),
        (
            Language::Kotlin,
            "class Box { val value = 1; fun f(): Int = value }",
        ),
    ] {
        let mut db = TestDb::at_availability(AvailabilityLevel::OpenFilesParsed);
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let library = SyntaxDocument::Library(
            LibraryDocument {
                archive: "abc".into(),
                binary_name: "Box".into(),
                text: source.into(),
                language,
                from_source: true,
            }
            .into(),
        );
        let parsed = semantic_tokens(db.db(), &library, None);
        assert!(tokens_of(source, &parsed, "Box").is_empty());
        db.set_availability(AvailabilityLevel::FullyParsed);
        let outlined = semantic_tokens(db.db(), &library, None);
        assert_eq!(
            tokens_of(source, &outlined, "Box")[0].kind,
            TokenType::Class
        );
        assert_eq!(tokens_of(source, &outlined, "value").len(), 1);
        assert_eq!(
            tokens_of(source, &outlined, "value")[0].kind,
            TokenType::Property
        );
        db.set_availability(AvailabilityLevel::FullSemantic);
        assert_eq!(semantic_tokens(db.db(), &library, None), outlined);
        let workspace = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        let value = tokens_of(source, &workspace, "value");
        assert_eq!(value.len(), 2);
        assert_eq!(value[1].kind, TokenType::Property);
        assert_eq!(value[1].modifiers & modifier::DECLARATION, 0);
    }
}

#[test]
fn resolving_and_removing_a_source_class_updates_uses_without_reclassifying_unresolved_values() {
    for (language, source, absent, present) in [
        (
            Language::Java,
            "class Use { Api api; Missing missing; }",
            "class Other {}",
            "class Api {}",
        ),
        (
            Language::Kotlin,
            "class Use(val api: Api, val missing: Missing)",
            "class Other",
            "class Api",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        let declaration = db.add_file_lang(absent, language).0;
        db.seal_workspace();
        let document = SyntaxDocument::File(file);
        for (text, resolved) in [(absent, false), (present, true), (absent, false)] {
            db.set_file_text(declaration, text);
            let tokens = semantic_tokens(db.db(), &document, None);
            let api = tokens_of(source, &tokens, "Api");
            if resolved {
                assert_eq!(api.len(), 1);
                assert_eq!(api[0].kind, TokenType::Class);
                assert_eq!(api[0].modifiers, 0);
            } else {
                assert!(api.is_empty(), "{api:?}");
            }
            assert!(tokens_of(source, &tokens, "Missing").is_empty());
            assert_eq!(
                tokens_of(source, &tokens, "api")[0].kind,
                TokenType::Property
            );
        }
    }
}

#[test]
fn short_template_entries_split_at_the_dollar_without_splitting_unicode_names() {
    let source = "fun f(café: Int): String = \"$café\"";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let document = SyntaxDocument::File(file);
    let full = semantic_tokens(db.db(), &document, None);
    let dollar = source.find('$').unwrap();
    let name = dollar + 1;
    let size = |offset: usize| TextSize::from(offset as u32);
    let dollar_range = TextRange::at(size(dollar), TextSize::from(1));
    let dollar = semantic_tokens(db.db(), &document, Some(dollar_range));
    assert_eq!(dollar.len(), 1);
    assert_eq!(dollar[0].kind, TokenType::String);
    assert_eq!(dollar[0].range, dollar_range);
    let name_range = TextRange::at(size(name), TextSize::of("café"));
    for offset in name..name + "café".len() {
        let part = TextRange::at(size(offset), TextSize::from(1));
        let found = semantic_tokens(db.db(), &document, Some(part));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].range, name_range);
        assert_eq!(found[0].kind, TokenType::Parameter);
        assert_ne!(found[0].modifiers & modifier::READONLY, 0);
        assert!(full.contains(&found[0]));
    }
    assert!(semantic_tokens(db.db(), &document, Some(TextRange::empty(size(name)))).is_empty());
}

#[test]
fn semantic_token_requests_observe_call_cancellation_at_each_available_stage() {
    for availability in [
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ] {
        let mut db = TestDb::at_availability(availability);
        let file = db.add_java("class A { int n; void f() { n = 1; } }").0;
        db.seal_workspace();
        let document = SyntaxDocument::File(file);
        let call = CallCancellation::default();
        call.attach(db.db());
        call.cancel();
        assert!(
            Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                semantic_tokens(db.db(), &document, None)
            }))
            .is_err(),
            "{availability:?}"
        );
        call.finish();
    }
}
#[test]
fn local_java_records_classify_synthesized_accessors_and_written_methods() {
    let source = "class A { void f() { record Point(int x) { int twice() { return x * 2; } } Point point = new Point(2); int n = point.x(); int m = point.twice(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    for (snippet, name, kind) in [
        ("Point point", "Point", TokenType::Class),
        ("Point(2)", "Point", TokenType::Class),
        ("point.x()", "x", TokenType::Method),
        ("point.twice()", "twice", TokenType::Method),
    ] {
        let start = source.find(snippet).unwrap() + snippet.find(name).unwrap();
        let token = tokens
            .iter()
            .find(|token| token.range.start() == TextSize::of(&source[..start]))
            .unwrap();
        assert_eq!(&source[token.range], name);
        assert_eq!(token.kind, kind);
        assert_eq!(
            token.modifiers & (modifier::DEFAULT_LIBRARY | modifier::DECLARATION),
            0
        );
    }
}

#[test]
fn overloaded_kotlin_members_classify_contains_comparison_range_and_unary_operators() {
    let source = "class Value {\n@Deprecated(\"\") operator fun contains(other: Value): Boolean = true\noperator fun compareTo(other: Value): Int = 0\noperator fun unaryMinus(): Value = this\noperator fun rangeTo(other: Value): Value = this\noperator fun rangeUntil(other: Value): Value = this\ninfix fun merge(other: Value): Value = this\n}\nfun run(a: Value, b: Value) { val contained = a in b; val absent = a !in b; val less = a < b; val negative = -a; val range = a .. b; val until = a ..< b; val merged = a merge b }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    for (snippet, operator, deprecated) in [
        ("a in b", "in", true),
        ("a !in b", "in", true),
        ("a < b", "<", false),
        ("-a", "-", false),
        ("a .. b", "..", false),
        ("a ..< b", "..<", false),
    ] {
        let start = source.find(snippet).unwrap() + snippet.find(operator).unwrap();
        let token = tokens
            .iter()
            .find(|token| token.range.start() == TextSize::of(&source[..start]))
            .unwrap_or_else(|| panic!("no operator token for {snippet}/{operator}: {tokens:?}"));
        assert_eq!(&source[token.range], operator);
        assert_eq!(token.kind, TokenType::Operator);
        assert_eq!(token.modifiers & modifier::DEPRECATED != 0, deprecated);
        assert_eq!(token.modifiers & modifier::DECLARATION, 0);
    }
    // The parser represents !in as two tokens. Only in calls contains.
    let bang = source.find("!in").unwrap();
    assert!(
        tokens
            .iter()
            .all(|token| token.range.start() != TextSize::of(&source[..bang]))
    );
    let merge = tokens_of(source, &tokens, "merge");
    assert_eq!(merge.len(), 2);
    assert_eq!(merge[1].kind, TokenType::Method);
}

#[test]
fn projected_java_accessors_and_kotlin_properties_keep_the_resolved_declarations_class() {
    let kotlin = "package p\nclass Holder(var count: Int, val fixed: Int)";
    let java = "package p; class Use { void f(Holder h) { h.setCount(2); int n = h.getCount(); int m = h.getFixed(); } }";
    let library = "package p; public class J { @Deprecated public int getSize() { return 0; } public void setSize(int size) {} }";
    let client = "package p\nfun f(j: J) { val n = j.size; j.size = 2; j.size += 3 }";
    let mut db = TestDb::new();
    db.add_kotlin(kotlin);
    db.add_java(library);
    let java_file = db.add_java(java).0;
    let kotlin_file = db.add_kotlin(client).0;
    db.seal_workspace();
    let java_tokens = semantic_tokens(db.db(), &SyntaxDocument::File(java_file), None);
    for (name, bit) in [
        ("getCount", modifier::MUTABLE),
        ("setCount", modifier::MUTABLE),
        ("getFixed", modifier::READONLY),
    ] {
        let found = tokens_of(java, &java_tokens, name);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, TokenType::Property);
        assert_ne!(found[0].modifiers & bit, 0);
        assert_eq!(found[0].modifiers & modifier::DECLARATION, 0);
    }
    let kotlin_tokens = semantic_tokens(db.db(), &SyntaxDocument::File(kotlin_file), None);
    let size = tokens_of(client, &kotlin_tokens, "size");
    assert_eq!(size.len(), 3);
    assert!(size.iter().all(|token| token.kind == TokenType::Method));
    assert_ne!(size[0].modifiers & modifier::DEPRECATED, 0);
    assert_eq!(size[1].modifiers & modifier::DEPRECATED, 0);
    assert_ne!(size[1].modifiers & modifier::MODIFICATION, 0);
    assert_eq!(size[2].modifiers & modifier::DEPRECATED, 0);
    assert_ne!(size[2].modifiers & modifier::MODIFICATION, 0);
}

#[test]
fn a_kotlin_local_type_parameter_shadows_an_outer_local_class_in_its_header_and_body() {
    let source = "fun outer() { class T; class Local<T>(val value: T) { fun <U> get(u: U): T = value }; val outside: T? = null }";
    let mut db = TestDb::new();
    let file = db.add_kotlin(source).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    for (snippet, name, kind) in [
        ("<T>", "T", TokenType::TypeParameter),
        ("value: T", "T", TokenType::TypeParameter),
        ("): T =", "T", TokenType::TypeParameter),
        ("<U>", "U", TokenType::TypeParameter),
        ("u: U", "U", TokenType::TypeParameter),
        ("outside: T", "T", TokenType::Class),
    ] {
        let start = source.find(snippet).unwrap() + snippet.find(name).unwrap();
        let token = tokens
            .iter()
            .find(|token| token.range.start() == TextSize::of(&source[..start]))
            .unwrap();
        assert_eq!(&source[token.range], name);
        assert_eq!(token.kind, kind, "{snippet}: {token:?}");
    }
}

#[test]
fn unresolved_operator_punctuation_keeps_its_lexical_class_after_resolution_changes() {
    let source = |declaration: &str| {
        format!(
            "class Box {{ {declaration} }}\nfun f(b: Box, u: Missing) {{ b + b; u + b; b * b; b[1]; b(1); }}"
        )
    };
    let resolved = source("operator fun plus(other: Box): Box = this");
    let mut db = TestDb::new();
    let file = db.add_kotlin(&resolved).0;
    db.seal_workspace();
    for (text, expected) in [(resolved, vec!["+"]), (source(""), Vec::new())] {
        db.set_file_text(file, &text);
        let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
        let operators = tokens
            .iter()
            .filter(|token| token.kind == TokenType::Operator)
            .map(|token| &text[token.range])
            .collect::<Vec<_>>();
        assert_eq!(operators, expected, "{tokens:?}");
    }
}

#[test]
fn recovered_crlf_and_cr_sources_keep_whole_unicode_comment_tokens_for_out_of_bounds_ranges() {
    for (language, source) in [
        (
            Language::Java,
            "class A {\r\nvoid f() { /* é😀 */ int n = 1;\r\n",
        ),
        (Language::Kotlin, "fun f() {\r/* é😀 */ val n = 1\r\n"),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let document = SyntaxDocument::File(file);
        let full = semantic_tokens(db.db(), &document, None);
        assert!(
            full.windows(2)
                .all(|pair| pair[0].range.end() <= pair[1].range.start())
        );
        assert!(
            full.iter()
                .all(|token| source.is_char_boundary(token.range.start().into())
                    && source.is_char_boundary(token.range.end().into()))
        );
        let start = TextSize::from((source.find('😀').unwrap() + 1) as u32);
        let end = TextSize::of(source) + TextSize::from(20);
        let selected = semantic_tokens(db.db(), &document, Some(TextRange::new(start, end)));
        assert_eq!(
            selected,
            full.iter()
                .filter(|token| token.range.end() > start)
                .copied()
                .collect::<Vec<_>>()
        );
        assert_eq!(selected[0].kind, TokenType::Comment);
        assert_eq!(&source[selected[0].range], "/* é😀 */");
        assert!(
            semantic_tokens(
                db.db(),
                &document,
                Some(TextRange::at(end, TextSize::from(1)))
            )
            .is_empty()
        );
    }
}
#[test]
fn local_java_enum_constants_and_deprecated_class_members_keep_their_declared_class() {
    let source = "class A { void f() { enum Shade { RED, BLUE } Shade shade = Shade.RED; @Deprecated class Old { Old(int number) {} @Deprecated void gone() {} } Old old = new Old(1); old.gone(); } }";
    let mut db = TestDb::new();
    let file = db.add_java(source).0;
    db.seal_workspace();
    let tokens = semantic_tokens(db.db(), &SyntaxDocument::File(file), None);
    for (snippet, name, kind, expected) in [
        ("Shade shade", "Shade", TokenType::Enum, 0),
        ("Shade.RED", "Shade", TokenType::Enum, 0),
        (
            "Shade.RED",
            "RED",
            TokenType::EnumMember,
            modifier::READONLY | modifier::STATIC,
        ),
        ("Old old", "Old", TokenType::Class, modifier::DEPRECATED),
        ("Old(1)", "Old", TokenType::Class, modifier::DEPRECATED),
        (
            "old.gone()",
            "gone",
            TokenType::Method,
            modifier::DEPRECATED,
        ),
    ] {
        let start = source.find(snippet).unwrap() + snippet.find(name).unwrap();
        let token = tokens
            .iter()
            .find(|token| token.range.start() == TextSize::of(&source[..start]))
            .unwrap_or_else(|| panic!("no token for {snippet}/{name}: {tokens:?}"));
        assert_eq!(&source[token.range], name);
        assert_eq!(token.kind, kind, "{snippet}: {token:?}");
        assert_eq!(token.modifiers, expected, "{snippet}: {token:?}");
    }
}
