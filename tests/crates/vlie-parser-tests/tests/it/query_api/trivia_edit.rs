// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Regression tests for `REQ-8017`: trivia-only edits anywhere in an open
//! Java, Kotlin, or KotlinScript file reuse the cached token snapshot without
//! running a full-file lex.

use std::fmt::Write as _;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use salsa::Durability;
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Language};
use vlie_salsa::{AvailabilityLevel, SourceFile, VfsChange, VlieDatabase, apply_vfs_changes};

use vlie_parse_queries::queries::{
    diet_cst, edit_open_document, full_cst, lexed, lexer_diagnostics, parse_text,
};
use vlie_parse_queries::token_cache::{CHECKPOINT_INTERVAL, TokenSnapshot};
use vlie_parse_queries::{ParseMode, TextEdit};

/// Worst-case token budget for a checkpoint-restarted incremental window:
/// at most one checkpoint interval (`CHECKPOINT_INTERVAL` = 128) before the
/// edit plus `MAX_RESYNC_TOKENS` (256) past the edit.
const RELEX_WINDOW_BUDGET: u64 = (CHECKPOINT_INTERVAL + 256) as u64;

#[derive(Copy, Clone, Debug)]
enum LexWork {
    /// Isolated interior edit inside a single whitespace or comment token.
    SingleToken,
    /// Multi-token or new-comment edit exercising checkpoint restart and splice.
    Window,
}

struct TriviaEdit {
    label: &'static str,
    context: &'static str,
    inner: &'static str,
    replacement: &'static str,
    work: LexWork,
    expect_full_parse: bool,
}

fn setup_db() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    db
}

fn add_file(
    db: &mut VlieDatabase,
    id: u32,
    path: &str,
    content: &str,
    language: Language,
) -> SourceFile {
    let file_id = FileId::new(id);
    let sf = SourceFile::new(
        db,
        file_id,
        vlie_salsa::SourceText::from(content),
        ContentHash::of(content),
        language,
        SmolStr::new(path),
    );
    db.insert_file(file_id, sf);
    sf
}

/// Build an edit targeting `inner` inside the first occurrence of `context`.
///
/// Targeting `inner` (instead of the whole `context`) keeps interior edits
/// strictly inside a single whitespace or comment token so the single-token
/// fast path is genuinely exercised.
fn edit_within(source: &str, context: &str, inner: &str, replacement: &str) -> TextEdit {
    let ctx_start = source.find(context).expect("context present in source");
    let rel = context.find(inner).expect("inner present in context");
    let start = ctx_start + rel;
    TextEdit::new(
        TextRange::at(
            TextSize::try_from(start).unwrap(),
            TextSize::try_from(inner.len()).unwrap(),
        ),
        replacement,
    )
}

fn assert_matches_fresh(db: &VlieDatabase, sf: SourceFile, path: &str) {
    let content = sf.content(db);
    let language = sf.language(db);
    let actual_lex = lexed(db, sf);
    let fresh_lex = TokenSnapshot::lex(language, Arc::clone(content));

    assert_eq!(actual_lex.source(), fresh_lex.source());
    assert_eq!(actual_lex.tokens(), fresh_lex.tokens());
    assert_eq!(actual_lex.offsets(), fresh_lex.offsets());
    assert_eq!(actual_lex.diagnostics(), fresh_lex.diagnostics());
    assert_eq!(
        lexer_diagnostics(db, sf).as_ref(),
        fresh_lex.diagnostics(),
        "{language:?} {path}"
    );
    assert_eq!(
        diet_cst(db, sf),
        parse_text(path, content, language, ParseMode::Diet),
        "{language:?} {path} diet_cst"
    );
    assert_eq!(
        full_cst(db, sf),
        parse_text(path, content, language, ParseMode::Full),
        "{language:?} {path} full_cst"
    );
}

