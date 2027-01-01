// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Incremental token-cache wiring tests for [`vlie_parse_queries::queries::edit_open_document`] and
//! `lexed` (`REQ-6215`).

use std::fmt::Write as _;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use salsa::{Durability, Setter as _};
use smol_str::SmolStr;
use vlie_core::{ContentHash, FileId, Language, Undecodable, UndecodableSequence};
use vlie_salsa::{
    AvailabilityLevel, ReparseBase, SourceFile, TokenCacheSnapshot, VfsChange, VlieDatabase,
    apply_vfs_changes,
};

use vlie_parse_queries::queries::{
    diet_cst, edit_open_document, full_cst, lexed, lexer_diagnostics, parse_text,
};
use vlie_parse_queries::token_cache::TokenSnapshot;
use vlie_parse_queries::{ParseMode, TextEdit};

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

fn large_source(language: Language) -> String {
    let mut out = String::new();
    match language {
        Language::Java => {
            out.push_str("class Big {\n");
            for i in 0..220 {
                let _ = writeln!(out, "    int field{i} = {i};");
            }
            out.push_str("    int targetField = 42;\n");
            out.push_str(
                "    int compute() {\n        int localVal = 1;\n        return localVal;\n    }\n",
            );
            out.push_str("}\n");
        }
        Language::Kotlin => {
            out.push_str("class Big {\n");
            for i in 0..220 {
                let _ = writeln!(out, "    val field{i}: Int = {i}");
            }
            out.push_str("    val targetField: Int = 42\n");
            out.push_str("    fun compute(): Int {\n        val localVal = 1\n        return localVal\n    }\n");
            out.push_str("}\n");
        }
        Language::KotlinScript => {
            for i in 0..220 {
                let _ = writeln!(out, "val field{i}: Int = {i}");
            }
            out.push_str("val targetField: Int = 42\n");
            out.push_str("fun compute(): Int {\n    val localVal = 1\n    return localVal\n}\n");
        }
        _ => {}
    }
    out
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

fn replace_substring(source: &str, needle: &str, replacement: &str) -> TextEdit {
    let start = source.find(needle).expect("needle present in source");
    TextEdit::new(
        TextRange::at(
            TextSize::try_from(start).unwrap(),
            TextSize::try_from(needle.len()).unwrap(),
        ),
        replacement,
    )
}

/// REQ-6215: a single-character edit on an open Java, Kotlin, or KotlinScript
/// document updates the cached token snapshot instead of re-lexing the file,
/// both outside and inside bodies and across checkpoint-restart edits, and
/// matches a fresh lex and parse.
#[test]
fn single_character_edit_lexes_only_affected_range_and_matches_fresh_lex() {
    for (id, language, path) in [
        (1, Language::Java, "Big.java"),
        (2, Language::Kotlin, "Big.kt"),
        (3, Language::KotlinScript, "big.kts"),
    ] {
        let mut db = setup_db();
        let source = large_source(language);
        let sf = add_file(&mut db, id, path, &source, language);

        let initial_lex = lexed(&db, sf);
        let total_tokens = initial_lex.tokens().len() as u64;
        assert!(
            total_tokens > 1_500,
            "{language:?}: fixture must span multiple checkpoints, got {total_tokens}"
        );
        let _ = (
            lexer_diagnostics(&db, sf),
            diet_cst(&db, sf),
            full_cst(&db, sf),
        );

        // 1. Single-character edit outside any method body (full_cst/diet_cst
        //    fall back to `run_parser`, which consumes `lexed` directly).
        let edit_field = replace_substring(&source, "targetField", "targetFielx");
        let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        edit_open_document(&mut db, sf, &edit_field);
        let after_lex = lexed(&db, sf);
        let _ = (
            lexer_diagnostics(&db, sf),
            diet_cst(&db, sf),
            full_cst(&db, sf),
        );
        let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

        let base = sf.reparse_base(&db).expect("edit installs reparse_base");
        let base_tokens = base.tokens.as_ref().expect("edit installs token snapshot");
        assert!(
            Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens),
            "{language:?}: lexed must reuse ReparseBase's token slice without re-lexing"
        );
        assert!(
            delta < total_tokens / 10,
            "{language:?}: single-char field edit lexed {delta} tokens out of {total_tokens}"
        );
        assert_matches_fresh(&db, sf, path);

        // 2. Single-character edit inside a method/function body.
        let current = sf.content(&db).to_string();
        let edit_body = replace_substring(&current, "localVal", "localVar");
        let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        edit_open_document(&mut db, sf, &edit_body);
        let after_lex = lexed(&db, sf);
        let _ = lexer_diagnostics(&db, sf);
        let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

        let base = sf
            .reparse_base(&db)
            .expect("body edit installs reparse_base");
        let base_tokens = base
            .tokens
            .as_ref()
            .expect("body edit installs token snapshot");
        assert!(
            Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens),
            "{language:?}: lexed must reuse ReparseBase's token slice after body edit"
        );
        assert!(
            delta < total_tokens / 10,
            "{language:?}: single-char body edit lexed {delta} tokens out of {total_tokens}"
        );
        assert_matches_fresh(&db, sf, path);

        // 3. Single-character insertion that splits one identifier into two
        //    tokens, exercising stateful checkpoint restart and suffix splice.
        let current = sf.content(&db).to_string();
        let edit_split = replace_substring(&current, "targetFielx", "target Fielx");
        let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        edit_open_document(&mut db, sf, &edit_split);
        let after_lex = lexed(&db, sf);
        let _ = lexer_diagnostics(&db, sf);
        let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

        let base = sf
            .reparse_base(&db)
            .expect("split edit installs reparse_base");
        let base_tokens = base
            .tokens
            .as_ref()
            .expect("split edit installs token snapshot");
        assert!(
            Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens),
            "{language:?}: lexed must reuse spliced snapshot from ReparseBase"
        );
        assert!(
            delta < total_tokens / 4,
            "{language:?}: checkpoint-splice edit lexed {delta} tokens out of {total_tokens}"
        );
        assert_matches_fresh(&db, sf, path);
    }
}

