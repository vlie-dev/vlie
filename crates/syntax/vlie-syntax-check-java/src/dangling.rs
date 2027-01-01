// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J32005 — DanglingDocComment
//!
//! javac's `dangling-doc-comments` lint, off by default: a documentation
//! comment that documents no declaration. The check replays what
//! `JavacParser` does with the documentation comments it has read, in token
//! order:
//!
//! - it queues each one;
//! - it drops the queue after a block's `{`, after each block statement and
//!   `case L:` group, at the start of a statement that begins with a keyword
//!   or `;`, and at the `{` of an anonymous class body or an initializer
//!   block;
//! - a declaration saves the queue, but for its own comment, once its header
//!   is read, under that comment, replacing what was saved there before;
//! - a parsed declaration reports what is saved under its comment.
//!
//! A run of `///` lines is one Markdown documentation comment, reported at
//! its first line, except one that starts the file and ends on its first
//! line.

use rowan::TextSize;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_documentation_comment::{is_markdown_line, starts_doc_comment};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{SyntaxNode, SyntaxToken};

/// A documentation comment attached to no declaration.
pub(super) struct DanglingDocComment;

/// The documentation comment of a declaration, by where it starts.
type Primary = Option<TextSize>;

#[derive(Clone, Copy)]
enum Action {
    /// A declaration reports the comments saved under its own.
    Attach(Primary),
    /// The queued comments are forgotten.
    Drop,
    /// The queued comments are saved under a declaration's own.
    Save(Primary),
}

/// What the parser does to its queue once it has read the comments before
/// `at`.
#[derive(Clone, Copy)]
struct Event {
    at: TextSize,
    action: Action,
}

/// The file's tokens in order. Neighbors are looked up here, because
/// rowan's `next_token` and `prev_token` stop at an empty node.
struct Tokens(Vec<SyntaxToken>);

impl Tokens {
    fn of(file: &SyntaxNode) -> Self {
        Self(
            file.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .collect(),
        )
    }

    fn before(&self, at: TextSize) -> &[SyntaxToken] {
        let end = self.0.partition_point(|t| t.text_range().start() < at);
        &self.0[..end]
    }

    fn after(&self, token: &SyntaxToken) -> &[SyntaxToken] {
        &self.0[self.before(token.text_range().end()).len()..]
    }

    fn next_significant(&self, token: &SyntaxToken) -> Option<SyntaxToken> {
        self.after(token)
            .iter()
            .find(|t| !t.kind().is_trivia())
            .cloned()
    }

    fn last_significant(&self, node: &SyntaxNode) -> Option<SyntaxToken> {
        self.before(node.text_range().end())
            .iter()
            .rev()
            .take_while(|t| node.text_range().contains_range(t.text_range()))
            .find(|t| !t.kind().is_trivia())
            .cloned()
    }

    /// The documentation comment of a declaration: the last one before its
    /// first token.
    fn primary(&self, node: &SyntaxNode) -> Primary {
        let first = first_significant(node)?;
        self.before(first.text_range().start())
            .iter()
            .rev()
            .take_while(|t| t.kind().is_trivia())
            .find(|t| starts_doc_comment(t))
            .map(|t| t.text_range().start())
    }
}

struct Events<'a> {
    tokens: &'a Tokens,
    list: Vec<Event>,
}

