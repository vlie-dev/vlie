// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use proptest::prelude::*;
use vlie_common::Language;

use crate::lexer::java_cursor::JavaLexerState;
use crate::lexer::kotlin::KotlinLexerState;

use super::edit::{NormalizedEdit, normalize_edits};
use super::{
    CHECKPOINT_INTERVAL, Edit, EditResult, LexerState, TokenCache, TokenSnapshot,
    token_stream_in_range,
};

fn edit(old_start: u32, old_end: u32, new_start: u32, new_len: u32) -> Edit {
    Edit {
        old_start,
        old_end,
        new_start,
        new_len,
    }
}

/// Assert `cache` matches a fresh full lex of `expected_source` in source,
/// tokens, offsets, and lexer diagnostics, plus internal checkpoint invariants.
fn assert_matches_fresh_lex(cache: &TokenCache, expected_source: &str) {
    let language = cache.language();
    assert_eq!(cache.source(), expected_source, "{language:?}");
    let Some(lexed) = token_stream_in_range(language, expected_source, 0..expected_source.len())
    else {
        assert!(cache.tokens().is_empty());
        assert!(cache.offsets().is_empty());
        assert!(cache.diagnostics().is_empty());
        return;
    };

    let mut expected_offsets = Vec::with_capacity(lexed.tokens.len());
    let mut offset = 0u32;
    for tok in &lexed.tokens {
        expected_offsets.push(offset);
        offset += tok.len;
    }

    assert_eq!(
        cache.tokens(),
        lexed.tokens.as_slice(),
        "{language:?} {expected_source:?}"
    );
    assert_eq!(
        cache.offsets(),
        expected_offsets.as_slice(),
        "{language:?} {expected_source:?}"
    );
    assert_eq!(
        cache.diagnostics(),
        lexed.diagnostics.as_slice(),
        "{language:?} {expected_source:?}"
    );

    let cps = cache.snapshot().checkpoints();
    if cache.tokens().is_empty() {
        assert!(cps.is_empty(), "empty snapshot must hold no checkpoints");
    } else {
        assert_eq!(cps[0].token_index, 0);
        assert_eq!(cps[0].byte_offset, 0);
        for pair in cps.windows(2) {
            assert!(pair[0].token_index < pair[1].token_index);
            assert!(pair[0].byte_offset < pair[1].byte_offset);
        }
        for cp in cps {
            assert!(cp.token_index < cache.tokens().len());
            assert_eq!(cache.offsets()[cp.token_index], cp.byte_offset);
        }
    }
}

fn apply_edits(language: Language, old: &str, new: &str, edits: &[Edit]) -> EditResult {
    let mut cache = TokenCache::new(language, Arc::from(old));
    let before = Arc::clone(cache.snapshot());
    let result = cache.edit(Arc::from(new), edits);
    assert_matches_fresh_lex(&cache, new);
    assert_eq!(before.source(), old);
    result
}

fn apply_java(old: &str, new: &str, e: Edit) -> EditResult {
    apply_edits(Language::Java, old, new, &[e])
}

#[test]
fn snapshot_accessors_and_immutability() {
    assert_eq!(CHECKPOINT_INTERVAL, 128);
    for language in [Language::Java, Language::Kotlin] {
        let empty = TokenCache::new(language, Arc::from(""));
        assert_eq!(empty.byte_range(), 0..0);
        assert!(empty.tokens().is_empty());
        assert!(empty.token_at_offset(0).is_none());
    }

    let mut cache = TokenCache::new(Language::Java, Arc::from("package foo;"));
    assert_matches_fresh_lex(&cache, "package foo;");
    assert_eq!(cache.language(), Language::Java);
    assert_eq!(cache.byte_range(), 0..12);
    assert_eq!(cache.token_offset(2), 8);
    assert_eq!(cache.token_at_offset(8).unwrap().0, 2);
    assert!(cache.token_at_offset(12).is_none());

    let snap = Arc::clone(cache.snapshot());
    let res = cache.edit(Arc::from("package bar;"), &[edit(8, 11, 8, 3)]);
    assert_eq!(
        res,
        EditResult::Replaced {
            old_range: 8..11,
            new_range: 8..11,
        }
    );
    assert_eq!(snap.source(), "package foo;");
    assert_matches_fresh_lex(&cache, "package bar;");
}

