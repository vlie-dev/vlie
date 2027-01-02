// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for `vlie_lexing::token_cache` helpers, snapshot
//! validation, checkpoint serialization, and incremental edit branches.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language::{self, Clojure, Groovy, Java, Kotlin, KotlinScript, Scala, Unknown};
use vlie_diagnostics::{Diagnostic, DiagnosticContext, DiagnosticKind, TextReplacement};
use vlie_lexing::token_cache::edit::{NormalizedEdit, normalize_edits};
use vlie_lexing::token_cache::{
    CHECKPOINT_INTERVAL, Edit, EditResult, TokenCache, TokenSnapshot, rebase_diagnostic,
    shift_size, token_stream_in_range,
};
use vlie_lexing::{TextEdit, Token};
use vlie_syntax_kind::SyntaxKind;

use EditResult::{FallbackFullLex, Replaced, Trivial, Unchanged};

const UNSUPPORTED_LANGUAGES: [Language; 4] = [Unknown, Groovy, Scala, Clojure];

fn ed(old_start: u32, old_end: u32, new_start: u32, new_len: u32) -> Edit {
    Edit {
        old_start,
        old_end,
        new_start,
        new_len,
    }
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::from(start), TextSize::from(end))
}

fn full_context_diag(
    diag_range: TextRange,
    checked: u32,
    reported: u32,
    suppression: u32,
    rep_range: TextRange,
) -> Diagnostic {
    let mut diag = Diagnostic::with_args(
        DiagnosticKind::JIllegalTextBlockOpen,
        diag_range,
        [SmolStr::from("arg0")],
    );
    diag.context = Some(Box::new(DiagnosticContext {
        checked_at: Some(TextSize::from(checked)),
        reported_at: Some(TextSize::from(reported)),
        suppression_at: Some(TextSize::from(suppression)),
        replacement: Some(TextReplacement {
            range: rep_range,
            text: SmolStr::from("fixed"),
            title: SmolStr::from("Apply fix"),
            names: Box::from([]),
        }),
        ..DiagnosticContext::default()
    }));
    diag
}

fn raw(
    lang: Language,
    src: &str,
    tokens: &[Token],
    offsets: &[u32],
    diags: &[Diagnostic],
    cp: &[u8],
) -> Option<Arc<TokenSnapshot>> {
    TokenSnapshot::from_raw_parts(
        lang,
        Arc::from(src),
        Arc::from(tokens),
        Arc::from(offsets),
        Arc::from(diags),
        cp,
    )
}

fn rebuild_cp(snap: &TokenSnapshot, cp: &[u8]) -> Option<Arc<TokenSnapshot>> {
    TokenSnapshot::from_raw_parts(
        snap.language(),
        Arc::clone(snap.source_arc()),
        Arc::clone(snap.tokens_arc()),
        Arc::clone(snap.offsets_arc()),
        Arc::clone(snap.diagnostics_arc()),
        cp,
    )
}

fn assert_matches_fresh_lex(cache: &TokenCache, expected_source: &str) {
    let lang = cache.language();
    assert_eq!(cache.source(), expected_source, "{lang:?}");
    let Some(lexed) = token_stream_in_range(lang, expected_source, 0..expected_source.len()) else {
        assert!(cache.tokens().is_empty() && cache.offsets().is_empty());
        assert!(cache.diagnostics().is_empty());
        return;
    };
    let mut off = 0u32;
    let offsets: Vec<u32> = lexed
        .tokens
        .iter()
        .map(|t| {
            let start = off;
            off += t.len;
            start
        })
        .collect();
    assert_eq!(cache.tokens(), lexed.tokens.as_slice(), "{lang:?}");
    assert_eq!(cache.offsets(), offsets.as_slice(), "{lang:?}");
    assert_eq!(
        cache.diagnostics(),
        lexed.diagnostics.as_slice(),
        "{lang:?}"
    );
}

fn edit_once(lang: Language, old: &str, new: &str, edit: &Edit) -> EditResult {
    let mut cache = TokenCache::new(lang, Arc::from(old));
    let res = cache.edit(Arc::from(new), std::slice::from_ref(edit));
    assert_matches_fresh_lex(&cache, new);
    res
}

