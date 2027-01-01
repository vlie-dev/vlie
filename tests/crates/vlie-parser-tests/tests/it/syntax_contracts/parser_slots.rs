// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax::parser::{
        AstNode, SyntaxNode,
        support::{Slot, slot_children},
    };
    use vlie_syntax_kind::SyntaxKind;

    struct NameRef(SyntaxNode);
    impl AstNode for NameRef {
        fn cast(node: SyntaxNode) -> Option<Self> {
            Self::can_cast(node.kind()).then_some(Self(node))
        }
        fn can_cast(kind: SyntaxKind) -> bool {
            kind == SyntaxKind::NAME_REF
        }
        fn syntax(&self) -> &SyntaxNode {
            &self.0
        }
    }

    struct NameExpr;
    impl NameExpr {
        fn can_cast(kind: SyntaxKind) -> bool {
            kind == SyntaxKind::NAME_EXPR
        }
    }

    /// The texts of the children in each of `slots` of a node with these
    /// children: a word is a `NAME_REF` node.
    fn slots_of(children: &[&str], slots: &'static [Slot]) -> Vec<String> {
        let raw = |kind: SyntaxKind| rowan::SyntaxKind(kind as u16);
        let mut builder = rowan::GreenNodeBuilder::new();
        builder.start_node(raw(SyntaxKind::ERROR));
        for text in children {
            match *text {
                "+" => builder.token(raw(SyntaxKind::PLUS), text),
                ";" => builder.token(raw(SyntaxKind::SEMICOLON), text),
                _ => {
                    let kind = match *text {
                        "args" => SyntaxKind::ARG_LIST,
                        "loop" => SyntaxKind::WHILE_STMT,
                        _ => SyntaxKind::NAME_REF,
                    };
                    builder.start_node(raw(kind));
                    builder.token(raw(SyntaxKind::IDENT), text);
                    builder.finish_node();
                }
            }
        }
        builder.finish_node();
        let parent = SyntaxNode::new_root(builder.finish());
        (0..slots.len())
            .map(|index| {
                slot_children::<NameRef>(&parent, index, slots)
                    .map(|child| child.syntax().text().to_string())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }

    #[test]
    fn a_child_behind_a_skipped_entry_of_a_slot_keeps_its_slot() {
        // `N = a:NameRef? ('+' b:NameRef)? (';' b:NameRef)?`
        const SLOTS: &[Slot] = &[
            Slot {
                takes: NameRef::can_cast,
                many: false,
                ends: &[SyntaxKind::PLUS, SyntaxKind::SEMICOLON],
                others: None,
            },
            Slot {
                takes: NameRef::can_cast,
                many: true,
                ends: &[],
                others: None,
            },
        ];
        for (children, expected) in [
            (&["a", "+", "b", ";", "c"][..], ["a", "b c"]),
            (&["+", "b"], ["", "b"]),
            (&[";", "c"], ["", "c"]),
            (&["a", ";", "c"], ["a", "c"]),
            (&["a"], ["a", ""]),
            (&[], ["", ""]),
        ] {
            assert_eq!(slots_of(children, SLOTS), expected, "{children:?}");
        }
    }

    #[test]
    fn a_node_without_a_slot_stands_in_the_place_of_a_child_that_is_always_there() {
        // `N = a:NameRef ArgList? b:(NameRef | NameExpr)*`
        const SLOTS: &[Slot] = &[
            Slot {
                takes: NameRef::can_cast,
                many: false,
                ends: &[SyntaxKind::ARG_LIST],
                others: Some(&[SyntaxKind::ARG_LIST, SyntaxKind::NAME_EXPR]),
            },
            Slot {
                takes: |kind| NameRef::can_cast(kind) || NameExpr::can_cast(kind),
                many: true,
                ends: &[],
                others: None,
            },
        ];
        for (children, expected) in [
            (&["a", "b", "c"][..], ["a", "b c"]),
            (&["a", "args", "b"], ["a", "b"]),
            (&["loop", "b"], ["", "b"]),
            (&["loop", "args", "b", "loop", "c"], ["", "b c"]),
            (&["args", "b"], ["", "b"]),
        ] {
            assert_eq!(slots_of(children, SLOTS), expected, "{children:?}");
        }
    }
}