/// Sibling check: `module-info.java` never uses body reparse, so both parse
/// queries consume `lexed`; a single-character edit still lexes only the
/// affected token.
#[test]
fn module_info_single_character_edit_reuses_token_cache_and_matches_fresh_lex() {
    let mut source = String::from("module com.example.big {\n");
    for i in 0..220 {
        let _ = writeln!(source, "    exports com.example.pkg{i};");
    }
    source.push_str("    exports com.example.targetPkg;\n}\n");

    let mut db = setup_db();
    let sf = add_file(&mut db, 10, "m/module-info.java", &source, Language::Java);
    let total_tokens = lexed(&db, sf).tokens().len() as u64;
    assert!(total_tokens > 1_500);
    let _ = (diet_cst(&db, sf), full_cst(&db, sf));

    let edit = replace_substring(&source, "targetPkg", "targetPkx");
    let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
    edit_open_document(&mut db, sf, &edit);
    let after_lex = lexed(&db, sf);
    let _ = (
        lexer_diagnostics(&db, sf),
        diet_cst(&db, sf),
        full_cst(&db, sf),
    );
    let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

    let base_tokens = sf
        .reparse_base(&db)
        .and_then(|b| b.tokens.clone())
        .expect("token snapshot installed");
    assert!(Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens));
    assert!(
        delta < total_tokens / 10,
        "module-info single-char edit lexed {delta} tokens out of {total_tokens}"
    );
    assert_matches_fresh(&db, sf, "m/module-info.java");
}

/// Sibling check: consecutive edits where the intermediate revision only runs
/// body reparse (never querying `lexed` directly) still reuse the cached
/// snapshot on the second edit.
#[test]
fn consecutive_edits_without_intermediate_lexed_query_stay_incremental() {
    for (id, language, path) in [
        (20, Language::Java, "Consec.java"),
        (21, Language::Kotlin, "Consec.kt"),
    ] {
        let mut db = setup_db();
        let source = large_source(language);
        let sf = add_file(&mut db, id, path, &source, language);
        let total_tokens = lexed(&db, sf).tokens().len() as u64;
        let _ = (diet_cst(&db, sf), full_cst(&db, sf));

        // Edit 1: only run `full_cst` (body reparse), leaving `lexed` unqueried.
        let edit1 = replace_substring(&source, "localVal", "localVa1");
        edit_open_document(&mut db, sf, &edit1);
        let _ = full_cst(&db, sf);

        // Edit 2: `edit_open_document` reads revision 1's `lexed`, which must
        // come from revision 1's `ReparseBase` without re-lexing the file.
        let text1 = sf.content(&db).to_string();
        let edit2 = replace_substring(&text1, "targetField", "targetFiel2");
        let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        edit_open_document(&mut db, sf, &edit2);
        let _ = lexer_diagnostics(&db, sf);
        let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

        assert!(
            delta < total_tokens / 10,
            "{language:?}: second consecutive edit lexed {delta} tokens out of {total_tokens}"
        );
        assert_matches_fresh(&db, sf, path);
    }
}

