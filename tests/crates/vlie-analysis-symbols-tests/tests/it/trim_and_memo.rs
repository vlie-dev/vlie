// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for crate-root helpers in `vlie_analysis_symbols`:
//! `trim_ranges`, `set_memo_capacity`, `is_test_source`, and `file_availability`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_analysis_symbols::argument_labels::{Callee, parameters};
use vlie_analysis_symbols::{file_availability, is_test_source, set_memo_capacity, trim_ranges};
use vlie_core::FileId;
use vlie_declaration_index::{resolve_type_id, type_decl};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::Name;
use vlie_parse_queries::MAX_ERRORS_PER_FILE;
use vlie_parse_queries::positioning::is_significant;
use vlie_parse_queries::queries::full_cst;
use vlie_salsa::{
    AvailabilityLevel, Compilation, CompilationId, Db, FileCompilations, SourcePaths, TestDb,
};

use crate::support::{full_root, offset_of, single_java_sealed, single_kotlin_sealed};

fn range_of(source: &str, needle: &str) -> TextRange {
    let start = offset_of(source, needle);
    let len = TextSize::try_from(needle.len()).expect("needle len fits in TextSize");
    TextRange::new(start, start + len)
}

fn slice_text(source: &str, range: TextRange) -> &str {
    &source[usize::from(range.start())..usize::from(range.end())]
}

// ---------------------------------------------------------------------------
// trim_ranges
// ---------------------------------------------------------------------------

#[test]
fn trim_ranges_empty_slice_is_a_noop() {
    let (db, sf) = single_java_sealed("");
    let mut out: Vec<Diagnostic> = Vec::new();
    trim_ranges(db.db(), sf, &mut out, 0);
    assert!(out.is_empty());
}

#[test]
fn trim_ranges_strips_java_whitespace_line_comments_and_block_comments() {
    let source = concat!(
        "  // leading line comment\n",
        "  /* block */ /** javadoc */ class Demo { /* mid */ int x = 1; // trailing\n",
        "  }   \n",
    );
    let (db, sf) = single_java_sealed(source);
    let root = full_root(db.db(), sf);

    let full_span = TextRange::new(TextSize::from(0), TextSize::try_from(source.len()).unwrap());
    let field_with_trivia = range_of(source, "/* mid */ int x = 1; // trailing\n");

    let mut diags = vec![
        Diagnostic::new(DiagnosticKind::JExpectedSemicolon, full_span),
        Diagnostic::new(DiagnosticKind::JUnexpectedInClassBody, field_with_trivia),
    ];

    trim_ranges(db.db(), sf, &mut diags, 0);

    assert_eq!(
        slice_text(source, diags[0].range),
        "class Demo { /* mid */ int x = 1; // trailing\n  }"
    );
    assert_eq!(slice_text(source, diags[1].range), "int x = 1;");
    assert!(is_significant(&root, diags[0].range));
    assert!(is_significant(&root, diags[1].range));
}

#[test]
fn trim_ranges_strips_kotlin_whitespace_and_nested_comments() {
    let source = concat!(
        "\t// kotlin line comment\n",
        "/* outer /* nested */ comment */ fun greet(name: String) = name // end\n",
        "   \n",
    );
    let (db, sf) = single_kotlin_sealed(source);
    let root = full_root(db.db(), sf);

    let full_span = TextRange::new(TextSize::from(0), TextSize::try_from(source.len()).unwrap());
    let param_with_trivia = range_of(source, "/* outer /* nested */ comment */ fun greet");

    let mut diags = vec![
        Diagnostic::new(DiagnosticKind::KExpectedRParen, full_span),
        Diagnostic::new(DiagnosticKind::KExpectedIdentifier, param_with_trivia),
    ];

    trim_ranges(db.db(), sf, &mut diags, 2);

    assert!(is_significant(&root, diags[0].range));
    assert!(is_significant(&root, diags[1].range));
    assert_eq!(
        slice_text(source, diags[0].range),
        "fun greet(name: String) = name"
    );
    assert_eq!(slice_text(source, diags[1].range), "fun greet");
}

