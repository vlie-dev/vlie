// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_syntax::{counters, positioning, structural, analysis}`
//! through their public APIs.

use std::sync::Arc;

use parking_lot::Mutex;
use rowan::{
    GreenNode, GreenNodeBuilder, GreenToken, NodeOrToken, TextRange, TextSize, TokenAtOffset,
};
use vlie_core::{
    FileId, JavaFeature, JavaVersion, KotlinCompilerVersion, KotlinVersion, Language,
    TargetVersions,
};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parser_java::{parse_java_at_raw, parse_java_raw, parse_java_type_raw};
use vlie_parser_kotlin::parse_kotlin_raw;
use vlie_runtime::counters::{AnalysisPhase, WorkCount, delta};
use vlie_syntax::analysis::{
    JumpTarget, ParentMap, SyntaxCheck, SyntaxContext, checked_after_construct, java_label_name,
    kind_scoped_check, reported_after_construct, run_checks, run_enabled_checks, token_after,
};
use vlie_syntax::positioning::*;
use vlie_syntax::{ParseMode, ParseResult, SyntaxNode, counters, structural::validate_cst};
use vlie_syntax_kind::SyntaxKind;

fn raw(kind: SyntaxKind) -> rowan::SyntaxKind {
    rowan::SyntaxKind(kind as u16)
}
fn java_root(src: &str) -> SyntaxNode {
    parse_java_raw(src, ParseMode::Full).cst()
}
fn kotlin_root(src: &str) -> SyntaxNode {
    parse_kotlin_raw(src, ParseMode::Full).cst()
}
fn first_of(root: &SyntaxNode, kind: SyntaxKind) -> SyntaxNode {
    root.descendants().find(|n| n.kind() == kind).unwrap()
}
fn range_of(src: &str, needle: &str) -> TextRange {
    let start = src.find(needle).unwrap();
    TextRange::at(
        TextSize::from(start as u32),
        TextSize::from(needle.len() as u32),
    )
}
fn first_ident(node: &SyntaxNode) -> Option<String> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text().to_string())
}
fn counter_value(snapshot: &[WorkCount], name: &str) -> u64 {
    snapshot
        .iter()
        .find(|entry| entry.name == name)
        .unwrap()
        .value
}
fn build_token_node(kind: SyntaxKind, tokens: &[(SyntaxKind, &str)]) -> SyntaxNode {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(kind));
    for &(tok_kind, text) in tokens {
        b.token(raw(tok_kind), text);
    }
    b.finish_node();
    SyntaxNode::new_root(b.finish())
}
fn wrap_in_error(node: &SyntaxNode) -> SyntaxNode {
    let child = NodeOrToken::<GreenNode, GreenToken>::Node(node.green().to_owned());
    SyntaxNode::new_root(GreenNode::new(raw(SyntaxKind::ERROR), [child]))
}

struct CountingCheck {
    name: &'static str,
    languages: &'static [Language],
    kinds: &'static [SyntaxKind],
    codes: &'static [DiagnosticKind],
    visited: Arc<Mutex<Vec<SyntaxKind>>>,
    emit: Option<DiagnosticKind>,
}
impl CountingCheck {
    fn new(
        name: &'static str,
        languages: &'static [Language],
        kinds: &'static [SyntaxKind],
        codes: &'static [DiagnosticKind],
        emit: Option<DiagnosticKind>,
    ) -> (Self, Arc<Mutex<Vec<SyntaxKind>>>) {
        let visited = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                name,
                languages,
                kinds,
                codes,
                visited: Arc::clone(&visited),
                emit,
            },
            visited,
        )
    }
}
impl SyntaxCheck for CountingCheck {
    fn name(&self) -> &'static str {
        self.name
    }
    fn languages(&self) -> &'static [Language] {
        self.languages
    }
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        self.kinds
    }
    fn codes(&self) -> &'static [DiagnosticKind] {
        self.codes
    }
    fn visit(
        &self,
        node: &SyntaxNode,
        _: &ParentMap,
        _: FileId,
        _: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visited.lock().push(node.kind());
        if let Some(kind) = self.emit
            && !node.text_range().is_empty()
        {
            out.push(Diagnostic::new(kind, node.text_range()));
        }
    }
}

struct ContextProbe<F> {
    languages: &'static [Language],
    kinds: &'static [SyntaxKind],
    on_visit: F,
}
impl<F: Fn(&SyntaxNode, &SyntaxContext) + Send + Sync> SyntaxCheck for ContextProbe<F> {
    fn name(&self) -> &'static str {
        "context-probe"
    }
    fn languages(&self) -> &'static [Language] {
        self.languages
    }
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        self.kinds
    }
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JBreakOutsideSwitchOrLoop]
    }
    fn visit(
        &self,
        _: &SyntaxNode,
        _: &ParentMap,
        _: FileId,
        _: Language,
        _: &mut Vec<Diagnostic>,
    ) {
    }
    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _: &ParentMap,
        context: &SyntaxContext,
        _: FileId,
        _: Language,
        _: &mut Vec<Diagnostic>,
    ) {
        (self.on_visit)(node, context);
    }
}

