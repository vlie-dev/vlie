// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie_syntax::parser` core, markers, support, tree sink,
//! diet/Java/Kotlin state, error frontier, groups, recovery, speculation, and
//! incremental body reparse helpers via their public APIs.

use std::sync::Arc;

use rowan::{GreenNodeBuilder, TextRange};
use vlie_diagnostics::{Diagnostic, DiagnosticKind as D, TextReplacement};
use vlie_lexing::lexer::{self, Lexed};
use vlie_lexing::token_cache::TokenSnapshot;
use vlie_syntax::counters::{EVENTS_DISCARDED, PARSE_EVENTS, ROLLBACKS};
use vlie_syntax::parser::core::java_state::{Angle, MethodBodies, Scans, TypeArgs};
use vlie_syntax::parser::core::recovery::{MAX_RECOVERY_TOKENS, SkipEnd};
use vlie_syntax::parser::core::{LexerFault, MemberBodies, Parser};
use vlie_syntax::parser::event::{ErrorSpan, Event};
use vlie_syntax::parser::reparse::{Language, TextEdit, brace_interior, incremental_reparse_with};
use vlie_syntax::parser::support::{Slot, child, children, slot_child, slot_children, token, word};
use vlie_syntax::parser::token_source::TokenSource;
use vlie_syntax::parser::tree_sink::TreeSink;
use vlie_syntax::parser::{AstNode, Entry, ParseMode, ParseResult, SyntaxNode, VlieLang, run_raw};
use vlie_syntax_kind::SyntaxKind as K;

macro_rules! node_wrapper {
    ($name:ident, $kind:path) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        struct $name(SyntaxNode);
        impl AstNode for $name {
            fn cast(node: SyntaxNode) -> Option<Self> {
                Self::can_cast(node.kind()).then_some(Self(node))
            }
            fn can_cast(kind: K) -> bool {
                kind == $kind
            }
            fn syntax(&self) -> &SyntaxNode {
                &self.0
            }
        }
    };
}
node_wrapper!(NameRefNode, K::NAME_REF);
node_wrapper!(SourceFileNode, K::SOURCE_FILE);

fn raw(kind: K) -> rowan::SyntaxKind {
    VlieLang::kind_to_raw(kind)
}
fn jlex(src: &str) -> Lexed {
    lexer::java::token_stream(src).into()
}
fn klex(src: &str) -> Lexed {
    lexer::kotlin::token_stream(src).into()
}
fn parser_for<'a>(lexed: &'a Lexed, src: &'a str, mode: ParseMode) -> Parser<'a> {
    Parser::new(TokenSource::from_lexed(lexed, src), mode)
}
fn finish_tree(src: &str, lexed: &Lexed, p: Parser<'_>) -> (SyntaxNode, Vec<Diagnostic>) {
    let (green, errs) =
        TreeSink::new(TokenSource::from_lexed(lexed, src), src, p.finish()).finish();
    (SyntaxNode::new_root(green), errs)
}
fn last_err(p: &Parser<'_>) -> (u32, D, ErrorSpan, Option<u32>) {
    match p.events().last() {
        Some(Event::Error {
            offset,
            kind,
            span,
            reported_at,
            ..
        }) => (*offset, *kind, *span, *reported_at),
        other => panic!("expected Event::Error, got {other:?}"),
    }
}

#[test]
fn lang_raw_kind_round_trip_parse_mode_and_parse_results() {
    for kind in [
        K::SOURCE_FILE,
        K::KT_SOURCE_FILE,
        K::IDENT,
        K::BLOCK_STUB,
        K::ERROR,
    ] {
        let r = <VlieLang as rowan::Language>::kind_to_raw(kind);
        assert_eq!(r, raw(kind));
        assert_eq!(<VlieLang as rowan::Language>::kind_from_raw(r), kind);
    }
    assert_eq!(ParseMode::default(), ParseMode::Full);

    let empty = ParseResult::empty();
    assert!(empty.errors.is_empty() && empty.cst().text().to_string().is_empty());
    assert_eq!(empty.green().text_len(), 0.into());

    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(K::SOURCE_FILE));
    b.token(raw(K::IDENT), "ok");
    b.finish_node();
    let green = b.finish();

    let ok_res = ParseResult::new(green.clone(), Arc::from([]));
    assert_eq!(
        (ok_res.cst().text().to_string(), ok_res.green()),
        ("ok".into(), &green)
    );
    let ok_typed = ok_res.into_typed::<SourceFileNode>();
    assert!(ok_typed.ok() && ok_typed.errors().is_empty());
    assert_eq!(
        (
            ok_typed.green(),
            ok_typed.tree().syntax().text().to_string()
        ),
        (&green, "ok".into())
    );

    let diag = Diagnostic::at_point(D::JExpectedSemicolon, 2.into());
    let err_typed =
        ParseResult::new(green, Arc::from([diag.clone()])).into_typed::<SourceFileNode>();
    assert!(!err_typed.ok() && err_typed.errors() == [diag]);
}

#[test]
#[should_panic(expected = "invariant: a tree holds only kinds")]
fn lang_kind_from_raw_panics_on_invalid_kind() {
    let _ = <VlieLang as rowan::Language>::kind_from_raw(rowan::SyntaxKind(u16::MAX));
}

#[test]
fn run_raw_handles_unread_tokens_and_counts_parse_events() {
    fn eat_one(p: &mut Parser) {
        if !p.at_end() {
            p.bump();
        }
    }
    let (src, lexed) = ("a b c", jlex("a b c"));
    for unread in [Some(D::JUnexpectedInDeclaration), None] {
        let before = PARSE_EVENTS.get();
        let res = run_raw(
            parser_for(&lexed, src, ParseMode::Full),
            src,
            &lexed,
            K::SOURCE_FILE,
            Entry {
                grammar: eat_one,
                unread,
            },
            &[],
        );
        assert!(PARSE_EVENTS.get() >= before + 5 && res.cst().text().to_string() == src);
        let kinds: Vec<_> = res.errors.iter().map(|d| d.kind).collect();
        match unread {
            Some(k) => assert_eq!(kinds, [k, k]),
            None => assert!(kinds.is_empty()),
        }
    }
}

