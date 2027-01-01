// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Whether the cursor is where a member of a class body is declared, read
//! from the tokens, since the half-written member parses in many shapes.

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_item_tree::Visibility;
use vlie_parse_queries::positioning::significant_token_before;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_syntax_kind::SyntaxKind;

use crate::member_stub::Written;

/// A position where an override can be declared.
pub(in crate::completion) struct OverridePosition {
    /// The class body around the cursor.
    pub(super) body: SyntaxNode,
    /// What is written of the declaration.
    pub(super) written: Written,
    /// The written modifiers the stub replaces.
    pub(super) remove: Option<TextRange>,
    /// The declaration keyword written after `override`.
    pub(super) keyword: Keyword,
    /// The comments among the replaced modifiers.
    pub(super) comments: Vec<SmolStr>,
}

/// What kind of declaration is being written.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Keyword {
    /// Kotlin: nothing yet. Java never writes one.
    Unwritten,
    Fun,
    Val,
    /// Overrides a `var`, or a `val` widening it.
    Var,
}

impl OverridePosition {
    /// Whether a declaration keyword is written after `override`.
    pub(in crate::completion) fn declares(&self) -> bool {
        self.keyword != Keyword::Unwritten
    }
}

const JAVA_MODIFIERS: &[&str] = &[
    "public",
    "protected",
    "private",
    "static",
    "final",
    "abstract",
    "synchronized",
    "native",
    "strictfp",
    "default",
    "transient",
    "volatile",
];

const KOTLIN_MODIFIERS: &[&str] = &[
    "public",
    "protected",
    "private",
    "internal",
    "override",
    "open",
    "final",
    "abstract",
    "suspend",
    "operator",
    "infix",
    "inline",
    "tailrec",
    "external",
    "lateinit",
    "actual",
    "expect",
];

fn is_body(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY | SyntaxKind::KT_CLASS_BODY
    )
}

/// The override position at `at`, where the typed prefix starts.
pub(in crate::completion) fn override_position(
    root: &SyntaxNode,
    at: TextSize,
    kotlin: bool,
) -> Option<OverridePosition> {
    let before = significant_token_before(root, at)?;
    let body = before.parent_ancestors().find(|node| {
        let brace = |text: &str| {
            node.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| t.text() == text)
        };
        is_body(node.kind())
            && brace("{").is_some_and(|open| open.text_range().end() <= at)
            && brace("}").is_none_or(|close| at <= close.text_range().start())
    })?;
    let header = header(&body, at)?;
    let mut position = if kotlin {
        kotlin_position(body, &header, at)
    } else {
        java_position(body, &header, at)
    }?;
    if let Some(removed) = position.remove {
        position.comments = position
            .body
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|t| {
                matches!(
                    t.kind(),
                    SyntaxKind::LINE_COMMENT | SyntaxKind::BLOCK_COMMENT | SyntaxKind::DOC_COMMENT
                ) && removed.contains_range(t.text_range())
            })
            .map(|t| SmolStr::new(t.text().trim_end()))
            .collect();
    }
    Some(position)
}

/// The significant tokens between the last member of `body` before `at` and
/// `at`, or `None` when `at` is nested inside a member.
struct Header {
    tokens: Vec<SyntaxToken>,
    /// A `;` closed a member before them.
    separated: bool,
}

fn header(body: &SyntaxNode, at: TextSize) -> Option<Header> {
    let mut depth = 0_u32;
    let mut tokens = Vec::new();
    let mut separated = false;
    let all = body
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|token| !token.kind().is_trivia() && token.kind() != SyntaxKind::NEWLINE)
        .skip(1)
        .take_while(|token| token.text_range().start() < at);
    for token in all {
        // By kind, as a Kotlin string has its text and its templates' braces
        // as tokens of their own.
        match token.kind() {
            SyntaxKind::L_BRACE | SyntaxKind::L_PAREN | SyntaxKind::L_BRACKET => depth += 1,
            SyntaxKind::R_BRACE | SyntaxKind::R_PAREN | SyntaxKind::R_BRACKET => {
                depth = depth.checked_sub(1)?;
                if depth == 0 && token.kind() == SyntaxKind::R_BRACE {
                    tokens.clear();
                    continue;
                }
            }
            SyntaxKind::SEMICOLON if depth == 0 => {
                separated = true;
                tokens.clear();
                continue;
            }
            _ => {}
        }
        tokens.push(token);
    }
    (depth == 0).then_some(Header { tokens, separated })
}