/// A stale or mismatched `ReparseBase` falls back cleanly to a full lex and
/// produces the exact result of a fresh lex.
#[test]
fn stale_or_mismatched_reparse_base_falls_back_to_full_lex() {
    for (id, language, path) in [
        (30, Language::Java, "Stale.java"),
        (31, Language::Kotlin, "Stale.kt"),
    ] {
        let mut db = setup_db();
        let source = large_source(language);
        let sf = add_file(&mut db, id, path, &source, language);
        let _ = (lexed(&db, sf), diet_cst(&db, sf), full_cst(&db, sf));

        let edit = replace_substring(&source, "targetField", "targetFielx");
        edit_open_document(&mut db, sf, &edit);
        let valid_base = sf.reparse_base(&db).expect("edit sets reparse_base");
        let valid_tokens = valid_base.tokens.clone().expect("edit sets token snapshot");
        let edited_text = sf.content(&db).clone();
        let edited_hash = sf.content_hash(&db);
        let full_tokens = valid_tokens.tokens.len() as u64;

        let check_fallback = |db: &mut VlieDatabase, label: &str| {
            let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
            let result = lexed(db, sf);
            let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;
            assert!(
                delta >= full_tokens,
                "{language:?} {label}: expected full lex (>= {full_tokens}), got {delta}"
            );
            assert!(
                !Arc::ptr_eq(result.tokens_arc(), &valid_tokens.tokens),
                "{language:?} {label}: stale base token slice must not be reused"
            );
            assert_matches_fresh(db, sf, path);
        };

        // 1. Content hash mismatch on SourceFile.
        sf.set_content_hash(&mut db)
            .to(ContentHash::of("unrelated content"));
        check_fallback(&mut db, "mismatched SourceFile content_hash");
        sf.set_content_hash(&mut db).to(edited_hash);

        // 2. Previous revision's base_content_hash does not match base.old_text.
        let mut bad_base_hash = (*valid_tokens).clone();
        bad_base_hash.base_content_hash = ContentHash::of("different previous revision");
        sf.set_reparse_base(&mut db).to(Some(Arc::new(ReparseBase {
            language: valid_base.language,
            green: valid_base.green.clone(),
            errors: valid_base.errors.clone(),
            diet_green: valid_base.diet_green.clone(),
            diet_errors: valid_base.diet_errors.clone(),
            old_text: valid_base.old_text.clone(),
            edit_range: valid_base.edit_range,
            inserted: valid_base.inserted.clone(),
            tokens: Some(Arc::new(bad_base_hash)),
        })));
        check_fallback(&mut db, "mismatched base_content_hash");

        // 3. Missing token snapshot (`tokens: None`).
        sf.set_reparse_base(&mut db).to(Some(Arc::new(ReparseBase {
            language: valid_base.language,
            green: valid_base.green.clone(),
            errors: valid_base.errors.clone(),
            diet_green: valid_base.diet_green.clone(),
            diet_errors: valid_base.diet_errors.clone(),
            old_text: valid_base.old_text.clone(),
            edit_range: valid_base.edit_range,
            inserted: valid_base.inserted.clone(),
            tokens: None,
        })));
        check_fallback(&mut db, "missing token snapshot");

        // 4. Corrupted checkpoint bytes in TokenCacheSnapshot.
        let mut bad_checkpoints = (*valid_tokens).clone();
        bad_checkpoints.checkpoints = Arc::from([99u8, 0, 1, 2]);
        sf.set_reparse_base(&mut db).to(Some(Arc::new(ReparseBase {
            language: valid_base.language,
            green: valid_base.green.clone(),
            errors: valid_base.errors.clone(),
            diet_green: valid_base.diet_green.clone(),
            diet_errors: valid_base.diet_errors.clone(),
            old_text: valid_base.old_text.clone(),
            edit_range: valid_base.edit_range,
            inserted: valid_base.inserted.clone(),
            tokens: Some(Arc::new(bad_checkpoints)),
        })));
        check_fallback(&mut db, "corrupted checkpoints");

        // 5. SourceFile content replaced while stale reparse_base remains.
        let replaced_text: Arc<str> = Arc::from(edited_text.replace("field0", "fieldX"));
        sf.set_reparse_base(&mut db)
            .to(Some(Arc::clone(&valid_base)));
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(Arc::clone(&replaced_text)));
        sf.set_content_hash(&mut db)
            .to(ContentHash::of(&replaced_text));
        check_fallback(&mut db, "stale content behind old reparse_base");

        // 6. Language changed while stale reparse_base remains.
        let other_lang = if language == Language::Java {
            Language::Kotlin
        } else {
            Language::Java
        };
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(Arc::clone(&edited_text)));
        sf.set_content_hash(&mut db).to(edited_hash);
        sf.set_reparse_base(&mut db)
            .to(Some(Arc::clone(&valid_base)));
        sf.set_language(&mut db).to(other_lang);
        let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        let switched = lexed(&db, sf);
        let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;
        assert!(delta > 0, "{language:?}: language change must re-lex");
        assert!(!Arc::ptr_eq(switched.tokens_arc(), &valid_tokens.tokens));
        assert_eq!(switched.language(), other_lang);
        assert_matches_fresh(&db, sf, path);
        sf.set_language(&mut db).to(language);

        // 7. VfsChange::modify clears reparse_base and triggers a full lex.
        let modified: Arc<str> = Arc::from(edited_text.replace("field1", "fieldY"));
        let file_id = sf.file_id(&db);
        apply_vfs_changes(
            &mut db,
            &[VfsChange::modify(
                file_id,
                Arc::clone(&modified),
                Durability::LOW,
            )],
        );
        assert!(sf.reparse_base(&db).is_none());
        let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
        let after_vfs = lexed(&db, sf);
        let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;
        assert!(delta >= full_tokens);
        assert_eq!(
            after_vfs.tokens(),
            TokenSnapshot::lex(language, modified).tokens()
        );

        // 8. Truncated / wrong-length token slice in TokenCacheSnapshot.
        sf.set_text(&mut db)
            .to(vlie_salsa::SourceText::Loaded(Arc::clone(&edited_text)));
        sf.set_content_hash(&mut db).to(edited_hash);
        let bad_slice = TokenCacheSnapshot {
            tokens: Arc::from(&valid_tokens.tokens[..1]),
            ..(*valid_tokens).clone()
        };
        sf.set_reparse_base(&mut db).to(Some(Arc::new(ReparseBase {
            language: valid_base.language,
            green: valid_base.green.clone(),
            errors: valid_base.errors.clone(),
            diet_green: valid_base.diet_green.clone(),
            diet_errors: valid_base.diet_errors.clone(),
            old_text: valid_base.old_text.clone(),
            edit_range: valid_base.edit_range,
            inserted: valid_base.inserted.clone(),
            tokens: Some(Arc::new(bad_slice)),
        })));
        check_fallback(&mut db, "mismatched tokens/offsets length");
    }
}

