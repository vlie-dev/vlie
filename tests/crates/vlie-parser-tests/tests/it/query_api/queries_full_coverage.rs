// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};

use parking_lot::Mutex;
use proptest::prelude::*;
use rowan::{GreenNode, NodeOrToken, TextRange, TextSize};
use salsa::Setter as _;
use smol_str::SmolStr;
use vlie_core::{
    ContentHash, FileId, JavaVersion, KotlinCompilerVersion, MemoBudget, TargetVersions,
};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_parse_queries::analysis::builtin_syntax_checks;
use vlie_parse_queries::counters;
use vlie_parse_queries::parser::reparse::{
    TextEdit, apply_edits, find_reparse_boundary, incremental_reparse,
};
use vlie_parse_queries::queries::{
    diet_cst, file_error_count, full_cst, full_parser_diagnostics, lexed, lexer_diagnostics,
    parse_text, parser_diagnostics, set_diet_capacity, set_memo_capacity, sorted,
    syntax_check_diagnostics, syntax_diagnostics, text_error_count,
};
use vlie_parse_queries::token_cache::TokenSnapshot;
use vlie_parse_queries::{
    AstNode, MAX_ERRORS_PER_FILE, ParseMode, SyntaxNode, parse_java, parse_kotlin,
};
use vlie_parser_kotlin::parse_kotlin_raw;
use vlie_runtime::counters::AnalysisPhase;
use vlie_salsa::{
    AvailabilityLevel, DiagnosticsConfig, Language, LanguageVersions, SourceFile, SourceText,
    VlieDatabase,
};
use vlie_syntax::parser::token_source::measure_kind_reads;
use vlie_syntax_kind::SyntaxKind;

type Logs = Arc<Mutex<Option<Vec<String>>>>;

fn setup_db() -> VlieDatabase {
    let mut db = VlieDatabase::new();
    db.set_availability(AvailabilityLevel::FullyParsed);
    db
}

fn insert_file_at(db: &mut VlieDatabase, id: u32, path: &str, text: &str, lang: Language) -> SourceFile {
    let fid = FileId::new(id);
    let sf = SourceFile::new(db, fid, SourceText::from(text), ContentHash::of(text), lang, SmolStr::new(path));
    db.insert_file(fid, sf);
    sf
}

fn executed(logs: &Logs, query: &str) -> usize {
    let needle = format!("{query}(");
    logs.lock().as_ref().map_or(0, |ev| ev.iter().filter(|e| e.contains(&needle)).count())
}

fn set_target_versions(db: &mut VlieDatabase, versions: TargetVersions) {
    let input = LanguageVersions::new(db, BTreeMap::new(), versions);
    db.set_language_versions(input);
}

fn disable_rules(db: &mut VlieDatabase, codes: &[&str]) {
    let disabled: BTreeSet<String> = codes.iter().map(|c| (*c).to_owned()).collect();
    let cfg = DiagnosticsConfig::new(
        db, disabled, BTreeSet::new(), BTreeMap::new(), BTreeMap::new(), true, None, None,
    );
    db.set_diagnostics_config(cfg);
}

fn fresh_parse(text: &str, language: Language, mode: ParseMode) -> (GreenNode, Vec<Diagnostic>) {
    let (green, mut errors) = match language {
        Language::Java => {
            let p = parse_java(text, mode);
            (p.green().clone(), p.errors().to_vec())
        }
        _ => {
            let p = parse_kotlin(text, mode);
            (p.green().clone(), p.errors().to_vec())
        }
    };
    errors.sort_by_key(|d| (d.range.start(), d.range.end()));
    (green, errors)
}

fn edit_for(source: &str, needle: &str, replacement: &str) -> TextEdit {
    let start = source.find(needle).expect("needle present in source");
    TextEdit::new(
        TextRange::new(TextSize::from(start as u32), TextSize::from((start + needle.len()) as u32)),
        replacement,
    )
}