fn visibility(word: &str) -> Option<Visibility> {
    match word {
        "public" => Some(Visibility::Public),
        "protected" => Some(Visibility::Protected),
        "internal" => Some(Visibility::Internal),
        _ => None,
    }
}

/// The written modifiers from `run`, a trailing run of keywords, and the
/// range the stub replaces.
fn written(run: &[SyntaxToken], at: TextSize) -> (Written, Option<TextRange>) {
    let mut out = Written::default();
    for token in run {
        match token.text() {
            "override" | "fun" | "val" | "var" => {}
            word => match visibility(word) {
                Some(visibility) => out.visibility = Some(visibility),
                None => out.modifiers.push(SmolStr::new(word)),
            },
        }
    }
    let remove = run
        .first()
        .map(|first| TextRange::new(first.text_range().start(), at));
    (out, remove)
}

/// Whether `token` is a modifier and not a name spelled as one, such as the
/// value of the property before the declaration.
fn is_kotlin_modifier(token: &SyntaxToken) -> bool {
    KOTLIN_MODIFIERS.contains(&token.text())
        && token
            .parent()
            .is_none_or(|parent| parent.kind() != SyntaxKind::KT_NAME_REF)
}

fn kotlin_position(body: SyntaxNode, header: &Header, at: TextSize) -> Option<OverridePosition> {
    let mut tokens = header.tokens.as_slice();
    let keyword = match tokens.last().map(SyntaxToken::text) {
        Some("fun") => Keyword::Fun,
        Some("val") => Keyword::Val,
        Some("var") => Keyword::Var,
        _ => Keyword::Unwritten,
    };
    tokens = &tokens[..tokens.len() - usize::from(keyword != Keyword::Unwritten)];
    let start = tokens
        .iter()
        .rposition(|t| !is_kotlin_modifier(t))
        .map_or(0, |i| i + 1);
    if !tokens[start..].iter().any(|t| t.text() == "override") {
        return None;
    }
    let (mut written, remove) = written(&header.tokens[start..], at);
    written.mutable = keyword == Keyword::Var;
    Some(OverridePosition {
        body,
        written,
        remove,
        keyword,
        comments: Vec::new(),
    })
}

/// Java: the header holds only annotations and modifiers.
fn java_position(body: SyntaxNode, header: &Header, at: TextSize) -> Option<OverridePosition> {
    // An enum's constants end at its first `;`.
    if body.kind() == SyntaxKind::ENUM_BODY && !header.separated {
        return None;
    }
    let tokens = header.tokens.as_slice();
    let text = |i: usize| tokens.get(i).map(SyntaxToken::text);
    let mut i = 0;
    let mut annotated = false;
    let mut run = None;
    while i < tokens.len() {
        if text(i) == Some("@") {
            run = None;
            // `@a.b.Name`, then an optional argument list.
            i += 2;
            while text(i) == Some(".") {
                i += 2;
            }
            annotated |= i.checked_sub(1).and_then(text) == Some("Override");
            if text(i) == Some("(") {
                let mut depth = 0_u32;
                while let Some(token) = text(i) {
                    i += 1;
                    match token {
                        "(" => depth += 1,
                        ")" => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
            }
            continue;
        }
        if !JAVA_MODIFIERS.contains(&tokens[i].text()) {
            return None;
        }
        if matches!(
            tokens[i].text(),
            "static" | "private" | "abstract" | "native"
        ) {
            return None;
        }
        run.get_or_insert(i);
        i += 1;
    }
    let (mut written, remove) = written(run.map_or(&[], |start| &tokens[start..]), at);
    written.annotated = annotated;
    written.interface = body
        .parent()
        .is_some_and(|class| class.kind() == SyntaxKind::INTERFACE_DECL);
    Some(OverridePosition {
        body,
        written,
        remove,
        keyword: Keyword::Unwritten,
        comments: Vec::new(),
    })
}