#[test]
fn normalize_edits_validates_coalesces_and_rejects_stale_gaps() {
    assert!(normalize_edits("abc", "abc", &[]).is_none());
    assert_eq!(
        normalize_edits("abc def", "abXXef", &[edit(2, 5, 2, 2)]),
        Some(NormalizedEdit {
            old_start: 2,
            old_end: 5,
            new_start: 2,
            new_end: 4,
            delta: -1,
        })
    );

    let old = "class A { int a; int b; }";
    let new = "class A { int a1; int b1; }";
    assert_eq!(
        normalize_edits(old, new, &[edit(22, 22, 23, 1), edit(15, 15, 15, 1)]),
        Some(NormalizedEdit {
            old_start: 15,
            old_end: 22,
            new_start: 15,
            new_end: 24,
            delta: 2,
        })
    );

    assert!(
        normalize_edits(
            "01234567890123456789",
            "01234567890123456789",
            &[edit(2, 8, 2, 6), edit(5, 10, 5, 5)]
        )
        .is_none()
    );
    assert!(normalize_edits(old, new, &[edit(15, 15, 15, 1), edit(22, 22, 22, 1)]).is_none());
    assert!(normalize_edits("int α;", "int β;", &[edit(5, 6, 5, 1)]).is_none());
    assert!(
        normalize_edits(
            "class A { int x = 1; }",
            "class B { int x = 2; }",
            &[edit(18, 19, 18, 1)]
        )
        .is_none()
    );
    assert!(
        normalize_edits(
            "a b c; d e f g h;",
            "x Z y; d e f g h;",
            &[edit(0, 1, 0, 1), edit(4, 5, 4, 1)],
        )
        .is_none()
    );
}