fn assert_diet_matches_full_outside_stubs(
    diet: &SyntaxNode,
    full: &SyntaxNode,
    stubs_seen: &mut usize,
    label: &str,
) {
    assert_eq!(diet.kind(), full.kind(), "{label}: kind mismatch");
    assert_eq!(diet.text_range(), full.text_range(), "{label}: range mismatch");
    let mut full_iter = full.children_with_tokens().peekable();
    for diet_child in diet.children_with_tokens() {
        match diet_child {
            NodeOrToken::Node(dn) if dn.kind() == SyntaxKind::BLOCK_STUB => {
                *stubs_seen += 1;
                let fn_node = full_iter.next().and_then(NodeOrToken::into_node)
                    .unwrap_or_else(|| panic!("{label}: missing body for BLOCK_STUB"));
                assert!(matches!(fn_node.kind(), SyntaxKind::BLOCK | SyntaxKind::KT_BLOCK), "{label}");
                assert_eq!(dn.text_range(), fn_node.text_range(), "{label}: stub range");
                assert_eq!(dn.text().to_string(), fn_node.text().to_string(), "{label}: stub text");
            }
            NodeOrToken::Node(dn) if dn.kind() == SyntaxKind::EXPRESSION_BODY_STUB => {
                *stubs_seen += 1;
                let stub_range = dn.text_range();
                let (mut combined, mut first_start, mut last_end) = (String::new(), None, stub_range.start());
                while let Some(peeked) = full_iter.peek() {
                    if peeked.text_range().end() > stub_range.end() {
                        break;
                    }
                    let elem = full_iter.next().expect("peeked");
                    first_start.get_or_insert(elem.text_range().start());
                    last_end = elem.text_range().end();
                    match elem {
                        NodeOrToken::Node(n) => combined.push_str(&n.text().to_string()),
                        NodeOrToken::Token(t) => combined.push_str(t.text()),
                    }
                }
                if !stub_range.is_empty() {
                    assert_eq!(first_start, Some(stub_range.start()), "{label}: expr stub start");
                }
                assert_eq!(last_end, stub_range.end(), "{label}: expr stub end");
                assert_eq!(dn.text().to_string(), combined, "{label}: expr stub text");
            }
            NodeOrToken::Node(dn) => {
                let fn_node = full_iter.next().and_then(NodeOrToken::into_node)
                    .unwrap_or_else(|| panic!("{label}: missing {:?}", dn.kind()));
                assert_diet_matches_full_outside_stubs(&dn, &fn_node, stubs_seen, label);
            }
            NodeOrToken::Token(dt) => {
                let ft = full_iter.next().and_then(NodeOrToken::into_token)
                    .unwrap_or_else(|| panic!("{label}: missing {:?}", dt.kind()));
                assert_eq!((dt.kind(), dt.text_range(), dt.text()), (ft.kind(), ft.text_range(), ft.text()), "{label}");
            }
        }
    }
    assert!(full_iter.next().is_none(), "{label}: trailing children in full CST");
}

#[test]
fn diet_and_full_cst_reuse_mutate_and_backdate_on_identical_reset() {
    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = VlieDatabase::with_logs(Arc::clone(&logs));
    db.set_availability(AvailabilityLevel::FullyParsed);

    let sf = insert_file_at(&mut db, 1, "A.java", "class A { void f() { int x = 1; } }\n", Language::Java);
    let (first_diet, first_full) = (diet_cst(&db, sf), full_cst(&db, sf));
    assert_eq!((executed(&logs, "diet_cst"), executed(&logs, "full_cst")), (1, 1));

    // Unchanged file reuses both memos.
    *logs.lock() = Some(Vec::new());
    assert_eq!((diet_cst(&db, sf), full_cst(&db, sf)), (first_diet, first_full.clone()));
    assert_eq!((executed(&logs, "diet_cst"), executed(&logs, "full_cst")), (0, 0));

    // Input mutation reruns both queries.
    let mutated = "class A { void f() { int x = 2; } }\n";
    sf.set_text(&mut db).to(SourceText::from(mutated));
    sf.set_content_hash(&mut db).to(ContentHash::of(mutated));
    *logs.lock() = Some(Vec::new());
    let (second_diet, second_full) = (diet_cst(&db, sf), full_cst(&db, sf));
    assert_eq!((executed(&logs, "diet_cst"), executed(&logs, "full_cst")), (1, 1));
    assert_eq!(second_diet.cst().text().to_string(), mutated);
    assert_eq!(second_full.cst().text().to_string(), mutated);
    assert_ne!(second_full, first_full);

    // Identical-content re-set produces equal ParseResults and backdates downstream queries.
    let diet_errors_before = parser_diagnostics(&db, sf);
    let full_errors_before = full_parser_diagnostics(&db, sf);
    let syn_before = syntax_diagnostics(&db, sf);
    sf.set_text(&mut db).to(SourceText::from(mutated));
    sf.set_content_hash(&mut db).to(ContentHash::of(mutated));
    *logs.lock() = Some(Vec::new());
    assert_eq!((diet_cst(&db, sf), full_cst(&db, sf)), (second_diet, second_full));
    assert_eq!(parser_diagnostics(&db, sf), diet_errors_before);
    assert_eq!(full_parser_diagnostics(&db, sf), full_errors_before);
    assert_eq!(syntax_diagnostics(&db, sf), syn_before);
    assert_eq!(
        (
            executed(&logs, "parser_diagnostics"),
            executed(&logs, "full_parser_diagnostics"),
            executed(&logs, "syntax_diagnostics"),
        ),
        (0, 0, 0)
    );
}