/// REQ-7602: editing an unsupported language keeps an empty snapshot without
/// panicking.
#[test]
fn unsupported_language_edit_stays_empty_without_panicking() {
    let mut db = setup_db();
    let sf = add_file(&mut db, 40, "Main.scala", "object Main {}", Language::Scala);
    assert!(lexed(&db, sf).tokens().is_empty());

    let edit = replace_substring("object Main {}", "Main", "App1");
    edit_open_document(&mut db, sf, &edit);
    let snapshot = lexed(&db, sf);
    assert!(snapshot.tokens().is_empty());
    assert!(snapshot.offsets().is_empty());
    assert!(lexer_diagnostics(&db, sf).is_empty());
}

/// Editing a Java file clears any `undecodable` overlay while still updating
/// the token cache incrementally.
#[test]
fn edit_open_document_clears_undecodable_and_updates_token_cache_incrementally() {
    let mut db = setup_db();
    let mut source = large_source(Language::Java);
    source.push_str("// \u{FFFD}\n");
    let sf = add_file(&mut db, 50, "Decode.java", &source, Language::Java);
    let offset = source.find('\u{FFFD}').unwrap() as u32;
    sf.set_raw_undecodable(&mut db)
        .to(Some(Arc::new(Undecodable {
            encoding: SmolStr::new("UTF-8"),
            sequences: Box::from([UndecodableSequence {
                offset,
                bytes: Box::from([0xFEu8].as_slice()),
            }]),
        })));
    assert!(
        lexer_diagnostics(&db, sf)
            .iter()
            .any(|d| d.kind == vlie_diagnostics::DiagnosticKind::IllegalCharForEncoding)
    );
    let total_tokens = lexed(&db, sf).tokens().len() as u64;
    let _ = (diet_cst(&db, sf), full_cst(&db, sf));

    let edit = replace_substring(&source, "targetField", "targetFielx");
    let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
    edit_open_document(&mut db, sf, &edit);
    let diags = lexer_diagnostics(&db, sf);
    let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

    assert!(sf.undecodable(&db).is_none());
    assert!(
        diags
            .iter()
            .all(|d| d.kind != vlie_diagnostics::DiagnosticKind::IllegalCharForEncoding)
    );
    assert!(
        delta < total_tokens / 10,
        "expected incremental lex after clearing undecodable, got {delta} of {total_tokens}"
    );
    assert_matches_fresh(&db, sf, "Decode.java");
}