#[test]
fn markers_complete_unless_empty_abandon_precede_change_kind_and_chains() {
    let (src, lexed) = ("a + b + c", jlex("a + b + c"));
    let mut p = parser_for(&lexed, src, ParseMode::Full);
    let root = p.start();

    let empty_pos = p.current_pos();
    p.start().complete_unless_empty(&mut p, empty_pos, K::ERROR);

    let m1 = p.start();
    p.bump(); // a
    let cm1 = m1.complete(&mut p, K::NAME_REF);
    assert_eq!(cm1.kind(), K::NAME_REF);
    let cm1 = cm1.change_kind(&mut p, K::CLASS_TYPE);
    assert_eq!(cm1.kind(), K::CLASS_TYPE);

    // Abandoning after `precede` resets `forward_parent` so `TreeSink` stays valid.
    cm1.precede(&mut p).abandon(&mut p);
    assert!(p.events().iter().any(|e| matches!(
        e,
        Event::Start {
            kind: K::CLASS_TYPE,
            forward_parent: None
        }
    )));

    // Multi-level `precede` chain + non-empty `complete_unless_empty`.
    let m2 = cm1.precede(&mut p);
    p.bump(); // +
    let rhs_pos = p.current_pos();
    let rhs = p.start();
    p.bump(); // b
    rhs.complete_unless_empty(&mut p, rhs_pos, K::NAME_REF);
    let cm2 = m2.complete(&mut p, K::BINARY_EXPR);

    let m3 = cm2.precede(&mut p);
    p.bump(); // +
    p.bump(); // c
    assert_eq!(m3.complete(&mut p, K::PAREN_EXPR).kind(), K::PAREN_EXPR);

    root.complete(&mut p, K::SOURCE_FILE);
    let (tree, errors) = finish_tree(src, &lexed, p);
    assert!(errors.is_empty() && tree.text().to_string() == src);
    let outer = tree.first_child().unwrap();
    let middle = outer.first_child().unwrap();
    assert_eq!(
        (outer.kind(), middle.kind()),
        (K::PAREN_EXPR, K::BINARY_EXPR)
    );
    assert_eq!(
        middle.children().map(|n| n.kind()).collect::<Vec<_>>(),
        [K::CLASS_TYPE, K::NAME_REF]
    );
}

#[test]
fn support_accessors_word_token_and_slot_edge_cases() {
    let mut b = GreenNodeBuilder::new();
    b.start_node(raw(K::ERROR));
    b.token(raw(K::KT_VAL_KW), "val");
    b.token(raw(K::IDENT), "record");
    for (kind, text) in [
        (K::WHILE_STMT, "nested"),
        (K::NAME_REF, "first"),
        (K::NAME_REF, "second"),
        (K::ARG_LIST, "args"),
        (K::NAME_REF, "third"),
    ] {
        b.start_node(raw(kind));
        b.token(raw(K::IDENT), text);
        b.finish_node();
    }
    b.finish_node();
    let parent = SyntaxNode::new_root(b.finish());

    let txt = |n: NameRefNode| n.syntax().text().to_string();
    assert_eq!(child::<NameRefNode>(&parent).map(txt), Some("first".into()));
    assert_eq!(
        children::<NameRefNode>(&parent)
            .map(txt)
            .collect::<Vec<_>>(),
        ["first", "second", "third"]
    );
    assert_eq!(
        token(&parent, K::KT_VAL_KW).map(|t| t.text().to_owned()),
        Some("val".into())
    );
    assert!(token(&parent, K::KT_VAR_KW).is_none());
    // `word` matches direct IDENT children only — never keywords or nested IDENTs.
    assert!(
        word(&parent, "val").is_none()
            && word(&parent, "nested").is_none()
            && word(&parent, "missing").is_none()
    );
    assert_eq!(
        word(&parent, "record").map(|t| t.text().to_owned()),
        Some("record".into())
    );

    const SLOTS: &[Slot] = &[
        Slot {
            takes: NameRefNode::can_cast,
            many: false,
            ends: &[K::ARG_LIST],
            others: Some(&[K::ARG_LIST]),
        },
        Slot {
            takes: NameRefNode::can_cast,
            many: false,
            ends: &[],
            others: None,
        },
        Slot {
            takes: NameRefNode::can_cast,
            many: true,
            ends: &[],
            others: None,
        },
    ];
    assert_eq!(slot_child::<NameRefNode>(&parent, 0, SLOTS), None);
    assert_eq!(
        slot_children::<NameRefNode>(&parent, 1, SLOTS)
            .map(txt)
            .collect::<Vec<_>>(),
        ["first"]
    );
    assert_eq!(
        slot_child::<NameRefNode>(&parent, 1, SLOTS).map(txt),
        Some("first".into())
    );
    assert_eq!(
        slot_children::<NameRefNode>(&parent, 2, SLOTS)
            .map(txt)
            .collect::<Vec<_>>(),
        ["second", "third"]
    );
    assert_eq!(slot_child::<NameRefNode>(&parent, 3, SLOTS), None);
    assert_eq!(slot_children::<NameRefNode>(&parent, 99, SLOTS).count(), 0);
}