#[test]
fn parse_query_cancellation_unwinds_cleanly_and_db_recovers() {
    let (entered, cancel_flag_set) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    let (entered_hook, cancel_hook) = (Arc::clone(&entered), Arc::clone(&cancel_flag_set));
    let (hooked, signaled) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));

    let mut db = VlieDatabase::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && !hooked.swap(true, Ordering::AcqRel)
        {
            entered_hook.wait();
            cancel_hook.wait();
        } else if matches!(event.kind, salsa::EventKind::DidSetCancellationFlag)
            && !signaled.swap(true, Ordering::AcqRel)
        {
            cancel_hook.wait();
        }
    });
    db.set_availability(AvailabilityLevel::FullyParsed);

    let sf = insert_file_at(&mut db, 2, "Cancel.java", "class Before {}", Language::Java);
    let worker_db = db.clone();
    assert_eq!(db.outstanding_snapshots(), 1);
    let worker = std::thread::spawn(move || {
        salsa::Cancelled::catch(AssertUnwindSafe(|| full_cst(&worker_db, sf)))
    });

    entered.wait();
    let updated = "class After { int value = 7; }";
    sf.set_text(&mut db).to(SourceText::from(updated));
    sf.set_content_hash(&mut db).to(ContentHash::of(updated));

    let outcome = worker.join().expect("worker thread must not panic");
    assert!(matches!(outcome, Err(salsa::Cancelled::PendingWrite)), "got {outcome:?}");
    assert_eq!(db.outstanding_snapshots(), 0);
    assert_eq!(full_cst(&db, sf).cst().text().to_string(), updated);
    assert_eq!(diet_cst(&db, sf).cst().text().to_string(), updated);
    assert!(syntax_diagnostics(&db, sf).is_empty());
}

#[test]
fn diet_capacity_and_memo_budget_control_eviction_and_keep_results() {
    let logs: Logs = Arc::new(Mutex::new(Some(Vec::new())));
    let mut db = VlieDatabase::with_logs(Arc::clone(&logs));
    db.set_availability(AvailabilityLevel::FullyParsed);

    let files = [
        insert_file_at(&mut db, 10, "One.java", "class One { void a() {} }", Language::Java),
        insert_file_at(&mut db, 11, "Two.java", "class Two { void b() {} }", Language::Java),
        insert_file_at(&mut db, 12, "Three.java", "class Three { void c() {} }", Language::Java),
    ];
    for (cap, expected_reruns) in [(1usize, files.len() - 1), (0usize, 0usize)] {
        set_diet_capacity(&mut db, cap);
        for sf in files {
            let _ = diet_cst(&db, sf);
        }
        db.gc_sweep();
        *logs.lock() = Some(Vec::new());
        for sf in files {
            let _ = diet_cst(&db, sf);
        }
        assert_eq!(executed(&logs, "diet_cst"), expected_reruns, "cap={cap}");
    }
    for budget in [
        MemoBudget::Flush,
        MemoBudget::Pool { threads: 1, scale: 1 },
        MemoBudget::Pool { threads: 8, scale: 2 },
        MemoBudget::Restore { threads: 4, scale: 1 },
    ] {
        set_memo_capacity(&mut db, budget);
        db.gc_sweep();
        assert_eq!(full_cst(&db, files[0]).cst().text().to_string(), "class One { void a() {} }");
        assert!(syntax_diagnostics(&db, files[0]).is_empty());
    }
}