fn run_probe<T: Send + 'static>(
    root: &SyntaxNode,
    language: Language,
    kinds: &'static [SyntaxKind],
    versions: TargetVersions,
    on_visit: impl Fn(&SyntaxNode, &SyntaxContext, &mut Vec<T>) + Send + Sync + 'static,
) -> Vec<T> {
    let out = Arc::new(Mutex::new(Vec::new()));
    let out_ref = Arc::clone(&out);
    let languages: &'static [Language] = if language == Language::Java {
        &[Language::Java]
    } else {
        &[Language::Kotlin]
    };
    let probe: Box<dyn SyntaxCheck> = Box::new(ContextProbe {
        languages,
        kinds,
        on_visit: move |node: &SyntaxNode, ctx: &SyntaxContext| {
            on_visit(node, ctx, &mut out_ref.lock());
        },
    });
    let _ = run_checks(
        root,
        &ParentMap::build(root),
        FileId::new(0),
        language,
        &[probe],
        versions,
    );
    let mut guard = out.lock();
    std::mem::take(&mut *guard)
}

// === Counters ===

#[test]
fn counters_snapshot_and_delta_cover_all_eight_and_increments() {
    let entries: Vec<_> = counters::snapshot()
        .into_iter()
        .map(|c| (c.phase, c.name))
        .collect();
    assert_eq!(
        entries,
        vec![
            (AnalysisPhase::Parsing, "full_parses"),
            (AnalysisPhase::Parsing, "diet_parses"),
            (AnalysisPhase::Parsing, "parse_events"),
            (AnalysisPhase::Parsing, "rollbacks"),
            (AnalysisPhase::Parsing, "events_discarded"),
            (AnalysisPhase::Parsing, "position_steps"),
            (AnalysisPhase::SemanticChecks, "syntax_check_files"),
            (AnalysisPhase::SemanticChecks, "syntax_check_visits"),
        ]
    );

    let root = java_root("class A { int x = 1; }");
    let before_pos = counters::snapshot();
    let _ = token_at_offset(&root, TextSize::from(6));
    assert!(counter_value(&delta(&before_pos, &counters::snapshot()), "position_steps") > 0);

    let expected = root.descendants().count() as u64;
    let before_chk = counters::snapshot();
    let visited = run_probe(
        &root,
        Language::Java,
        &[],
        TargetVersions::default(),
        |n, _, out| out.push(n.kind()),
    );
    assert!(
        counter_value(
            &delta(&before_chk, &counters::snapshot()),
            "syntax_check_visits"
        ) >= expected
    );
    assert_eq!(visited.len() as u64, expected);
}

// === Positioning ===

#[test]
fn source_text_type_text_and_significant_text_handle_trivia_and_annotations() {
    let root = java_root("class A { /** doc */ int /* mid */ x = 1; // end\n }");
    assert_eq!(
        source_text(&first_of(&root, SyntaxKind::FIELD_DECL)),
        "intx=1;"
    );
    assert_eq!(source_text(&root), "classA{intx=1;}");
    assert_eq!(source_text(&ParseResult::empty().cst()), "");

    let ty = first_of(
        &parse_java_type_raw("@A /* c */ Outer . @B Inner < @C T >").cst(),
        SyntaxKind::CLASS_TYPE,
    );
    assert_eq!(type_text(&ty), "Outer.Inner<T>");

    let spaced = build_token_node(
        SyntaxKind::FIELD_DECL,
        &[
            (SyntaxKind::WHITESPACE, "  "),
            (SyntaxKind::BLOCK_COMMENT, "/* a */"),
            (SyntaxKind::INT_KW, "int"),
            (SyntaxKind::WHITESPACE, " "),
            (SyntaxKind::IDENT, "x"),
            (SyntaxKind::BLOCK_COMMENT, "/* b */"),
            (SyntaxKind::WHITESPACE, "  "),
        ],
    );
    assert_eq!(significant_text(&spaced), "int x");
    let trivia = build_token_node(
        SyntaxKind::ERROR,
        &[
            (SyntaxKind::WHITESPACE, "  "),
            (SyntaxKind::BLOCK_COMMENT, "/* only */"),
            (SyntaxKind::NEWLINE, "\n"),
        ],
    );
    assert_eq!(significant_text(&trivia), "");
}

#[test]
fn javac_tree_position_handles_call_with_trivia_postfix_and_fallback() {
    let call_src = "class A { void f() { foo /* c */ (1); } }";
    let call_pos = usize::from(javac_tree_position(&first_of(
        &java_root(call_src),
        SyntaxKind::CALL_EXPR,
    )));
    assert_eq!(call_pos, call_src.find("(1)").unwrap());
    assert!(call_pos > call_src.find("/* c */").unwrap());

    let multiline = "class A { void f() { foo\n // c\n (1); } }";
    assert_eq!(
        usize::from(javac_tree_position(&first_of(
            &java_root(multiline),
            SyntaxKind::CALL_EXPR
        ))),
        multiline.find("(1)").unwrap()
    );

    let post_src = "class A { void f(int x) { x++; } }";
    assert_eq!(
        usize::from(javac_tree_position(&first_of(
            &java_root(post_src),
            SyntaxKind::POSTFIX_EXPR
        ))),
        post_src.find("++").unwrap()
    );

    let bin_src = "class A { void f(int a, int b) { int c = a + b; } }";
    let binary = first_of(&java_root(bin_src), SyntaxKind::BINARY_EXPR);
    assert_eq!(
        javac_tree_position(&binary),
        javac_expression_position(&binary)
    );
    assert_eq!(
        usize::from(javac_tree_position(&binary)),
        bin_src.find('+').unwrap()
    );
}