fn assert_spliced_from_zero(res: &EditResult) {
    assert!(
        matches!(res, Replaced { old_range, .. } if old_range.start == 0),
        "expected splice from byte 0, got {res:?}"
    );
}

#[test]
fn shift_size_handles_deltas_and_bounds() {
    let cases = [
        (10, 5, Some(15)),
        (10, -4, Some(6)),
        (10, -10, Some(0)),
        (42, 0, Some(42)),
        (u32::MAX - 5, 5, Some(u32::MAX)),
        (3, -4, None),
        (0, -1, None),
        (0, i64::MIN, None),
        (u32::MAX, 1, None),
        (1, i64::MAX, None),
    ];
    for (size, delta, expected) in cases {
        assert_eq!(
            shift_size(TextSize::from(size), delta),
            expected.map(TextSize::from)
        );
    }
}

#[test]
fn rebase_diagnostic_shifts_plain_and_full_context() {
    let plain = Diagnostic::with_args(
        DiagnosticKind::JEmptyCharLiteral,
        range(10, 14),
        [SmolStr::from("x")],
    );
    let plus = rebase_diagnostic(&plain, 7).expect("positive shift");
    assert_eq!(plus.kind, DiagnosticKind::JEmptyCharLiteral);
    assert_eq!(plus.range, range(17, 21));
    assert_eq!(plus.args, plain.args);
    assert!(plus.context.is_none());
    assert_eq!(
        rebase_diagnostic(&plain, -10).expect("to zero").range,
        range(0, 4)
    );

    let with_ctx = full_context_diag(range(20, 26), 21, 22, 24, range(25, 30));
    for (delta, base) in [(10, 30u32), (-10, 10u32)] {
        let rebased = rebase_diagnostic(&with_ctx, delta).expect("context shift");
        assert_eq!(rebased.range, range(base, base + 6));
        let ctx = rebased.context.as_deref().expect("context present");
        assert_eq!(ctx.checked_at, Some(TextSize::from(base + 1)));
        assert_eq!(ctx.reported_at, Some(TextSize::from(base + 2)));
        assert_eq!(ctx.suppression_at, Some(TextSize::from(base + 4)));
        let rep = ctx.replacement.as_ref().expect("replacement present");
        assert_eq!(rep.range, range(base + 5, base + 10));
        assert_eq!(rep.text, "fixed");
        assert_eq!(rep.title, "Apply fix");
    }
}

#[test]
fn rebase_diagnostic_rejects_range_and_context_bounds_errors() {
    let low = Diagnostic::new(DiagnosticKind::JIllegalChar, range(2, 5));
    let high = Diagnostic::new(DiagnosticKind::JIllegalChar, range(u32::MAX - 2, u32::MAX));
    assert!(rebase_diagnostic(&low, -3).is_none());
    assert!(rebase_diagnostic(&high, 1).is_none());

    let underflow = [
        full_context_diag(range(100, 110), 5, 50, 50, range(50, 60)),
        full_context_diag(range(100, 110), 50, 5, 50, range(50, 60)),
        full_context_diag(range(100, 110), 50, 50, 5, range(50, 60)),
        full_context_diag(range(100, 110), 50, 50, 50, range(5, 20)),
    ];
    for diag in &underflow {
        assert!(rebase_diagnostic(diag, -10).is_none());
    }

    let hi = u32::MAX - 5;
    let overflow = [
        full_context_diag(range(10, 20), hi, 20, 20, range(20, 30)),
        full_context_diag(range(10, 20), 20, hi, 20, range(20, 30)),
        full_context_diag(range(10, 20), 20, 20, hi, range(20, 30)),
        full_context_diag(range(10, 20), 20, 20, 20, range(hi, u32::MAX)),
    ];
    for diag in &overflow {
        assert!(rebase_diagnostic(diag, 10).is_none());
    }
}

