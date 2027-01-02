// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_semantic_tokens::{SemanticToken, TokenType, modifier, semantic_tokens};
use vlie_ide_symbol_queries::document::SyntaxDocument;
use vlie_salsa::{AvailabilityLevel, TestDb};

const DEFINED: u32 = modifier::DECLARATION | modifier::DEFINITION;

fn file_tokens(language: Language, text: &str, level: AvailabilityLevel) -> Vec<SemanticToken> {
    let mut db = TestDb::at_availability(level);
    let (file, _) = db.add_file_lang(text, language);
    db.seal_workspace();
    semantic_tokens(db.db(), &SyntaxDocument::File(file), None)
}

fn token_at<'a>(
    text: &str,
    tokens: &'a [SemanticToken],
    snippet: &str,
    offset: usize,
) -> Option<&'a SemanticToken> {
    let start = text.find(snippet).unwrap() + offset;
    let start = TextSize::of(&text[..start]);
    tokens.iter().find(|token| token.range.start() == start)
}

fn named(text: &str, tokens: &[SemanticToken], name: &str) -> Vec<SemanticToken> {
    tokens
        .iter()
        .filter(|token| &text[token.range] == name)
        .copied()
        .collect()
}

#[test]
fn lexical_annotation_arguments_do_not_inherit_the_annotation_name_class() {
    for (language, text) in [
        (
            Language::Java,
            "@p.Mark(value = Unresolved) class Example {}",
        ),
        (
            Language::Kotlin,
            "@p.Mark(value = Unresolved) class Example",
        ),
    ] {
        let tokens = file_tokens(language, text, AvailabilityLevel::OpenFilesParsed);
        for (snippet, offset) in [("@p", 0), ("@p", 1), (".Mark", 1)] {
            let token = token_at(text, &tokens, snippet, offset).unwrap();
            assert_eq!(token.kind, TokenType::Decorator, "{language:?} {snippet}");
            assert_eq!(token.modifiers, 0);
        }
        assert!(named(text, &tokens, "value").is_empty(), "{language:?}");
        assert!(
            named(text, &tokens, "Unresolved").is_empty(),
            "{language:?}"
        );
    }
}

#[test]
fn kotlin_annotation_groups_and_type_annotations_keep_name_tokens() {
    let text = "@[First Second(value = Unknown)] class Example\nfun f(x: @p.Mark Int) {}";
    let tokens = file_tokens(Language::Kotlin, text, AvailabilityLevel::OpenFilesParsed);
    for name in ["First", "Second", "p", "Mark"] {
        let found = named(text, &tokens, name);
        assert_eq!(found.len(), 1, "{name}");
        assert_eq!(found[0].kind, TokenType::Decorator, "{name}");
    }
    assert!(named(text, &tokens, "Unknown").is_empty());
}

#[test]
fn java_lexical_labels_and_annotation_tokens_remain_distinct() {
    let text = "class A { @Mark void f() { outer: while (true) { if (false) continue outer; break outer; } } }";
    let tokens = file_tokens(Language::Java, text, AvailabilityLevel::OpenFilesParsed);
    let labels = named(text, &tokens, "outer");
    assert_eq!(labels.len(), 3);
    assert!(
        labels
            .iter()
            .all(|token| token.kind == TokenType::Label && token.modifiers == 0)
    );
    for name in ["@", "Mark"] {
        let found = named(text, &tokens, name);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].kind, TokenType::Decorator);
    }
}

#[test]
fn kotlin_label_at_signs_and_annotation_at_signs_keep_their_own_classes() {
    let text = "@Mark fun f() { outer@ while (true) { if (false) continue@outer; break@outer } }";
    let tokens = file_tokens(Language::Kotlin, text, AvailabilityLevel::OpenFilesParsed);
    let signs = named(text, &tokens, "@");
    assert_eq!(signs.len(), 4);
    assert_eq!(signs[0].kind, TokenType::Decorator);
    assert!(
        signs[1..]
            .iter()
            .all(|token| token.kind == TokenType::Label)
    );
    let labels = named(text, &tokens, "outer");
    assert_eq!(labels.len(), 3);
    assert!(labels.iter().all(|token| token.kind == TokenType::Label));
}

#[test]
fn primitive_java_operations_have_no_operator_semantic_tokens() {
    let text =
        "class A { int f(int n) { int copy = n + 2; copy++; copy <<= 1; return copy * n; } }";
    let tokens = file_tokens(Language::Java, text, AvailabilityLevel::FullSemantic);
    assert!(tokens.iter().all(|token| token.kind != TokenType::Operator));
    for name in ["+", "++", "<<=", "*"] {
        assert!(named(text, &tokens, name).is_empty());
    }
    let copy = named(text, &tokens, "copy");
    assert_eq!(copy.len(), 4);
    assert!(
        copy[1..=2]
            .iter()
            .all(|token| token.modifiers & modifier::MODIFICATION != 0)
    );
    assert_eq!(copy[3].kind, TokenType::Variable);
    assert_eq!(copy[3].modifiers & modifier::MODIFICATION, 0);
}