#[test]
fn tree_sink_error_spans_expected_reported_at_and_split_tokens() {
    let (src, lexed) = ("  /* c */ foo bar", jlex("  /* c */ foo bar"));
    let err = |offset, kind, expected: &[K], span, reported_at| Event::Error {
        offset,
        kind,
        expected: expected.into(),
        span,
        reported_at,
    };
    let events = vec![
        Event::Start {
            kind: K::SOURCE_FILE,
            forward_parent: None,
        },
        err(
            10,
            D::JExpectedIdent,
            &[K::IDENT, K::CLASS_KW],
            ErrorSpan::NextToken,
            Some(2),
        ),
        err(10, D::JExpectedType, &[], ErrorSpan::Over(10), None),
        err(10, D::JExpectedType, &[], ErrorSpan::Over(5), None),
        err(10, D::JExpectedExpr, &[], ErrorSpan::Over(17), None),
        err(13, D::JExpectedSemicolon, &[], ErrorSpan::Point, None),
        Event::Token {
            kind: K::IDENT,
            n_raw_tokens: 1,
        },
        Event::Token {
            kind: K::IDENT,
            n_raw_tokens: 1,
        },
        err(
            src.len() as u32,
            D::JPrematureEOF,
            &[],
            ErrorSpan::Point,
            None,
        ),
        Event::Finish,
    ];
    let (green, errors) = TreeSink::new(TokenSource::from_lexed(&lexed, src), src, events).finish();
    assert_eq!(SyntaxNode::new_root(green).text().to_string(), src);
    let ranges: Vec<_> = errors
        .iter()
        .map(|d| (u32::from(d.range.start()), u32::from(d.range.end())))
        .collect();
    assert_eq!(
        ranges,
        [(10, 13), (10, 13), (10, 13), (10, 17), (13, 13), (17, 17)]
    );
    assert_eq!(errors[0].reported_at(), 2.into());
    assert_eq!(
        errors[0]
            .context
            .as_deref()
            .map(|c| c.expected_tokens.as_ref()),
        Some(&[K::IDENT, K::CLASS_KW][..])
    );

    let (tri, tri_lex) = (">>>", jlex(">>>"));
    let run_split = |steps: fn(&mut Parser)| -> Vec<(K, String)> {
        let mut p = parser_for(&tri_lex, tri, ParseMode::Full);
        let m = p.start();
        steps(&mut p);
        assert!(p.at_end());
        m.complete(&mut p, K::SOURCE_FILE);
        let (tree, errs) = finish_tree(tri, &tri_lex, p);
        assert!(errs.is_empty() && tree.text().to_string() == tri);
        tree.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .map(|t| (t.kind(), t.text().to_owned()))
            .collect()
    };
    assert_eq!(
        run_split(|p| {
            assert_eq!(p.current(), K::GT_GT_GT);
            p.bump_split(K::GT, K::GT_GT);
            assert_eq!(p.current(), K::GT_GT);
            p.bump_split(K::GT, K::GT);
            assert_eq!(p.current(), K::GT);
            p.bump();
        }),
        [
            (K::GT, ">".to_owned()),
            (K::GT, ">".to_owned()),
            (K::GT, ">".to_owned())
        ]
    );
    assert_eq!(
        run_split(|p| {
            p.bump_split(K::GT_GT, K::GT);
            p.bump();
        }),
        [(K::GT_GT, ">>".to_owned()), (K::GT, ">".to_owned())]
    );
}

#[test]
fn parser_navigation_fuel_limits_remaps_body_context_outer_node_and_rollback() {
    let (src, lexed) = ("foo ( a { b } )\nbar", klex("foo ( a { b } )\nbar"));
    let mut p = parser_for(&lexed, src, ParseMode::Full);

    assert!(p.at(K::IDENT) && p.at_ident("foo") && !p.at_ident("bar"));
    assert_eq!((p.current_text(), p.nth_text(2)), ("foo", "a"));
    assert!(p.nth_is_ident(2, "a") && !p.nth_is_ident(2, "b"));
    assert_eq!((p.kind_at(7), p.text_at(7)), (K::IDENT, "bar"));
    assert!(!p.has_newline_before(0) && p.has_newline_before(7));
    assert_eq!(
        (p.current_pos(), p.nth_back(1), p.tokens_left()),
        (0, K::EOF, 8)
    );
    assert_eq!(
        (
            p.closing_paren(0),
            p.closing_paren(1),
            p.closing_brace(0),
            p.closing_brace(3)
        ),
        (None, Some(6), None, Some(5))
    );

    for _ in 0..256 {
        let _ = p.current();
    }
    assert!(p.at_end() && p.has_remaining_tokens());
    p.refuel();
    assert!(!p.at_end());

    assert!(!p.no_inferred_lambda() && !p.swap_no_inferred_lambda(true));
    assert!(p.no_inferred_lambda() && p.swap_no_inferred_lambda(false));

    assert!(!p.eat(K::L_PAREN) && p.eat(K::IDENT) && p.nth_back(1) == K::IDENT);
    let lim = p.enter_token_limit(1, None);
    let ev_lim = p.event_count();
    p.bump();
    p.bump_remap(K::CLASS_KW);
    assert_eq!((p.current_pos(), p.event_count()), (1, ev_lim));
    p.leave_token_limit(&lim);

    p.context_error_code = Some(D::KUnexpectedInType);
    let nl_saved = p.enter_disabled_newlines();
    let _ = p.swap_no_inferred_lambda(true);
    p.no_trailing_lambda = true;
    let cb_saved = p.enter_class_body();
    p.method_body_required = true;
    p.method_bodies = MethodBodies::None;
    p.member_bodies = MemberBodies::Never;

    let body_ctx = p.enter_body_context();
    assert!(p.context_error_code.is_none() && !p.no_inferred_lambda() && !p.no_trailing_lambda);
    assert!(!p.in_class_body() && !p.method_body_required);
    assert_eq!(
        (p.method_bodies, p.member_bodies),
        (MethodBodies::All, MemberBodies::Required)
    );
    p.leave_body_context(&body_ctx);
    assert_eq!(p.context_error_code, Some(D::KUnexpectedInType));
    assert!(
        p.no_inferred_lambda()
            && p.no_trailing_lambda
            && p.in_class_body()
            && p.method_body_required
    );
    assert_eq!(
        (p.method_bodies, p.member_bodies),
        (MethodBodies::None, MemberBodies::Never)
    );
    p.leave_class_body(cb_saved);
    p.leave_disabled_newlines(nl_saved);

    assert_eq!(p.outer_node_since(p.event_count()), None);
    let tok_from = p.event_count();
    p.bump_remap(K::CLASS_KW);
    assert_eq!(p.outer_node_since(tok_from), None);
    assert!(matches!(
        p.events()[tok_from],
        Event::Token {
            kind: K::CLASS_KW,
            n_raw_tokens: 1
        }
    ));

    let node_from = p.event_count();
    let m = p.start();
    p.bump();
    let cm = m.complete(&mut p, K::NAME_REF);
    assert_eq!(p.outer_node_since(node_from), Some(K::NAME_REF));
    let m_outer = cm.precede(&mut p);
    p.bump();
    m_outer.complete(&mut p, K::BINARY_EXPR);
    assert_eq!(p.outer_node_since(node_from), Some(K::BINARY_EXPR));

    let (rb_before, disc_before) = (ROLLBACKS.get(), EVENTS_DISCARDED.get());
    let cp = p.checkpoint();
    let tm = p.start();
    p.bump();
    tm.complete(&mut p, K::ERROR);
    p.rollback(cp);
    assert!(ROLLBACKS.get() >= rb_before + 1 && EVENTS_DISCARDED.get() >= disc_before + 3);
}