#[test]
fn error_counts_sorted_builtin_checks_and_counters_snapshot() {
    let mut db = setup_db();
    let (java_broken, kt_broken) = ("class A { int x = `; void f( { } }", "class A { val c = ''; fun f( { } }");
    let sf_java = insert_file_at(&mut db, 20, "Broken.java", java_broken, Language::Java);
    let sf_kt = insert_file_at(&mut db, 21, "Broken.kt", kt_broken, Language::Kotlin);
    let sf_clean = insert_file_at(&mut db, 22, "Clean.java", "class Clean {}", Language::Java);
    let sf_unknown = insert_file_at(&mut db, 23, "Data.txt", "???(((", Language::Unknown);

    for (sf, path, src, lang) in [
        (sf_java, "Broken.java", java_broken, Language::Java),
        (sf_kt, "Broken.kt", kt_broken, Language::Kotlin),
    ] {
        let (lex_n, parse_n) = (lexer_diagnostics(&db, sf).len(), full_cst(&db, sf).errors.len());
        assert!(lex_n > 0 && parse_n > 0, "{path}");
        assert_eq!(text_error_count(path, src, lang), lex_n + parse_n);
        assert_eq!(file_error_count(&db, sf), lex_n + parse_n);
    }
    assert_eq!(file_error_count(&db, sf_clean), 0);
    assert_eq!((text_error_count("Data.txt", "???(((", Language::Unknown), file_error_count(&db, sf_unknown)), (0, 0));

    let at_10_hi = Diagnostic::new(DiagnosticKind::JBreakOutsideSwitchOrLoop, TextRange::new(10.into(), 15.into()));
    let at_10_lo = Diagnostic::new(DiagnosticKind::JUnexpectedChar, TextRange::new(10.into(), 11.into()));
    let at_2 = Diagnostic::new(DiagnosticKind::JExpectedSemicolon, TextRange::new(2.into(), 3.into()));
    let ordered = sorted(vec![at_10_hi.clone(), at_2.clone(), at_10_lo.clone()]);
    assert_eq!(
        ordered.iter().map(|d| (u32::from(d.range.start()), d.code())).collect::<Vec<_>>(),
        vec![(2, at_2.code()), (10, at_10_lo.code()), (10, at_10_hi.code())]
    );

    assert!(!builtin_syntax_checks(Language::Java).is_empty());
    assert!(!builtin_syntax_checks(Language::Kotlin).is_empty());
    assert_eq!(builtin_syntax_checks(Language::Kotlin).len(), builtin_syntax_checks(Language::KotlinScript).len());
    for lang in [Language::Unknown, Language::Scala, Language::Groovy, Language::Clojure] {
        assert!(builtin_syntax_checks(lang).is_empty(), "{lang:?}");
    }

    let before = counters::snapshot();
    assert!(!before.is_empty());
    let counted = insert_file_at(&mut db, 24, "Counted.java", "class Counted { void m() { break; } }", Language::Java);
    let _ = (lexed(&db, counted), diet_cst(&db, counted), full_cst(&db, counted), syntax_check_diagnostics(&db, counted));
    let diffs: BTreeMap<&'static str, (AnalysisPhase, u64)> =
        vlie_runtime::counters::delta(&before, &counters::snapshot())
            .into_iter()
            .map(|wc| (wc.name, (wc.phase, wc.value)))
            .collect();
    for (name, expected_phase) in [
        ("files_lexed", AnalysisPhase::Lexing),
        ("tokens_lexed", AnalysisPhase::Lexing),
        ("diet_parses", AnalysisPhase::Parsing),
        ("full_parses", AnalysisPhase::Parsing),
        ("syntax_check_files", AnalysisPhase::SemanticChecks),
    ] {
        let &(phase, value) = diffs.get(name).unwrap_or_else(|| panic!("missing counter {name}"));
        assert_eq!(phase, expected_phase, "{name}");
        assert!(value > 0, "counter {name} did not advance");
    }
}

#[test]
fn java_extraneous_semicolon_version_gating_and_javac_stage_tagging() {
    let mut db = setup_db();
    let sf_semi = insert_file_at(&mut db, 30, "Semi.java", ";\nimport java.util.List;\nclass A {}\n", Language::Java);

    set_target_versions(&mut db, TargetVersions { java: JavaVersion::V17, ..TargetVersions::default() });
    let v17 = syntax_diagnostics(&db, sf_semi);
    assert!(v17.iter().any(|d| d.kind == DiagnosticKind::JExtraneousSemicolonBeforeImport));
    assert!(v17.iter().all(|d| d.kind != DiagnosticKind::JExtraneousSemicolon));

    disable_rules(&mut db, &[DiagnosticKind::JExtraneousSemicolonBeforeImport.code()]);
    assert!(syntax_diagnostics(&db, sf_semi).is_empty());

    set_target_versions(&mut db, TargetVersions { java: JavaVersion::V21, ..TargetVersions::default() });
    let v21 = syntax_diagnostics(&db, sf_semi);
    let kept = v21.iter().find(|d| d.kind == DiagnosticKind::JExtraneousSemicolon).expect("V21 keeps error");
    assert_eq!(kept.javac_stage(), Some(JavacStage::Syntax));
    assert!(v21.iter().all(|d| d.kind != DiagnosticKind::JExtraneousSemicolonBeforeImport));

    let sf_staged = insert_file_at(
        &mut db, 31, "Stages.java", ";\nimport java.util.List;\nclass Stages { int x = `; void m() { break; } }\n", Language::Java,
    );
    assert!(lexer_diagnostics(&db, sf_staged).iter().any(|d| d.kind == DiagnosticKind::JUnexpectedChar && d.javac_stage().is_none()));
    assert!(full_parser_diagnostics(&db, sf_staged).iter().any(|d| d.kind == DiagnosticKind::JExtraneousSemicolon && d.javac_stage().is_none()));
    assert!(syntax_check_diagnostics(&db, sf_staged).iter().any(|d| d.kind == DiagnosticKind::JBreakOutsideSwitchOrLoop && d.javac_stage().is_none()));

    let combined = syntax_diagnostics(&db, sf_staged);
    for (kind, stage) in [
        (DiagnosticKind::JUnexpectedChar, JavacStage::Lexer),
        (DiagnosticKind::JExtraneousSemicolon, JavacStage::Syntax),
        (DiagnosticKind::JBreakOutsideSwitchOrLoop, JavacStage::Attribution),
    ] {
        let diag = combined.iter().find(|d| d.kind == kind).unwrap_or_else(|| panic!("missing {kind:?}"));
        assert_eq!(diag.javac_stage(), Some(stage), "{kind:?}");
    }
}