#[test]
fn trim_ranges_preserves_point_and_trivia_only_diagnostics() {
    let source = "/* only comment */ class A {}";
    let (db, sf) = single_java_sealed(source);

    let comment_range = range_of(source, "/* only comment */");
    let point_offset = offset_of(source, "class");
    let mut diags = vec![
        Diagnostic::new(DiagnosticKind::JUnterminatedBlockComment, comment_range),
        Diagnostic::at_point(DiagnosticKind::JExpectedSemicolon, point_offset),
    ];

    trim_ranges(db.db(), sf, &mut diags, 2);

    assert_eq!(diags[0].range, comment_range);
    assert_eq!(diags[1].range, TextRange::empty(point_offset));
}

#[test]
fn trim_ranges_orders_syntax_prefix_on_trimmed_start_and_code_and_keeps_tail_order() {
    let source = "class Order {\n    /* trivia */ int first;\n    int second;\n}\n";
    let (db, sf) = single_java_sealed(source);

    // `first_with_trivia` starts earlier in raw bytes than `first_exact`,
    // and both trim to the exact same `int` token start.
    let first_with_trivia = range_of(source, "/* trivia */ int first");
    let first_exact = range_of(source, "int first");
    let second_exact = range_of(source, "int second");

    // Syntax slice (indices 0..3):
    // - Parser code (`J01001`) at `second`
    // - Parser code (`J01001`) at `first` (with trivia)
    // - Lexer code (`J00001`) at `first` (exact)
    // Tail slice (indices 3..5):
    // - Deliberately reversed order (`second` before `first`) to verify
    //   post-`syntax_len` order is preserved verbatim.
    let mut diags = vec![
        Diagnostic::new(DiagnosticKind::JExpectedSemicolon, second_exact),
        Diagnostic::new(DiagnosticKind::JExpectedSemicolon, first_with_trivia),
        Diagnostic::new(DiagnosticKind::JUnexpectedChar, first_exact),
        Diagnostic::new(DiagnosticKind::JUnexpectedInClassBody, second_exact),
        Diagnostic::new(DiagnosticKind::JUnexpectedInStatement, first_with_trivia),
    ];

    trim_ranges(db.db(), sf, &mut diags, 3);

    // Prefix 0..3 is sorted by (trimmed start, code): lexer J00001 before parser J01001 at `first`, then `second`.
    assert_eq!(diags[0].kind, DiagnosticKind::JUnexpectedChar);
    assert_eq!(diags[0].range, first_exact);

    assert_eq!(diags[1].kind, DiagnosticKind::JExpectedSemicolon);
    assert_eq!(diags[1].range, first_exact);

    assert_eq!(diags[2].kind, DiagnosticKind::JExpectedSemicolon);
    assert_eq!(diags[2].range, second_exact);

    // Tail 3..5 kept original order, while its ranges were still trimmed.
    assert_eq!(diags[3].kind, DiagnosticKind::JUnexpectedInClassBody);
    assert_eq!(diags[3].range, second_exact);

    assert_eq!(diags[4].kind, DiagnosticKind::JUnexpectedInStatement);
    assert_eq!(diags[4].range, first_exact);
}

#[test]
fn trim_ranges_trims_before_sorting_when_leading_trivia_would_invert_positions() {
    let source = "class Invert { int a;\n    /* long leading comment */ int b; }";
    let (db, sf) = single_java_sealed(source);

    // A recovery node covering `/* long leading comment */ int b` starts
    // after `a`, whereas a span starting on `/* ... */` before `b` vs exact `int b`:
    // Put `int b` with trivia starting BEFORE `int b`, and exact `int b` with a smaller code.
    let span_a = range_of(source, "int a");
    let span_b_trivia = range_of(source, "/* long leading comment */ int b");
    let span_b_exact = range_of(source, "int b");

    let mut diags = vec![
        Diagnostic::new(DiagnosticKind::JExpectedSemicolon, span_b_trivia),
        Diagnostic::new(DiagnosticKind::JUnexpectedChar, span_b_exact),
        Diagnostic::new(DiagnosticKind::JExpectedRBrace, span_a),
    ];

    trim_ranges(db.db(), sf, &mut diags, 3);

    // `span_a` comes first; at `int b`, lexer `J00001` sorts ahead of parser `J01001`
    // because `span_b_trivia` trimmed forward onto `int b` before sorting.
    assert_eq!(diags[0].kind, DiagnosticKind::JExpectedRBrace);
    assert_eq!(diags[0].range, span_a);
    assert_eq!(diags[1].kind, DiagnosticKind::JUnexpectedChar);
    assert_eq!(diags[1].range, span_b_exact);
    assert_eq!(diags[2].kind, DiagnosticKind::JExpectedSemicolon);
    assert_eq!(diags[2].range, span_b_exact);
}