#[test]
fn diet_mode_full_bodies_skip_blocks_and_java_state_defaults() {
    assert_eq!(MethodBodies::default(), MethodBodies::All);
    let scans = Scans::default();
    assert!(
        scans.angles.0.borrow().is_empty()
            && scans.modifiers.0.borrow().is_empty()
            && scans.bodies.0.borrow().is_empty()
    );
    assert!(!parser_for(&jlex("{}"), "{}", ParseMode::Full).is_diet());

    let (src, lexed) = (
        "{ a { b } c } {} { unclosed { inner }",
        jlex("{ a { b } c } {} { unclosed { inner }"),
    );
    let mut p = parser_for(&lexed, src, ParseMode::Diet);
    assert!(p.is_diet() && !p.with_full_bodies(|p| p.is_diet()) && p.is_diet());
    p.enter_full_bodies();
    p.enter_full_bodies();
    assert!(!p.is_diet());
    p.leave_full_bodies();
    assert!(!p.is_diet());
    p.leave_full_bodies();
    assert!(p.is_diet());

    let root = p.start();
    p.diet_skip_block();
    p.diet_skip_block();
    p.diet_skip_block();
    assert!(p.at_end());
    root.complete(&mut p, K::SOURCE_FILE);

    let (tree, errors) = finish_tree(src, &lexed, p);
    assert!(errors.is_empty() && tree.text().to_string() == src);
    let stubs: Vec<_> = tree
        .children()
        .map(|n| (n.kind(), n.text().to_string()))
        .collect();
    assert_eq!(
        stubs,
        [
            (K::BLOCK_STUB, "{ a { b } c }".to_owned()),
            (K::BLOCK_STUB, " {}".to_owned()),
            (K::BLOCK_STUB, " { unclosed { inner }".to_owned())
        ]
    );
}

#[test]
fn error_frontier_lexer_faults_unclosed_comment_and_moved_mark() {
    let (src, lexed) = ("a b c d", jlex("a b c d"));
    let mut p = parser_for(&lexed, src, ParseMode::Full);
    p.report_one_error_per_fault(vec![
        LexerFault {
            offset: 2,
            token_lost: true,
        },
        LexerFault {
            offset: 4,
            token_lost: false,
        },
    ]);
    assert!(!p.nth_is_lost(0) && p.nth_is_lost(1) && !p.nth_is_lost(2) && !p.inside_fault());
    p.bump();
    p.bump(); // a (0..1), b (2..3, lost; advances frontier to 2)
    assert_eq!(p.missing_token_position(), 2);
    let ev = p.event_count();
    // Suppressed at `c` (offset 4) because of the lexer fault at offset 4.
    p.error_diagnostic(D::JExpectedIdent);
    assert_eq!(p.event_count(), ev);
    p.bump(); // c (4..5) -> now at `d` (6..7, past all lexer faults)
    p.error_diagnostic(D::JExpectedType);
    assert!(p.event_count() == ev + 2 && p.inside_fault());

    let (csrc, clex) = ("a /* unclosed", jlex("a /* unclosed"));
    let mut pc = parser_for(&clex, csrc, ParseMode::Full);
    pc.report_one_error_per_fault(vec![LexerFault {
        offset: 2,
        token_lost: true,
    }]);
    assert!(!pc.after_unclosed_comment());
    pc.bump();
    assert!(pc.after_unclosed_comment() && pc.missing_token_position() == csrc.len() as u32);

    let mut pm = parser_for(&lexed, src, ParseMode::Full);
    pm.report_one_error_per_fault(vec![]);
    let lim = pm.enter_token_limit(1, Some((2, 3)));
    pm.bump();
    let before = pm.event_count();
    pm.missing_operand_diagnostic(D::JExpectedExpr);
    assert_eq!(pm.event_count(), before);
    assert!(!pm.expect_diagnostic(K::SEMICOLON, D::JExpectedSemicolon));
    assert_eq!(
        last_err(&pm),
        (3, D::JExpectedSemicolon, ErrorSpan::Point, None)
    );
    pm.leave_token_limit(&lim);

    let mut pd = parser_for(&lexed, src, ParseMode::Full);
    pd.report_one_error_per_fault(vec![]);
    pd.error_over(D::JExpectedExpr, 4, 5);
    pd.move_error_mark_back(1, 3);
    pd.missing_token_diagnostic(D::JExpectedSemicolon);
    assert_eq!(
        last_err(&pd),
        (3, D::JExpectedSemicolon, ErrorSpan::Point, None)
    );
}