#[test]
fn javac_expression_position_covers_assign_class_type_annotated_array_and_error_wrapper() {
    let assign_src = "class A { void f(int x) { x = 1; x += 2; } }";
    let assigns: Vec<_> = java_root(assign_src)
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::ASSIGN_EXPR)
        .collect();
    assert_eq!(assigns.len(), 2);
    assert_eq!(
        usize::from(javac_expression_position(&assigns[0])),
        assign_src.find("= 1").unwrap()
    );
    assert_eq!(
        usize::from(javac_expression_position(&assigns[1])),
        assign_src.find("+= 2").unwrap()
    );

    for (src, expected) in [
        ("String", 0usize),
        ("a.B.C", "a.B.C".rfind('.').unwrap()),
        ("a.B<T>", "a.B<T>".find('<').unwrap()),
        ("a.B<T>.C", "a.B<T>.C".rfind('.').unwrap()),
    ] {
        let ty = first_of(&parse_java_type_raw(src).cst(), SyntaxKind::CLASS_TYPE);
        assert_eq!(
            usize::from(javac_expression_position(&ty)),
            expected,
            "{src}"
        );
    }

    let arr_src = "int @A []";
    let arr_ty = first_of(&parse_java_type_raw(arr_src).cst(), SyntaxKind::ARRAY_TYPE);
    assert_eq!(
        usize::from(javac_expression_position(&arr_ty)),
        arr_src.find('@').unwrap()
    );

    let nested_src = "a.B<T>.C";
    let nested_ty = first_of(
        &parse_java_type_raw(nested_src).cst(),
        SyntaxKind::CLASS_TYPE,
    );
    assert_eq!(
        usize::from(javac_expression_position(&wrap_in_error(&nested_ty))),
        nested_src.rfind('.').unwrap()
    );
    assert_eq!(
        usize::from(javac_expression_position(&wrap_in_error(&arr_ty))),
        arr_src.find('@').unwrap()
    );
}

#[test]
fn clause_keyword_and_clause_range_cover_clauses_and_missing_keyword_fallback() {
    let iface_src = "sealed interface I extends /* c */ A permits /* c */ B {}";
    let iface_root = java_root(iface_src);
    let ext = first_of(&iface_root, SyntaxKind::EXTENDS_LIST);
    assert_eq!(clause_keyword(&ext).unwrap().kind(), SyntaxKind::EXTENDS_KW);
    assert_eq!(&iface_src[clause_range(&ext)], "extends /* c */ A");
    let perm = first_of(&iface_root, SyntaxKind::PERMITS_LIST);
    assert_eq!(clause_keyword(&perm).unwrap().text(), "permits");
    assert_eq!(&iface_src[clause_range(&perm)], "permits /* c */ B");

    let cls_src = "class C implements /* c */ I {}";
    let imp = first_of(&java_root(cls_src), SyntaxKind::IMPLEMENTS_LIST);
    assert_eq!(
        clause_keyword(&imp).unwrap().kind(),
        SyntaxKind::IMPLEMENTS_KW
    );
    assert_eq!(&cls_src[clause_range(&imp)], "implements /* c */ I");

    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::CLASS_DECL));
    b.start_node(raw(SyntaxKind::NAME));
    b.token(raw(SyntaxKind::IDENT), "C");
    b.finish_node();
    b.start_node(raw(SyntaxKind::EXTENDS_LIST));
    b.token(raw(SyntaxKind::IDENT), "Base");
    b.finish_node();
    b.finish_node();
    let synth = SyntaxNode::new_root(b.finish());
    let orphan = first_of(&synth, SyntaxKind::EXTENDS_LIST);
    assert!(clause_keyword(&orphan).is_none());
    assert_eq!(clause_range(&orphan), orphan.text_range());
    assert!(clause_keyword(&synth).is_none());
    assert_eq!(clause_range(&synth), synth.text_range());
}