#[test]
fn edit_of_converts_replacement_insertion_and_deletion() {
    let ins = TextEdit::new(TextRange::empty(TextSize::from(7)), "abc");
    assert_eq!(
        Edit::of(&TextEdit::new(range(4, 9), "hello!")),
        Some(ed(4, 9, 4, 6))
    );
    assert_eq!(Edit::of(&ins), Some(ed(7, 7, 7, 3)));
    assert_eq!(
        Edit::of(&TextEdit::new(range(2, 8), "")),
        Some(ed(2, 8, 2, 0))
    );
}

#[test]
fn from_snapshot_and_token_at_offset_cover_multibyte_and_bounds() {
    let empty = TokenSnapshot::lex(Java, Arc::from(""));
    assert_eq!(empty.byte_range(), 0..0);
    assert_eq!(empty.token_at_offset(0), None);

    // "int " = 4 bytes, "αβ" = 4 UTF-8 bytes at 4..8, ";" = 1 byte at 8..9.
    let snap = TokenSnapshot::lex(Java, Arc::from("int αβ;"));
    let cache = TokenCache::from_snapshot(Arc::clone(&snap));
    assert!(Arc::ptr_eq(cache.snapshot(), &snap));
    assert_eq!(cache.language(), Java);
    assert_eq!(cache.source(), "int αβ;");
    assert_eq!(cache.byte_range(), 0..9);
    assert_eq!(cache.token_offset(2), 4);

    let ident = Token::new(SyntaxKind::IDENT, 4);
    for off in 4..8 {
        assert_eq!(snap.token_at_offset(off), Some((2, &ident)));
    }
    assert_eq!(cache.token_at_offset(5), Some((2, &ident)));
    assert_eq!(
        snap.token_at_offset(8),
        Some((3, &Token::new(SyntaxKind::SEMICOLON, 1)))
    );
    assert_eq!(snap.token_at_offset(snap.byte_range().end), None);
    assert_eq!(snap.token_at_offset(snap.byte_range().end + 10), None);
}

#[test]
fn token_stream_in_range_handles_valid_invalid_kts_and_unsupported_languages() {
    let src = "int αβ = 1;";
    let sub = token_stream_in_range(Java, src, 4..8).expect("valid UTF-8 sub-range");
    assert_eq!(sub.tokens, vec![Token::new(SyntaxKind::IDENT, 4)]);
    assert!(sub.diagnostics.is_empty());

    for (start, end) in [(0, 99), (8, 4), (5, 8), (4, 7)] {
        assert!(token_stream_in_range(Java, src, start..end).is_none());
    }
    assert_eq!(
        token_stream_in_range(KotlinScript, "val x = 1", 0..9),
        token_stream_in_range(Kotlin, "val x = 1", 0..9)
    );
    for lang in UNSUPPORTED_LANGUAGES {
        assert!(token_stream_in_range(lang, "abc", 0..3).is_none());
    }
}