#[test]
fn kotlin_forced_non_initial_checkpoint_restart_and_rebased_reuse() {
    // `"a + "` is 4 tokens: 35 reps = 140 tokens (> 128, < 256), so edit1 restarts
    // at non-initial checkpoint 1 and edit2 restarts at rebased checkpoint 2.
    let mut src = String::from("val s = \"${ \"${ ");
    for _ in 0..35 {
        src.push_str("a + ");
    }
    let edit1_pos = src.len();
    src.push_str("foo + bar + ");
    for _ in 0..35 {
        src.push_str("c + ");
    }
    let edit2_pos = src.len();
    src.push_str("qux + zap }\" }\" ; val tail = 1");

    let mut cache = TokenCache::new(Language::Kotlin, Arc::from(src.as_str()));
    assert!(cache.snapshot().checkpoint_count() >= 3);
    let cp1 = &cache.snapshot().checkpoints()[1];
    assert!(cp1.byte_offset > 0);
    assert_ne!(cp1.state, LexerState::Kotlin(KotlinLexerState::initial()));
    let cp1_byte = cp1.byte_offset;

    // Multi-token edit (`foo + bar` -> `baz1 - qux2`) bypasses the single-token
    // fast path, forcing a restart at non-initial checkpoint 1 with suffix reuse.
    let mut next1 = src.clone();
    next1.replace_range(edit1_pos..edit1_pos + 9, "baz1 - qux2");
    let res1 = cache.edit(
        Arc::from(next1.as_str()),
        &[edit(
            edit1_pos as u32,
            (edit1_pos + 9) as u32,
            edit1_pos as u32,
            11,
        )],
    );
    assert_matches_fresh_lex(&cache, &next1);
    let EditResult::Replaced {
        old_range,
        new_range,
    } = res1
    else {
        panic!("expected checkpoint-restarted Replaced, got {res1:?}");
    };
    assert_eq!(old_range.start, cp1_byte);
    assert!(old_range.end < src.len() as u32, "suffix must be reused");
    assert_eq!(new_range.start, cp1_byte);

    // Second multi-token edit after rebased checkpoint 2 exercises rebased state.
    let rebased_cp2_byte = cache.snapshot().checkpoints()[2].byte_offset;
    assert!(rebased_cp2_byte > cp1_byte);
    let edit2_shifted = edit2_pos + 2;
    let mut next2 = next1.clone();
    next2.replace_range(edit2_shifted..edit2_shifted + 9, "m1 * n2");
    let res2 = cache.edit(
        Arc::from(next2.as_str()),
        &[edit(
            edit2_shifted as u32,
            (edit2_shifted + 9) as u32,
            edit2_shifted as u32,
            7,
        )],
    );
    assert_matches_fresh_lex(&cache, &next2);
    let EditResult::Replaced { old_range: r2, .. } = res2 else {
        panic!("expected rebased-checkpoint Replaced, got {res2:?}");
    };
    assert_eq!(r2.start, rebased_cp2_byte);
    assert!(r2.end < next1.len() as u32);

    // Multi-dollar interpolation forced checkpoint restart (`foo + bar` -> `x1 - y2`).
    let mut md = String::from("val s = $$\"$${ ");
    for _ in 0..35 {
        md.push_str("a + ");
    }
    let md_pos = md.len();
    md.push_str("foo + bar }\" ; val tail = 1");
    let md_cache = TokenCache::new(Language::Kotlin, Arc::from(md.as_str()));
    let md_cp1_byte = md_cache.snapshot().checkpoints()[1].byte_offset;
    let mut md_next = md.clone();
    md_next.replace_range(md_pos..md_pos + 9, "x1 - y2");
    let md_res = apply_edits(
        Language::Kotlin,
        &md,
        &md_next,
        &[edit(md_pos as u32, (md_pos + 9) as u32, md_pos as u32, 7)],
    );
    let EditResult::Replaced {
        old_range: md_r, ..
    } = md_res
    else {
        panic!("expected multi-dollar checkpoint Replaced, got {md_res:?}");
    };
    assert_eq!(md_r.start, md_cp1_byte);
    assert!(md_r.end < md.len() as u32);

    // Stack-changing edit past checkpoint 1: inserting `}` closes the inner
    // interpolation early and resynchronizes at the closing quote, reusing the
    // trailing suffix.
    let mut closed = src.clone();
    closed.insert(edit1_pos, '}');
    let closed_res = apply_edits(
        Language::Kotlin,
        &src,
        &closed,
        &[edit(
            edit1_pos as u32,
            edit1_pos as u32,
            edit1_pos as u32,
            1,
        )],
    );
    let EditResult::Replaced {
        old_range: closed_r,
        ..
    } = closed_res
    else {
        panic!("expected stack-changing checkpoint Replaced, got {closed_res:?}");
    };
    assert_eq!(closed_r.start, cp1_byte);
    assert!(
        closed_r.end < src.len() as u32,
        "trailing suffix must be reused"
    );
}

