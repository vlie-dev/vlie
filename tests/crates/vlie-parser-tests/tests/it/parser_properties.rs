// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Property tests for the Java and Kotlin parsers (REQ-9441): on any input,
//! a parse ends without panicking, and its tree holds exactly the input text,
//! so recovery never drops or invents source and reports text it gives up on.
//! After any edit, an incremental reparse either declines or equals a full
//! parse of the edited text.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
use rowan::{GreenNode, TextRange};
use vlie_parse_queries::lexer::{LexOutput, java, kotlin};
use vlie_parse_queries::token_cache::TokenSnapshot;
use vlie_parse_queries::{
    AstNode, Diagnostic, Language, ParseMode, SyntaxNode, TextEdit, apply_edits,
    incremental_reparse, parse_java, parse_java_module, parse_kotlin,
};
use vlie_syntax_kind::SyntaxKind;

/// Fragments that steer generated input toward declarations, bodies and
/// unbalanced brackets, where recovery does most of its work.
const JAVA_FRAGMENTS: &[&str] = &[
    "class ",
    "interface ",
    "enum ",
    "record ",
    "@A ",
    "void ",
    "int ",
    "x",
    "(",
    ")",
    "{",
    "}",
    "<",
    ">",
    ";",
    ",",
    "=",
    "->",
    "::",
    "\"s\"",
    "'c'",
    "1",
    "/*",
    "*/",
    "//",
    "\n",
    " ",
    "switch ",
    "case ",
    "default",
    "return ",
    "new ",
    "import ",
    "package ",
    ".",
    "?",
    ":",
    "@interface ",
    "sealed ",
    "non-sealed ",
    "permits A ",
    "extends ",
    "implements ",
    "throws ",
    "public ",
    "static ",
    "final ",
    "module ",
    "this",
    "super",
    "[",
    "]",
    "...",
    "&",
    "|",
    "+",
    "++",
    "+=",
    "(int) ",
    "if ",
    "else ",
    "for ",
    "while ",
    "do ",
    "try ",
    "catch ",
    "finally ",
    "throw ",
    "assert ",
    "yield ",
    "synchronized ",
    "instanceof ",
    "when ",
    "class A { ",
    "void f() { ",
    "int y = ",
    // Remaining Java keywords (0x0400..=0x04FF)
    "abstract ",
    "boolean ",
    "break ",
    "byte ",
    "char ",
    "const ",
    "continue ",
    "double ",
    "float ",
    "goto ",
    "long ",
    "native ",
    "private ",
    "protected ",
    "short ",
    "strictfp ",
    "transient ",
    "volatile ",
    // Remaining Java operators (0x0300..=0x03FF)
    "-",
    "*",
    "/",
    "%",
    "^",
    "~",
    "!",
    "--",
    "&&",
    "||",
    "==",
    "!=",
    "<=",
    ">=",
    "<<",
    ">>",
    ">>>",
    "-=",
    "*=",
    "/=",
    "%=",
    "&=",
    "|=",
    "^=",
    "<<=",
    ">>=",
    ">>>=",
];

const MODULE_FRAGMENTS: &[&str] = &[
    "module ",
    "open ",
    "requires ",
    "transitive ",
    "static ",
    "exports ",
    "opens ",
    "uses ",
    "provides ",
    "to ",
    "with ",
    "import ",
    "class ",
    "@A ",
    "a",
    ".",
    ",",
    ";",
    "{",
    "}",
    "(",
    ")",
    "*",
    "1",
    "/*",
    "\n",
    " ",
];

