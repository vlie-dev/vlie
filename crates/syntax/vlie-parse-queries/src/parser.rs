// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Parser facade re-exporting shared parser types, per-language entry points,
//! and incremental body reparsing.

pub use vlie_ast_java::{parse_java, parse_java_at, parse_java_module, parse_java_type};
pub use vlie_ast_kotlin::{parse_kotlin, parse_kotlin_script};
pub use vlie_parser_kotlin::expand_kotlin_declaration_stub;
pub use vlie_syntax::parser::{
    AstNode, Diagnostic, Entry, JAVA_FILE_KIND, KOTLIN_FILE_KIND, Parse, ParseMode, ParseResult,
    SyntaxElement, SyntaxNode, SyntaxToken, VlieLang, core, event, is_java_module_info_path,
    marker, support, test_utils, token_source, tree_sink,
};

/// Incremental body reparsing wired to the Java and Kotlin CST parsers.
pub mod reparse {
    use rowan::GreenNode;
    use vlie_diagnostics::Diagnostic;
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax::parser::core::Parser;
    use vlie_syntax::token_cache::TokenSnapshot;
    use vlie_syntax_kind::SyntaxKind;

    pub use vlie_syntax::parser::reparse::{
        Language, TextEdit, apply_edits, brace_interior, find_reparse_boundary,
        incremental_reparse_with,
    };

    fn parse_body(p: &mut Parser, kind: SyntaxKind, language: Language, mode: ParseMode) -> bool {
        match (kind, mode) {
            (SyntaxKind::BLOCK, ParseMode::Full) => {
                vlie_parser_java::parse_body(p);
                true
            }
            (SyntaxKind::BLOCK_STUB, ParseMode::Diet) if language == Language::Java => {
                vlie_parser_java::parse_body(p);
                true
            }
            (SyntaxKind::BLOCK_STUB, ParseMode::Diet) => {
                p.diet_skip_block();
                true
            }
            (SyntaxKind::KT_BLOCK, ParseMode::Full) => {
                vlie_parser_kotlin::parse_block(p);
                true
            }
            // A diet tree holds a `KT_BLOCK` only for an `inline` function's body, which stays
            // in full with every declaration inside it.
            (SyntaxKind::KT_BLOCK, ParseMode::Diet) => {
                p.with_full_bodies(vlie_parser_kotlin::parse_block);
                true
            }
            _ => false,
        }
    }

    /// The `mode` parse of `old_text` with `edit` applied, built by reparsing only
    /// the body the edit falls inside, or `None` when the reparser can't be sure
    /// the result equals a fresh parse.
    pub fn incremental_reparse(
        old_green: &GreenNode,
        old_errors: &[Diagnostic],
        old_text: &str,
        edit: &TextEdit,
        tokens: &TokenSnapshot,
        mode: ParseMode,
    ) -> Option<(GreenNode, Vec<Diagnostic>)> {
        incremental_reparse_with(
            old_green, old_errors, old_text, edit, tokens, mode, parse_body,
        )
    }

    #[cfg(test)]
    mod tests;
}

#[cfg(test)]
mod tests {
    //! Unit tests for the parser infrastructure.

    use vlie_diagnostics::DiagnosticKind;
    use vlie_syntax_kind::SyntaxKind;

    use super::core::Parser;
    use super::event::Event;
    use super::token_source::TokenSource;
    use super::tree_sink::TreeSink;
    use super::*;
    use crate::lexer;