/// Two consecutive `edit_open_document` calls inside a Kotlin nested string
/// template (and a Java file with a `was_backslash` checkpoint) decode the
/// non-default checkpoint carried in `ReparseBase::tokens` on the second edit
/// and restart in the exact lexer state.
#[test]
fn consecutive_edits_restart_from_decoded_non_default_checkpoints() {
    // Kotlin nested template: 100 repetitions of `a + ` (400 tokens) before
    // the first edit and 100 more after, so both edits live well past
    // checkpoint 1 inside the nested `${ "${ ... }" }` interpolation.
    let mut kt_src = String::from("val s = \"${ \"${ ");
    for _ in 0..100 {
        kt_src.push_str("a + ");
    }
    kt_src.push_str("foo + bar + ");
    for _ in 0..100 {
        kt_src.push_str("c + ");
    }
    kt_src.push_str("qux + zap }\" }\"\nval tail = 1\n");

    let mut db = setup_db();
    let kt_sf = add_file(&mut db, 60, "Template.kt", &kt_src, Language::Kotlin);
    let kt_total = lexed(&db, kt_sf).tokens().len() as u64;
    let _ = (diet_cst(&db, kt_sf), full_cst(&db, kt_sf));

    // Edit 1 encodes the updated snapshot into `ReparseBase::tokens`. Querying
    // `full_cst` (which parses via `lexed`) decodes it through
    // `from_salsa_snapshot`, and Edit 2 then restarts from that decoded
    // non-default Kotlin template checkpoint on a multi-token edit.
    let edit1 = replace_substring(&kt_src, "foo + bar", "baz1 - qux2");
    edit_open_document(&mut db, kt_sf, &edit1);
    let _ = full_cst(&db, kt_sf);

    let text1 = kt_sf.content(&db).to_string();
    let edit2 = replace_substring(&text1, "qux + zap", "m1 * n2");
    let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
    edit_open_document(&mut db, kt_sf, &edit2);
    let after_lex = lexed(&db, kt_sf);
    let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

    let base_tokens = kt_sf
        .reparse_base(&db)
        .and_then(|b| b.tokens.clone())
        .expect("second edit must populate ReparseBase::tokens");
    assert!(Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens));
    assert!(Arc::ptr_eq(after_lex.source_arc(), &base_tokens.source));
    assert!(Arc::ptr_eq(after_lex.offsets_arc(), &base_tokens.offsets));
    assert!(Arc::ptr_eq(
        after_lex.diagnostics_arc(),
        &base_tokens.diagnostics
    ));
    assert!(
        delta < kt_total / 2,
        "second edit inside Kotlin template lexed {delta} tokens out of {kt_total}"
    );
    assert_matches_fresh(&db, kt_sf, "Template.kt");

    // Sibling: Java `was_backslash: true` at checkpoint 1 (token 128).
    let mut java_src = "a;".repeat(63);
    java_src.push_str(";\\\\u0041; int foo = 1; ");
    for i in 0..200 {
        let _ = writeln!(java_src, "int f{i} = {i};");
    }
    let java_sf = add_file(&mut db, 61, "Escapes.java", &java_src, Language::Java);
    let java_total = lexed(&db, java_sf).tokens().len() as u64;
    let _ = (diet_cst(&db, java_sf), full_cst(&db, java_sf));

    let j_edit1 = replace_substring(&java_src, "int f150 = 150", "int g150 = 151");
    edit_open_document(&mut db, java_sf, &j_edit1);
    let _ = full_cst(&db, java_sf);

    // Multi-token edit right after checkpoint 1 (`was_backslash: true`) forces
    // restart from the decoded checkpoint 1; losing `was_backslash` would
    // mislex `\\u0041` and fail `assert_matches_fresh`.
    let j_text1 = java_sf.content(&db).to_string();
    let j_edit2 = replace_substring(&j_text1, "int foo", "long bar");
    let before = vlie_parse_queries::counters::TOKENS_LEXED.get();
    edit_open_document(&mut db, java_sf, &j_edit2);
    let after_lex = lexed(&db, java_sf);
    let delta = vlie_parse_queries::counters::TOKENS_LEXED.get() - before;

    let base_tokens = java_sf
        .reparse_base(&db)
        .and_then(|b| b.tokens.clone())
        .expect("second Java edit must populate ReparseBase::tokens");
    assert!(Arc::ptr_eq(after_lex.tokens_arc(), &base_tokens.tokens));
    assert!(Arc::ptr_eq(after_lex.source_arc(), &base_tokens.source));
    assert!(Arc::ptr_eq(after_lex.offsets_arc(), &base_tokens.offsets));
    assert!(Arc::ptr_eq(
        after_lex.diagnostics_arc(),
        &base_tokens.diagnostics
    ));
    assert!(
        delta < java_total / 2,
        "second edit after Java backslash checkpoint lexed {delta} tokens out of {java_total}"
    );
    assert_matches_fresh(&db, java_sf, "Escapes.java");
}