const KOTLIN_FRAGMENTS: &[&str] = &[
    "fun ",
    "class ",
    "object ",
    "val ",
    "var ",
    "x",
    "(",
    ")",
    "{",
    "}",
    "<",
    ">",
    ";",
    ",",
    "=",
    "->",
    "::",
    "\"s$x\"",
    "'c'",
    "1",
    "/*",
    "*/",
    "//",
    "\n",
    " ",
    "when ",
    "if ",
    "else ",
    "return ",
    "import ",
    "package ",
    ".",
    "?",
    ":",
    "@A ",
    "const val ",
    "get() ",
    "set(v) ",
    "fun f() { ",
    "fun g() = ",
    "val p = ",
    "val q: Int = ",
    "by lazy { ",
    "init { ",
    "inline ",
    "[",
    "]",
    "+",
    "*",
    "is ",
    "!in ",
    "as ",
    "a@",
    "@",
    "&",
    "\"${",
    "typealias A = ",
    "where T : ",
    "for (i in ",
    "while (",
    "do ",
    "try { ",
    "catch (e: ",
    "throw ",
    "context(",
    "fun <T : ",
    "constructor(",
    "suspend ",
    "out ",
    // Remaining Kotlin hard keywords (0x0500..=0x05FF)
    "break ",
    "continue ",
    "false ",
    "interface ",
    "null ",
    "super ",
    "this ",
    "true ",
    "typeof ",
    "as? ",
    // Remaining Kotlin delimiters and operators (0x0200..=0x027F, 0x0300..=0x03FF)
    "#",
    ";;",
    "-",
    "/",
    "%",
    "|",
    "^",
    "~",
    "!",
    "++",
    "--",
    "&&",
    "||",
    "==",
    "!=",
    "<=",
    ">=",
    "+=",
    "-=",
    "*=",
    "/=",
    "%=",
    "=>",
    "!!",
    "?:",
    "===",
    "!==",
    "?.",
    "..",
    "..<",
    "...",
];

fn soup(fragments: &'static [&'static str]) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(fragments), 0..60).prop_map(|parts| parts.concat())
}

const UTF8_MIX_DELIMITERS: &[char] = &[
    '\0', '\t', '\n', '\r', ' ', '!', '"', '#', '$', '%', '&', '\'', '(', ')', '*', '+', ',', '-',
    '.', '/', '0', '1', ':', ';', '<', '=', '>', '?', '@', '[', '\\', ']', '^', '_', '`', '{', '|',
    '}', '~',
];

/// Arbitrary UTF-8 scalar values mixed with ASCII delimiters so both multi-byte
/// characters and punctuation-heavy recovery paths are exercised (`REQ-8930`).
fn mixed_utf8_input() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            2 => any::<char>(),
            3 => prop::sample::select(UTF8_MIX_DELIMITERS),
        ],
        0..160,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

/// Whether recovery left an `ERROR` node with nothing reported, by the parser
/// or by the lexer: text the parser gave up on and told no one about.
fn hides_an_error(root: &SyntaxNode, errors: &[Diagnostic], lexed: &LexOutput) -> bool {
    errors.is_empty()
        && lexed.diagnostics.is_empty()
        && root.descendants().any(|n| n.kind() == SyntaxKind::ERROR)
}