fn run_trivia_sequence(
    id: u32,
    language: Language,
    path: &str,
    source: &str,
    edits: &[TriviaEdit],
) {
    let mut db = setup_db();
    let sf = add_file(&mut db, id, path, source, language);
    let total_tokens = lexed(&db, sf).tokens().len() as u64;
    assert!(
        total_tokens > 1_500,
        "{language:?}: fixture must span multiple checkpoints, got {total_tokens}"
    );
    let _ = (
        lexer_diagnostics(&db, sf),
        diet_cst(&db, sf),
        full_cst(&db, sf),
    );

    for case in edits {
        let current = sf.content(&db).to_string();
        let edit = edit_within(&current, case.context, case.inner, case.replacement);

        let files_before = vlie_parse_queries::counters::FILES_LEXED.get();
        let tokens_before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        let full_parses_before = vlie_parse_queries::counters::FULL_PARSES.get();

        edit_open_document(&mut db, sf, &edit);
        let after_lex = lexed(&db, sf);
        let _ = (
            lexer_diagnostics(&db, sf),
            diet_cst(&db, sf),
            full_cst(&db, sf),
        );

        let files_delta = vlie_parse_queries::counters::FILES_LEXED.get() - files_before;
        let tokens_delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - tokens_before;
        let full_parses_delta =
            vlie_parse_queries::counters::FULL_PARSES.get() - full_parses_before;

        let base = sf
            .reparse_base(&db)
            .expect("trivia edit must keep ReparseBase");
        let base_tokens = base
            .tokens
            .as_ref()
            .expect("trivia edit must keep TokenCacheSnapshot");
        assert!(
            Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens),
            "{language:?} [{}]: lexed must reuse ReparseBase's cached token slice",
            case.label
        );
        assert_eq!(
            files_delta, 0,
            "{language:?} [{}]: trivia-only edit must not run a full-file lex",
            case.label
        );
        match case.work {
            LexWork::SingleToken => assert_eq!(
                tokens_delta, 1,
                "{language:?} [{}]: interior trivia edit must hit single-token fast path (expected 1 token, got {tokens_delta})",
                case.label
            ),
            LexWork::Window => assert!(
                tokens_delta <= RELEX_WINDOW_BUDGET && tokens_delta < total_tokens / 4,
                "{language:?} [{}]: splice trivia edit lexed {tokens_delta} tokens (budget {RELEX_WINDOW_BUDGET}, total {total_tokens})",
                case.label
            ),
        }
        if case.expect_full_parse {
            assert!(
                full_parses_delta >= 1,
                "{language:?} [{}]: edit outside body should exercise full-parse fallback",
                case.label
            );
        } else {
            assert_eq!(
                full_parses_delta, 0,
                "{language:?} [{}]: edit inside body should stay on body reparse",
                case.label
            );
        }
        assert_matches_fresh(&db, sf, path);
    }
}