#[test]
fn from_raw_parts_rejects_structural_and_language_mismatches() {
    let base = TokenSnapshot::lex(Java, Arc::from("a;"));
    let cp = base.encode_checkpoints().expect("encode checkpoints");
    let empty_cp = [1u8, 0, 0, 0, 0];

    // tokens.len() != offsets.len()
    assert!(raw(Java, "a;", base.tokens(), &[0], &[], &cp).is_none());
    // Supported languages reject empty tokens with non-empty source.
    for lang in [Java, Kotlin, KotlinScript] {
        assert!(raw(lang, "a", &[], &[], &[], &empty_cp).is_none());
    }
    // offsets[0] != 0
    let one_tok = [Token::new(SyntaxKind::IDENT, 1)];
    assert!(raw(Java, "ab", &one_tok, &[1], &[], &cp).is_none());
    // offsets[last] + len != source.len() and checked_add overflow
    assert!(raw(Java, "a;x", base.tokens(), base.offsets(), &[], &cp).is_none());
    let ov_toks = [
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::SEMICOLON, 2),
    ];
    assert!(raw(Java, "a;", &ov_toks, &[0, u32::MAX], &[], &cp).is_none());

    // Malformed interior spans: zero-length token, interior gap, overlapping/non-monotonic
    // offset, and non-UTF-8 char boundary split inside a multi-byte character.
    let zero_mid = [
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::WHITESPACE, 0),
        Token::new(SyntaxKind::SEMICOLON, 1),
    ];
    assert!(raw(Java, "a;", &zero_mid, &[0, 1, 1], &[], &cp).is_none());
    let gap_mid = [
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::SEMICOLON, 1),
    ];
    assert!(raw(Java, "ab;x", &gap_mid, &[0, 2, 3], &[], &cp).is_none());
    assert!(raw(Java, "a;", &gap_mid[..2], &[0, 0], &[], &cp).is_none());
    let split_utf8 = [
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::IDENT, 1),
    ];
    assert!(raw(Java, "é", &split_utf8, &[0, 1], &[], &cp).is_none());

    // Unsupported languages accept empty parts + [1, 0, 0, 0, 0], reject non-empty tokens/diags.
    let one_diag = [Diagnostic::new(DiagnosticKind::JIllegalChar, range(0, 1))];
    for lang in UNSUPPORTED_LANGUAGES {
        let rebuilt = raw(lang, "def x = 1", &[], &[], &[], &empty_cp).expect("empty snapshot");
        assert_eq!(rebuilt.language(), lang);
        assert!(rebuilt.tokens().is_empty());
        assert_eq!(rebuilt.checkpoint_count(), 0);
        assert!(raw(lang, "a;", base.tokens(), base.offsets(), &[], &empty_cp).is_none());
        assert!(raw(lang, "a;", &[], &[], &one_diag, &empty_cp).is_none());
    }
}

#[test]
fn from_raw_parts_validates_checkpoints_and_dos_guards() {
    let java_snap = TokenSnapshot::lex(Java, Arc::from("a;"));
    let mut with_trailing = java_snap.encode_checkpoints().expect("cp").to_vec();
    with_trailing.push(0);

    // Bogus huge count DoS guard, empty, wrong version, zero count, and trailing byte.
    for bad_cp in [
        &[1u8, 0xFF, 0xFF, 0xFF, 0xFF][..],
        &[],
        &[2, 0, 0, 0, 0],
        &[1, 0, 0, 0, 0],
        &with_trailing,
    ] {
        assert!(rebuild_cp(&java_snap, bad_cp).is_none());
    }

    // Two Java checkpoints: valid cp0=(0,0) and custom cp1=(idx, off).
    let two_java_cps = |idx: u32, off: u32| -> Vec<u8> {
        let mut b = vec![1u8];
        for v in [2u32, 0, 0] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[0, 0]);
        for v in [idx, off] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&[0, 0]);
        b
    };
    assert!(rebuild_cp(&java_snap, &two_java_cps(5, 1)).is_none());
    assert!(rebuild_cp(&java_snap, &two_java_cps(1, 99)).is_none());

    // Kotlin stack_len DoS guard: valid checkpoint count=1, stack_len=u32::MAX.
    let kt_snap = TokenSnapshot::lex(Kotlin, Arc::from("a;"));
    let mut kt_dos = vec![1u8];
    for v in [1u32, 0, 0] {
        kt_dos.extend_from_slice(&v.to_le_bytes());
    }
    kt_dos.extend_from_slice(&[1, 0]); // Kotlin tag, Mode::Normal
    for v in [0u32, 1] {
        kt_dos.extend_from_slice(&v.to_le_bytes());
    }
    kt_dos.push(1); // at_file_start
    kt_dos.extend_from_slice(&u32::MAX.to_le_bytes()); // bogus huge stack_len
    assert!(rebuild_cp(&kt_snap, &kt_dos).is_none());
}

#[test]
fn from_raw_parts_round_trips_kotlin_template_stack_checkpoints() {
    let inner = "a + ".repeat(64);
    let cases = [
        format!("val s = \"\"\"${{\"${{{inner}b}}\"}}\"\"\""),
        format!("val s = \"{}\"", "$a ".repeat(80)),
        format!("val s = \"\"\"{}\"\"\"", "$a ".repeat(80)),
    ];
    for src in &cases {
        let snap = TokenSnapshot::lex(Kotlin, Arc::from(src.as_str()));
        assert!(snap.checkpoint_count() >= 2);
        let encoded = snap.encode_checkpoints().expect("encode checkpoints");
        let rebuilt = rebuild_cp(&snap, &encoded).expect("decode Kotlin template checkpoints");
        assert_eq!(rebuilt.as_ref(), snap.as_ref());
    }
}