#[test]
fn error_emitters_context_expectations_and_token_offsets() {
    let (src, lexed) = ("a b c d", jlex("a b c d"));
    let mk = || parser_for(&lexed, src, ParseMode::Full);

    let mut p = mk();
    p.report_one_error_per_fault(vec![]);
    assert_eq!(
        (
            p.current_token_start(),
            p.current_token_end(),
            p.previous_token_start(),
            p.previous_token_text_end()
        ),
        (0, 1, 0, 0)
    );
    assert_eq!(
        (
            p.nth_token_start(2),
            p.nth_token_end(2),
            p.nth_token_start(9),
            p.nth_token_end(9)
        ),
        (4, 5, 7, 7)
    );

    p.bump();
    assert_eq!(
        (p.previous_token_start(), p.previous_token_text_end()),
        (0, 1)
    );
    p.error_diagnostic(D::JExpectedSemicolon);
    let after = p.event_count();
    p.error_diagnostic(D::JExpectedIdent);
    assert_eq!(p.event_count(), after);
    p.error_beside_frontier(D::JExpectedType);
    assert_eq!(p.event_count(), after + 1);
    p.error_over_reported_past(D::JExpectedExpr, 0, 1, 5);
    assert_eq!(
        last_err(&p),
        (0, D::JExpectedExpr, ErrorSpan::Over(1), Some(5))
    );

    // Without a frontier, `error_diagnostic` deduplicates same-offset errors while `error_at_token` emits.
    let mut p_nf = mk();
    p_nf.error_diagnostic(D::JExpectedSemicolon);
    let nf_after = p_nf.event_count();
    p_nf.error_diagnostic(D::JExpectedIdent);
    assert_eq!(p_nf.event_count(), nf_after);
    p_nf.error_at_token(D::JExpectedIdent);
    assert_eq!(p_nf.event_count(), nf_after + 1);

    let mut p2 = mk();
    p2.error_before_current(D::JExpectedColon, 0);
    assert_eq!(
        last_err(&p2),
        (0, D::JExpectedColon, ErrorSpan::NextToken, None)
    );
    p2.bump();
    p2.error_after_previous(D::JExpectedComma);
    assert_eq!(
        last_err(&p2),
        (2, D::JExpectedComma, ErrorSpan::NextToken, Some(1))
    );
    p2.bump();
    p2.error_found_at(D::JExpectedDot, 1);
    assert_eq!(
        last_err(&p2),
        (4, D::JExpectedDot, ErrorSpan::NextToken, Some(1))
    );
    p2.bump();
    p2.error_reported_at(D::JExpectedAt, 0);
    assert_eq!(
        last_err(&p2),
        (6, D::JExpectedAt, ErrorSpan::NextToken, Some(0))
    );
    p2.error_over_found_at(D::JExpectedEq, 0, 1, 4);
    assert_eq!(
        last_err(&p2),
        (0, D::JExpectedEq, ErrorSpan::Over(1), Some(4))
    );
    p2.error_over_found_at(D::JExpectedEq, 0, 1, 0);
    assert_eq!(last_err(&p2), (0, D::JExpectedEq, ErrorSpan::Over(1), None));

    let mut p3 = mk();
    p3.error_diagnostic_expecting(D::JExpectedIdent, &[K::IDENT]);
    assert!(
        matches!(p3.events().last(), Some(Event::Error { expected, .. }) if expected.as_ref() == [K::IDENT])
    );
    p3.bump();
    p3.missing_token_at_current(D::JExpectedLParen);
    assert_eq!(
        last_err(&p3),
        (2, D::JExpectedLParen, ErrorSpan::Point, None)
    );
    p3.bump();
    p3.error_before_current(D::JExpectedColon, 0);
    assert_eq!(
        last_err(&p3),
        (0, D::JExpectedColon, ErrorSpan::Over(3), Some(4))
    );

    let (ext_src, ext_lex) = ("extends A.B, C {", jlex("extends A.B, C {"));
    let mut pe = parser_for(&ext_lex, ext_src, ParseMode::Full);
    pe.report_one_error_per_fault(vec![]);
    pe.error_at_extends_clause(D::JExpectedExtendsImplements);
    assert!(
        pe.inside_fault()
            && last_err(&pe) == (0, D::JExpectedExtendsImplements, ErrorSpan::Over(14), None)
    );

    let mut pb = mk();
    assert_eq!(
        pb.context_kind_or(D::KUnexpectedInType),
        D::KUnexpectedInType
    );
    pb.error_context_diagnostic(D::JExpectedIdent);
    pb.bump();
    pb.context_error_code = Some(D::JUnexpectedInType);
    assert_eq!(
        pb.context_kind_or(D::KUnexpectedInType),
        D::JUnexpectedInType
    );
    pb.error_and_bump_diagnostic(D::JExpectedExpr);
    pb.error_and_bump_after_previous(D::JExpectedComma);
    pb.error_and_bump_found_at(D::JExpectedDot, 0);
    let emitted: Vec<_> = pb
        .events()
        .iter()
        .filter_map(|e| match e {
            Event::Error {
                kind, reported_at, ..
            } => Some((*kind, *reported_at)),
            _ => None,
        })
        .collect();
    assert_eq!(
        emitted,
        [
            (D::JExpectedIdent, None),
            (D::JExpectedExpr, None),
            (D::JExpectedComma, Some(3)),
            (D::JExpectedDot, Some(0))
        ]
    );

    let mut pbc = mk();
    pbc.context_error_code = Some(D::JUnexpectedInStatement);
    pbc.error_and_bump_context_diagnostic(D::JExpectedIdent);
    assert!(pbc.events().iter().any(|e| matches!(
        e,
        Event::Error {
            kind: D::JUnexpectedInStatement,
            ..
        }
    )));

    let mut px = mk();
    assert!(
        px.expect_diagnostic(K::IDENT, D::JExpectedIdent)
            && !px.expect_diagnostic(K::SEMICOLON, D::JExpectedSemicolon)
    );
    while !px.at_end() {
        px.bump();
    }
    assert!(!px.expect_diagnostic(K::R_BRACE, D::JExpectedRBrace));
    let after_eof = px.event_count();
    assert!(!px.expect_diagnostic(K::R_BRACE, D::JExpectedRBrace));
    assert_eq!(
        (px.event_count(), last_err(&px).1),
        (after_eof, D::JPrematureEOF)
    );

    let (kt_src, kt_lex) = ("a }", klex("a }"));
    let mut pk = parser_for(&kt_lex, kt_src, ParseMode::Full);
    pk.context_error_code = Some(D::KUnexpectedInStatement);
    assert!(!pk.kt_expect_block_close(true));
    pk.bump();
    assert!(pk.kt_expect_block_close(true) && !pk.kt_expect_block_close(true));
    let after_kt_eof = pk.event_count();
    assert!(!pk.kt_expect_block_close(true) && pk.event_count() == after_kt_eof);

    let empty_lex = klex("");
    let mut pk_empty = parser_for(&empty_lex, "", ParseMode::Full);
    assert!(!pk_empty.kt_expect_block_close(false) && last_err(&pk_empty).1 == D::KExpectedRBrace);
}