proptest! {
    #[test]
    fn java_parse_reports_every_error_node(input in soup(JAVA_FRAGMENTS)) {
        let parse = parse_java(&input, ParseMode::Full);
        let lexed = java::token_stream(&input);
        prop_assert!(!hides_an_error(parse.tree().syntax(), parse.errors(), &lexed));
    }

    #[test]
    fn java_module_parse_reports_every_error_node(input in soup(MODULE_FRAGMENTS)) {
        let parse = parse_java_module(&input);
        let lexed = java::token_stream(&input);
        prop_assert!(!hides_an_error(parse.tree().syntax(), parse.errors(), &lexed));
    }

    #[test]
    fn kotlin_parse_reports_every_error_node(input in soup(KOTLIN_FRAGMENTS)) {
        let parse = parse_kotlin(&input, ParseMode::Full);
        let lexed = kotlin::token_stream(&input);
        prop_assert!(!hides_an_error(parse.tree().syntax(), parse.errors(), &lexed));
    }

    #[test]
    fn java_parse_keeps_every_byte_of_any_ascii_input(input in mixed_utf8_input()) {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }

    #[test]
    fn java_parse_keeps_every_byte_of_token_soup(input in soup(JAVA_FRAGMENTS)) {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_java(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }

    #[test]
    fn java_module_parse_keeps_every_byte_of_token_soup(input in soup(MODULE_FRAGMENTS)) {
        let parse = parse_java_module(&input);
        prop_assert_eq!(parse.tree().syntax().text().to_string(), input);
    }

    #[test]
    fn kotlin_parse_keeps_every_byte_of_any_ascii_input(input in mixed_utf8_input()) {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_kotlin(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }

    #[test]
    fn kotlin_parse_keeps_every_byte_of_token_soup(input in soup(KOTLIN_FRAGMENTS)) {
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let parse = parse_kotlin(&input, mode);
            prop_assert_eq!(parse.tree().syntax().text().to_string(), input.clone());
        }
    }
}

/// The sources of the CST gold fixtures with a brace in them, so that edits
/// land inside real declarations and blocks.
fn seeds(directory: &str, extension: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/layers/cst")
        .join(directory);
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .expect("the CST fixture directory")
        .map(|entry| entry.expect("a CST fixture entry").path())
        .filter(|path| path.extension().is_some_and(|found| found == extension))
        .collect();
    // The directory order differs between machines, and a seed index must not.
    paths.sort();
    let seeds: Vec<String> = paths
        .iter()
        .map(|path| std::fs::read_to_string(path).expect("a UTF-8 CST fixture"))
        .filter(|text| text.contains('{'))
        .collect();
    assert!(!seeds.is_empty(), "no {extension} seeds");
    seeds
}

static JAVA_SEEDS: LazyLock<Vec<String>> = LazyLock::new(|| seeds("java", "java"));
static KOTLIN_SEEDS: LazyLock<Vec<String>> = LazyLock::new(|| seeds("kotlin", "kt"));

/// The first character boundary of `text` at or after a place picked by `at`.
fn boundary(text: &str, at: prop::sample::Index) -> usize {
    let mut offset = at.index(text.len() + 1);
    while !text.is_char_boundary(offset) {
        offset += 1;
    }
    offset
}

/// A source text and one edit of it. The source is a seed, at times with token
/// soup spliced in. The edit starts anywhere or right after a `{`, removes
/// mostly a few bytes and at times a long stretch, and inserts soup or ASCII.
fn source_and_edit(
    seeds: &'static [String],
    fragments: &'static [&'static str],
) -> impl Strategy<Value = (String, TextEdit)> {
    let source = (
        prop::sample::select(seeds),
        prop::option::weighted(0.25, (any::<prop::sample::Index>(), soup(fragments))),
    )
        .prop_map(|(mut text, mixed)| {
            if let Some((at, soup)) = mixed {
                text.insert_str(boundary(&text, at), &soup);
            }
            text
        });
    let removed = prop_oneof![8 => 0..4_usize, 3 => 4..24_usize, 1 => 24..400_usize];
    let inserted = prop_oneof![
        4 => prop::collection::vec(prop::sample::select(fragments), 0..4)
            .prop_map(|parts| parts.concat()),
        1 => "[\\x00-\\x7f]{0,6}",
    ];
    (
        source,
        any::<prop::sample::Index>(),
        any::<bool>(),
        removed,
        inserted,
    )
        .prop_map(|(source, at, in_block, removed, inserted)| {
            let braces: Vec<usize> = source.match_indices('{').map(|(i, _)| i + 1).collect();
            let start = if in_block && !braces.is_empty() {
                // At or shortly after the brace, to reach the body's later text.
                let brace = braces[at.index(braces.len())];
                let mut start = (brace + removed % 16).min(source.len());
                while !source.is_char_boundary(start) {
                    start += 1;
                }
                start
            } else {
                boundary(&source, at)
            };
            let mut end = (start + removed).min(source.len());
            while !source.is_char_boundary(end) {
                end += 1;
            }
            let offset = |at: usize| {
                u32::try_from(at)
                    .expect("a seed is shorter than 4 GiB")
                    .into()
            };
            let edit = TextEdit::new(TextRange::new(offset(start), offset(end)), inserted);
            (source, edit)
        })
}