#[test]
fn trim_ranges_trims_same_file_related_ranges_and_leaves_other_files_untouched() {
    let source_a = "class A { /* c1 */ int x; /* c2 */ int y; }";
    let source_b = "class B { /* other */ int z; }";

    let mut db = TestDb::new();
    let (sf_a, id_a) = db.add_java(source_a);
    let (_sf_b, id_b) = db.add_java(source_b);
    db.seal_workspace();

    let main_range = range_of(source_a, "/* c2 */ int y");
    let same_file_related = range_of(source_a, "/* c1 */ int x");
    let other_file_related = range_of(source_b, "/* other */ int z");
    // Also include a remote offset beyond `source_a.len()` to prove `trim_ranges`
    // does not clamp or touch foreign file ranges.
    let remote_past_end = TextRange::new(TextSize::from(500), TextSize::from(520));

    let diag = Diagnostic::new(DiagnosticKind::JUnexpectedInClassBody, main_range)
        .with_related(id_a, same_file_related, "same file")
        .with_related(id_b, other_file_related, "other file")
        .with_related(FileId::new(99), remote_past_end, "far file");

    let mut diags = vec![diag];
    trim_ranges(db.db(), sf_a, &mut diags, 1);

    assert_eq!(slice_text(source_a, diags[0].range), "int y");
    let related = diags[0].related();
    assert_eq!(related.len(), 3);
    assert_eq!(related[0].file, id_a);
    assert_eq!(slice_text(source_a, related[0].range), "int x");
    assert_eq!(related[1].file, id_b);
    assert_eq!(related[1].range, other_file_related);
    assert_eq!(related[2].file, FileId::new(99));
    assert_eq!(related[2].range, remote_past_end);
}

#[test]
fn trim_ranges_with_syntax_len_zero_and_full_len() {
    let source = "class Bounds { int a; int b; }";
    let (db, sf) = single_java_sealed(source);

    let a_range = range_of(source, " int a");
    let b_range = range_of(source, " int b");

    // `syntax_len == 0`: trims all entries without reordering.
    let mut unsorted = vec![
        Diagnostic::new(DiagnosticKind::JExpectedSemicolon, b_range),
        Diagnostic::new(DiagnosticKind::JUnexpectedChar, a_range),
    ];
    trim_ranges(db.db(), sf, &mut unsorted, 0);
    assert_eq!(slice_text(source, unsorted[0].range), "int b");
    assert_eq!(slice_text(source, unsorted[1].range), "int a");

    // `syntax_len == out.len()`: trims and sorts every entry.
    let mut sorted = vec![
        Diagnostic::new(DiagnosticKind::JExpectedSemicolon, b_range),
        Diagnostic::new(DiagnosticKind::JUnexpectedChar, a_range),
    ];
    let full = sorted.len();
    trim_ranges(db.db(), sf, &mut sorted, full);
    assert_eq!(slice_text(source, sorted[0].range), "int a");
    assert_eq!(slice_text(source, sorted[1].range), "int b");
}

#[test]
#[should_panic]
fn trim_ranges_panics_when_syntax_len_exceeds_slice_len() {
    let source = "class PanicCase { int x; }";
    let (db, sf) = single_java_sealed(source);
    let mut diags = vec![Diagnostic::new(
        DiagnosticKind::JExpectedSemicolon,
        range_of(source, "int x"),
    )];
    trim_ranges(db.db(), sf, &mut diags, 2);
}

// ---------------------------------------------------------------------------
// set_memo_capacity
// ---------------------------------------------------------------------------