#[test]
fn groups_boundaries_nonzero_pos_and_token_limit_isolation() {
    let (src, lexed) = (
        "x ( a [ b ] { ( } ) y ( z",
        jlex("x ( a [ b ] { ( } ) y ( z"),
    );
    let mut p = parser_for(&lexed, src, ParseMode::Full);
    assert_eq!((p.group_end(0), p.skip_group(0)), (None, p.tokens_left()));

    p.bump(); // pos = 1 (`(`)
    assert_eq!(
        (p.group_end(0), p.skip_group(0), p.nth_text(9)),
        (Some(9), 9, "y")
    );
    assert_eq!(
        (p.group_end(6), p.group_end(10), p.skip_group(10)),
        (None, None, p.tokens_left())
    );

    // Regression: `group_end` and Java scan memos under `enter_token_limit` must NOT
    // poison later calls after `leave_token_limit`.
    let (lim_src, lim_lex) = ("( a b ) c", jlex("( a b ) c"));
    let mut pl = parser_for(&lim_lex, lim_src, ParseMode::Full);
    let full_end = pl.token_view_end();
    let lim = pl.enter_token_limit(3, None);
    assert_eq!(pl.token_view_end(), 3);
    assert_eq!(pl.group_end(0), None);
    pl.scans.angles.0.borrow_mut().insert(
        (0, pl.token_view_end(), TypeArgs::Strict),
        Angle {
            close: None,
            adjacent_names: false,
        },
    );
    pl.scans
        .modifiers
        .0
        .borrow_mut()
        .insert((0, pl.token_view_end()), Err(3));
    pl.leave_token_limit(&lim);
    assert_eq!(pl.token_view_end(), full_end);
    assert_eq!((pl.group_end(0), pl.nth_text(4)), (Some(4), "c"));
    assert!(
        !pl.scans
            .angles
            .0
            .borrow()
            .contains_key(&(0, full_end, TypeArgs::Strict))
    );
    assert!(!pl.scans.modifiers.0.borrow().contains_key(&(0, full_end)));
}

#[test]
fn kotlin_state_adjacency_newlines_class_and_local_bodies() {
    assert_eq!(MemberBodies::default(), MemberBodies::Required);
    let (src, lexed) = ("a+b\nc", klex("a+b\nc"));
    let mut p = parser_for(&lexed, src, ParseMode::Full);

    assert!(p.current_and_next_adjacent() && !p.follows_previous_directly());
    assert!(
        !p.has_newline_before_nth(0) && !p.has_newline_before_nth(2) && p.has_newline_before_nth(3)
    );
    p.bump();
    assert!(p.follows_previous_directly() && p.current_and_next_adjacent());
    p.bump();
    assert!(p.follows_previous_directly() && !p.current_and_next_adjacent());
    p.bump();
    assert!(
        !p.follows_previous_directly() && !p.current_and_next_adjacent() && p.at_newline_boundary()
    );

    p.no_trailing_lambda = true;
    p.with_disabled_newlines(|p| {
        assert!(!p.no_trailing_lambda && !p.at_newline_boundary() && p.has_newline_before_nth(0));
        p.no_trailing_lambda = true;
        let reset = p.enter_newlines_reset();
        assert!(p.at_newline_boundary() && !p.no_trailing_lambda);
        p.leave_newlines_reset(reset);
        assert!(!p.at_newline_boundary() && p.no_trailing_lambda);
    });
    assert!(p.no_trailing_lambda && p.at_newline_boundary());

    let saved_nl = p.enter_disabled_newlines();
    assert!(saved_nl && !p.no_trailing_lambda && !p.at_newline_boundary());
    p.leave_disabled_newlines(saved_nl);
    assert!(p.no_trailing_lambda && p.at_newline_boundary());

    assert!(!p.in_class_body() && !p.in_local_body);
    let s_loc = p.enter_local_body();
    assert!(!s_loc && p.in_local_body);
    let s_cls1 = p.enter_class_body();
    assert!(s_cls1 && p.in_class_body() && !p.in_local_body);
    let s_cls2 = p.enter_class_body();
    assert!(!s_cls2 && p.in_class_body());
    p.leave_class_body(s_cls2);
    assert!(p.in_class_body());
    p.leave_class_body(s_cls1);
    assert!(!p.in_class_body() && p.in_local_body);
    p.leave_local_body(s_loc);
    assert!(!p.in_local_body);
}