    /// Run `f` on a default-size (2 MiB) thread stack, independent of any
    /// `RUST_MIN_STACK` override in the test environment.
    pub(super) fn on_default_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(f)
            .unwrap()
            .join()
            .unwrap()
    }

    /// Parentheses nested past the recursion budget report one internal-limit
    /// diagnostic instead of overflowing the stack, and the tree still holds
    /// every byte of the input (REQ-9889).
    #[test]
    fn java_nesting_past_the_budget_reports_the_limit() {
        let depth = vlie_runtime::depth::MAX_DEPTH as usize * 3;
        let source = format!(
            "class A {{ int x = {}1{}; }}",
            "(".repeat(depth),
            ")".repeat(depth)
        );
        let (kinds, text) = on_default_stack(move || {
            let parse = parse_java(&source, ParseMode::Full);
            let kinds: Vec<_> = parse.errors().iter().map(|d| d.kind).collect();
            let text = crate::AstNode::syntax(&parse.tree()).text().to_string();
            (kinds, text == source)
        });
        assert!(kinds.contains(&vlie_diagnostics::DiagnosticKind::JInternalLimit));
        assert!(text, "the tree must stay lossless past the limit");
    }

    /// Orphaned switch rules nested past the budget stop nesting there
    /// instead of overflowing the stack: a rule's block reads orphaned groups
    /// again without passing through a statement (REQ-9889). Each level
    /// reports its own fault, which spends the file's error cap before the
    /// limit, so the tree's nesting shows the bound.
    #[test]
    fn java_orphaned_rule_nesting_stops_at_the_budget() {
        let depth = vlie_runtime::depth::MAX_DEPTH as usize * 3;
        let source = format!(
            "class A {{ void f() {{ {}{} }} }}",
            "default -> { ".repeat(depth),
            "}".repeat(depth)
        );
        let (blocks, lossless) = on_default_stack(move || {
            let parse = parse_java(&source, ParseMode::Full);
            let root = crate::AstNode::syntax(&parse.tree()).clone();
            let blocks = root
                .descendants()
                .filter(|node| node.kind() == vlie_syntax_kind::SyntaxKind::BLOCK)
                .count();
            (blocks, root.text().to_string() == source)
        });
        assert!(blocks <= vlie_runtime::depth::MAX_DEPTH as usize + 1);
        assert!(lossless, "the tree must stay lossless past the limit");
    }

    /// Kotlin expressions nested past the budget report the Kotlin limit
    /// (REQ-9889).
    #[test]
    fn kotlin_nesting_past_the_budget_reports_the_limit() {
        let depth = vlie_runtime::depth::MAX_DEPTH as usize * 3;
        let source = format!("val x = {}1{}\n", "(".repeat(depth), ")".repeat(depth));
        let kinds = on_default_stack(move || {
            let parse = parse_kotlin(&source, ParseMode::Full);
            parse.errors().iter().map(|d| d.kind).collect::<Vec<_>>()
        });
        assert!(kinds.contains(&vlie_diagnostics::DiagnosticKind::KInternalLimit));
    }

    /// A left-associative chain far longer than the budget costs one level,
    /// so real code such as a long string concatenation never hits the limit
    /// (REQ-9889).
    #[test]
    fn a_long_binary_chain_stays_under_the_budget() {
        let terms = vlie_runtime::depth::MAX_DEPTH as usize * 3;
        let source = format!(
            "class A {{ String s = {}; }}",
            vec!["\"a\""; terms].join(" + ")
        );
        let kinds = on_default_stack(move || {
            let parse = parse_java(&source, ParseMode::Full);
            parse.errors().iter().map(|d| d.kind).collect::<Vec<_>>()
        });
        assert!(!kinds.contains(&vlie_diagnostics::DiagnosticKind::JInternalLimit));
    }

    // `Marker`'s drop bomb is deliberately `debug_assertions`-only: a release
    // build must not abort a language server over a parser bookkeeping slip. So
    // the panic this asserts does not exist in a release build, and the test
    // cannot exist there either — without this gate `cargo test --release`
    // reported a permanent failure that had nothing to do with the code under
    // test.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "Marker dropped without being completed or abandoned")]
    fn marker_drop_bomb_fires() {
        let source = "x";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);
        let _m = p.start(); // not completed or abandoned
        drop(_m);
    }

    #[test]
    fn marker_complete_produces_start_finish() {
        let source = "x";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);
        let m = p.start();
        p.bump();
        m.complete(&mut p, SyntaxKind::ERROR);
        let events = p.finish();
        assert!(matches!(
            events[0],
            Event::Start {
                kind: SyntaxKind::ERROR,
                forward_parent: None,
            }
        ));
        assert!(matches!(
            events[1],
            Event::Token {
                kind: SyntaxKind::IDENT,
                n_raw_tokens: 1,
            }
        ));
        assert!(matches!(events[2], Event::Finish));
    }

    #[test]
    fn marker_abandon_leaves_placeholder() {
        let source = "x";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);
        let m = p.start();
        m.abandon(&mut p);
        p.bump();
        let events = p.finish();
        assert!(matches!(events[0], Event::Placeholder));
    }

    #[test]
    fn precede_creates_forward_parent() {
        let source = "a + b";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);

        // Parse "a" as a name expr
        let m = p.start();
        p.bump(); // a
        let cm = m.complete(&mut p, SyntaxKind::IDENT);

        // Now wrap it: precede with a binary expr
        let m2 = cm.precede(&mut p);
        p.bump(); // +
        p.bump(); // b
        m2.complete(&mut p, SyntaxKind::ERROR); // using ERROR as placeholder composite

        let events = p.finish();

        // First Start should have forward_parent pointing to the new Start
        match &events[0] {
            Event::Start {
                forward_parent: Some(delta),
                ..
            } => {
                assert!(*delta > 0);
            }
            _ => panic!("expected Start with forward_parent"),
        }
    }

    #[test]
    fn fuel_exhaustion_returns_eof() {
        let source = "x";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let p = Parser::new(ts, ParseMode::Full);

        for _ in 0..256 {
            assert_eq!(p.current(), SyntaxKind::IDENT);
        }
        assert_eq!(p.current(), SyntaxKind::EOF);
    }

    #[test]
    fn a_grammar_that_runs_out_of_fuel_loses_no_text() {
        fn stalled(p: &mut Parser) {
            while p.current() != SyntaxKind::EOF {}
        }
        let source = "class A { /* a */ int x; } // end";
        for unread in [None, Some(DiagnosticKind::JUnexpectedInDeclaration)] {
            let entry = Entry {
                grammar: stalled,
                unread,
            };
            let lexed = lexer::java::token_stream(source).into();
            let java =
                vlie_parser_java::parse_java_from_raw(source, &lexed, ParseMode::Full, entry);
            assert_eq!(java.cst().text().to_string(), source);
        }
        let entry = Entry {
            grammar: stalled,
            unread: Some(DiagnosticKind::KUnexpectedInDeclaration),
        };
        let source = "val a = \"$b\" /* c */";
        let lexed = lexer::kotlin::token_stream(source).into();
        let kotlin =
            vlie_parser_kotlin::parse_kotlin_from_raw(source, &lexed, ParseMode::Full, entry);
        assert_eq!(kotlin.cst().text().to_string(), source);
    }

    #[test]
    fn tree_sink_next_token_error_is_a_point_at_eof() {
        for (source, eof) in [
            ("", 0),
            ("class A { int x", 15),
            ("class A { int é", 16),
            ("é /* end */", 12),
        ] {
            let lex = lexer::java::token_stream(source);
            let tokens = TokenSource::new(&lex.tokens, source);
            let mut parser = Parser::new(tokens, ParseMode::Full);
            let root = parser.start();
            while !parser.at_end() {
                parser.bump();
            }
            parser.error_diagnostic(DiagnosticKind::JExpectedRBrace);
            root.complete(&mut parser, SyntaxKind::SOURCE_FILE);

            let tokens = TokenSource::new(&lex.tokens, source);
            let (green, errors) = TreeSink::new(tokens, source, parser.finish()).finish();
            assert_eq!(SyntaxNode::new_root(green).text().to_string(), source);
            let [error] = errors.as_slice() else {
                panic!("expected one syntax diagnostic for {source:?}, got {errors:?}");
            };
            assert_eq!(
                error.range,
                rowan::TextRange::empty(eof.into()),
                "input: {source:?}"
            );
        }
    }

    #[test]
    fn tree_sink_attaches_leading_trivia_to_the_next_tokens_parent_and_trailing_trivia_to_root() {
        let source = "/* leading */ x // trailing\n";
        let lex = lexer::java::token_stream(source);
        let tokens = TokenSource::new(&lex.tokens, source);
        let mut parser = Parser::new(tokens, ParseMode::Full);
        let root = parser.start();
        let child = parser.start();
        parser.bump();
        child.complete(&mut parser, SyntaxKind::ERROR);
        root.complete(&mut parser, SyntaxKind::SOURCE_FILE);

        let tokens = TokenSource::new(&lex.tokens, source);
        let (green, errors) = TreeSink::new(tokens, source, parser.finish()).finish();
        assert!(errors.is_empty());
        let root = SyntaxNode::new_root(green);
        let child = root.first_child().unwrap();
        let trivia_parents: Vec<_> = root
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|token| token.kind().is_trivia())
            .map(|token| (token.text().to_owned(), token.parent().unwrap()))
            .collect();
        assert_eq!(
            trivia_parents,
            [
                ("/* leading */".into(), child.clone()),
                (" ".into(), child),
                (" ".into(), root.clone()),
                ("// trailing".into(), root.clone()),
                ("\n".into(), root.clone()),
            ]
        );
        assert_eq!(root.text().to_string(), source);
    }

    #[test]
    fn kotlin_missing_token_is_a_point_before_the_unconsumed_token() {
        let source = "x  {";
        let lex = lexer::kotlin::token_stream(source);
        let tokens = TokenSource::new(&lex.tokens, source);
        let mut parser = Parser::new(tokens, ParseMode::Full);
        let root = parser.start();
        parser.bump();
        assert!(!parser.kt_expect_in(SyntaxKind::R_PAREN, DiagnosticKind::KExpectedRParen));
        assert_eq!(parser.current(), SyntaxKind::L_BRACE);
        parser.bump();
        root.complete(&mut parser, SyntaxKind::KT_SOURCE_FILE);

        let tokens = TokenSource::new(&lex.tokens, source);
        let (green, errors) = TreeSink::new(tokens, source, parser.finish()).finish();
        assert_eq!(SyntaxNode::new_root(green).text().to_string(), source);
        let [error] = errors.as_slice() else {
            panic!("expected one missing-token diagnostic, got {errors:?}");
        };
        assert_eq!(error.kind, DiagnosticKind::KExpectedRParen);
        assert_eq!(error.range, rowan::TextRange::empty(1.into()));
    }

    #[test]
    fn kotlin_missing_context_asserts_in_debug_and_reports_a_catch_all_in_release() {
        let result = std::panic::catch_unwind(|| {
            let source = "x";
            let lex = lexer::kotlin::token_stream(source);
            let tokens = TokenSource::new(&lex.tokens, source);
            let mut parser = Parser::new(tokens, ParseMode::Full);
            assert!(!parser.kt_expect(SyntaxKind::R_PAREN));
            parser.finish()
        });
        if cfg!(debug_assertions) {
            let panic = result.expect_err("an unset context must trip the debug assertion");
            let message = panic
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| panic.downcast_ref::<String>().map(String::as_str));
            assert_eq!(
                message,
                Some("context_error_code not set before kt_expect call")
            );
        } else {
            assert!(matches!(
                result.unwrap().as_slice(),
                [Event::Error {
                    kind: DiagnosticKind::KUnexpectedInDeclaration,
                    ..
                }]
            ));
        }
    }

    #[test]
    fn checkpoint_rollback_restores_state() {
        let source = "a b c";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);

        let cp = p.checkpoint();
        p.bump(); // a
        p.bump(); // b
        assert_eq!(p.current_text(), "c");

        p.rollback(cp);
        assert_eq!(p.current_text(), "a");
    }

    #[test]
    fn rollback_discards_speculative_error_bookkeeping() {
        let source = "a b";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);

        let cp = p.checkpoint();
        p.error_diagnostic(DiagnosticKind::JExpectedType);
        p.rollback(cp);
        p.error_diagnostic(DiagnosticKind::JExpectedType);

        let errors = p
            .finish()
            .iter()
            .filter(|event| matches!(event, Event::Error { .. }))
            .count();
        assert_eq!(errors, 1);
    }

    #[test]
    fn bump_split_gt_gt() {
        // Lex ">>" as a single GT_GT token, then split it.
        let source = ">>";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);

        assert_eq!(p.current(), SyntaxKind::GT_GT);
        p.bump_split(SyntaxKind::GT, SyntaxKind::GT);
        // Now current should be GT (the remainder)
        assert_eq!(p.current(), SyntaxKind::GT);
        p.bump();
        assert!(p.at_end());

        // Verify events
        let events = p.finish();
        assert!(matches!(
            events[0],
            Event::Token {
                kind: SyntaxKind::GT,
                n_raw_tokens: 0,
            }
        ));
        assert!(matches!(
            events[1],
            Event::Token {
                kind: SyntaxKind::GT,
                n_raw_tokens: 1,
            }
        ));
    }

    #[test]
    fn tree_sink_split_lossless() {
        let source = ">>";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);

        let m = p.start();
        p.bump_split(SyntaxKind::GT, SyntaxKind::GT);
        p.bump();
        m.complete(&mut p, SyntaxKind::ERROR);

        let events = p.finish();
        let ts2 = TokenSource::new(&lex.tokens, source);
        let sink = TreeSink::new(ts2, source, events);
        let (green, errors) = sink.finish();

        let root = SyntaxNode::new_root(green);
        assert_eq!(root.text().to_string(), source);
        assert!(errors.is_empty());
    }

    #[test]
    fn newline_boundary_kotlin() {
        let source = "a\nb";
        let lex = lexer::kotlin::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);

        // At first token, no newline before
        assert!(!p.at_newline_boundary());
        p.bump(); // a

        // At second token, newline before
        assert!(p.at_newline_boundary());

        // Disable newlines
        p.disable_newlines();
        assert!(!p.at_newline_boundary());
        p.enable_newlines();
        assert!(p.at_newline_boundary());
    }

    #[test]
    fn error_budget_suppresses_after_limit() {
        // Build a source with 101 distinct identifier tokens so each error fires
        // at a different byte offset (deduplication only suppresses same-offset repeats).
        let source = (0..101)
            .map(|i| format!("x{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        let lex = lexer::java::token_stream(&source);
        let ts = TokenSource::new(&lex.tokens, &source);
        let mut p = Parser::new(ts, ParseMode::Full);

        // Emit 100 errors at distinct positions by bumping between each.
        for _i in 0..100 {
            p.error_diagnostic(DiagnosticKind::JPrematureEOF);
            if !p.at_end() {
                p.bump_any();
            }
        }
        // 101st error should be suppressed by the budget cap.
        let event_count = p.event_count();
        p.error_diagnostic(DiagnosticKind::JPrematureEOF);
        assert_eq!(p.event_count(), event_count); // no new event
    }

    /// Run one recovery step that skips to a `;` over `source`. Returns the
    /// kinds of the tokens the step wrapped in an `ERROR` node, and whether the
    /// parser then stands at the `;`.
    fn skip_to_semicolon(source: &str) -> (Vec<SyntaxKind>, bool) {
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);
        p.skip_to_recovery_point(|p| p.at(SyntaxKind::SEMICOLON));
        let at_semicolon = p.at(SyntaxKind::SEMICOLON);
        while !p.at_end() {
            p.bump_any();
        }
        let mut wrapped = Vec::new();
        let mut in_error = false;
        for event in p.finish() {
            match event {
                Event::Start {
                    kind: SyntaxKind::ERROR,
                    ..
                } => in_error = true,
                Event::Finish => in_error = false,
                Event::Token { kind, .. } if in_error => wrapped.push(kind),
                _ => {}
            }
        }
        (wrapped, at_semicolon)
    }

    #[test]
    fn errors_at_one_offset_keep_the_first() {
        let source = "x y";
        let lex = lexer::java::token_stream(source);
        let ts = TokenSource::new(&lex.tokens, source);
        let mut p = Parser::new(ts, ParseMode::Full);
        p.error_diagnostic(DiagnosticKind::JExpectedIdent);
        let count = p.event_count();
        p.error_diagnostic(DiagnosticKind::JPrematureEOF);
        assert_eq!(p.event_count(), count);
        assert!(matches!(
            p.events().last(),
            Some(Event::Error {
                kind: DiagnosticKind::JExpectedIdent,
                ..
            })
        ));
        p.bump_any();
        p.error_diagnostic(DiagnosticKind::JPrematureEOF);
        assert_eq!(p.event_count(), count + 2);
    }

    #[test]
    fn recovery_skip_stops_at_recovery_point() {
        let (wrapped, at_semicolon) = skip_to_semicolon("a b c ;");
        assert_eq!(wrapped, vec![SyntaxKind::IDENT; 3]);
        assert!(at_semicolon);
    }

    #[test]
    fn recovery_skip_halts_at_the_token_budget() {
        let source = format!("{}b ;", "a ".repeat(120));
        let (wrapped, at_semicolon) = skip_to_semicolon(&source);
        assert_eq!(
            wrapped.len(),
            super::core::recovery::MAX_RECOVERY_TOKENS as usize
        );
        assert!(!at_semicolon);
    }

    #[test]
    fn annotation_arg_after_qualified_expr_reports_unexpected_arg() {
        let qualified = super::parse_java("@Foo(a.b c) class Bar {}", ParseMode::Full);
        assert!(
            qualified
                .errors()
                .iter()
                .any(|d| d.kind == DiagnosticKind::JUnexpectedInAnnotationArg),
            "expected J01035 on `@Foo(a.b c)`, got {:?}",
            qualified.errors()
        );
        assert!(
            !qualified
                .errors()
                .iter()
                .any(|d| d.kind == DiagnosticKind::JExpectedEq),
            "must not emit J01025 on `@Foo(a.b c)`, got {:?}",
            qualified.errors()
        );

        let missing_eq = super::parse_java("@Foo(a = 1, b 2) class Bar {}", ParseMode::Full);
        assert!(
            missing_eq
                .errors()
                .iter()
                .any(|d| d.kind == DiagnosticKind::JExpectedEq),
            "expected J01025 on `@Foo(a = 1, b 2)`, got {:?}",
            missing_eq.errors()
        );
    }

    #[test]
    fn top_level_lost_char_literal_at_eof_reports_premature_eof() {
        let unclosed_char = super::parse_java("'a\n", ParseMode::Full);
        assert!(
            unclosed_char
                .errors()
                .iter()
                .any(|d| d.kind == DiagnosticKind::JPrematureEOF),
            "expected J01053 at EOF after unclosed char literal, got {:?}",
            unclosed_char.errors()
        );
        assert!(
            !unclosed_char
                .errors()
                .iter()
                .any(|d| d.kind == DiagnosticKind::JUnexpectedInDeclaration),
            "must not emit J01027 at EOF after unclosed char literal, got {:?}",
            unclosed_char.errors()
        );
    }
}