#[test]
fn kotlin_version_gating_and_check_enabled_toggle_in_syntax_diagnostics() {
    let mut db = setup_db();
    let sf = insert_file_at(
        &mut db, 35, "Gated.kt", "typealias F = suspend suspend () -> Unit\nval x: String?? = null\n", Language::Kotlin,
    );
    let has = |diags: &[Diagnostic], kind: DiagnosticKind| diags.iter().any(|d| d.kind == kind);

    let parsed = full_parser_diagnostics(&db, sf);
    assert!(has(&parsed, DiagnosticKind::KDuplicateSuspendModifier));
    assert!(has(&parsed, DiagnosticKind::KNullableTypeMultiple));

    for (ver, expect_suspend, expect_nullable) in [
        (KotlinCompilerVersion::new(2, 1, 20), false, false),
        (KotlinCompilerVersion::new(2, 2, 0), true, false),
        (KotlinCompilerVersion::new(2, 3, 0), true, true),
    ] {
        set_target_versions(&mut db, TargetVersions { kotlin_compiler: Some(ver), ..TargetVersions::default() });
        let diags = syntax_diagnostics(&db, sf);
        assert_eq!(has(&diags, DiagnosticKind::KDuplicateSuspendModifier), expect_suspend, "{ver:?}");
        assert_eq!(has(&diags, DiagnosticKind::KNullableTypeMultiple), expect_nullable, "{ver:?}");
    }

    disable_rules(&mut db, &[DiagnosticKind::KNullableTypeMultiple.code()]);
    let diags = syntax_diagnostics(&db, sf);
    assert!(has(&diags, DiagnosticKind::KDuplicateSuspendModifier));
    assert!(!has(&diags, DiagnosticKind::KNullableTypeMultiple));
}

#[test]
fn empty_range_syntax_check_finding_suppressed_at_parser_error_offset() {
    let mut db = setup_db();
    let sf = insert_file_at(&mut db, 36, "EmptyOverlap.java", "class A { void f() { var a[] = {1} int b; } }", Language::Java);
    let semis = |diags: &[Diagnostic], empty_only: bool| -> Vec<TextSize> {
        diags
            .iter()
            .filter(|d| d.kind == DiagnosticKind::JExpectedSemicolon && (!empty_only || d.range.is_empty()))
            .map(Diagnostic::reported_at)
            .collect()
    };
    let parser_semis = semis(&full_parser_diagnostics(&db, sf), false);
    assert_eq!(parser_semis.len(), 1);
    assert_eq!(semis(&syntax_check_diagnostics(&db, sf), true), parser_semis);

    let aggregate = syntax_diagnostics(&db, sf);
    assert_eq!(semis(&aggregate, false), parser_semis);
    assert!(aggregate.iter().any(|d| d.kind == DiagnosticKind::JVarWithArrayNotation));
}

#[test]
fn incremental_reparse_covers_all_body_arms_and_rejects_unsupported_boundaries() {
    let cases = [
        ("class A { void m() { int x = 1; } }", "1", "42", Language::Java, ParseMode::Full, SyntaxKind::BLOCK),
        ("class A { void m() { int x = 1; } }", "1", "42", Language::Java, ParseMode::Diet, SyntaxKind::BLOCK_STUB),
        ("fun f() {\n    val x = 1\n}\n", "1", "42", Language::Kotlin, ParseMode::Diet, SyntaxKind::BLOCK_STUB),
        ("fun f() {\n    val x = 1\n}\n", "1", "42", Language::Kotlin, ParseMode::Full, SyntaxKind::KT_BLOCK),
        ("inline fun f(g: () -> Unit) {\n    val x = 1\n    g()\n}\n", "1", "42", Language::Kotlin, ParseMode::Diet, SyntaxKind::KT_BLOCK),
    ];
    for (old, needle, replacement, language, mode, expected_boundary) in cases {
        let edit = edit_for(old, needle, replacement);
        let (old_green, old_errors) = fresh_parse(old, language, mode);
        let boundary = find_reparse_boundary(&SyntaxNode::new_root(old_green.clone()), edit.range, mode)
            .unwrap_or_else(|| panic!("expected boundary {expected_boundary:?}"));
        assert_eq!(boundary.kind(), expected_boundary);

        let new_text = apply_edits(old, std::slice::from_ref(&edit));
        let tokens = TokenSnapshot::lex(language, new_text.as_str().into());
        let reparsed = incremental_reparse(&old_green, &old_errors, old, &edit, &tokens, mode)
            .unwrap_or_else(|| panic!("expected reparse for {expected_boundary:?}"));
        assert_eq!(reparsed, fresh_parse(&new_text, language, mode));
    }

    let java_src = "class A { void m(int a) { int x = 1; } }";
    let (full_green, full_errors) = fresh_parse(java_src, Language::Java, ParseMode::Full);
    let (diet_green, diet_errors) = fresh_parse(java_src, Language::Java, ParseMode::Diet);
    for (green, errors, edit, mode) in [
        (&full_green, &full_errors, edit_for(java_src, "int a", "long a"), ParseMode::Full),
        (&full_green, &full_errors, edit_for(java_src, "{ int", " int"), ParseMode::Full),
        (&full_green, &full_errors, edit_for(java_src, "1", "2"), ParseMode::Diet),
        (&diet_green, &diet_errors, edit_for(java_src, "1", "2"), ParseMode::Full),
    ] {
        let new_text = apply_edits(java_src, std::slice::from_ref(&edit));
        let tokens = TokenSnapshot::lex(Language::Java, new_text.as_str().into());
        assert!(incremental_reparse(green, errors, java_src, &edit, &tokens, mode).is_none());
    }
}