#[test]
fn recovery_skip_budget_silent_clear_depth_angles_and_native_limit() {
    let (src, lexed) = ("; a", jlex("; a"));
    let mut p = parser_for(&lexed, src, ParseMode::Full);
    assert_eq!(
        p.skip_to_recovery_point(|p| p.at(K::SEMICOLON)),
        SkipEnd::RecoveryPoint
    );
    assert_eq!(p.event_count(), 0);
    let em = p.start();
    assert_eq!(
        p.skip_into_error(em, |p| p.at(K::SEMICOLON)),
        SkipEnd::RecoveryPoint
    );
    assert!(matches!(
        p.events(),
        [Event::Start { kind: K::ERROR, .. }, Event::Finish]
    ));
    p.bump();
    p.bump();
    assert_eq!(p.skip_to_recovery_point(|_| false), SkipEnd::RecoveryPoint);

    for stopper in [";", "{", "}"] {
        let long_src = format!("{}b {stopper} c", "a ".repeat(MAX_RECOVERY_TOKENS as usize));
        let long_lex = jlex(&long_src);
        let mut pb = parser_for(&long_lex, &long_src, ParseMode::Full);
        assert_eq!(pb.skip_to_recovery_point(|_| false), SkipEnd::Budget);
        let silent = pb.event_count();
        pb.error_diagnostic(D::JExpectedIdent);
        assert_eq!(pb.event_count(), silent);
        pb.bump();
        pb.bump();
        let after = pb.event_count();
        pb.error_diagnostic(D::JExpectedIdent);
        assert_eq!(pb.event_count(), after + 1);
    }

    let fault_src = format!("{};", "a ".repeat(115));
    let fault_lex = jlex(&fault_src);
    let mut pf = parser_for(&fault_lex, &fault_src, ParseMode::Full);
    pf.skip_fault(|p| p.at(K::SEMICOLON));
    let err_nodes = pf
        .events()
        .iter()
        .filter(|e| matches!(e, Event::Start { kind: K::ERROR, .. }))
        .count();
    assert!(pf.at(K::SEMICOLON) && err_nodes == 3);

    let mut pr = parser_for(&lexed, src, ParseMode::Full);
    pr.recover_to(D::JExpectedIdent, |p| p.at(K::SEMICOLON));
    assert_eq!(pr.event_count(), 0);
    let (rec_src, rec_lex) = ("a b ;", jlex("a b ;"));
    let mut pr2 = parser_for(&rec_lex, rec_src, ParseMode::Full);
    pr2.recover_to(D::JExpectedIdent, |p| p.at(K::SEMICOLON));
    assert!(pr2.at(K::SEMICOLON));
    assert!(pr2.events().iter().any(|e| matches!(
        e,
        Event::Error {
            kind: D::JExpectedIdent,
            ..
        }
    )));
    pr2.bump();
    let eof_ev = pr2.event_count();
    pr2.recover_to(D::JExpectedIdent, |_| false);
    assert_eq!(pr2.event_count(), eof_ev);

    for (de_src, stop) in [
        ("a ( ; ) [ ] ; rest", K::SEMICOLON),
        ("a ( b ) ) rest", K::R_PAREN),
    ] {
        let de_lex = jlex(de_src);
        let mut pd = parser_for(&de_lex, de_src, ParseMode::Full);
        assert_eq!(pd.depth_exceeded(D::JInternalLimit).kind(), K::ERROR);
        assert!(pd.at(stop), "{de_src}");
    }
    let kt_lex = klex("a\nb");
    let mut pkd = parser_for(&kt_lex, "a\nb", ParseMode::Full);
    let _ = pkd.depth_exceeded(D::KInternalLimit);
    assert_eq!(pkd.current_text(), "b");

    for (ang_src, rem) in [
        ("A<B>> x", K::GT),
        ("A<B>>> x", K::GT_GT),
        ("(a > b) > c", K::GT),
    ] {
        let ang_lex = jlex(ang_src);
        let mut pa = parser_for(&ang_lex, ang_src, ParseMode::Full);
        let root = pa.start();
        let _ = pa.depth_exceeded_in_angles(D::JInternalLimit);
        assert_eq!(pa.current(), rem, "{ang_src}");
        while !pa.at_end() {
            pa.bump();
        }
        root.complete(&mut pa, K::SOURCE_FILE);
        let (tree, errors) = finish_tree(ang_src, &ang_lex, pa);
        assert_eq!((tree.text().to_string(), errors.len()), (ang_src.into(), 1));
    }

    let mut pn = parser_for(&lexed, src, ParseMode::Full);
    drop(pn.enter_native(D::JInternalLimit).unwrap());
    let held: Vec<_> = (0..vlie_runtime::depth::MAX_NATIVE_DEPTH)
        .map(|_| vlie_runtime::depth::enter_native().expect("native budget slot"))
        .collect();
    assert_eq!(
        pn.enter_native(D::JInternalLimit).unwrap_err().kind(),
        K::ERROR
    );
    drop(held);
}