impl Events<'_> {
    fn push(&mut self, at: TextSize, action: Action) {
        self.list.push(Event { at, action });
    }

    fn drop_at(&mut self, token: Option<SyntaxToken>) {
        if let Some(token) = token {
            self.push(token.text_range().start(), Action::Drop);
        }
    }

    fn attach_after(&mut self, node: &SyntaxNode, primary: Primary) {
        if let Some(last) = self.tokens.last_significant(node) {
            self.push(last.text_range().end(), Action::Attach(primary));
        }
    }

    /// Record what parsing `node` itself does to the queue.
    fn visit(&mut self, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL => {
                let body = node.children().find(|c| is_body(c.kind()));
                self.declaration(node, body.and_then(|b| first_significant(&b)));
            }
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL => {
                self.declaration(node, end_of_signature(node));
            }
            SyntaxKind::ENUM_CONSTANT => self.enum_constant(node),
            SyntaxKind::DECLARATOR => {
                let field = node.parent().filter(|p| p.kind() == SyntaxKind::FIELD_DECL);
                self.declarator(node, field.and_then(|f| self.tokens.primary(&f)));
            }
            SyntaxKind::FOR_EACH_STMT => {
                self.drop_at(first_significant(node));
                self.declarator(node, None);
            }
            SyntaxKind::LOCAL_VAR_DECL => self.local_variable(node),
            SyntaxKind::IF_STMT
            | SyntaxKind::FOR_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::DO_WHILE_STMT
            | SyntaxKind::TRY_STMT
            | SyntaxKind::SWITCH_STMT
            | SyntaxKind::SYNCHRONIZED_STMT
            | SyntaxKind::RETURN_STMT
            | SyntaxKind::THROW_STMT
            | SyntaxKind::BREAK_STMT
            | SyntaxKind::CONTINUE_STMT
            | SyntaxKind::ASSERT_STMT
            | SyntaxKind::EMPTY_STMT => self.drop_at(first_significant(node)),
            SyntaxKind::BLOCK => self.block(node),
            SyntaxKind::SWITCH_CASE => self.case_group(node),
            SyntaxKind::CLASS_BODY => {
                // An anonymous class body has no declaration of its own.
                let owner = node.parent().map(|p| p.kind());
                if !matches!(
                    owner,
                    Some(
                        SyntaxKind::CLASS_DECL
                            | SyntaxKind::INTERFACE_DECL
                            | SyntaxKind::RECORD_DECL
                            | SyntaxKind::ANNOTATION_DECL
                            | SyntaxKind::ENUM_CONSTANT
                            | SyntaxKind::SOURCE_FILE
                    )
                ) {
                    self.drop_at(first_significant(node));
                }
            }
            _ => {}
        }
    }

    fn declaration(&mut self, node: &SyntaxNode, save: Option<SyntaxToken>) {
        let primary = self.tokens.primary(node);
        if let Some(save) = save {
            self.push(save.text_range().start(), Action::Save(primary));
        }
        self.attach_after(node, primary);
    }

    /// javac saves at the token after a constant's name, but reports no
    /// comment between the two unless annotations precede the name.
    fn enum_constant(&mut self, node: &SyntaxNode) {
        let primary = self.tokens.primary(node);
        let name = node
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| {
                t.kind() == SyntaxKind::IDENT
                    && t.parent_ancestors()
                        .take_while(|a| a != node)
                        .all(|a| a.kind() == SyntaxKind::NAME)
            });
        if let Some(name) = name {
            let next = self.tokens.next_significant(&name);
            let annotated = first_significant(node).as_ref() != Some(&name);
            match next {
                Some(next) if annotated => {
                    self.push(next.text_range().start(), Action::Save(primary));
                }
                next => {
                    self.push(name.text_range().start(), Action::Save(primary));
                    self.drop_at(next);
                }
            }
        }
        self.attach_after(node, primary);
    }

    /// javac saves at the token after a variable's name, then parses the
    /// initializer, if any, and only then attaches. A for-each variable
    /// has no initializer, and `node` is then the whole statement.
    fn declarator(&mut self, node: &SyntaxNode, primary: Primary) {
        let save = save_point(self.tokens, node);
        if let Some(save) = save {
            self.push(save, Action::Save(primary));
        }
        let end = (node.kind() == SyntaxKind::DECLARATOR)
            .then(|| self.tokens.last_significant(node))
            .flatten()
            .map(|last| last.text_range().end());
        if let Some(at) = save.max(end) {
            self.push(at, Action::Attach(primary));
        }
    }

    /// A local variable declaration that is a block statement saves the
    /// comments before its first declarator under its own comment, which
    /// none of its declarators reports.
    fn local_variable(&mut self, node: &SyntaxNode) {
        if !node.parent().is_some_and(|p| holds_statements(p.kind())) {
            return;
        }
        let name = node
            .children()
            .find(|c| c.kind() == SyntaxKind::DECLARATOR)
            .and_then(|d| first_significant(&d));
        if let (Some(primary), Some(name)) = (self.tokens.primary(node), name) {
            self.push(name.text_range().start(), Action::Save(Some(primary)));
        }
    }

    fn block(&mut self, node: &SyntaxNode) {
        let Some(brace) = first_significant(node) else {
            return;
        };
        if node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::INITIALIZER_BLOCK)
        {
            self.drop_at(Some(brace.clone()));
        }
        self.drop_at(self.tokens.next_significant(&brace));
        for statement in node.children() {
            self.drop_after(&statement);
        }
    }

    fn case_group(&mut self, node: &SyntaxNode) {
        let Some(colon) = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::COLON)
        else {
            return;
        };
        let mut empty = true;
        for statement in node
            .children()
            .filter(|c| c.text_range().start() >= colon.text_range().end())
        {
            empty = false;
            self.drop_after(&statement);
        }
        if empty {
            self.drop_at(self.tokens.next_significant(&colon));
        }
    }

    fn drop_after(&mut self, statement: &SyntaxNode) {
        let last = self.tokens.last_significant(statement);
        self.drop_at(last.and_then(|t| self.tokens.next_significant(&t)));
    }
}

