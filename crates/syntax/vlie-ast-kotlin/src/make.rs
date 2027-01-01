// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Construct Kotlin CST fragments for insertion into source files and scripts.
//!
//! Reused children must be valid in their destination grammar slots. Builders
//! preserve internal trivia and use single spaces for new layout. Format the
//! enclosing edit after splicing.

mod declarations;
mod expressions;
mod types;

pub use declarations::*;
pub use expressions::*;
pub use types::*;

use std::fmt;
use std::str::FromStr;

use rowan::{GreenNodeBuilder, NodeOrToken, TextSize, WalkEvent};
use vlie_syntax_kind::SyntaxKind::{self, *};

use vlie_lexing::lexer::kotlin_keyword;
use vlie_lexing::lexer::{is_kotlin_identifier_part, is_kotlin_identifier_start};
use vlie_syntax::parser::{AstNode, SyntaxNode, VlieLang};

use super::{KtName, KtNameExpr, KtNameRef, KtType};

/// A checked Kotlin identifier, stored with its source spelling.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Identifier(String);

/// The spelling cannot be represented as a Kotlin/JVM identifier.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InvalidIdentifier;

/// Whether a Kotlin declaration can take `name` without backticks. One of
/// underscores alone needs them, as a hard keyword does.
#[must_use]
pub fn is_plain_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_kotlin_identifier_start)
        && chars.all(is_kotlin_identifier_part)
        && name.chars().any(|c| c != '_')
        && kotlin_keyword(name).is_none()
}

impl fmt::Display for InvalidIdentifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("invalid Kotlin identifier")
    }
}

impl std::error::Error for InvalidIdentifier {}

impl FromStr for Identifier {
    type Err = InvalidIdentifier;

    /// Reads an unescaped name and adds backticks when its spelling requires them.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidIdentifier`] for an empty name or a character disallowed
    /// in a quoted Kotlin/JVM name.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        if name.is_empty()
            || name.contains([
                '`', '.', ';', ':', '\\', '/', '[', ']', '<', '>', '\r', '\n', '\0',
            ])
        {
            return Err(InvalidIdentifier);
        }

        Ok(Self(if is_plain_name(name) {
            name.to_owned()
        } else {
            format!("`{name}`")
        }))
    }
}

/// Builds the name of a declaration or binding.
#[must_use]
pub fn name(name: &Identifier) -> KtName {
    KtName {
        syntax: build(KT_NAME, |out| out.ident(name)),
    }
}

/// Builds a reference to a name.
#[must_use]
pub fn name_ref(name: &Identifier) -> KtNameRef {
    KtNameRef {
        syntax: build(KT_NAME_REF, |out| out.ident(name)),
    }
}

/// Builds an expression that refers to a name.
#[must_use]
pub fn name_expr(name: &Identifier) -> KtNameExpr {
    KtNameExpr {
        syntax: build(KT_NAME_EXPR, |out| out.name(KT_NAME_REF, name)),
    }
}

fn build(kind: SyntaxKind, contents: impl FnOnce(&mut Builder)) -> SyntaxNode {
    let mut out = Builder {
        green: GreenNodeBuilder::new(),
        space: false,
    };
    out.node(kind, contents);
    SyntaxNode::new_root(out.green.finish())
}

struct Builder {
    green: GreenNodeBuilder<'static>,
    space: bool,
}

impl Builder {
    fn token(&mut self, kind: SyntaxKind, text: &str) {
        if std::mem::take(&mut self.space) {
            self.green.token(VlieLang::kind_to_raw(WHITESPACE), " ");
        }
        self.green.token(VlieLang::kind_to_raw(kind), text);
    }

    fn space(&mut self) {
        self.space = true;
    }

    fn node(&mut self, kind: SyntaxKind, contents: impl FnOnce(&mut Self)) {
        self.green.start_node(VlieLang::kind_to_raw(kind));
        contents(self);
        self.green.finish_node();
    }

    fn ident(&mut self, name: &Identifier) {
        self.token(IDENT, &name.0);
    }

    fn name(&mut self, kind: SyntaxKind, name: &Identifier) {
        self.node(kind, |out| out.ident(name));
    }

    fn child(&mut self, node: &impl AstNode) {
        self.syntax(node.syntax());
    }

    fn syntax(&mut self, node: &SyntaxNode) {
        self.copy(node, |_| false, None);
    }

    fn copy(
        &mut self,
        node: &SyntaxNode,
        transparent: impl Fn(&SyntaxNode) -> bool,
        skip_through: Option<TextSize>,
    ) {
        // The parser puts trivia inside the deepest node opened before the next
        // token. Replace leading layout when inserting the child and retain
        // its remaining tokens and node boundaries.
        let mut leading = true;
        for event in node.preorder_with_tokens() {
            match event {
                WalkEvent::Enter(NodeOrToken::Node(node)) if !transparent(&node) => {
                    self.green.start_node(VlieLang::kind_to_raw(node.kind()));
                }
                WalkEvent::Enter(NodeOrToken::Token(token)) => {
                    let end = token.text_range().end();
                    if skip_through.is_some_and(|through| end <= through) {
                        leading = skip_through != Some(end);
                    } else if !leading || !matches!(token.kind(), WHITESPACE | NEWLINE) {
                        leading = false;
                        self.token(token.kind(), token.text());
                    }
                }
                WalkEvent::Leave(NodeOrToken::Node(node)) if !transparent(&node) => {
                    self.green.finish_node();
                }
                _ => {}
            }
        }
    }

    fn separated<T>(
        &mut self,
        items: impl IntoIterator<Item = T>,
        separator: (SyntaxKind, &str),
        emit: impl Fn(&mut Self, T),
    ) {
        for (index, item) in items.into_iter().enumerate() {
            if index != 0 {
                self.token(separator.0, separator.1);
                self.space();
            }
            emit(self, item);
        }
    }

    fn comma_list<T: AstNode>(&mut self, items: &[T]) {
        self.separated(items, (COMMA, ","), Self::child);
    }

    fn annotation(&mut self, type_: &KtType) {
        self.token(COLON, ":");
        self.space();
        self.child(type_);
    }

    fn equals(&mut self) {
        self.space();
        self.token(EQ, "=");
        self.space();
    }
}