#[test]
fn deprecated_invoke_marks_implicit_parentheses_but_not_explicit_call_parentheses() {
    let text = "class Callable { @Deprecated(\"old\") operator fun invoke(x: Int) = x }\nfun run(c: Callable) { c(1); c.invoke(2) }";
    let tokens = file_tokens(Language::Kotlin, text, AvailabilityLevel::FullSemantic);
    for offset in [1, 3] {
        let op = token_at(text, &tokens, "c(1)", offset).unwrap();
        assert_eq!(op.kind, TokenType::Operator);
        assert_ne!(op.modifiers & modifier::DEPRECATED, 0);
    }
    let callee = token_at(text, &tokens, "c(1)", 0).unwrap();
    assert_eq!(callee.kind, TokenType::Parameter);
    assert_ne!(callee.modifiers & modifier::READONLY, 0);
    let explicit = token_at(text, &tokens, "c.invoke(2)", 2).unwrap();
    assert_eq!(explicit.kind, TokenType::Method);
    assert_ne!(explicit.modifiers & modifier::DEPRECATED, 0);
    assert!(token_at(text, &tokens, "c.invoke(2)", 8).is_none());
    assert!(token_at(text, &tokens, "c.invoke(2)", 10).is_none());
}

#[test]
fn a_range_on_an_index_close_keeps_the_operator_modifiers_from_both_calls() {
    let text = "class Cell { @Deprecated(\"old\") operator fun get(i: Int) = i; operator fun set(i: Int, v: Int) {} }\nfun f(cell: Cell) { cell[0] += 1 }";
    let mut db = TestDb::new();
    let (file, _) = db.add_kotlin(text);
    db.seal_workspace();
    let document = SyntaxDocument::File(file);
    let full = semantic_tokens(db.db(), &document, None);
    let open = token_at(text, &full, "cell[0]", 4).unwrap();
    let close = token_at(text, &full, "cell[0]", 6).unwrap();
    assert_eq!(open.kind, TokenType::Operator);
    assert_eq!(close.kind, TokenType::Operator);
    assert_eq!(open.modifiers, close.modifiers);
    assert_ne!(close.modifiers & modifier::DEPRECATED, 0);
    assert_eq!(
        semantic_tokens(db.db(), &document, Some(close.range)),
        [*close]
    );
    let after = TextRange::empty(close.range.end());
    assert!(semantic_tokens(db.db(), &document, Some(after)).is_empty());
}

#[test]
fn alias_references_keep_only_the_deprecation_of_the_aliased_type() {
    let text = "@Deprecated(\"old\") class Old\ntypealias Alias = Old\nfun choose(a: Alias): Alias = Alias()";
    let tokens = file_tokens(Language::Kotlin, text, AvailabilityLevel::FullSemantic);
    let aliases = named(text, &tokens, "Alias");
    assert_eq!(aliases.len(), 4);
    assert_eq!(aliases[0].kind, TokenType::Type);
    assert_eq!(aliases[0].modifiers & DEFINED, DEFINED);
    for alias in &aliases[1..] {
        assert_eq!(alias.kind, TokenType::Type);
        assert_ne!(alias.modifiers & modifier::DEPRECATED, 0);
        assert_eq!(
            alias.modifiers & (DEFINED | modifier::STATIC | modifier::DEFAULT_LIBRARY),
            0
        );
    }
}

#[test]
fn local_and_anonymous_source_classes_in_standard_packages_are_not_library_classes() {
    let text = "package java.custom; class Example { void f() { class Local { int count; } Local local = new Local(); local.count = 1; Object anon = new Object() { int member; int use() { return member; } }; } }";
    let tokens = file_tokens(Language::Java, text, AvailabilityLevel::FullSemantic);
    let local = token_at(text, &tokens, "Local local", 0).unwrap();
    assert_eq!(local.kind, TokenType::Class);
    assert_eq!(local.modifiers & modifier::DEFAULT_LIBRARY, 0);
    let constructor = token_at(text, &tokens, "new Local", 4).unwrap();
    assert_eq!(constructor.kind, TokenType::Class);
    assert_eq!(constructor.modifiers & modifier::DEFAULT_LIBRARY, 0);
    let field = token_at(text, &tokens, "local.count", 6).unwrap();
    assert_eq!(field.kind, TokenType::Property);
    assert_eq!(field.modifiers & modifier::DEFAULT_LIBRARY, 0);
    let anonymous_field = token_at(text, &tokens, "return member", 7).unwrap();
    assert_eq!(anonymous_field.kind, TokenType::Property);
    assert_eq!(anonymous_field.modifiers & modifier::DEFAULT_LIBRARY, 0);
}