#[test]
fn diet_cst_matches_full_cst_outside_skipped_bodies_for_valid_and_broken_java() {
    let mut db = setup_db();
    let cases = [
        ("Valid.java", "package demo;\nimport java.util.List;\n@Deprecated\npublic class Valid<T> {\n    int field = 1 + 2;\n    static { int s = 0; }\n    Valid() { this.field = 3; }\n    int compute(int x) { if (x > 0) { return x; } return 0; }\n    record Pair(int a, int b) {}\n    enum Kind { A, B; void tag() { int k = 1; } }\n}\n", true),
        ("module-info.java", "module demo.app {\n    requires java.base;\n    exports demo.api;\n}\n", false),
        ("BrokenBody.java", "class BrokenBody { void f() { int x = ; } int y = 1; }", true),
        ("MissingOpenBrace.java", "class A { void f()\n g().h = 1; } int h; void i(int a)\n this.h = a; } int j; }", true),
        ("UnclosedBeforeMember.java", "class A { void a() { int x = 1; public void b() { return; } }", true),
        ("BrokenParams.java", "class A { void f(int a int b) { foo(; } static { bar(; } int c = 1; }", true),
    ];
    for (idx, (path, source, expect_stubs)) in cases.into_iter().enumerate() {
        let sf = insert_file_at(&mut db, 50 + idx as u32, path, source, Language::Java);
        let (diet, full) = (diet_cst(&db, sf).cst(), full_cst(&db, sf).cst());
        let mut stubs = 0;
        assert_diet_matches_full_outside_stubs(&diet, &full, &mut stubs, path);
        assert_eq!(stubs > 0, expect_stubs, "{path}: stubs={stubs}");
        assert_eq!(parse_text(path, source, Language::Java, ParseMode::Diet).cst().text().to_string(), source);
    }
}

#[test]
fn diet_cst_matches_full_cst_outside_skipped_bodies_for_valid_and_broken_kotlin() {
    let mut db = setup_db();
    let cases = [
        ("Valid.kt", Language::Kotlin, "package demo\nimport kotlin.math.abs\nconst val TAG = \"v\"\nclass Valid(val n: Int) {\n    val list = listOf(1, 2)\n    val lazyVal by lazy { abs(n) }\n    val computed: Int\n        get() = n + 1\n    var mutableProp: Int = 0\n        set(v) { field = v }\n    init { val z = n }\n    constructor() : this(0) { val w = 1 }\n    fun blockFn(a: Int): Int { return a + 1 }\n    fun exprFn(a: Int) = a * 2\n    inline fun inlined(f: () -> Unit) { val k = 1; f() }\n    inline fun inlinedExpr(a: Int) = a + 3\n}\n", true),
        ("Script.kts", Language::KotlinScript, "val top = 1 + 2\nfun helper(x: Int) {\n    val y = x + 1\n}\n", true),
        ("BrokenBlock.kt", Language::Kotlin, "class A {\n    fun f() { val x = ( }\n    fun g() { val y = 2 }\n}\n", true),
        ("BrokenExprBody.kt", Language::Kotlin, "class A {\n    fun a() = 1 +\n    fun b() { val y = 2 }\n}\n", true),
        ("EmptyExprBody.kt", Language::Kotlin, "fun f() =\nval x = 1\nfun g() { val y = 2 }\n", true),
        ("MissingBodyAndParams.kt", Language::Kotlin, "class A {\n    fun missing(): Int\n    fun broken(a: Int b: String) { val x = 1 }\n}\n", true),
    ];
    for (idx, (path, lang, source, expect_stubs)) in cases.into_iter().enumerate() {
        let sf = insert_file_at(&mut db, 70 + idx as u32, path, source, lang);
        let (diet, full) = (diet_cst(&db, sf).cst(), full_cst(&db, sf).cst());
        let mut stubs = 0;
        assert_diet_matches_full_outside_stubs(&diet, &full, &mut stubs, path);
        assert_eq!(stubs > 0, expect_stubs, "{path}: stubs={stubs}");
        assert_eq!(parser_diagnostics(&db, sf), diet_cst(&db, sf).errors);
    }
}