/// REQ-8017: whitespace and comment edits anywhere in an open Java, Kotlin, or
/// KotlinScript file — in a body, between members, adjacent to strings, in a
/// signature, among imports, and at Kotlin script top level — reuse the cached
/// token snapshot without running a full-file lex, even when the parse falls
/// back to a full parse, and match a fresh lex and parse.
#[test]
fn trivia_only_edits_anywhere_reuse_cached_tokens_across_languages() {
    super::trivia_edit::run_java_trivia_edits();
    super::trivia_edit::run_kotlin_trivia_edits();
    super::trivia_edit::run_kotlin_script_trivia_edits();
}

/// Sibling check for REQ-8017: `module-info.java` always falls back to a full
/// module parse, and trivia-only edits between directives or in the header
/// still reuse the cached token snapshot without running a full-file lex.
#[test]
fn module_info_trivia_only_edits_reuse_cached_tokens() {
    super::trivia_edit::run_module_info_trivia_edits();
}

/// An edit inside a body cannot splice a tree produced by another language
/// or entry point, even when the previous base still matches the text.
#[test]
fn body_edit_with_stale_language_matches_fresh_parse() {
    for (id, original, switched, source, path) in [
        (
            91,
            Language::Java,
            Language::Kotlin,
            "class Demo { void m() { int x = 1; } }",
            "Demo.java",
        ),
        (
            92,
            Language::Kotlin,
            Language::Java,
            "fun m() { val x = 1 }",
            "Demo.kt",
        ),
        (
            93,
            Language::KotlinScript,
            Language::Kotlin,
            "println(0)\nfun m() { val x = 1 }",
            "Demo.kts",
        ),
        (
            94,
            Language::Kotlin,
            Language::KotlinScript,
            "println(0)\nfun m() { val x = 1 }",
            "Demo.kt",
        ),
    ] {
        let mut db = setup_db();
        let sf = add_file(&mut db, id, path, source, original);
        let edit = replace_substring(source, "1", "2");
        edit_open_document(&mut db, sf, &edit);
        assert!(sf.reparse_base(&db).is_some());
        sf.set_language(&mut db).to(switched);
        assert_matches_fresh(&db, sf, path);
    }
}

#[test]
#[should_panic(
    expected = "open-document edit range must be within the current text on UTF-8 character boundaries"
)]
fn open_document_edit_rejects_split_character() {
    let mut db = setup_db();
    let sf = add_file(&mut db, 95, "Demo.java", "// é", Language::Java);
    edit_open_document(
        &mut db,
        sf,
        &TextEdit::new(TextRange::empty(TextSize::from(4)), "x"),
    );
}

#[test]
#[should_panic(
    expected = "open-document edit range must be within the current text on UTF-8 character boundaries"
)]
fn open_document_edit_rejects_out_of_bounds() {
    let mut db = setup_db();
    let sf = add_file(&mut db, 96, "Demo.kt", "", Language::Kotlin);
    edit_open_document(
        &mut db,
        sf,
        &TextEdit::new(TextRange::empty(TextSize::from(1)), "x"),
    );
}