#[test]
fn first_significant_significant_range_and_token_before_cover_boundaries() {
    let src = "  /* lead */ class Alpha { /* c */  int x; }  // end\n";
    let root = java_root(src);

    assert_eq!(
        first_significant(&root, range_of(src, "/* c */  int"))
            .unwrap()
            .kind(),
        SyntaxKind::INT_KW
    );
    assert!(first_significant(&root, range_of(src, "/* c */  ")).is_none());
    assert_eq!(
        first_significant(&root, range_of(src, "lph"))
            .unwrap()
            .text(),
        "Alpha"
    );

    let empty = TextRange::empty(TextSize::from(5));
    assert_eq!(significant_range(&root, empty), empty);
    let past_end = TextRange::new(
        TextSize::from(0),
        root.text_range().end() + TextSize::from(10),
    );
    assert_eq!(significant_range(&root, past_end), past_end);

    assert!(significant_token_before(&root, TextSize::from(0)).is_none());
    assert!(significant_token_before(&root, range_of(src, "class").start()).is_none());
    assert_eq!(
        significant_token_before(&root, range_of(src, "lph").start())
            .unwrap()
            .kind(),
        SyntaxKind::CLASS_KW
    );
    assert_eq!(
        significant_token_before(&root, root.text_range().end())
            .unwrap()
            .kind(),
        SyntaxKind::R_BRACE
    );
}

#[test]
fn token_at_offset_headers_and_member_selection_handle_edge_cases() {
    assert!(matches!(
        token_at_offset(&ParseResult::empty().cst(), TextSize::from(0)),
        TokenAtOffset::None
    ));

    let cls_root = java_root("class A { int x; }");
    let body = first_of(&cls_root, SyntaxKind::CLASS_BODY);
    assert!(matches!(
        token_at_offset(&body, TextSize::from(0)),
        TokenAtOffset::None
    ));
    assert!(declaration_keyword(&cls_root).is_none());
    let no_direct_tok = SyntaxNode::new_root(GreenNode::new(
        raw(SyntaxKind::CLASS_DECL),
        [NodeOrToken::<GreenNode, GreenToken>::Node(
            body.green().to_owned(),
        )],
    ));
    assert!(declaration_keyword(&no_direct_tok).is_none());

    let mod_src = "@Deprecated open module com.example.app {}";
    let mod_decl = first_of(
        &parse_java_at_raw("module-info.java", mod_src, ParseMode::Full).cst(),
        SyntaxKind::MODULE_DECL,
    );
    assert_eq!(
        &mod_src[declaration_header(&mod_decl)],
        "open module com.example.app"
    );
    let unnamed_cls = first_of(&java_root("class { }"), SyntaxKind::CLASS_DECL);
    assert_eq!(declaration_header(&unnamed_cls), unnamed_cls.text_range());
    let unnamed_mod = first_of(
        &parse_java_at_raw("module-info.java", "module { }", ParseMode::Full).cst(),
        SyntaxKind::MODULE_DECL,
    );
    assert_eq!(declaration_header(&unnamed_mod), unnamed_mod.text_range());

    let bad_catch = first_of(
        &java_root("class A { void f() { try {} catch (Exception e { } } }"),
        SyntaxKind::CATCH_CLAUSE,
    );
    assert_eq!(catch_clause_header(&bad_catch), bad_catch.text_range());
    let no_kw_catch = build_token_node(SyntaxKind::CATCH_CLAUSE, &[(SyntaxKind::R_PAREN, ")")]);
    assert_eq!(catch_clause_header(&no_kw_catch), no_kw_catch.text_range());

    let ms_src = "class A { /* c */ }";
    let ms_root = java_root(ms_src);
    let empty = TextRange::empty(TextSize::from(3));
    assert_eq!(member_selection(&ms_root, empty), empty);
    assert_eq!(
        member_selection(&ms_root, range_of(ms_src, "/* c */")),
        range_of(ms_src, "/* c */")
    );
    assert_eq!(
        member_selection(&ms_root, range_of(ms_src, "class")),
        range_of(ms_src, "class")
    );
    let beyond = TextRange::new(
        TextSize::from(0),
        ms_root.text_range().end() + TextSize::from(4),
    );
    assert_eq!(member_selection(&ms_root, beyond), beyond);
}

// === Structural validation ===

#[test]
fn validate_cst_accepts_valid_trees_and_empty_root_and_reports_composite_trivia() {
    assert!(validate_cst(&java_root("class A { /* c */ int x = 1; // e\n }")).is_empty());
    assert!(validate_cst(&kotlin_root("class A { /* c */ val x = 1 }")).is_empty());
    assert!(validate_cst(&ParseResult::empty().cst()).is_empty());

    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(SyntaxKind::SOURCE_FILE));
    b.start_node(raw(SyntaxKind::NEWLINE));
    b.token(raw(SyntaxKind::NEWLINE), "\n");
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_DECL));
    b.start_node(raw(SyntaxKind::LINE_COMMENT));
    b.token(raw(SyntaxKind::LINE_COMMENT), "// a");
    b.finish_node();
    b.start_node(raw(SyntaxKind::CLASS_BODY));
    for (k, t) in [
        (SyntaxKind::BLOCK_COMMENT, "/* b */"),
        (SyntaxKind::DOC_COMMENT, "/** c */"),
    ] {
        b.start_node(raw(k));
        b.token(raw(k), t);
        b.finish_node();
    }
    b.finish_node();
    b.finish_node();
    b.finish_node();
    assert_eq!(
        validate_cst(&SyntaxNode::new_root(b.finish())),
        vec![
            "HIER trivia kind NEWLINE appears as composite node under SOURCE_FILE",
            "HIER trivia kind LINE_COMMENT appears as composite node under CLASS_DECL",
            "HIER trivia kind BLOCK_COMMENT appears as composite node under CLASS_BODY",
            "HIER trivia kind DOC_COMMENT appears as composite node under CLASS_BODY",
        ]
    );
}