#[test]
fn kotlin_lookahead_token_reads_scale_linearly_and_enforce_512_token_type_arg_limit() {
    const KOTLIN_FRAGMENTS: &[&str] = &[
        "a ", "a.b ", "a<b> ", "val x = 1 ", "fun g() { } ", "class C { } ", "object O { } ",
        "if (a) ", "else ", "when (a) { } ", "for (i in a) ", "while (a) ", "try { } ",
        "catch (e: E) { } ", "return ", "suspend ", "inline ", "by ", "-> ", ":: ", "?. ", "? ",
        ": ", ", ", "; ", "(a) ", "{ } ", "[a] ", "1 + ", "a(b, c) ",
    ];
    let kt_reads = |source: &str| measure_kind_reads(|| parse_kotlin_raw(source, ParseMode::Full)).1;
    let mut slow = Vec::new();
    for before in ["", "fun f() { "] {
        for first in KOTLIN_FRAGMENTS {
            for second in KOTLIN_FRAGMENTS {
                let count = |n: usize| kt_reads(&format!("{before}{}", format!("{first}{second}").repeat(n)));
                let grows = |n: usize| count(2 * n) > count(n) * 5 / 2 + 200;
                if grows(12) && grows(48) {
                    slow.push(format!("`{before}` `{first}{second}`"));
                }
            }
        }
    }
    assert!(slow.is_empty(), "{}:\n{}", slow.len(), slow.join("\n"));

    let type_arg_call = |args: usize| {
        let list = std::iter::repeat_n("T", args).collect::<Vec<_>>().join(", ");
        format!("fun f() {{ val x = g<{list}>() }}")
    };
    let within = parse_kotlin_raw(&type_arg_call(256), ParseMode::Full).cst();
    assert!(within.descendants().any(|n| n.kind() == SyntaxKind::KT_TYPE_ARG_LIST));
    let past = parse_kotlin_raw(&type_arg_call(257), ParseMode::Full).cst();
    assert!(!past.descendants().any(|n| n.kind() == SyntaxKind::KT_TYPE_ARG_LIST));

    let chain = |n: usize| format!("fun f() {{ val x = a{} }}", " < b".repeat(n));
    let (reads_800, reads_1600) = (kt_reads(&chain(800)), kt_reads(&chain(1600)));
    assert!(reads_1600 <= reads_800 * 5 / 2 + 200, "reads(800)={reads_800}, reads(1600)={reads_1600}");
}

#[test]
fn kotlin_single_token_deletion_and_duplication_stay_lossless_and_keep_trailing_decl() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/layers/cst/kotlin");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("kotlin CST fixtures directory")
        .map(|entry| entry.expect("fixture entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "kt"))
        .collect();
    paths.sort();

    let seeds: Vec<(String, String)> = paths
        .into_iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).ok()?;
            (text.len() <= 1000 && !text.contains("\"\"\"") && !text.contains("/*")).then_some((name, text))
        })
        .take(10)
        .collect();
    assert!(!seeds.is_empty());

    const SENTINEL_NAME: &str = "trailingSentinelDeclaration";
    const SENTINEL_SUFFIX: &str = "\nfun recoveryAnchorOne() = 1\nfun trailingSentinelDeclaration(): Int = 42\n";
    let mut edits_checked = 0usize;
    for (name, seed) in &seeds {
        let base = format!("{seed}{SENTINEL_SUFFIX}");
        let seed_end = TextSize::from(seed.len() as u32);
        let tokens: Vec<_> = parse_kotlin(&base, ParseMode::Full)
            .tree().syntax().descendants_with_tokens().filter_map(NodeOrToken::into_token)
            .filter(|tok| !tok.kind().is_trivia() && tok.text_range().end() <= seed_end)
            .collect();
        for tok in tokens.into_iter().step_by((seed.len() / 64).max(1)) {
            let r = tok.text_range();
            let edits = [("delete", TextEdit::new(r, "")), ("duplicate", TextEdit::new(TextRange::empty(r.end()), format!(" {}", tok.text())))];
            for (kind, edit) in edits {
                let edited = apply_edits(&base, std::slice::from_ref(&edit));
                let (full, diet) = (parse_kotlin(&edited, ParseMode::Full), parse_kotlin(&edited, ParseMode::Diet));
                assert_eq!(full.tree().syntax().text().to_string(), edited, "{name} ({kind})");
                assert_eq!(diet.tree().syntax().text().to_string(), edited, "{name} ({kind})");
                assert!(full.errors().len() <= MAX_ERRORS_PER_FILE, "{name} ({kind})");
                let breaks_delimiter = matches!(
                    tok.kind(),
                    SyntaxKind::L_BRACE
                        | SyntaxKind::R_BRACE
                        | SyntaxKind::STRING_TEMPLATE_START
                        | SyntaxKind::STRING_TEMPLATE_END
                        | SyntaxKind::TEMPLATE_ENTRY_START
                        | SyntaxKind::TEMPLATE_ENTRY_END
                );
                if !breaks_delimiter && !edited.contains("/*") && !edited.contains("\"\"\"") {
                    let kept = full.tree().syntax().descendants().any(|n| {
                        n.kind() == SyntaxKind::KT_FUN_DECL
                            && n.children().any(|c| {
                                c.kind() == SyntaxKind::KT_NAME
                                    && c.text().to_string().trim() == SENTINEL_NAME
                            })
                    });
                    assert!(kept, "{name} ({kind} {:?}): lost trailing decl", tok.text());
                }
                edits_checked += 1;
            }
        }
    }
    assert!(edits_checked >= 40, "expected sampled edits, got {edits_checked}");
}