#[test]
fn unchanged_edits_and_ptr_eq_fast_path_preserve_snapshot() {
    let mut cache = TokenCache::new(Java, Arc::from("class A { int x = 1; }"));
    let before = Arc::clone(cache.snapshot());

    let res = cache.edit(Arc::from("class A { int x = 1; }"), &[ed(14, 15, 14, 1)]);
    assert_eq!(res, Unchanged);
    assert!(Arc::ptr_eq(cache.snapshot(), &before));

    let same_arc = Arc::clone(cache.snapshot().source_arc());
    assert_eq!(cache.edit(same_arc, &[]), Unchanged);
    assert!(Arc::ptr_eq(cache.snapshot(), &before));
}

#[test]
fn string_and_template_outer_whitespace_vs_inner_boundary() {
    let j_old = "class A { String s =\"hi\"; int x = 1; }";
    let j_new = "class A { String s = \"hi\"; int x = 1; }";
    let q1 = j_old.find("\"hi\"").expect("quote") as u32;
    let q2 = j_new.find("\"hi\"").expect("quote") as u32;
    let kt_out = "val s = \"hi $x\" ; val a = 1; val b = 2";
    let aq = (kt_out.rfind('"').expect("end quote") + 1) as u32;
    let kt_mid = "val s = \"hi$x\" ; val a = 1; val b = 2";
    let dol = kt_mid.find("$x").expect("template ref") as u32;

    let cases = [
        // Pure outer horizontal whitespace adjacent to string/template stays incremental.
        (Java, j_old, j_new, ed(q1, q1, q1, 1), Trivial),
        (
            Java,
            j_new,
            "class A { String s =  \"hi\"; int x = 1; }",
            ed(q2, q2, q2, 1),
            Trivial,
        ),
        (
            Kotlin,
            kt_out,
            "val s = \"hi $x\"  ; val a = 1; val b = 2",
            ed(aq, aq, aq, 1),
            Trivial,
        ),
        // Newline at outer boundary or whitespace between two template tokens falls back.
        (
            Java,
            j_old,
            "class A { String s =\n\"hi\"; int x = 1; }",
            ed(q1, q1, q1, 1),
            FallbackFullLex,
        ),
        (
            Kotlin,
            kt_mid,
            "val s = \"hi $x\" ; val a = 1; val b = 2",
            ed(dol, dol, dol, 1),
            FallbackFullLex,
        ),
    ];
    for (lang, old, new, edit, expected) in &cases {
        assert_eq!(edit_once(*lang, old, new, edit), *expected);
    }
}

#[test]
fn single_token_attaches_to_prev_and_comment_kind_transitions() {
    let ws = "class A { int a; }";
    let a = ws.find("a;").expect("ident") as u32;
    assert_eq!(
        edit_once(Java, ws, "class A { int  a; }", &ed(a, a, a, 1)),
        Trivial
    );

    let lc = "class A { // hi\n int x; }";
    let nl = lc.find('\n').expect("newline") as u32;
    assert_eq!(
        edit_once(Java, lc, "class A { // hi!\n int x; }", &ed(nl, nl, nl, 1)),
        Trivial
    );

    let block = "class A { /* hi */ int x; }";
    let doc = "class A { /** hi */ int x; }";
    let star = (block.find("/*").expect("comment") + 2) as u32;
    for lang in [Java, Kotlin] {
        let mut cache = TokenCache::new(lang, Arc::from(block));
        let idx = cache
            .tokens()
            .iter()
            .position(|t| t.kind == SyntaxKind::BLOCK_COMMENT)
            .expect("comment");
        assert_eq!(
            cache.edit(Arc::from(doc), &[ed(star, star, star, 1)]),
            Trivial
        );
        assert_eq!(cache.tokens()[idx].kind, SyntaxKind::DOC_COMMENT);
        assert_matches_fresh_lex(&cache, doc);

        assert_eq!(
            cache.edit(Arc::from(block), &[ed(star, star + 1, star, 0)]),
            Trivial
        );
        assert_eq!(cache.tokens()[idx].kind, SyntaxKind::BLOCK_COMMENT);
        assert_matches_fresh_lex(&cache, block);
    }
}