// === Analysis framework ===

#[test]
fn run_enabled_checks_filters_by_codes_language_and_kind_and_fast_paths_empty() {
    let root = java_root("class A { void m() {} int x; }");
    let pm = ParentMap::build(&root);
    let tv = TargetVersions::default();
    assert!(
        run_enabled_checks(&root, &pm, FileId::new(0), Language::Java, &[], tv, &|_| {
            true
        })
        .is_empty()
    );

    let (c_scoped, scoped) = CountingCheck::new(
        "java-scoped",
        &[Language::Java],
        &[SyntaxKind::METHOD_DECL],
        &[
            DiagnosticKind::JBreakOutsideSwitchOrLoop,
            DiagnosticKind::JContinueOutsideLoop,
        ],
        Some(DiagnosticKind::JContinueOutsideLoop),
    );
    let (c_univ, universal) = CountingCheck::new(
        "java-universal",
        &[Language::Java],
        &[],
        &[DiagnosticKind::JBreakOutsideSwitchOrLoop],
        None,
    );
    let (c_kt, kotlin) = CountingCheck::new(
        "kotlin-only",
        &[Language::Kotlin],
        &[],
        &[DiagnosticKind::KBreakOutsideLoop],
        None,
    );
    let checks: Vec<Box<dyn SyntaxCheck>> =
        vec![Box::new(c_scoped), Box::new(c_univ), Box::new(c_kt)];

    assert!(
        run_enabled_checks(
            &root,
            &pm,
            FileId::new(0),
            Language::Java,
            &checks,
            tv,
            &|_| false
        )
        .is_empty()
    );
    assert!(scoped.lock().is_empty() && universal.lock().is_empty() && kotlin.lock().is_empty());

    let partial = run_enabled_checks(
        &root,
        &pm,
        FileId::new(0),
        Language::Java,
        &checks,
        tv,
        &|c| c == DiagnosticKind::JContinueOutsideLoop,
    );
    assert_eq!(partial.len(), 1);
    assert_eq!(*scoped.lock(), vec![SyntaxKind::METHOD_DECL]);
    assert!(universal.lock().is_empty() && kotlin.lock().is_empty());

    scoped.lock().clear();
    let _ = run_enabled_checks(
        &root,
        &pm,
        FileId::new(0),
        Language::Java,
        &checks,
        tv,
        &|_| true,
    );
    assert_eq!(*scoped.lock(), vec![SyntaxKind::METHOD_DECL]);
    assert_eq!(universal.lock().len(), root.descendants().count());
    assert!(kotlin.lock().is_empty());
}

#[test]
fn kind_scoped_check_and_default_visit_with_context_forward_metadata_and_visits() {
    let root = java_root("class A { int x; void m() {} }");
    let pm = ParentMap::build(&root);
    let tv = TargetVersions::default();

    let (univ, default_visits) = CountingCheck::new(
        "universal-default",
        &[Language::Java],
        &[],
        &[DiagnosticKind::JBreakOutsideSwitchOrLoop],
        None,
    );
    let _ = run_checks(
        &root,
        &pm,
        FileId::new(0),
        Language::Java,
        &[Box::new(univ)],
        tv,
    );
    assert_eq!(default_visits.lock().len(), root.descendants().count());

    let (inner, wrapped_visits) = CountingCheck::new(
        "wrapped-inner",
        &[Language::Java],
        &[],
        &[DiagnosticKind::JContinueOutsideLoop],
        Some(DiagnosticKind::JContinueOutsideLoop),
    );
    let wrapped = kind_scoped_check(inner, &[SyntaxKind::FIELD_DECL]);
    assert_eq!(wrapped.name(), "wrapped-inner");
    assert_eq!(wrapped.languages(), &[Language::Java]);
    assert_eq!(wrapped.codes(), &[DiagnosticKind::JContinueOutsideLoop]);
    assert_eq!(wrapped.interested_kinds(), &[SyntaxKind::FIELD_DECL]);

    let mut direct_out = Vec::new();
    wrapped.visit(
        &first_of(&root, SyntaxKind::FIELD_DECL),
        &pm,
        FileId::new(0),
        Language::Java,
        &mut direct_out,
    );
    assert_eq!(direct_out.len(), 1);
    assert_eq!(*wrapped_visits.lock(), vec![SyntaxKind::FIELD_DECL]);

    wrapped_visits.lock().clear();
    let run_out = run_checks(&root, &pm, FileId::new(0), Language::Java, &[wrapped], tv);
    assert_eq!(run_out.len(), 1);
    assert_eq!(*wrapped_visits.lock(), vec![SyntaxKind::FIELD_DECL]);

    let ctx_seen = Arc::new(Mutex::new(Vec::new()));
    let ctx_ref = Arc::clone(&ctx_seen);
    let scoped_probe = kind_scoped_check(
        ContextProbe {
            languages: &[Language::Java],
            kinds: &[],
            on_visit: move |n: &SyntaxNode, ctx: &SyntaxContext| {
                ctx_ref.lock().push((n.kind(), ctx.java_enclosing_type()));
            },
        },
        &[SyntaxKind::METHOD_DECL],
    );
    let _ = run_checks(
        &root,
        &pm,
        FileId::new(0),
        Language::Java,
        &[scoped_probe],
        tv,
    );
    assert_eq!(
        *ctx_seen.lock(),
        vec![(SyntaxKind::METHOD_DECL, Some(SyntaxKind::CLASS_DECL))]
    );
}