#[test]
fn set_memo_capacity_preserves_argument_label_parameter_results_across_evictions() {
    let source = r#"
class Service {
    fun alpha(first: Int, second: String) {}
    fun beta(flag: Boolean, count: Long) {}
    fun gamma(x: Int, y: Int, z: Int) {}
}
class Box(val width: Int, var height: Int)
"#;
    let (mut db, sf) = single_kotlin_sealed(source);

    let check_all = |db: &dyn Db| {
        let service = resolve_type_id(db, "", "Service").expect("Service resolved");
        let box_cls = resolve_type_id(db, "", "Box").expect("Box resolved");

        let td = type_decl(db, service);
        let alpha_idx = td
            .members_by_name(db, &Name::new("alpha"))
            .first()
            .expect("alpha")
            .member_index;
        let beta_idx = td
            .members_by_name(db, &Name::new("beta"))
            .first()
            .expect("beta")
            .member_index;
        let gamma_idx = td
            .members_by_name(db, &Name::new("gamma"))
            .first()
            .expect("gamma")
            .member_index;

        let alpha_params = parameters(db, Callee::new(db, service, Some(alpha_idx), false));
        assert_eq!(alpha_params.len(), 2);
        assert!(alpha_params.contains_key("first"));
        assert!(alpha_params.contains_key("second"));

        let beta_params = parameters(db, Callee::new(db, service, Some(beta_idx), false));
        assert_eq!(beta_params.len(), 2);
        assert!(beta_params.contains_key("flag"));
        assert!(beta_params.contains_key("count"));

        let gamma_params = parameters(db, Callee::new(db, service, Some(gamma_idx), false));
        assert_eq!(gamma_params.len(), 3);
        assert!(gamma_params.contains_key("x"));
        assert!(gamma_params.contains_key("y"));
        assert!(gamma_params.contains_key("z"));

        let box_params = parameters(db, Callee::new(db, box_cls, None, true));
        assert_eq!(box_params.len(), 2);
        assert!(matches!(
            box_params.get("width"),
            Some(DefKind::Property(MemberId { owner, .. })) if *owner == box_cls
        ));
        assert!(matches!(
            box_params.get("height"),
            Some(DefKind::Property(MemberId { owner, .. })) if *owner == box_cls
        ));
    };

    // Exercise capacity 1 (forces eviction on every alternating callee),
    // then 0 (unbounded), 2, 16, and 512.
    for cap in [1, 0, 2, 16, 512, 1] {
        set_memo_capacity(db.db_mut(), cap);
        check_all(db.db());
        // Query a second round at the same capacity to exercise cache hits / re-eviction.
        check_all(db.db());
    }

    // Verify incremental updates still reflect accurately after resizing the memo cache.
    set_memo_capacity(db.db_mut(), 1);
    let updated = r#"
class Service {
    fun alpha(renamedFirst: Int, second: String) {}
    fun beta(flag: Boolean, count: Long) {}
    fun gamma(x: Int, y: Int, z: Int) {}
}
class Box(val width: Int, var height: Int)
"#;
    db.set_file_text(sf, updated);
    let service = resolve_type_id(db.db(), "", "Service").expect("Service resolved");
    let alpha_idx = type_decl(db.db(), service)
        .members_by_name(db.db(), &Name::new("alpha"))
        .first()
        .expect("alpha")
        .member_index;
    let alpha_params = parameters(
        db.db(),
        Callee::new(db.db(), service, Some(alpha_idx), false),
    );
    assert!(!alpha_params.contains_key("first"));
    assert!(alpha_params.contains_key("renamedFirst"));
    assert!(alpha_params.contains_key("second"));
}

// ---------------------------------------------------------------------------
// Root re-exports: is_test_source and file_availability
// ---------------------------------------------------------------------------

#[test]
fn is_test_source_distinguishes_test_main_and_unclaimed_compilations() {
    let mut db = TestDb::new();
    let (main_sf, main_id) = db.add_java("class Main {}");
    let (test_sf, test_id) = db.add_java("class MainTest {}");
    let (unclaimed_sf, _) = db.add_java("class Unclaimed {}");
    db.seal_workspace();

    // Without FileCompilations, every file counts as a production source.
    assert!(!is_test_source(db.db(), main_sf));
    assert!(!is_test_source(db.db(), test_sf));
    assert!(!is_test_source(db.db(), unclaimed_sf));

    let main_comp = CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("main"),
    };
    let test_comp = CompilationId {
        module: SmolStr::new("app"),
        name: SmolStr::new("test"),
    };
    let by_file = BTreeMap::from([(main_id, main_comp.clone()), (test_id, test_comp.clone())]);
    let compilations = BTreeMap::from([
        (main_comp, Compilation::default()),
        (test_comp.clone(), Compilation::default()),
    ]);
    let fc = FileCompilations::builder(by_file, compilations)
        .tests(BTreeSet::from([test_comp]))
        .new(db.db());
    db.db_mut().set_file_compilations(fc);

    assert!(!is_test_source(db.db(), main_sf));
    assert!(is_test_source(db.db(), test_sf));
    assert!(!is_test_source(db.db(), unclaimed_sf));
}