#[test]
fn java_forced_non_initial_checkpoint_restart_and_escapes() {
    // Tokens 0..126 are `a;` * 63, token 126 is `;`, token 127 is `\`, token 128 is `\`,
    // token 129 is `u0041`. Losing `was_backslash` on restart at token 128 would decode
    // `\u0041` as `A` instead of paired `\` + `u0041` and fail fresh-lex equivalence.
    let mut src = "a;".repeat(63);
    src.push_str(";\\\\u0041; int foo = 1; int tail = 2;");
    let cache = TokenCache::new(Language::Java, Arc::from(src.as_str()));
    let cp1 = &cache.snapshot().checkpoints()[1];
    assert_eq!(cp1.token_index, CHECKPOINT_INTERVAL);
    assert_eq!(
        cp1.state,
        LexerState::Java(JavaLexerState {
            was_backslash: true,
            was_unicode_escape: false,
            in_escape_tail: false,
        })
    );
    let cp1_byte = cp1.byte_offset;

    let edit_pos = src.find("int foo").unwrap();
    let mut next = src.clone();
    next.replace_range(edit_pos..edit_pos + 7, "long bar");
    let res = apply_java(
        &src,
        &next,
        edit(edit_pos as u32, (edit_pos + 7) as u32, edit_pos as u32, 8),
    );
    let EditResult::Replaced { old_range, .. } = res else {
        panic!("expected non-initial Java checkpoint Replaced, got {res:?}");
    };
    assert_eq!(old_range.start, cp1_byte);
    assert!(old_range.end < src.len() as u32);

    // Checkpoint 1 at token 128 (`u12`) has `in_escape_tail == true`. Editing `int x`
    // at token 131 makes checkpoint 1 the nearest candidate (`128 <= 131 - 2`), proving
    // `find_restartable_checkpoint` skips it and restarts at checkpoint 0 with suffix reuse.
    let mut tail_src = "a;".repeat(63);
    tail_src.push_str(";\\u12; int x = 1; int tail = 2;");
    let tail_cache = TokenCache::new(Language::Java, Arc::from(tail_src.as_str()));
    assert!(
        !tail_cache.snapshot().checkpoints()[1]
            .state
            .is_restartable()
    );
    let edit_x = tail_src.find("int x").unwrap();
    let mut tail_next = tail_src.clone();
    tail_next.replace_range(edit_x..edit_x + 5, "long y");
    let tail_res = apply_java(
        &tail_src,
        &tail_next,
        edit(edit_x as u32, (edit_x + 5) as u32, edit_x as u32, 6),
    );
    let EditResult::Replaced {
        old_range: tail_r, ..
    } = tail_res
    else {
        panic!("expected skipped-checkpoint Replaced, got {tail_res:?}");
    };
    assert_eq!(tail_r.start, 0);
    assert!(tail_r.end < tail_src.len() as u32);

    let p = "a;".repeat(70);
    let at = p.len();
    apply_java(
        &format!("{p}\\\\u0041; int x;"),
        &format!("{p}\\u0041; int x;"),
        edit(at as u32, (at + 1) as u32, at as u32, 0),
    );
    apply_java(
        &format!("{p}\\u005c\\u0041; int x;"),
        &format!("{p}\\u005c\\\\u0041; int x;"),
        edit((at + 6) as u32, (at + 6) as u32, (at + 6) as u32, 1),
    );
    apply_java(
        &format!("{p}\\u12; int x;"),
        &format!("{p}\\u12é int x;"),
        edit(
            (at + 4) as u32,
            (at + 5) as u32,
            (at + 4) as u32,
            "é".len() as u32,
        ),
    );
    apply_java(
        &format!("{p}\\uD83D; int x;"),
        &format!("{p}\\uD83D\\uDC00; int x;"),
        edit((at + 6) as u32, (at + 6) as u32, (at + 6) as u32, 6),
    );
}