#[test]
fn token_after_and_checked_reported_after_construct_handle_mid_file_empty_and_eof() {
    let mid_src = "class /* c */ \n A /* d */ {}";
    let mid_root = java_root(mid_src);
    let class_kw = declaration_keyword(&first_of(&mid_root, SyntaxKind::CLASS_DECL)).unwrap();
    assert_eq!(
        token_after(&NodeOrToken::Token(class_kw)).unwrap().text(),
        "A"
    );
    let name_node = first_of(&mid_root, SyntaxKind::NAME);
    let next_brace = token_after(&NodeOrToken::Node(name_node.clone())).unwrap();
    assert_eq!(next_brace.kind(), SyntaxKind::L_BRACE);

    let base = Diagnostic::new(
        DiagnosticKind::JBreakOutsideSwitchOrLoop,
        range_of(mid_src, "class"),
    );
    let checked = checked_after_construct(base.clone(), &NodeOrToken::Node(name_node.clone()));
    assert_eq!(checked.checked_at(), Some(next_brace.text_range().start()));
    assert_eq!(checked.reported_at(), base.range.start());
    let reported = reported_after_construct(base, &NodeOrToken::Node(name_node));
    assert_eq!(reported.checked_at(), Some(next_brace.text_range().start()));
    assert_eq!(reported.reported_at(), next_brace.text_range().start());

    let empty_root = java_root("class N { void m() { return /* c */ ); } }");
    let empty_expr = first_of(&empty_root, SyntaxKind::RETURN_STMT)
        .children()
        .next()
        .unwrap();
    assert!(empty_expr.text_range().is_empty());
    assert_eq!(
        token_after(&NodeOrToken::Node(empty_expr)).unwrap().kind(),
        SyntaxKind::R_PAREN
    );

    let exact_eof = java_root("class A {}");
    let exact_brace = significant_token_before(&exact_eof, exact_eof.text_range().end()).unwrap();
    assert!(token_after(&NodeOrToken::Token(exact_brace)).is_none());

    let eof_src = "class A {}  /* end */\n";
    let eof_root = java_root(eof_src);
    let cls = first_of(&eof_root, SyntaxKind::CLASS_DECL);
    let last_rbrace = significant_token_before(&eof_root, eof_root.text_range().end()).unwrap();
    assert!(token_after(&NodeOrToken::Node(eof_root)).is_none());
    assert!(token_after(&NodeOrToken::Node(cls.clone())).is_none());
    assert!(token_after(&NodeOrToken::Token(last_rbrace)).is_none());

    let eof_diag = Diagnostic::new(
        DiagnosticKind::JBreakOutsideSwitchOrLoop,
        range_of(eof_src, "class"),
    );
    let checked_eof = checked_after_construct(eof_diag.clone(), &NodeOrToken::Node(cls.clone()));
    assert_eq!(checked_eof.checked_at(), Some(cls.text_range().end()));
    assert_eq!(checked_eof.reported_at(), eof_diag.range.start());
    let reported_eof = reported_after_construct(eof_diag, &NodeOrToken::Node(cls.clone()));
    assert_eq!(reported_eof.checked_at(), Some(cls.text_range().end()));
    assert_eq!(reported_eof.reported_at(), cls.text_range().end());
}

#[test]
fn parent_map_and_java_label_name_walk_ancestors_and_extract_labels() {
    let root = java_root("class A { void f() { outer: while (true) { break outer; break; } } }");
    let pm = ParentMap::build(&root);
    assert!(pm.ancestors(&root).next().is_none());
    let chain: Vec<_> = pm
        .ancestors(&first_of(&root, SyntaxKind::NAME))
        .map(|n| n.kind())
        .collect();
    assert_eq!(chain, vec![SyntaxKind::CLASS_DECL, SyntaxKind::SOURCE_FILE]);

    assert_eq!(
        java_label_name(&first_of(&root, SyntaxKind::LABELED_STMT)).as_deref(),
        Some("outer")
    );
    let breaks: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::BREAK_STMT)
        .collect();
    assert_eq!(breaks.len(), 2);
    assert_eq!(java_label_name(&breaks[0]).as_deref(), Some("outer"));
    assert_eq!(java_label_name(&breaks[1]), None);
}

// === Analysis context ===