fn java_fixture() -> String {
    let mut out = String::from(
        "package com.example;\n\n\
         import java.util.List;\n\
         // import note\n\
         import java.util.Map;\n\n\
         class Big {\n",
    );
    for i in 0..220 {
        let _ = writeln!(out, "    int field{i} = {i};");
    }
    out.push_str("    // member note\n");
    out.push_str("    String label = \"x\";\n");
    out.push_str("    int targetField = 42;\n");
    out.push_str("    int compute(int left, /* sig note */ int right) {\n");
    out.push_str("        // body note\n");
    out.push_str("        int localVal = left + right;\n");
    out.push_str("        return localVal;\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn kotlin_fixture() -> String {
    let mut out = String::from(
        "package com.example\n\n\
         import kotlin.math.abs\n\
         // import note\n\
         import kotlin.math.max\n\n\
         class Big {\n",
    );
    for i in 0..220 {
        let _ = writeln!(out, "    val field{i}: Int = {i}");
    }
    out.push_str("    // member note\n");
    out.push_str("    val label = \"x\"\n");
    out.push_str("    val targetField: Int = 42\n");
    out.push_str("    fun compute(left: Int, /* sig note */ right: Int): Int {\n");
    out.push_str("        // body note\n");
    out.push_str("        val localVal = left + right\n");
    out.push_str("        return localVal\n");
    out.push_str("    }\n");
    out.push_str("}\n");
    out
}

fn kotlin_script_fixture() -> String {
    let mut out = String::from(
        "import kotlin.math.abs\n\
         // import note\n\
         import kotlin.math.max\n\n",
    );
    for i in 0..220 {
        let _ = writeln!(out, "val field{i}: Int = {i}");
    }
    out.push_str(
        "// top level note\n\
         val label = \"x\"\n\
         val scriptValue = 1 + 2\n\
         class Helper {\n\
             val first: Int = 1\n\
             // member note\n\
             val second: Int = 2\n\
             fun compute(left: Int, /* sig note */ right: Int): Int {\n\
                 // body note\n\
                 val localVal = left + right\n\
                 return localVal\n\
             }\n\
         }\n",
    );
    out
}

/// REQ-8017: Java whitespace and comment edits among imports, between members,
/// adjacent to a string literal, in a signature, and in a body reuse cached
/// tokens on both the single-token fast path (1 token) and checkpoint splice.
pub(super) fn run_java_trivia_edits() {
    run_trivia_sequence(
        60,
        Language::Java,
        "Trivia.java",
        &java_fixture(),
        &[
            TriviaEdit {
                label: "imports interior whitespace",
                context: "import java.util.List;",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "imports interior comment",
                context: "// import note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "imports new comment",
                context: "import java.util.Map;",
                inner: "",
                replacement: "/* extra import */ ",
                work: LexWork::Window,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members interior whitespace",
                context: "    int targetField = 42;",
                inner: "    ",
                replacement: "        ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members interior comment",
                context: "// member note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members new comment",
                context: "        int targetField = 42;",
                inner: "",
                replacement: "        // added between members\n",
                work: LexWork::Window,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "space before opening quote of string literal",
                context: "\"x\";",
                inner: "",
                replacement: " ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "signature interior whitespace",
                context: "int compute(int left,",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "signature interior block comment",
                context: "/* sig note */",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "signature new comment",
                context: "int right)",
                inner: "",
                replacement: "/* param */ ",
                work: LexWork::Window,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "body interior whitespace",
                context: "int localVal = left + right;",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: false,
            },
            TriviaEdit {
                label: "body interior comment",
                context: "// body note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: false,
            },
            TriviaEdit {
                label: "body new comment",
                context: "return localVal;",
                inner: "",
                replacement: "/* returning */ ",
                work: LexWork::Window,
                expect_full_parse: false,
            },
        ],
    );
}

#[test]
fn java_trivia_only_edits_reuse_cached_tokens() {
    run_java_trivia_edits();
}

/// REQ-8017: Kotlin whitespace and comment edits across all file regions reuse
/// cached tokens on both the single-token fast path and checkpoint splice.
pub(super) fn run_kotlin_trivia_edits() {
    run_trivia_sequence(
        61,
        Language::Kotlin,
        "Trivia.kt",
        &kotlin_fixture(),
        &[
            TriviaEdit {
                label: "imports interior whitespace",
                context: "import kotlin.math.abs",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "imports interior comment",
                context: "// import note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "imports new comment",
                context: "import kotlin.math.max",
                inner: "",
                replacement: "/* extra import */ ",
                work: LexWork::Window,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members interior whitespace",
                context: "    val targetField: Int = 42",
                inner: "    ",
                replacement: "        ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members interior comment",
                context: "// member note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members new comment",
                context: "        val targetField: Int = 42",
                inner: "",
                replacement: "        // added between members\n",
                work: LexWork::Window,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "space before opening quote of string literal",
                context: "\"x\"\n",
                inner: "",
                replacement: " ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "signature interior whitespace",
                context: "fun compute(left: Int,",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "signature interior block comment",
                context: "/* sig note */",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "body interior whitespace",
                context: "val localVal = left + right",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: false,
            },
            TriviaEdit {
                label: "body interior comment",
                context: "// body note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: false,
            },
        ],
    );
}

#[test]
fn kotlin_trivia_only_edits_reuse_cached_tokens() {
    run_kotlin_trivia_edits();
}

/// REQ-8017: KotlinScript whitespace and comment edits among imports, at script
/// top level, adjacent to strings, between members, in signatures, and in bodies.
pub(super) fn run_kotlin_script_trivia_edits() {
    run_trivia_sequence(
        62,
        Language::KotlinScript,
        "trivia.kts",
        &kotlin_script_fixture(),
        &[
            TriviaEdit {
                label: "imports interior whitespace",
                context: "import kotlin.math.abs",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "top level interior whitespace",
                context: "val scriptValue = 1 + 2",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "top level interior comment",
                context: "// top level note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "top level new comment",
                context: "val   scriptValue = 1 + 2",
                inner: "",
                replacement: "// added at top level\n",
                work: LexWork::Window,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "space before opening quote of string literal",
                context: "\"x\"\n",
                inner: "",
                replacement: " ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "between members interior comment",
                context: "// member note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "signature interior block comment",
                context: "/* sig note */",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "body interior comment",
                context: "// body note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: false,
            },
        ],
    );
}

#[test]
fn kotlin_script_trivia_only_edits_reuse_cached_tokens() {
    run_kotlin_script_trivia_edits();
}

/// Sibling check for REQ-8017: `module-info.java` always falls back to a full
/// module parse and still reuses cached tokens on both fast-path and splice edits.
pub(super) fn run_module_info_trivia_edits() {
    let mut source = String::from("module com.example.big {\n");
    for i in 0..220 {
        let _ = writeln!(source, "    exports com.example.pkg{i};");
    }
    source.push_str("    // exports note\n");
    source.push_str("    exports com.example.targetPkg;\n}\n");

    run_trivia_sequence(
        63,
        Language::Java,
        "m/module-info.java",
        &source,
        &[
            TriviaEdit {
                label: "module header interior whitespace",
                context: "module com.example.big {",
                inner: " ",
                replacement: "   ",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "module interior comment",
                context: "// exports note",
                inner: "note",
                replacement: "note updated",
                work: LexWork::SingleToken,
                expect_full_parse: true,
            },
            TriviaEdit {
                label: "module new comment",
                context: "exports com.example.targetPkg;",
                inner: "",
                replacement: "/* added */ ",
                work: LexWork::Window,
                expect_full_parse: true,
            },
        ],
    );
}

/// REQ-8017: a trivia keystroke inside a large method/function body (>1,000
/// tokens) reuses `ReparseBase::tokens` in both `diet_cst` and `full_cst`
/// without re-lexing the body slice (`FILES_LEXED` +0, `TOKENS_LEXED` +1).
#[test]
fn large_body_trivia_edit_reuses_cached_tokens_without_relexing_body() {
    let java_large_body = {
        let mut out = String::from("class BigBody {\n    int run() {\n        int sum = 0;\n");
        for i in 0..220 {
            let _ = writeln!(out, "        sum += {i};");
        }
        out.push_str("        // large body note\n        return sum;\n    }\n}\n");
        out
    };
    let kotlin_large_body = {
        let mut out = String::from("class BigBody {\n    fun run(): Int {\n        var sum = 0\n");
        for i in 0..220 {
            let _ = writeln!(out, "        sum += {i}");
        }
        out.push_str("        // large body note\n        return sum\n    }\n}\n");
        out
    };

    for (id, language, path, source) in [
        (64, Language::Java, "BigBody.java", java_large_body),
        (65, Language::Kotlin, "BigBody.kt", kotlin_large_body),
    ] {
        let mut db = setup_db();
        let sf = add_file(&mut db, id, path, &source, language);
        let total_tokens = lexed(&db, sf).tokens().len() as u64;
        assert!(total_tokens > 1_200, "{language:?}: {total_tokens}");
        let _ = (
            lexer_diagnostics(&db, sf),
            diet_cst(&db, sf),
            full_cst(&db, sf),
        );

        let edit = edit_within(&source, "// large body note", "note", "note updated");
        let files_before = vlie_parse_queries::counters::FILES_LEXED.get();
        let tokens_before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        let full_parses_before = vlie_parse_queries::counters::FULL_PARSES.get();
        let diet_parses_before = vlie_parse_queries::counters::DIET_PARSES.get();

        edit_open_document(&mut db, sf, &edit);
        let _ = (
            lexer_diagnostics(&db, sf),
            diet_cst(&db, sf),
            full_cst(&db, sf),
        );

        let files_delta = vlie_parse_queries::counters::FILES_LEXED.get() - files_before;
        let tokens_delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - tokens_before;
        let full_parses_delta =
            vlie_parse_queries::counters::FULL_PARSES.get() - full_parses_before;
        let diet_parses_delta =
            vlie_parse_queries::counters::DIET_PARSES.get() - diet_parses_before;

        assert_eq!(files_delta, 0, "{language:?}: no full-file lex");
        assert_eq!(
            tokens_delta, 1,
            "{language:?}: body reparse must reuse ReparseBase tokens without re-lexing the {total_tokens}-token body"
        );
        assert_eq!(full_parses_delta, 0, "{language:?}: full body reparse");
        assert_eq!(diet_parses_delta, 0, "{language:?}: diet body reparse");
        assert_matches_fresh(&db, sf, path);
    }
}

/// Positive counter check: clearing `ReparseBase` via `VfsChange::modify`
/// falls back to a full-file lex and increments `FILES_LEXED` by 1 and
/// `TOKENS_LEXED` by at least the file's token count.
#[test]
fn full_file_fallback_increments_files_lexed_and_tokens_lexed() {
    for (id, language, path, source) in [
        (66, Language::Java, "Fallback.java", java_fixture()),
        (67, Language::Kotlin, "Fallback.kt", kotlin_fixture()),
    ] {
        let mut db = setup_db();
        let sf = add_file(&mut db, id, path, &source, language);
        let total_tokens = lexed(&db, sf).tokens().len() as u64;
        let replaced: Arc<str> = Arc::from(source.replace("field0", "fieldZ"));

        let file_id = sf.file_id(&db);
        let files_before = vlie_parse_queries::counters::FILES_LEXED.get();
        let tokens_before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(
                file_id,
                Arc::clone(&replaced),
                Durability::LOW,
            )],
        );
        let _ = (
            lexer_diagnostics(&db, sf),
            diet_cst(&db, sf),
            full_cst(&db, sf),
        );

        let files_delta = vlie_parse_queries::counters::FILES_LEXED.get() - files_before;
        let tokens_delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - tokens_before;
        assert_eq!(files_delta, 1, "{language:?}: full fallback counts 1 file");
        assert!(
            tokens_delta >= total_tokens,
            "{language:?}: full fallback must lex all tokens ({tokens_delta} < {total_tokens})"
        );
    }
}