#[test]
fn kotlin_incremental_reparse_with_errors_on_both_sides_deterministic() {
    let cases = [
        ("fun brokenBefore(a: Int { }\nfun middle() {\n    val x = 1\n}\nfun brokenAfter( { }\n", "1", "x + 2", true),
        ("class A {\n    fun badBefore(a: Int { }\n    inline fun mid(block: () -> Unit) {\n        val a = 10\n        block()\n    }\n    fun badAfter( { }\n}\n", "10", "20", true),
        ("fun eOne() { val a = ( }\nfun mid() {\n    val b = 1\n}\nfun eTwo() { val c = ) }\n", "val b = 1", "val b = 2", true),
        ("fun brokenBefore(a: Int { }\nfun middle() {\n    val x = 1\n}\nfun brokenAfter( { }\n", "val x = 1", "val x = (", false),
    ];
    for (old, needle, replacement, must_reparse) in cases {
        let edit = edit_for(old, needle, replacement);
        let new_text = apply_edits(old, std::slice::from_ref(&edit));
        let tokens = TokenSnapshot::lex(Language::Kotlin, new_text.as_str().into());
        let (_, full_old_errors) = fresh_parse(old, Language::Kotlin, ParseMode::Full);
        assert!(full_old_errors.iter().any(|e| e.range.end() <= edit.range.start()), "need prefix error");
        assert!(full_old_errors.iter().any(|e| e.range.start() >= edit.range.end()), "need suffix error");
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let (old_green, old_errors) = fresh_parse(old, Language::Kotlin, mode);
            let result = incremental_reparse(&old_green, &old_errors, old, &edit, &tokens, mode);
            if must_reparse {
                assert_eq!(result.unwrap_or_else(|| panic!("{mode:?} expected reparse")), fresh_parse(&new_text, Language::Kotlin, mode));
            } else if let Some(reparsed) = result {
                assert_eq!(reparsed, fresh_parse(&new_text, Language::Kotlin, mode));
            }
        }
    }
}

const BROKEN_KT_PREFIXES: &[&str] = &["fun before( { }\n", "val badBefore = \n", "class BadBefore(x: Int {\n}\n", "fun before() { val a = ( }\n"];
const BROKEN_KT_SUFFIXES: &[&str] = &["\nfun after( { }\n", "\nval badAfter = \n", "\nclass BadAfter(y: String {\n}\n", "\nfun after() { val b = ) }\n"];
const MIDDLE_KT_BODIES: &[&str] = &["fun target() {\n    val x = 1\n    val y = 2\n}\n", "inline fun target() {\n    val x = 1\n    val y = 2\n}\n"];
const EDIT_REPLACEMENTS: &[&str] = &["", "42", "x + y", "val z = ", "(", ")", "{", "}", "fun inner() { val k = 1 }", "\n"];

proptest! {
    #[test]
    fn kotlin_incremental_reparse_with_errors_on_both_sides_matches_or_declines(
        prefix in prop::sample::select(BROKEN_KT_PREFIXES),
        middle in prop::sample::select(MIDDLE_KT_BODIES),
        suffix in prop::sample::select(BROKEN_KT_SUFFIXES),
        start_idx in any::<prop::sample::Index>(),
        del_len in 0usize..12,
        replacement in prop::sample::select(EDIT_REPLACEMENTS),
    ) {
        let source = format!("{prefix}{middle}{suffix}");
        let mid_start = prefix.len();
        let mut edit_start = mid_start + start_idx.index(middle.len());
        while !source.is_char_boundary(edit_start) { edit_start += 1; }
        let mut edit_end = (edit_start + del_len).min(mid_start + middle.len());
        while !source.is_char_boundary(edit_end) { edit_end += 1; }
        let edit = TextEdit::new(TextRange::new(TextSize::from(edit_start as u32), TextSize::from(edit_end as u32)), replacement);
        let new_text = apply_edits(&source, std::slice::from_ref(&edit));
        let tokens = TokenSnapshot::lex(Language::Kotlin, new_text.as_str().into());
        for mode in [ParseMode::Full, ParseMode::Diet] {
            let (old_green, old_errors) = fresh_parse(&source, Language::Kotlin, mode);
            let Some(reparsed) = incremental_reparse(&old_green, &old_errors, &source, &edit, &tokens, mode) else {
                continue;
            };
            let expected = fresh_parse(&new_text, Language::Kotlin, mode);
            prop_assert_eq!(reparsed.0, expected.0, "{:?} tree mismatch", mode);
            prop_assert_eq!(reparsed.1, expected.1, "{:?} errors mismatch", mode);
        }
    }
}