#[test]
fn speculation_type_args_missing_braces_property_parts_and_state_keys() {
    let (src, lexed) = ("a -> b", jlex("a -> b"));
    for case in 0..3 {
        let mut p = parser_for(&lexed, src, ParseMode::Full);
        let (at, cp, errs) = p.begin_type_annotation_arguments().unwrap();
        match case {
            0 => {
                p.bump();
                p.finish_type_annotation_arguments(at, cp, errs, false);
            }
            1 => {
                p.bump();
                p.finish_type_annotation_arguments(at, cp, errs, true);
            }
            _ => {
                p.error_diagnostic(D::JExpectedIdent);
                p.finish_type_annotation_arguments(at, cp, errs, true);
            }
        }
        assert_eq!((p.current_pos(), p.event_count()), (0, 0));
        assert!(p.begin_type_annotation_arguments().is_none());
    }

    let ok_lex = jlex("a b");
    let mut p_keep = parser_for(&ok_lex, "a b", ParseMode::Full);
    let (at, cp, errs) = p_keep.begin_type_annotation_arguments().unwrap();
    p_keep.bump();
    p_keep.finish_type_annotation_arguments(at, cp, errs, true);
    assert_eq!(p_keep.current_pos(), 1);

    let mut pm = parser_for(&ok_lex, "a b", ParseMode::Full);
    let (at0, known0) = pm.missing_brace_at();
    assert_eq!(known0, None);
    let mut runs = 0usize;
    assert!(pm.peek_missing_brace(|p| {
        runs += 1;
        p.bump();
        true
    }));
    assert!(pm.peek_missing_brace(|_| {
        runs += 1;
        false
    }));
    assert_eq!(
        (pm.current_pos(), runs, pm.missing_brace_at()),
        (0, 1, (at0, Some(true)))
    );
    pm.bump();
    let (at1, known1) = pm.missing_brace_at();
    assert_eq!(known1, None);
    pm.remember_missing_braces(vec![at1], false);
    assert_eq!(pm.missing_brace_at(), (at1, Some(false)));

    let mut pp = parser_for(&ok_lex, "a b", ParseMode::Full);
    let (at, cp) = pp.begin_try_property_part().unwrap();
    pp.bump();
    pp.fail_try_property_part(at, cp);
    assert!(pp.current_pos() == 0 && pp.begin_try_property_part().is_none());

    let saved_nl = pp.enter_disabled_newlines();
    assert!(pp.begin_try_property_part().is_some());
    pp.leave_disabled_newlines(saved_nl);
    let saved_cb = pp.enter_class_body();
    assert!(pp.begin_try_property_part().is_some());
    pp.leave_class_body(saved_cb);
    pp.no_trailing_lambda = true;
    assert!(pp.begin_try_property_part().is_some());
    pp.no_trailing_lambda = false;
    assert!(pp.begin_try_property_part().is_none());
}

#[test]
fn reparse_brace_interior_and_incremental_rejection_paths() {
    let brace_cases: &[(&[(K, &str)], Option<(u32, u32)>)] = &[
        (
            &[
                (K::WHITESPACE, "  "),
                (K::BLOCK_COMMENT, "/*c*/"),
                (K::L_BRACE, "{"),
                (K::IDENT, "x"),
                (K::R_BRACE, "}"),
            ],
            Some((8, 9)),
        ),
        (&[(K::L_BRACE, "{"), (K::R_BRACE, "}")], Some((1, 1))),
        (&[(K::IDENT, "x")], None),
        (
            &[(K::L_BRACE, "{"), (K::L_BRACE, "{"), (K::R_BRACE, "}")],
            None,
        ),
        (
            &[(K::L_BRACE, "{"), (K::R_BRACE, "}"), (K::IDENT, "y")],
            None,
        ),
    ];
    for &(toks, expected) in brace_cases {
        let mut b = GreenNodeBuilder::new();
        b.start_node(raw(K::BLOCK));
        for &(kind, text) in toks {
            b.token(raw(kind), text);
        }
        b.finish_node();
        assert_eq!(
            brace_interior(&SyntaxNode::new_root(b.finish())),
            expected.map(|(s, e)| TextRange::new(s.into(), e.into()))
        );
    }

    let old_text = "class C { void m() { int x = 1; } }";
    let parsed = vlie_parse_queries::parse_java(old_text, ParseMode::Full);
    let old_green = parsed.green();
    let one_at = old_text.find('1').unwrap() as u32;
    let edit = TextEdit {
        range: TextRange::new(one_at.into(), (one_at + 1).into()),
        new_text: "22".into(),
    };
    let new_snap = TokenSnapshot::lex(
        Language::Java,
        Arc::from("class C { void m() { int x = 22; } }"),
    );
    let wrong_len_snap = TokenSnapshot::lex(Language::Java, Arc::from(old_text));

    fn valid_body(p: &mut Parser, _: K, _: Language, _: ParseMode) -> bool {
        vlie_parser_java::parse_body(p);
        true
    }
    fn reject_body(_: &mut Parser, _: K, _: Language, _: ParseMode) -> bool {
        false
    }
    fn partial_body(p: &mut Parser, _: K, _: Language, _: ParseMode) -> bool {
        let m = p.start();
        p.bump();
        m.complete(p, K::BLOCK);
        true
    }
    fn wrong_root_body(p: &mut Parser, _: K, _: Language, _: ParseMode) -> bool {
        let m = p.start();
        while !p.at_end() {
            p.bump();
        }
        m.complete(p, K::ERROR);
        true
    }

    let run = |errs: &[Diagnostic], snap: &TokenSnapshot, f| {
        incremental_reparse_with(old_green, errs, old_text, &edit, snap, ParseMode::Full, f)
    };
    assert!(run(&[], &new_snap, valid_body).is_some());
    assert!(
        run(&[], &wrong_len_snap, valid_body).is_none()
            && run(&[], &new_snap, reject_body).is_none()
    );
    assert!(
        run(&[], &new_snap, partial_body).is_none()
            && run(&[], &new_snap, wrong_root_body).is_none()
    );

    let before = TextRange::new(0.into(), 5.into());
    for diag in [
        Diagnostic::new(D::JExpectedIdent, before).with_reported_at(one_at.into()),
        Diagnostic::new(D::JExpectedIdent, before).with_suppression_at(one_at.into()),
        Diagnostic::new(D::JExpectedIdent, before).with_replacement(TextReplacement {
            range: TextRange::new(one_at.into(), (one_at + 1).into()),
            text: "0".into(),
            title: "fix".into(),
            names: Box::from([]),
        }),
    ] {
        assert!(run(&[diag], &new_snap, valid_body).is_none());
    }
}
