// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Helpers used by generated typed-AST child accessors.
//!
//! Accessors navigate the rowan tree transiently; per [the rowan/Salsa
//! boundary](crate), neither these helpers' results nor the typed nodes they
//! return may be stored across a Salsa query.

use std::marker::PhantomData;

use rowan::NodeOrToken;
use vlie_syntax_kind::SyntaxKind;

use super::{AstNode, SyntaxNode, SyntaxToken, VlieLang};

/// First child node castable to `N`.
pub fn child<N: AstNode>(parent: &SyntaxNode) -> Option<N> {
    parent.children().find_map(N::cast)
}

/// Iterator over child nodes castable to `N`, in tree order.
pub fn children<N: AstNode>(parent: &SyntaxNode) -> AstChildren<N> {
    AstChildren::new(Nodes::All(parent.children()))
}

/// First direct child token of the given kind (e.g. a `val`/`var` keyword).
pub fn token(parent: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    parent
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == kind)
}

/// First direct child token that is the word `text`: a keyword of the grammar
/// that the lexer reads as an identifier, such as `record` or `companion`.
pub fn word(parent: &SyntaxNode, text: &str) -> Option<SyntaxToken> {
    parent
        .children_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .find(|token| token.kind() == SyntaxKind::IDENT && token.text() == text)
}

/// One of the places in a node where a child of the same kind can stand, such
/// as the condition, the branch and the other branch of a Kotlin `if`.
///
/// The slots of a node have a fixed order. A child fills the first slot that
/// takes its kind and isn't filled or over yet. A node that has no slot stands
/// in the place of a child: the assignment in `if (a = b) c` in the place of
/// the condition, the loop in `do {} while (true) { c }` in that of the callee.
/// No accessor returns it, and the children behind it keep their slots.
pub struct Slot {
    /// Whether the slot takes a child of this kind.
    pub takes: fn(SyntaxKind) -> bool,
    /// Whether the slot takes any number of children.
    pub many: bool,
    /// The kinds of the tokens and nodes that only stand behind the slot. The
    /// first of them ends it, filled or not, so that a child behind it isn't
    /// taken for one that is missing.
    pub ends: &'static [SyntaxKind],
    /// The kinds of the nodes with another slot in the parent, for a slot that
    /// always has a child and that nothing has to end. A node of a kind that
    /// is none of them fills it, so that the next child isn't taken for it.
    pub others: Option<&'static [SyntaxKind]>,
}

impl Slot {
    /// Whether a node of this kind, which the slot doesn't take, stands in the
    /// place of its child.
    fn is_filled_by(&self, kind: SyntaxKind) -> bool {
        self.others.is_some_and(|others| !others.contains(&kind))
    }
}

/// The child in the slot `index` of `slots`.
pub fn slot_child<N: AstNode>(
    parent: &SyntaxNode,
    index: usize,
    slots: &'static [Slot],
) -> Option<N> {
    slot_children(parent, index, slots).next()
}

/// Iterator over the children in the slot `index` of `slots`, in tree order.
pub fn slot_children<N: AstNode>(
    parent: &SyntaxNode,
    index: usize,
    slots: &'static [Slot],
) -> AstChildren<N> {
    AstChildren::new(Nodes::OfSlot(SlotNodes {
        elements: parent.children_with_tokens(),
        slots,
        index,
        current: 0,
        is_filled: false,
    }))
}

/// Typed iterator over the `N`-castable children of a node, or of one of its
/// slots.
pub struct AstChildren<N> {
    nodes: Nodes,
    _ph: PhantomData<N>,
}

impl<N> AstChildren<N> {
    fn new(nodes: Nodes) -> Self {
        Self {
            nodes,
            _ph: PhantomData,
        }
    }
}

impl<N: AstNode> Iterator for AstChildren<N> {
    type Item = N;

    fn next(&mut self) -> Option<N> {
        match &mut self.nodes {
            Nodes::All(nodes) => nodes.find_map(N::cast),
            Nodes::OfSlot(nodes) => nodes.find_map(N::cast),
        }
    }
}

enum Nodes {
    All(rowan::SyntaxNodeChildren<VlieLang>),
    OfSlot(SlotNodes),
}

/// The nodes in one slot of their parent.
struct SlotNodes {
    elements: rowan::SyntaxElementChildren<VlieLang>,
    slots: &'static [Slot],
    index: usize,
    /// The first slot that isn't over.
    current: usize,
    /// Whether the current slot has the only child it takes.
    is_filled: bool,
}

impl SlotNodes {
    /// The slot that a node of this kind fills, and whether the slot takes it.
    fn slot_of(&self, kind: SyntaxKind) -> Option<(usize, bool)> {
        let first = self.current + usize::from(self.is_filled);
        for (index, slot) in self.slots.iter().enumerate().skip(first) {
            let is_taken = (slot.takes)(kind);
            if is_taken || slot.is_filled_by(kind) {
                return Some((index, is_taken));
            }
            if !slot.ends.is_empty() {
                return None;
            }
        }
        None
    }

    /// The slot that an element of this kind ends.
    fn ended_by(&self, kind: SyntaxKind) -> Option<usize> {
        (self.current..self.slots.len()).find(|&index| self.slots[index].ends.contains(&kind))
    }
}

impl Iterator for SlotNodes {
    type Item = SyntaxNode;

    fn next(&mut self) -> Option<SyntaxNode> {
        while self.current < self.index || (self.current == self.index && !self.is_filled) {
            let element = self.elements.next()?;
            let kind = element.kind();
            if let Some(ended) = self.ended_by(kind) {
                self.current = ended + 1;
                self.is_filled = false;
            } else if let Some(node) = element.into_node()
                && let Some((filled, is_taken)) = self.slot_of(kind)
            {
                self.current = filled;
                self.is_filled = !self.slots[filled].many;
                if is_taken && filled == self.index {
                    return Some(node);
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