/// An edit that opens or closes a string, a template or a comment changes the
/// mode that every token below it is lexed in, so the cache keeps none of
/// them, however many checkpoints lie between (REQ-1651).
#[test]
fn a_mode_change_above_cached_tokens_reaches_all_of_them() {
    let java = (Language::Java, "    int first = 1; char c = 'x'; /* n */\n");
    let kotlin = (
        Language::Kotlin,
        "    val first = 1; val c = \"x\" /* n */\n",
    );
    for ((language, line), openers) in [
        (java, ["\"\"\"\n", "/*", "/**", "\"", "//"].as_slice()),
        (
            kotlin,
            ["\"\"\"", "/*", "\"\"\"${", "\"${", "\"", "`"].as_slice(),
        ),
    ] {
        let plain = line.repeat(200);
        for at in [0, line.len() * 3 + 4, line.len() * 100 + 4] {
            for opener in openers {
                let mut opened = plain.clone();
                opened.insert_str(at, opener);
                let (start, len) = (at as u32, opener.len() as u32);
                apply_edits(language, &plain, &opened, &[edit(start, start, start, len)]);
                apply_edits(
                    language,
                    &opened,
                    &plain,
                    &[edit(start, start + len, start, 0)],
                );
            }
        }
    }
}

/// Checkpoints inside templates that open without end don't each keep the
/// whole stack: the stored state stays smaller than the text, and an edit
/// inside the nest still gives a fresh lex's tokens.
#[test]
fn checkpoints_of_deeply_nested_templates_stay_small() {
    let source = "\"${".repeat(10_000);
    let mut cache = TokenCache::new(Language::Kotlin, Arc::from(source.as_str()));
    let hash = vlie_common::ContentHash::of(&source);
    let stored = cache.snapshot().to_salsa_snapshot(hash, hash).unwrap();
    assert!(
        stored.checkpoints.len() < source.len(),
        "{} bytes of checkpoints for {} bytes of text",
        stored.checkpoints.len(),
        source.len()
    );

    for at in [150, 15_000] {
        let mut next = cache.source().to_owned();
        next.insert_str(at, "a + b");
        cache.edit(
            Arc::from(next.as_str()),
            &[edit(at as u32, at as u32, at as u32, 5)],
        );
        assert_matches_fresh_lex(&cache, &next);
    }
}