#[test]
fn syntax_context_versions_and_feature_deduplication() {
    let versions = TargetVersions {
        java: JavaVersion::V21,
        kotlin: KotlinVersion::V2_3,
        java_preview: true,
        java_force_preview: true,
        ..TargetVersions::default()
    };
    let ran = run_probe(
        &java_root("class A {}"),
        Language::Java,
        &[SyntaxKind::SOURCE_FILE],
        versions,
        move |_, ctx, out| {
            assert_eq!(ctx.java_version(), JavaVersion::V21);
            assert!(ctx.java_preview());
            assert_eq!(ctx.target_versions(), &versions);
            assert_eq!(ctx.kotlin_version(), KotlinVersion::V2_3);
            assert!(ctx.record_java_feature(JavaFeature::Records));
            assert!(!ctx.record_java_feature(JavaFeature::Records));
            assert!(ctx.record_java_feature(JavaFeature::SealedClasses));
            out.push(true);
        },
    );
    assert_eq!(ran, vec![true]);
}

#[test]
fn syntax_context_tracks_java_enclosing_type_across_declarations_and_bodies() {
    let src = "class C { int inClass; } interface I { int inIface = 1; }\n\
        enum E { A { int inConst; }; int inEnum; } @interface Ann { int inAnn = 1; }\n\
        record R() { static int inRecord = 1; static Object o = new Object() { int inAnon; }; static int afterAnon = 2; }";
    let rec = run_probe(
        &java_root(src),
        Language::Java,
        &[SyntaxKind::SOURCE_FILE, SyntaxKind::FIELD_DECL],
        TargetVersions::default(),
        |n, ctx, out| {
            if n.kind() == SyntaxKind::SOURCE_FILE {
                out.push(("root".to_string(), ctx.java_enclosing_type()));
            } else if let Some(name) = first_ident(n)
                && (name.starts_with("in") || name == "afterAnon")
            {
                out.push((name, ctx.java_enclosing_type()));
            }
        },
    );
    let actual: Vec<_> = rec.iter().map(|(n, k)| (n.as_str(), *k)).collect();
    assert_eq!(
        actual,
        vec![
            ("root", None),
            ("inClass", Some(SyntaxKind::CLASS_DECL)),
            ("inIface", Some(SyntaxKind::INTERFACE_DECL)),
            ("inConst", Some(SyntaxKind::CLASS_DECL)),
            ("inEnum", Some(SyntaxKind::ENUM_DECL)),
            ("inAnn", Some(SyntaxKind::ANNOTATION_DECL)),
            ("inRecord", Some(SyntaxKind::RECORD_DECL)),
            ("inAnon", Some(SyntaxKind::CLASS_DECL)),
            ("afterAnon", Some(SyntaxKind::RECORD_DECL)),
        ]
    );
}

#[test]
fn syntax_context_tracks_java_jumps_labels_switch_expressions_and_return() {
    let src = "class C { { mark_init(); } C() { mark_ctor(); } void m(int a, int[] arr) {\n\
        mark_method(); for (int i = 0; i < 1; i++) { mark_for(); } for (int x : arr) { mark_foreach(); }\n\
        while (true) { mark_while(); Runnable r = () -> { mark_lambda(); }; }\n\
        do { mark_do(); } while (false); switch (a) { case 1: mark_switch_stmt(); }\n\
        int v = switch (a) { case 1 -> mark_switch_expr(); default -> 0; };\n\
        A: B: for (;;) { mark_labeled_loop(); } class Local { { mark_local_init(); } } mark_after(); }\n\
        void dups() { L: { L: ; Runnable r = () -> { L: ; }; class Inner { void n() { L: ; } } } L: ; } }";
    let root = java_root(src);
    let calls = run_probe(
        &root,
        Language::Java,
        &[SyntaxKind::CALL_EXPR],
        TargetVersions::default(),
        |n, ctx, out| {
            let text = source_text(n);
            if text.starts_with("mark_") {
                out.push((
                    text,
                    ctx.java_return_allowed(),
                    ctx.java_has_switch_expression(),
                    ctx.java_jump_targets().cloned().collect::<Vec<_>>(),
                ));
            }
        },
    );
    assert_eq!(
        calls,
        vec![
            ("mark_init()".into(), false, false, vec![]),
            ("mark_ctor()".into(), true, false, vec![]),
            ("mark_method()".into(), true, false, vec![]),
            ("mark_for()".into(), true, false, vec![JumpTarget::Loop]),
            ("mark_foreach()".into(), true, false, vec![JumpTarget::Loop]),
            ("mark_while()".into(), true, false, vec![JumpTarget::Loop]),
            ("mark_lambda()".into(), true, false, vec![]),
            ("mark_do()".into(), true, false, vec![JumpTarget::Loop]),
            (
                "mark_switch_stmt()".into(),
                true,
                false,
                vec![JumpTarget::SwitchStatement]
            ),
            (
                "mark_switch_expr()".into(),
                true,
                true,
                vec![JumpTarget::SwitchExpression]
            ),
            (
                "mark_labeled_loop()".into(),
                true,
                false,
                vec![
                    JumpTarget::Loop,
                    JumpTarget::Labeled {
                        label: "B".into(),
                        is_loop: true
                    },
                    JumpTarget::Labeled {
                        label: "A".into(),
                        is_loop: false
                    },
                ]
            ),
            ("mark_local_init()".into(), false, false, vec![]),
            ("mark_after()".into(), true, false, vec![]),
        ]
    );
    let dups = run_probe(
        &root,
        Language::Java,
        &[SyntaxKind::LABELED_STMT],
        TargetVersions::default(),
        |n, ctx, out| {
            if java_label_name(n).as_deref() == Some("L") {
                out.push(ctx.java_duplicate_label("L"));
            }
        },
    );
    assert_eq!(dups, vec![false, true, true, false, false]);
}