#[test]
fn single_token_guards_for_kotlin_and_java_escapes() {
    // Kotlin INTERPOLATION_PREFIX guard bypasses Trivial fast path and splices from byte 0.
    let kt_cp = TokenSnapshot::lex(Kotlin, Arc::from("a;"))
        .encode_checkpoints()
        .expect("kotlin initial checkpoint");
    let toks = [
        Token::new(SyntaxKind::INTERPOLATION_PREFIX, 1),
        Token::new(SyntaxKind::WHITESPACE, 3),
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::SEMICOLON, 1),
        Token::new(SyntaxKind::IDENT, 1),
        Token::new(SyntaxKind::SEMICOLON, 1),
    ];
    let synth = raw(Kotlin, "$   a;b;", &toks, &[0, 1, 4, 5, 6, 7], &[], &kt_cp)
        .expect("synthetic snapshot");
    let mut interp = TokenCache::from_snapshot(synth);
    assert_spliced_from_zero(&interp.edit(Arc::from("$    a;b;"), &[ed(2, 3, 2, 2)]));
    assert_matches_fresh_lex(&interp, "$    a;b;");

    // Kotlin backtick/`$` and Java backslash guards bypass single-token fast path.
    let j_esc = "class A { int \\u0061bc = 1; int y = 2; }";
    let c_pos = (j_esc.find("bc").expect("bc") + 1) as u32;
    let j_plain = "class A { int foo = 1; int y = 2; }";
    let mid_o = (j_plain.find("foo").expect("foo") + 1) as u32;
    let splice_cases = [
        (
            Kotlin,
            "val `foo` = 1; val b = 2;",
            "val `bar` = 1; val b = 2;",
            ed(5, 8, 5, 3),
        ),
        (
            Kotlin,
            "val foo = 1; val b = 2;",
            "val f$o = 1; val b = 2;",
            ed(5, 6, 5, 1),
        ),
        (
            Java,
            j_esc,
            "class A { int \\u0061bd = 1; int y = 2; }",
            ed(c_pos, c_pos + 1, c_pos, 1),
        ),
        (
            Java,
            j_plain,
            "class A { int f\\u006fo = 1; int y = 2; }",
            ed(mid_o, mid_o + 1, mid_o, 6),
        ),
    ];
    for (lang, old, new, edit) in &splice_cases {
        assert_spliced_from_zero(&edit_once(*lang, old, new, edit));
    }
    assert_spliced_from_zero(&edit_once(
        Kotlin,
        "val foo = 1; val b = 2;",
        "val f`o = 1; val b = 2;",
        &ed(5, 6, 5, 1),
    ));
}