#[test]
fn salsa_snapshot_checkpoint_codec_round_trips_non_default_states_and_rejects_invalid_bytes() {
    use vlie_common::ContentHash;

    // 1. Kotlin nested SingleLineString interpolation stack with brace_depth > 0.
    let mut nested_single = String::from("val s = \"${ \"${ ");
    for _ in 0..35 {
        nested_single.push_str("a + ");
    }
    nested_single.push_str("foo }\" }\"");

    // 2. Kotlin MultiLineString interpolation with nested braces.
    let mut nested_multi = String::from("val m = \"\"\"${ run { ");
    for _ in 0..35 {
        nested_multi.push_str("a + ");
    }
    nested_multi.push_str("foo } }\"\"\"");

    // 3. Kotlin multi-dollar interpolation (`dollar_count == 2`) plus a checkpoint
    //    landing right after `INTERPOLATION_PREFIX` (`pending_dollar_count == 2`).
    let mut multi_dollar = String::from("val d = $$\"$${ ");
    for _ in 0..35 {
        multi_dollar.push_str("a + ");
    }
    multi_dollar.push_str("foo }\"");
    // 63 * 2 = 126 tokens (`a;` * 63) + `;` (126) + `$$` INTERPOLATION_PREFIX (127)
    // puts token 128 at `"` with `pending_dollar_count == 2`.
    let mut pending_prefix = "a;".repeat(63);
    pending_prefix.push_str(";$$\"hello\"");

    // 4. Java `was_backslash: true`, `in_escape_tail: true`, and `was_unicode_escape: true`.
    let mut java_backslash = "a;".repeat(63);
    java_backslash.push_str(";\\\\u0041; int x = 1;");

    let mut java_escape_tail = "a;".repeat(63);
    java_escape_tail.push_str(";\\u12; int x = 1;");

    let mut java_unicode_backslash = "a;".repeat(63);
    java_unicode_backslash.push_str(";\\u005c\\u0041; int x = 1;");

    let cases = [
        (
            "kotlin nested single-line template",
            Language::Kotlin,
            nested_single,
        ),
        ("kotlin multiline template", Language::Kotlin, nested_multi),
        (
            "kotlin multi-dollar template",
            Language::Kotlin,
            multi_dollar,
        ),
        (
            "kotlin pending dollar prefix",
            Language::Kotlin,
            pending_prefix,
        ),
        ("java was_backslash", Language::Java, java_backslash),
        ("java in_escape_tail", Language::Java, java_escape_tail),
        (
            "java was_unicode_escape",
            Language::Java,
            java_unicode_backslash,
        ),
    ];

    for (label, language, src) in &cases {
        let original = TokenSnapshot::lex(*language, Arc::from(src.as_str()));
        assert!(
            original.checkpoint_count() >= 2,
            "{label}: expected non-initial checkpoint"
        );
        let cp1 = &original.checkpoints()[1];
        match language {
            Language::Java => assert_ne!(
                cp1.state,
                LexerState::Java(JavaLexerState::INITIAL),
                "{label}: checkpoint 1 must carry non-default Java state"
            ),
            Language::Kotlin | Language::KotlinScript => assert_ne!(
                cp1.state,
                LexerState::Kotlin(KotlinLexerState::initial()),
                "{label}: checkpoint 1 must carry non-default Kotlin state"
            ),
            _ => {}
        }

        let hash = ContentHash::of(src);
        let encoded = original
            .to_salsa_snapshot(hash, hash)
            .expect("valid snapshot must encode");
        let decoded =
            TokenSnapshot::from_salsa_snapshot(&encoded).expect("encoded snapshot must decode");
        assert_eq!(
            *decoded, *original,
            "{label}: round trip lost checkpoint state"
        );
    }

    // Reject branches: construct a valid 2-checkpoint Java and Kotlin snapshot and
    // corrupt each field in turn.
    let java_src = format!("{}; int x = 1;", "a;".repeat(70));
    let java_snap = TokenSnapshot::lex(Language::Java, Arc::from(java_src.as_str()));
    let java_hash = ContentHash::of(&java_src);
    let java_encoded = java_snap.to_salsa_snapshot(java_hash, java_hash).unwrap();
    assert!(java_snap.checkpoint_count() >= 2);

    let kt_src = cases[0].2.as_str();
    let kt_snap = TokenSnapshot::lex(Language::Kotlin, Arc::from(kt_src));
    let kt_hash = ContentHash::of(kt_src);
    let kt_encoded = kt_snap.to_salsa_snapshot(kt_hash, kt_hash).unwrap();
    assert!(kt_snap.checkpoint_count() >= 2);

    // Wrong format version.
    let mut bad = java_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    bytes[0] = 2;
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    // Bad state tag (Kotlin tag in Java snapshot, Java tag in Kotlin snapshot, unknown tag).
    for (encoded, bad_tag) in [
        (&java_encoded, 1u8),
        (&java_encoded, 9u8),
        (&kt_encoded, 0u8),
    ] {
        let mut bad = encoded.clone();
        let mut bytes = bad.checkpoints.to_vec();
        // Header is 1 version + 4 count; first checkpoint is 4 token_index + 4 byte_offset + 1 tag.
        bytes[13] = bad_tag;
        bad.checkpoints = bytes.into();
        assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());
    }

    // Invalid Java state bitfield (reserved upper bits set).
    let mut bad = java_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    bytes[14] = 0b1000;
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    // Invalid Kotlin mode tag (tag 3) and invalid `at_file_start` byte (2).
    let mut bad = kt_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    bytes[14] = 3;
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    let mut bad = kt_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    // Checkpoint 0 has Mode::Normal (1 byte), brace_depth (4 bytes), pending_dollar_count (4 bytes),
    // then `at_file_start` at byte offset 14 + 1 + 4 + 4 = 23.
    bytes[23] = 2;
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    // Truncated bytes at every prefix shorter than the full encoding.
    for cut in [0, 1, 4, 5, 13, 14, java_encoded.checkpoints.len() - 1] {
        let mut bad = java_encoded.clone();
        bad.checkpoints = Arc::from(&java_encoded.checkpoints[..cut]);
        assert!(
            TokenSnapshot::from_salsa_snapshot(&bad).is_none(),
            "Java truncation at {cut} must be rejected"
        );
    }
    for cut in [0, 14, 24, kt_encoded.checkpoints.len() - 1] {
        let mut bad = kt_encoded.clone();
        bad.checkpoints = Arc::from(&kt_encoded.checkpoints[..cut]);
        assert!(
            TokenSnapshot::from_salsa_snapshot(&bad).is_none(),
            "Kotlin truncation at {cut} must be rejected"
        );
    }

    // Trailing garbage byte.
    let mut bad = java_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    bytes.push(0);
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    // Checkpoints out of order (duplicate `(0, 0)` as checkpoint 1).
    let mut bad = java_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    // Java checkpoint 0 is bytes 5..15 (10 bytes); checkpoint 1 starts at byte 15.
    bytes[15..19].copy_from_slice(&0u32.to_le_bytes());
    bytes[19..23].copy_from_slice(&0u32.to_le_bytes());
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    // First checkpoint not at `(0, 0)`.
    let mut bad = java_encoded.clone();
    let mut bytes = bad.checkpoints.to_vec();
    let tok1_offset = java_snap.offsets()[1];
    bytes[5..9].copy_from_slice(&1u32.to_le_bytes());
    bytes[9..13].copy_from_slice(&tok1_offset.to_le_bytes());
    bad.checkpoints = bytes.into();
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());

    // Empty checkpoint list for non-empty token stream.
    let mut bad = java_encoded;
    bad.checkpoints = Arc::from([1u8, 0, 0, 0, 0]);
    assert!(TokenSnapshot::from_salsa_snapshot(&bad).is_none());
}