#[test]
fn file_availability_respects_level_floor_slow_observations_and_source_paths() {
    let mut db = TestDb::new();
    let (normal_sf, normal_id) = db.add_java("class Healthy { int x = 1; }");
    let (sp_sf, sp_id) = db.add_java("class OnSourcePath { int y = 2; }");
    db.seal_workspace();

    // Healthy file keeps every availability level.
    for level in [
        AvailabilityLevel::Lexical,
        AvailabilityLevel::OpenFilesParsed,
        AvailabilityLevel::FullyParsed,
        AvailabilityLevel::FullSemantic,
    ] {
        assert_eq!(file_availability(db.db(), normal_sf, level), level);
    }

    // Record a slow full parse for both files.
    let slow = Duration::from_secs(10);
    db.db()
        .full_parse_observations()
        .record(normal_id, normal_sf.content_hash(db.db()), slow);
    db.db()
        .full_parse_observations()
        .record(sp_id, sp_sf.content_hash(db.db()), slow);

    // Register `sp_id` as a source-path file.
    let source_paths = SourcePaths::new(db.db(), BTreeMap::new(), None, BTreeSet::from([sp_id]));
    db.db_mut().set_source_paths(source_paths);

    // Levels <= OpenFilesParsed are returned untouched even for a slow file.
    assert_eq!(
        file_availability(db.db(), normal_sf, AvailabilityLevel::Lexical),
        AvailabilityLevel::Lexical
    );
    assert_eq!(
        file_availability(db.db(), normal_sf, AvailabilityLevel::OpenFilesParsed),
        AvailabilityLevel::OpenFilesParsed
    );

    // Levels above OpenFilesParsed downgrade to OpenFilesParsed for a slow normal file.
    assert_eq!(
        file_availability(db.db(), normal_sf, AvailabilityLevel::FullyParsed),
        AvailabilityLevel::OpenFilesParsed
    );
    assert_eq!(
        file_availability(db.db(), normal_sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::OpenFilesParsed
    );

    // A source-path file is never downgraded by slow observations.
    assert_eq!(
        file_availability(db.db(), sp_sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::FullSemantic
    );

    // Editing the slow file changes its content hash, clearing the slow downgrade.
    db.set_file_text(normal_sf, "class Healthy { int x = 2; }");
    assert_eq!(
        file_availability(db.db(), normal_sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::FullSemantic
    );
}

#[test]
fn file_availability_downgrades_when_parse_errors_reach_cap() {
    let mut broken = String::from("class Broken {\n");
    for _ in 0..(MAX_ERRORS_PER_FILE + 25) {
        broken.push_str("    int = ;\n");
    }
    broken.push_str("}\n");

    let (db, sf) = single_java_sealed(&broken);
    let parse = full_cst(db.db(), sf);
    assert!(
        parse.errors.len() >= MAX_ERRORS_PER_FILE,
        "fixture must reach MAX_ERRORS_PER_FILE ({MAX_ERRORS_PER_FILE}), got {}",
        parse.errors.len()
    );

    assert_eq!(
        file_availability(db.db(), sf, AvailabilityLevel::Lexical),
        AvailabilityLevel::Lexical
    );
    assert_eq!(
        file_availability(db.db(), sf, AvailabilityLevel::OpenFilesParsed),
        AvailabilityLevel::OpenFilesParsed
    );
    assert_eq!(
        file_availability(db.db(), sf, AvailabilityLevel::FullyParsed),
        AvailabilityLevel::OpenFilesParsed
    );
    assert_eq!(
        file_availability(db.db(), sf, AvailabilityLevel::FullSemantic),
        AvailabilityLevel::OpenFilesParsed
    );
}