/// Whether a node holds block statements: a block or a `case L:` group.
fn holds_statements(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE)
}

fn is_body(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY)
}

fn first_significant(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
}

/// The token where javac has read a method's signature: the body's `{`, or
/// the `;` or `default` of a method without one.
fn end_of_signature(method: &SyntaxNode) -> Option<SyntaxToken> {
    method.children_with_tokens().find_map(|e| match e {
        rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::BLOCK => first_significant(&n),
        rowan::NodeOrToken::Token(t)
            if matches!(t.kind(), SyntaxKind::SEMICOLON | SyntaxKind::DEFAULT_KW) =>
        {
            Some(t)
        }
        _ => None,
    })
}

/// Where javac saves a declarator's dangling comments: the start of the
/// first token after its name and the brackets that follow it.
fn save_point(tokens: &Tokens, declarator: &SyntaxNode) -> Option<TextSize> {
    let name = declarator
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?;
    let name = tokens.last_significant(&name)?;
    tokens
        .after(&name)
        .iter()
        .find(|t| {
            let in_dims = t
                .parent_ancestors()
                .any(|a| a.kind() == SyntaxKind::DIMENSIONS);
            !t.kind().is_trivia()
                && !in_dims
                && !matches!(t.kind(), SyntaxKind::L_BRACKET | SyntaxKind::R_BRACKET)
        })
        .map(|t| t.text_range().start())
}

/// Whether `token` is a `///` comment that starts the file and ends on its
/// first line, which javac never reports, because it acts as a Unix
/// shebang line (`JavacParser.shebang`).
fn is_shebang(tokens: &Tokens, token: &SyntaxToken) -> bool {
    let continued = tokens
        .after(token)
        .iter()
        .find(|t| !matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE))
        .is_some_and(|t| is_markdown_line(t) && !starts_doc_comment(t));
    is_markdown_line(token) && token.text_range().start() == 0.into() && !continued
}

/// Where each dangling documentation comment of the file starts.
fn dangling(file: &SyntaxNode, tokens: &Tokens) -> FxHashSet<TextSize> {
    let mut events = Events {
        tokens,
        list: Vec::new(),
    };
    for node in file.descendants() {
        events.visit(&node);
    }
    let mut events = events.list;
    // Stable, so that events at one place keep the parser's order: a
    // declaration saves before it attaches.
    events.sort_by_key(|e| e.at);

    let mut comments = tokens
        .0
        .iter()
        .filter(|t| starts_doc_comment(t))
        .map(|t| t.text_range().start())
        .peekable();
    let mut queue = Vec::new();
    let mut saved: FxHashMap<Primary, Vec<TextSize>> = FxHashMap::default();
    let mut out = FxHashSet::default();
    for event in events {
        while let Some(comment) = comments.next_if(|c| *c < event.at) {
            queue.push(comment);
        }
        match event.action {
            Action::Attach(primary) => out.extend(saved.remove(&primary).unwrap_or_default()),
            Action::Drop => queue.clear(),
            Action::Save(primary) => {
                let others: Vec<TextSize> =
                    queue.drain(..).filter(|c| Some(*c) != primary).collect();
                if !others.is_empty() {
                    saved.insert(primary, others);
                }
            }
        }
    }
    out
}

impl SyntaxCheck for DanglingDocComment {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::DanglingDocComment]
    }

    fn name(&self) -> &'static str {
        "JDanglingDocComment"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::SOURCE_FILE {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::DanglingDocComment);
        let tokens = Tokens::of(node);
        let reported = dangling(node, &tokens);
        for comment in tokens
            .0
            .iter()
            .filter(|t| reported.contains(&t.text_range().start()) && !is_shebang(&tokens, t))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::DanglingDocComment,
                comment.text_range(),
            ));
        }
    }
}