/// A parse's green tree and its errors in position order.
fn parse(text: &str, language: Language, mode: ParseMode) -> (GreenNode, Vec<Diagnostic>) {
    let (green, mut errors) = match language {
        Language::Java => {
            let parse = parse_java(text, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
        _ => {
            let parse = parse_kotlin(text, mode);
            (parse.green().clone(), parse.errors().to_vec())
        }
    };
    errors.sort_by_key(|e| (e.range.start(), e.range.end()));
    (green, errors)
}

/// Require that each mode's incremental reparse of `edit` declines or equals a
/// full parse (REQ-9441), and return whether `Full` and `Diet` reparsed.
fn check_reparse(
    source: &str,
    edit: &TextEdit,
    language: Language,
) -> Result<[bool; 2], TestCaseError> {
    let new_text = apply_edits(source, std::slice::from_ref(edit));
    let tokens = TokenSnapshot::lex(language, new_text.as_str().into());
    let mut reparsed = [false; 2];
    for (mode, done) in [ParseMode::Full, ParseMode::Diet]
        .into_iter()
        .zip(&mut reparsed)
    {
        let (old_green, old_errors) = parse(source, language, mode);
        let Some((green, errors)) =
            incremental_reparse(&old_green, &old_errors, source, edit, &tokens, mode)
        else {
            continue;
        };
        let (expected_green, expected_errors) = parse(&new_text, language, mode);
        prop_assert_eq!(green, expected_green, "{:?} tree of {:?}", mode, new_text);
        prop_assert_eq!(
            errors,
            expected_errors,
            "{:?} errors of {:?}",
            mode,
            new_text
        );
        *done = true;
    }
    Ok(reparsed)
}

proptest! {
    #[test]
    fn java_incremental_reparse_equals_a_full_parse(
        (source, edit) in source_and_edit(&JAVA_SEEDS, JAVA_FRAGMENTS),
    ) {
        check_reparse(&source, &edit, Language::Java)?;
    }

    #[test]
    fn kotlin_incremental_reparse_equals_a_full_parse(
        (source, edit) in source_and_edit(&KOTLIN_SEEDS, KOTLIN_FRAGMENTS),
    ) {
        check_reparse(&source, &edit, Language::Kotlin)?;
    }
}

#[test]
fn malformed_annotation_lambda_recovery_keeps_the_edited_text() {
    let source = include_str!("../../../../layers/cst/kotlin/decl_annotation_context_leak.kt");
    // The failed property-part lookahead is shared by getters, setters and
    // explicit backing fields, including when a semicolon precedes them.
    for (property, part) in [
        ("var test7", "get() = 42"),
        ("var test7;", "set(value) { field = value }"),
        ("var test7", "field = 42"),
    ] {
        let source = source
            .replacen("var test7", property, 1)
            .replacen("get() = 42", part, 1);
        let insertion =
            source.find("@Suppress(").expect("annotation in fixture") + "@Suppress(".len();
        let edit = TextEdit::new(
            TextRange::empty((insertion as u32).into()),
            "by lazy { ".to_owned(),
        );
        let malformed = apply_edits(&source, std::slice::from_ref(&edit));
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let (green, errors) = parse(&malformed, Language::Kotlin, mode);
            assert_eq!(SyntaxNode::new_root(green).text().to_string(), malformed);
            assert!(!errors.is_empty(), "{mode:?}: {part}");
        }
        check_reparse(&source, &edit, Language::Kotlin).expect("an equal reparse");
        let no_op = TextEdit::new(TextRange::empty(0.into()), String::new());
        check_reparse(&malformed, &no_op, Language::Kotlin).expect("an equal reparse");
    }
}

/// A reparser that declines every generated edit would pass the properties
/// above, so a fixed sample of their edits must reach the incremental path.
#[test]
fn generated_edits_reach_the_incremental_reparse() {
    const SAMPLES: u32 = 256;
    for (language, seeds, fragments) in [
        (Language::Java, &JAVA_SEEDS, JAVA_FRAGMENTS),
        (Language::Kotlin, &KOTLIN_SEEDS, KOTLIN_FRAGMENTS),
    ] {
        let strategy = source_and_edit(seeds, fragments);
        let mut runner = TestRunner::deterministic();
        let mut reparsed = [0_u32; 2];
        for _ in 0..SAMPLES {
            let (source, edit) = strategy
                .new_tree(&mut runner)
                .expect("the strategy yields a case")
                .current();
            let done = check_reparse(&source, &edit, language).expect("an equal reparse");
            for (count, done) in reparsed.iter_mut().zip(done) {
                *count += u32::from(done);
            }
        }
        // One in ten is a low bar, which each mode has to clear on its own.
        assert!(
            reparsed.iter().all(|&count| count > SAMPLES / 10),
            "{language:?}: only {reparsed:?} Full and Diet reparses"
        );
    }
}

/// Ensures the canonical Java and Kotlin token-soup vocabularies cover every
/// defined keyword, operator, and delimiter token kind emitted by each lexer,
/// so adding a new `SyntaxKind` automatically requires updating the soup.
#[test]
fn canonical_token_soup_covers_every_java_and_kotlin_keyword_and_operator() {
    // Operators reserved for Scala or Groovy lexers, never emitted by Java or Kotlin.
    const NON_JAVA_OR_KOTLIN_OPERATORS: &[SyntaxKind] = &[
        SyntaxKind::LEFT_ARROW,
        SyntaxKind::SPACESHIP,
        SyntaxKind::SPREAD_DOT,
        SyntaxKind::METHOD_PTR,
        SyntaxKind::FIND,
        SyntaxKind::MATCH,
        SyntaxKind::POWER,
        SyntaxKind::QUESTION_EQ,
        SyntaxKind::QUESTION_BRACKET,
        SyntaxKind::POWER_EQ,
        SyntaxKind::LT_COLON,
        SyntaxKind::GT_COLON,
    ];
    // Operators emitted by the Java lexer only (Kotlin lexes shifts/bitwise-assign as distinct tokens).
    const JAVA_ONLY_OPERATORS: &[SyntaxKind] = &[
        SyntaxKind::LT_LT,
        SyntaxKind::GT_GT,
        SyntaxKind::GT_GT_GT,
        SyntaxKind::AMP_EQ,
        SyntaxKind::PIPE_EQ,
        SyntaxKind::CARET_EQ,
        SyntaxKind::LT_LT_EQ,
        SyntaxKind::GT_GT_EQ,
        SyntaxKind::GT_GT_GT_EQ,
    ];
    // Operators emitted by the Kotlin lexer only.
    const KOTLIN_ONLY_OPERATORS: &[SyntaxKind] = &[
        SyntaxKind::FAT_ARROW,
        SyntaxKind::BANG_BANG,
        SyntaxKind::ELVIS,
        SyntaxKind::EQ_EQ_EQ,
        SyntaxKind::BANG_EQ_EQ,
        SyntaxKind::SAFE_DOT,
        SyntaxKind::RANGE,
        SyntaxKind::RANGE_UNTIL,
    ];
    // Delimiters in 0x0200..=0x027F emitted by Kotlin only.
    const KOTLIN_ONLY_DELIMITERS: &[SyntaxKind] = &[SyntaxKind::HASH, SyntaxKind::DOUBLE_SEMICOLON];

    let java_kinds: BTreeSet<SyntaxKind> = JAVA_FRAGMENTS
        .iter()
        .flat_map(|frag| java::token_stream(frag).tokens.into_iter().map(|t| t.kind))
        .collect();
    let kotlin_kinds: BTreeSet<SyntaxKind> = KOTLIN_FRAGMENTS
        .iter()
        .flat_map(|frag| {
            kotlin::token_stream(frag)
                .tokens
                .into_iter()
                .map(|t| t.kind)
        })
        .collect();

    let kinds_in = |range: std::ops::RangeInclusive<u16>| range.filter_map(SyntaxKind::from_raw);

    let mut missing_java = Vec::new();
    for kind in kinds_in(0x0400..=0x04FF) {
        if !java_kinds.contains(&kind) {
            missing_java.push(kind);
        }
    }
    for kind in kinds_in(0x0200..=0x027F) {
        if !KOTLIN_ONLY_DELIMITERS.contains(&kind) && !java_kinds.contains(&kind) {
            missing_java.push(kind);
        }
    }
    for kind in kinds_in(0x0300..=0x03FF) {
        if !NON_JAVA_OR_KOTLIN_OPERATORS.contains(&kind)
            && !KOTLIN_ONLY_OPERATORS.contains(&kind)
            && !java_kinds.contains(&kind)
        {
            missing_java.push(kind);
        }
    }
    assert!(
        missing_java.is_empty(),
        "JAVA_FRAGMENTS is missing Java keyword/delimiter/operator kinds: {missing_java:?}"
    );

    let mut missing_kotlin = Vec::new();
    for kind in kinds_in(0x0500..=0x05FF) {
        if !kotlin_kinds.contains(&kind) {
            missing_kotlin.push(kind);
        }
    }
    for kind in kinds_in(0x0200..=0x027F) {
        if !kotlin_kinds.contains(&kind) {
            missing_kotlin.push(kind);
        }
    }
    for kind in kinds_in(0x0300..=0x03FF) {
        if !NON_JAVA_OR_KOTLIN_OPERATORS.contains(&kind)
            && !JAVA_ONLY_OPERATORS.contains(&kind)
            && !kotlin_kinds.contains(&kind)
        {
            missing_kotlin.push(kind);
        }
    }
    assert!(
        missing_kotlin.is_empty(),
        "KOTLIN_FRAGMENTS is missing Kotlin keyword/delimiter/operator kinds: {missing_kotlin:?}"
    );
}