#[test]
fn single_token_diagnostics_and_checkpoint_shifting() {
    let base_src = "class A { int foo; int bar; }";
    let edited_src = "class A { int foobar; int bar; }";
    let foo = base_src.find("foo").expect("foo") as u32;
    let foo_edit = ed(foo, foo + 3, foo, 6);
    let base = TokenSnapshot::lex(Java, Arc::from(base_src));
    let base_cp = base.encode_checkpoints().expect("checkpoints");

    // 1. Overlapping diagnostic bypasses fast path (splices from byte 0).
    let overlap_diags = [Diagnostic::new(
        DiagnosticKind::JIllegalChar,
        range(foo, foo + 3),
    )];
    let overlap_snap = raw(
        Java,
        base_src,
        base.tokens(),
        base.offsets(),
        &overlap_diags,
        &base_cp,
    )
    .expect("overlapping diagnostic snapshot");
    let mut overlap_cache = TokenCache::from_snapshot(overlap_snap);
    assert_spliced_from_zero(
        &overlap_cache.edit(Arc::from(edited_src), std::slice::from_ref(&foo_edit)),
    );
    assert_matches_fresh_lex(&overlap_cache, edited_src);

    // 2. Prefix diagnostic stays unshifted; suffix diagnostic (with full context) rebases.
    let prefix_diag = Diagnostic::new(DiagnosticKind::JEmptyCharLiteral, range(0, 5));
    let bar = base_src.find("bar").expect("bar") as u32;
    let suffix_diag = full_context_diag(
        range(bar, bar + 3),
        bar,
        bar + 1,
        bar + 2,
        range(bar, bar + 3),
    );
    let diags = [prefix_diag.clone(), suffix_diag.clone()];
    let diag_snap = raw(
        Java,
        base_src,
        base.tokens(),
        base.offsets(),
        &diags,
        &base_cp,
    )
    .expect("prefix+suffix diagnostic snapshot");
    let mut diag_cache = TokenCache::from_snapshot(diag_snap);
    assert_eq!(
        diag_cache.edit(Arc::from(edited_src), &[foo_edit]),
        Replaced {
            old_range: foo..(foo + 3),
            new_range: foo..(foo + 6),
        }
    );
    assert_eq!(diag_cache.diagnostics()[0], prefix_diag);
    assert_eq!(
        diag_cache.diagnostics()[1],
        rebase_diagnostic(&suffix_diag, 3).expect("rebased suffix diagnostic")
    );

    // 3. Checkpoints <= start_idx stay unchanged while checkpoints > start_idx shift.
    let half = "a;".repeat(CHECKPOINT_INTERVAL / 2);
    let cp_old = format!("{half}foo;{half}");
    let cp_new = format!("{half}foobar;{half}");
    let cp_pos = half.len() as u32;
    let mut cp_cache = TokenCache::new(Java, Arc::from(cp_old.as_str()));
    let before_cps = cp_cache.snapshot().checkpoints().to_vec();
    assert_eq!(before_cps.len(), 3);
    assert_eq!(before_cps[1].token_index, CHECKPOINT_INTERVAL);
    assert_eq!(
        cp_cache.edit(
            Arc::from(cp_new.as_str()),
            &[ed(cp_pos, cp_pos + 3, cp_pos, 6)]
        ),
        Replaced {
            old_range: cp_pos..(cp_pos + 3),
            new_range: cp_pos..(cp_pos + 6),
        }
    );
    let after_cps = cp_cache.snapshot().checkpoints();
    assert_eq!(after_cps[0], before_cps[0]);
    assert_eq!(after_cps[1], before_cps[1]);
    assert_eq!(after_cps[2].token_index, before_cps[2].token_index);
    assert_eq!(after_cps[2].byte_offset, before_cps[2].byte_offset + 3);
    assert_matches_fresh_lex(&cp_cache, &cp_new);
}

#[test]
fn splice_checkpoints_deduplicates_close_checkpoints_after_deletion() {
    // 520 tokens -> 5 checkpoints at 0, 128, 256, 384, 512.
    // Deleting 100 tokens (132..232) moves 256 -> 156 (< 64 past 128), dropping it.
    let old = "a;".repeat(260);
    let new = "a;".repeat(210);
    let mut cache = TokenCache::new(Java, Arc::from(old.as_str()));
    assert_eq!(cache.snapshot().checkpoint_count(), 5);

    let res = cache.edit(Arc::from(new.as_str()), &[ed(132, 232, 132, 0)]);
    assert!(matches!(res, Replaced { .. }));
    assert_eq!(cache.snapshot().checkpoint_count(), 4);

    let indices: Vec<usize> = cache
        .snapshot()
        .checkpoints()
        .iter()
        .map(|cp| cp.token_index)
        .collect();
    assert_eq!(indices, vec![0, 128, 284, 412]);
    for cp in cache.snapshot().checkpoints() {
        assert_eq!(cp.byte_offset, cache.offsets()[cp.token_index]);
    }
    assert_matches_fresh_lex(&cache, &new);
}