#[test]
fn syntax_context_tracks_kotlin_return_allowed_and_kotlinc_default_lambda_gate() {
    let src = "val top = mark_top()\nval anon = fun() { mark_anon() }\n\
        var prop: Int = 0\n get() { mark_getter(); return 1 }\n set(v) { mark_setter() }\n\
        class C { constructor() { mark_ctor() } }\n\
        fun outer() { mark_fun(); class Local { val x = mark_local() }; object Obj { val y = mark_obj() }; val lit = object { val z = mark_lit() }; mark_after() }\n\
        fun withDefaults(a: Int = run { mark_trailing() }, b: Int = run({ mark_value_arg() }),\n\
            c: Int = run @Ann { mark_annotated() }, d: Int = run lbl@{ mark_labeled() },\n\
            e: () -> Unit = { mark_bare_lambda() }, f: Unit = { mark_callee_lambda() }()) { mark_body() }\n\
        class WithDefault(val g: Int = run { mark_class_param() })\n";
    let root = kotlin_root(src);
    let collect = |compiler: KotlinCompilerVersion| {
        let tv = TargetVersions {
            kotlin_compiler: Some(compiler),
            ..TargetVersions::default()
        };
        run_probe(
            &root,
            Language::Kotlin,
            &[SyntaxKind::KT_CALL_EXPR],
            tv,
            |n, ctx, out| {
                let text = source_text(n);
                if text.starts_with("mark_") {
                    out.push((text, ctx.kotlin_return_allowed()));
                }
            },
        )
    };
    let expected = |inlined: bool| -> Vec<(&str, bool)> {
        vec![
            ("mark_top()", false),
            ("mark_anon()", true),
            ("mark_getter()", true),
            ("mark_setter()", true),
            ("mark_ctor()", true),
            ("mark_fun()", true),
            ("mark_local()", false),
            ("mark_obj()", false),
            ("mark_lit()", false),
            ("mark_after()", true),
            ("mark_trailing()", inlined),
            ("mark_value_arg()", inlined),
            ("mark_annotated()", inlined),
            ("mark_labeled()", inlined),
            ("mark_bare_lambda()", false),
            ("mark_callee_lambda()", false),
            ("mark_body()", true),
            ("mark_class_param()", inlined),
        ]
    };
    let old_res = collect(KotlinCompilerVersion::new(2, 1, 20));
    let new_res = collect(KotlinCompilerVersion::new(2, 2, 0));
    assert_eq!(
        old_res
            .iter()
            .map(|(s, b)| (s.as_str(), *b))
            .collect::<Vec<_>>(),
        expected(true)
    );
    assert_eq!(
        new_res
            .iter()
            .map(|(s, b)| (s.as_str(), *b))
            .collect::<Vec<_>>(),
        expected(false)
    );
}

#[test]
fn syntax_context_tracks_kotlin_decl_scopes() {
    let src = "val inTop = 1\nclass Plain { val inPlain = 1 }\n\
        abstract class Abs { val inAbs = 1; fun m() { val inAbsFun = 1 } }\n\
        enum class En { A; val inEn = 1 }\nsealed class Sld { val inSld = 1 }\n\
        interface Iface { val inIface: Int }\nobject Obj { val inObj = 1 }\n\
        val litHolder = object { val inLit = 1 }\n";
    let rec = run_probe(
        &kotlin_root(src),
        Language::Kotlin,
        &[SyntaxKind::KT_PROPERTY_DECL],
        TargetVersions::default(),
        |n, ctx, out| {
            if let Some(name) = first_ident(n) {
                out.push((
                    name,
                    ctx.kotlin_const_scope_valid(),
                    ctx.kotlin_abstract_or_interface_scope(),
                    ctx.kotlin_init_block_allowed(),
                ));
            }
        },
    );
    let actual: Vec<_> = rec
        .iter()
        .map(|(n, a, b, c)| (n.as_str(), *a, *b, *c))
        .collect();
    assert_eq!(
        actual,
        vec![
            ("inTop", true, false, false),
            ("inPlain", false, false, true),
            ("inAbs", false, true, true),
            ("inAbsFun", false, true, false),
            ("inEn", false, true, true),
            ("inSld", false, true, true),
            ("inIface", false, true, false),
            ("inObj", true, false, true),
            ("litHolder", true, false, false),
            ("inLit", false, false, true),
        ]
    );
}
