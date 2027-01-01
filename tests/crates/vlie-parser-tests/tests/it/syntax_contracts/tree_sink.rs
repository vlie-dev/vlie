// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_diagnostics::{Diagnostic, DiagnosticKind};
    use vlie_lexing::lexer;
    use vlie_syntax::SyntaxNode;
    use vlie_syntax::parser::{
        KOTLIN_FILE_KIND,
        event::{ErrorSpan, Event},
        token_source::TokenSource,
        tree_sink::{MAX_TREE_HEIGHT, TreeSink},
    };
    use vlie_syntax_kind::SyntaxKind;

    const START: fn(SyntaxKind) -> Event = |kind| Event::Start {
        kind,
        forward_parent: None,
    };
    const TOKEN: Event = Event::Token {
        kind: SyntaxKind::IDENT,
        n_raw_tokens: 1,
    };

    /// Replay `events` over the Kotlin tokens of `text`: the tree, the errors
    /// and the measured height.
    fn replay(text: &str, events: Vec<Event>) -> (SyntaxNode, Vec<Diagnostic>, usize) {
        let lexed = lexer::kotlin::token_stream(text);
        let source = TokenSource::new(&lexed.tokens, text);
        let (green, errors, height) = TreeSink::new(source, text, events).finish_measured();
        (SyntaxNode::new_root(green), errors, height)
    }

    /// The number of nodes on the longest way down from `root`.
    fn height_of(root: &SyntaxNode) -> usize {
        let mut height = 0;
        let mut open = 0;
        for step in root.preorder() {
            match step {
                rowan::WalkEvent::Enter(_) => open += 1,
                rowan::WalkEvent::Leave(_) => open -= 1,
            }
            height = height.max(open);
        }
        height
    }

    /// `nodes` nodes inside a root of `root`, the innermost around one token.
    fn nested(root: SyntaxKind, nodes: usize) -> Vec<Event> {
        let mut events = vec![START(root)];
        events.extend(std::iter::repeat_n(START(SyntaxKind::KT_BLOCK), nodes));
        events.push(TOKEN);
        events.extend(std::iter::repeat_n(Event::Finish, nodes + 1));
        events
    }

    #[test]
    fn nodes_up_to_the_height_limit_all_open() {
        let events = nested(KOTLIN_FILE_KIND, MAX_TREE_HEIGHT - 1);
        let (root, errors, height) = replay(" a // end\n", events);
        assert_eq!(height, MAX_TREE_HEIGHT);
        assert_eq!(height_of(&root), MAX_TREE_HEIGHT);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(root.text(), " a // end\n");
    }

    #[test]
    fn a_node_past_the_height_limit_leaves_its_children_to_its_parent() {
        for (file, limit) in [
            (KOTLIN_FILE_KIND, DiagnosticKind::KInternalLimit),
            (SyntaxKind::SOURCE_FILE, DiagnosticKind::JInternalLimit),
        ] {
            // Three nodes past the limit, then a sibling of the outermost node
            // that is past it as well.
            let mut events = nested(file, MAX_TREE_HEIGHT + 2);
            let sibling_at = events.len() - MAX_TREE_HEIGHT;
            events.splice(
                sibling_at..sibling_at,
                [START(SyntaxKind::KT_BLOCK), TOKEN, Event::Finish],
            );
            let (root, errors, height) = replay("a b // end\n", events);

            assert_eq!(height, MAX_TREE_HEIGHT + 1, "a cut tree says so");
            assert_eq!(height_of(&root), MAX_TREE_HEIGHT);
            assert_eq!(root.text(), "a b // end\n");
            let innermost = root.descendants().last().expect("the root is a node");
            assert_eq!(innermost.text(), "a b", "both tokens go to the same parent");
            // The `Finish` of a node that never opened closes no other, so the
            // root is the one that takes the trivia at the end.
            let last = root.last_token().and_then(|token| token.parent());
            assert_eq!(last, Some(root));
            let kinds: Vec<_> = errors.iter().map(|error| error.kind).collect();
            assert_eq!(kinds, [limit], "one report for the whole tree");
        }
    }

    #[test]
    fn a_forward_parent_chain_crosses_the_height_limit() {
        // `a + b + c`: each link is the forward parent of the one before it, so all
        // of them open at the first `Start`, outermost first.
        let links = MAX_TREE_HEIGHT + 2;
        let mut events = vec![START(KOTLIN_FILE_KIND)];
        for link in 0..links {
            events.push(Event::Start {
                kind: SyntaxKind::KT_INFIX_EXPR,
                forward_parent: (link + 1 < links).then_some(3),
            });
            events.push(TOKEN);
            events.push(Event::Finish);
        }
        events.push(Event::Finish);
        let text = "a ".repeat(links);
        let (root, errors, height) = replay(&text, events);

        assert_eq!(height, MAX_TREE_HEIGHT + 1);
        assert_eq!(root.text(), text.as_str());
        assert_eq!(height_of(&root), MAX_TREE_HEIGHT);
        assert_eq!(errors.len(), 1);
        assert_eq!(
            errors[0].range.start(),
            0.into(),
            "at the start of the chain"
        );
    }

    #[test]
    fn the_limit_is_reported_in_the_order_of_the_events() {
        let error = |kind| Event::Error {
            offset: 0,
            kind,
            expected: Box::from([]),
            span: ErrorSpan::Point,
            reported_at: None,
        };
        let mut events = nested(KOTLIN_FILE_KIND, MAX_TREE_HEIGHT);
        events.insert(1, error(DiagnosticKind::KExpectedType));
        let end = events.len() - 1;
        events.insert(end, error(DiagnosticKind::KExpectedRParen));
        let (_, errors, _) = replay("a", events);
        let kinds: Vec<_> = errors.iter().map(|error| error.kind).collect();
        assert_eq!(
            kinds,
            [
                DiagnosticKind::KExpectedType,
                DiagnosticKind::KInternalLimit,
                DiagnosticKind::KExpectedRParen,
            ]
        );
    }
}