#[test]
fn kotlin_script_snapshot_and_incremental_edits() {
    let initial = "val foo = 1; val bar = 2";
    let kts_snap = TokenSnapshot::lex(KotlinScript, Arc::from(initial));
    let kt_snap = TokenSnapshot::lex(Kotlin, Arc::from(initial));
    assert_eq!(kts_snap.language(), KotlinScript);
    assert_eq!(kts_snap.tokens(), kt_snap.tokens());
    assert_eq!(kts_snap.offsets(), kt_snap.offsets());
    assert_eq!(kts_snap.diagnostics(), kt_snap.diagnostics());

    let encoded = kts_snap.encode_checkpoints().expect("kts checkpoints");
    assert_eq!(
        rebuild_cp(&kts_snap, &encoded)
            .expect("decode kts")
            .as_ref(),
        kts_snap.as_ref()
    );

    let mut cache = TokenCache::from_snapshot(kts_snap);
    let renamed = "val foobar = 1; val bar = 2";
    assert_eq!(
        cache.edit(Arc::from(renamed), &[ed(4, 7, 4, 6)]),
        Replaced {
            old_range: 4..7,
            new_range: 4..10,
        }
    );
    assert_matches_fresh_lex(&cache, renamed);

    let spaced = "val  foobar = 1; val bar = 2";
    assert_eq!(cache.edit(Arc::from(spaced), &[ed(3, 4, 3, 2)]), Trivial);
    assert_matches_fresh_lex(&cache, spaced);

    let expr = "val  foobar = 1 + 3; val bar = 2";
    let semi = spaced.find(';').expect("semicolon") as u32;
    assert!(matches!(
        cache.edit(Arc::from(expr), &[ed(semi, semi, semi, 4)]),
        Replaced { .. }
    ));
    assert_matches_fresh_lex(&cache, expr);
}

#[test]
fn normalize_edits_rejects_invalid_inputs_and_sorts_valid_batches() {
    let invalid: [(&str, &str, Vec<Edit>); 15] = [
        ("abc", "abc", vec![]),                                     // empty
        ("abcdef", "abcdef", vec![ed(5, 3, 5, 0)]),                 // old_start > old_end
        ("abc", "x", vec![ed(0, 99, 0, 1)]),                        // old_end > old_len
        ("abcdef", "abcdef", vec![ed(1, 4, 1, 3), ed(3, 5, 3, 2)]), // overlap
        ("aαb", "axb", vec![ed(2, 3, 2, 1)]),                       // old_start mid-UTF8
        ("aαb", "axb", vec![ed(1, 2, 1, 1)]),                       // old_end mid-UTF8
        ("abc", "axc", vec![ed(1, 2, 0, 1)]),                       // new_start mismatch
        ("a b c", "aa b cc", vec![ed(0, 1, 0, 2), ed(4, 5, 4, 2)]), // cum new_start mismatch
        ("abc", "xyz", vec![ed(0, 1, 0, 10)]),                      // new_end > new_len
        ("ab", "aα", vec![ed(1, 1, 1, 1)]),                         // new_end mid-UTF8
        ("αbc", "aαc", vec![ed(0, 2, 0, 1), ed(3, 4, 2, 1)]),       // new_start mid-UTF8
        ("abcd", "zbcd", vec![ed(2, 3, 2, 1)]),                     // prefix mismatch
        ("a b c", "x Z y", vec![ed(0, 1, 0, 1), ed(4, 5, 4, 1)]),   // gap mismatch
        ("abcd", "axcde", vec![ed(1, 2, 1, 1)]),                    // delta mismatch
        ("abcd", "axcz", vec![ed(1, 2, 1, 1)]),                     // suffix mismatch
    ];
    for (old, new, edits) in &invalid {
        assert!(
            normalize_edits(old, new, edits).is_none(),
            "{old:?} -> {new:?}"
        );
    }

    assert_eq!(
        normalize_edits("a b c", "aa b ccc", &[ed(4, 5, 5, 3), ed(0, 1, 0, 2)]),
        Some(NormalizedEdit {
            old_start: 0,
            old_end: 5,
            new_start: 0,
            new_end: 8,
            delta: 3,
        })
    );
}