#[test]
fn constructor_components_keep_property_tokens_instead_of_local_parameter_tokens() {
    let java = "record Sample(int component) { Sample { if (component < 0) throw new IllegalArgumentException(); } }";
    let tokens = file_tokens(Language::Java, java, AvailabilityLevel::FullSemantic);
    let record = token_at(java, &tokens, "component)", 0).unwrap();
    assert_eq!(record.kind, TokenType::Property);
    assert_eq!(
        record.modifiers & (DEFINED | modifier::READONLY),
        DEFINED | modifier::READONLY
    );

    let kotlin =
        "class Sample(val fixed: Int, var changed: Int, plain: Int) { val initial = plain }";
    let tokens = file_tokens(Language::Kotlin, kotlin, AvailabilityLevel::FullSemantic);
    for (snippet, kind, expected) in [
        ("fixed:", TokenType::Property, DEFINED | modifier::READONLY),
        ("changed:", TokenType::Property, DEFINED | modifier::MUTABLE),
        ("plain:", TokenType::Parameter, DEFINED | modifier::READONLY),
    ] {
        let token = token_at(kotlin, &tokens, snippet, 0).unwrap();
        assert_eq!(token.kind, kind, "{snippet}");
        assert_eq!(
            token.modifiers & (DEFINED | modifier::READONLY | modifier::MUTABLE),
            expected,
            "{snippet}"
        );
    }
    let local = "fun f() { class Local(val fixed: Int, var changed: Int, plain: Int) { val initial = plain }; val value = Local(1, 2, 3); value.changed = value.fixed }";
    for level in [
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ] {
        let tokens = file_tokens(Language::Kotlin, local, level);
        for (snippet, kind, expected) in [
            ("fixed:", TokenType::Property, DEFINED | modifier::READONLY),
            ("changed:", TokenType::Property, DEFINED | modifier::MUTABLE),
            ("plain:", TokenType::Parameter, DEFINED | modifier::READONLY),
        ] {
            let token = token_at(local, &tokens, snippet, 0).unwrap();
            assert_eq!(token.kind, kind, "{level:?}: {snippet}");
            assert_eq!(
                token.modifiers & (DEFINED | modifier::READONLY | modifier::MUTABLE),
                expected
            );
        }
    }
}

#[test]
fn interface_properties_with_accessor_bodies_and_delegated_properties_are_definitions() {
    let text = "interface Example { val abstractProperty: Int; val computed: Int get() = 0 }\nclass Holder { val delegated by lazy { 1 }; var stored = 2 }";
    let tokens = file_tokens(Language::Kotlin, text, AvailabilityLevel::FullyParsed);
    for (name, definition) in [
        ("abstractProperty", false),
        ("computed", true),
        ("delegated", true),
        ("stored", true),
    ] {
        let token = named(text, &tokens, name)[0];
        assert_eq!(token.kind, TokenType::Property);
        assert_ne!(token.modifiers & modifier::DECLARATION, 0);
        assert_eq!(
            token.modifiers & modifier::DEFINITION != 0,
            definition,
            "{name}"
        );
    }
}

#[test]
fn java_block_comments_and_documentation_comments_have_distinct_modifiers() {
    let text = "// line\n/* block */\n/** doc */\nclass Sample { boolean b = false; Object value = null; long number = 1L; double d = 2.0; }";
    let tokens = file_tokens(Language::Java, text, AvailabilityLevel::OpenFilesParsed);
    for (name, expected) in [
        ("// line", 0),
        ("/* block */", 0),
        ("/** doc */", modifier::DOCUMENTATION),
    ] {
        let token = named(text, &tokens, name)[0];
        assert_eq!(token.kind, TokenType::Comment);
        assert_eq!(token.modifiers, expected);
    }
    for name in ["false", "null"] {
        assert_eq!(named(text, &tokens, name)[0].kind, TokenType::Keyword);
    }
    for name in ["1L", "2.0"] {
        assert_eq!(named(text, &tokens, name)[0].kind, TokenType::Number);
    }
}

#[test]
fn a_local_class_does_not_shadow_a_type_parameter_in_its_own_header() {
    let java = "class Base<T> {} class Example { void f() { class Local {} class Generic<Local> extends Base<Local> {} } }";
    let tokens = file_tokens(Language::Java, java, AvailabilityLevel::FullSemantic);
    let parameter = token_at(java, &tokens, "Generic<Local>", 8).unwrap();
    assert_eq!(parameter.kind, TokenType::TypeParameter);
    let bound = token_at(java, &tokens, "Base<Local>", 5).unwrap();
    assert_eq!(bound.kind, TokenType::TypeParameter);
}

#[test]
fn a_kotlin_local_class_type_and_its_property_have_resolved_tokens() {
    let text = "fun f() { class Local(val item: Int); val local: Local = Local(1); local.item }";
    let tokens = file_tokens(Language::Kotlin, text, AvailabilityLevel::FullSemantic);
    let reference = token_at(text, &tokens, "Local = Local", 0).unwrap();
    let constructor = token_at(text, &tokens, "Local(1)", 0).unwrap();
    for token in [reference, constructor] {
        assert_eq!(token.kind, TokenType::Class);
        assert_eq!(token.modifiers & modifier::DEFAULT_LIBRARY, 0);
    }
    let property = token_at(text, &tokens, "local.item", 6).unwrap();
    assert_eq!(property.kind, TokenType::Property);
    assert_ne!(property.modifiers & modifier::READONLY, 0);
    assert_eq!(property.modifiers & modifier::DEFAULT_LIBRARY, 0);
}