#[test]
fn sequential_edits_preserve_exact_equivalence_and_checkpoints() {
    let mut src = String::from("class A {\n");
    for i in 0..90 {
        src.push_str(&format!("    int v{i} = {i};\n"));
    }
    src.push_str("}\n");

    let mut cache = TokenCache::new(Language::Java, Arc::from(src.as_str()));
    assert!(cache.snapshot().checkpoint_count() >= 4);
    for &(start, end, text) in &[
        (20, 20, "  "),
        (35, 37, "999"),
        (10, 10, "/* comment */ "),
        (15, 22, "updated"),
        (200, 205, ""),
        (200, 200, "int extra = 42; "),
        (500, 503, "foo"),
        (500, 503, "bar"),
    ] {
        let mut next = src.clone();
        next.replace_range(start..end, text);
        let _ = cache.edit(
            Arc::from(next.as_str()),
            &[edit(
                start as u32,
                end as u32,
                start as u32,
                text.len() as u32,
            )],
        );
        assert_matches_fresh_lex(&cache, &next);
        src = next;
    }
}

fn arb_unicode_source() -> impl Strategy<Value = String> {
    let pieces = prop_oneof![
        Just("a".to_string()),
        Just("u12".to_string()),
        Just("int ".to_string()),
        Just("val ".to_string()),
        Just("as".to_string()),
        Just(" ".to_string()),
        Just("\t".to_string()),
        Just("\n".to_string()),
        Just("\r\n".to_string()),
        Just("\u{000B}".to_string()),
        Just("\u{000C}".to_string()),
        Just("\u{0085}".to_string()),
        Just("\u{2028}".to_string()),
        Just("\u{FEFF}".to_string()),
        Just("//".to_string()),
        Just("/*".to_string()),
        Just("/**".to_string()),
        Just("*/".to_string()),
        Just("\"".to_string()),
        Just("\"\"\"".to_string()),
        Just("'".to_string()),
        Just("`".to_string()),
        Just("$".to_string()),
        Just("$$".to_string()),
        Just("${".to_string()),
        Just("{".to_string()),
        Just("}".to_string()),
        Just(".".to_string()),
        Just("..".to_string()),
        Just("?:".to_string()),
        Just("?".to_string()),
        Just(";".to_string()),
        Just("#!".to_string()),
        Just("\\".to_string()),
        Just("\\u0041".to_string()),
        Just("\\u005c".to_string()),
        Just("\\uD83D".to_string()),
        Just("\\uDC00".to_string()),
        Just("\\u12".to_string()),
        Just("\u{001A}".to_string()),
        Just("é".to_string()),
        Just("中".to_string()),
        Just("🦀".to_string()),
        Just("٤".to_string()),
        Just("Ⅰ".to_string()),
        any::<char>().prop_map(|c| c.to_string()),
    ];
    prop::collection::vec(pieces, 0..80).prop_map(|v| v.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn prop_arbitrary_unicode_edits_match_fresh_lex(
        is_kotlin in any::<bool>(),
        initial in arb_unicode_source(),
        edits in prop::collection::vec((any::<usize>(), 0usize..12, arb_unicode_source()), 1..=4),
    ) {
        let language = if is_kotlin { Language::Kotlin } else { Language::Java };
        let mut current = initial;
        let mut cache = TokenCache::new(language, Arc::from(current.as_str()));
        assert_matches_fresh_lex(&cache, &current);

        for (start_seed, del_chars, inserted) in edits {
            let boundaries: Vec<usize> = current
                .char_indices()
                .map(|(i, _)| i)
                .chain(std::iter::once(current.len()))
                .collect();
            let start_idx = start_seed % boundaries.len();
            let end_idx = (start_idx + del_chars).min(boundaries.len() - 1);
            let old_start = boundaries[start_idx];
            let old_end = boundaries[end_idx];

            let mut next = String::with_capacity(
                current.len() - (old_end - old_start) + inserted.len(),
            );
            next.push_str(&current[..old_start]);
            next.push_str(&inserted);
            next.push_str(&current[old_end..]);

            let e = edit(old_start as u32, old_end as u32, old_start as u32, inserted.len() as u32);
            let _ = cache.edit(Arc::from(next.as_str()), &[e]);
            assert_matches_fresh_lex(&cache, &next);
            current = next;
        }
    }

    #[test]
    fn prop_checkpoint_spanning_unicode_edits_match_fresh_lex(
        is_kotlin in any::<bool>(),
        prefix_reps in 65usize..75,
        mid in arb_unicode_source(),
        del_chars in 0usize..10,
        start_seed in any::<usize>(),
        inserted in arb_unicode_source(),
    ) {
        let language = if is_kotlin { Language::Kotlin } else { Language::Java };
        let mut current = "a;".repeat(prefix_reps);
        let mid_start = current.len();
        current.push_str(&mid);
        let mid_end = current.len();
        current.push_str(&"b;".repeat(prefix_reps));

        let boundaries: Vec<usize> = current[mid_start..mid_end]
            .char_indices()
            .map(|(i, _)| mid_start + i)
            .chain(std::iter::once(mid_end))
            .collect();
        let start_idx = start_seed % boundaries.len();
        let end_idx = (start_idx + del_chars).min(boundaries.len() - 1);
        let old_start = boundaries[start_idx];
        let old_end = boundaries[end_idx];

        let mut next = String::with_capacity(
            current.len() - (old_end - old_start) + inserted.len(),
        );
        next.push_str(&current[..old_start]);
        next.push_str(&inserted);
        next.push_str(&current[old_end..]);

        let e = edit(old_start as u32, old_end as u32, old_start as u32, inserted.len() as u32);
        let mut cache = TokenCache::new(language, Arc::from(current.as_str()));
        let _ = cache.edit(Arc::from(next.as_str()), &[e]);
        assert_matches_fresh_lex(&cache, &next);
    }
}
