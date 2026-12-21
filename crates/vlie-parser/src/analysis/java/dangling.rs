// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J32005 — DanglingDocComment
//!
//! javac's `dangling-doc-comments` lint, off by default: a documentation
//! comment that documents no declaration. A declaration takes the last doc
//! comment before its first token, so an earlier one before the same token
//! dangles, as does one inside a declaration's header, such as after an
//! annotation, among the modifiers or in a parameter list. A doc comment in
//! a field's initializer, before a body's `;` or `}`, or before an import or
//! the package declaration, dangles only when a declaration follows it in
//! the file, except before the `}` that ends an enum's
//! constants with no `;`; javac reports these when it reaches that
//! declaration. Method and initializer bodies are never read, except the
//! class bodies inside them, and neither is a module declaration. A run of
//! `///` lines is one Markdown documentation comment, reported at its first
//! line, except one that starts the file and ends on its first line.

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck};
use crate::doc_comment::{is_markdown_line, starts_doc_comment};
use crate::parser::{SyntaxNode, SyntaxToken};

/// A documentation comment attached to no declaration.
pub(super) struct DanglingDocComment;

const DECLARATIONS: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
    SyntaxKind::METHOD_DECL,
    SyntaxKind::CONSTRUCTOR_DECL,
    SyntaxKind::FIELD_DECL,
    SyntaxKind::ENUM_CONSTANT,
    SyntaxKind::INITIALIZER_BLOCK,
];

fn is_body(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY | SyntaxKind::SOURCE_FILE
    )
}

/// Whether an element sits in a method, constructor, initializer or lambda
/// body rather than in a class body or the compilation unit.
fn in_block(mut node: Option<SyntaxNode>) -> bool {
    while let Some(n) = node {
        if n.kind() == SyntaxKind::BLOCK {
            return true;
        }
        if is_body(n.kind()) {
            return false;
        }
        node = n.parent();
    }
    false
}

fn first_significant(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
}

/// Where a doc comment's next token stands.
enum Place {
    /// The first token of a declaration, which takes the last doc comment.
    DeclarationStart,
    /// Inside a declaration's header, where no doc comment attaches.
    Header,
    /// A body's `;` or `}`, an import or the package declaration.
    BetweenDeclarations,
    /// The `}` ending an enum's constants with no `;`, which javac never
    /// reports.
    EnumConstantsEnd,
}

fn place(token: &SyntaxToken, previous: Option<&SyntaxToken>) -> Place {
    let mut node = token.parent();
    while let Some(n) = node {
        if DECLARATIONS.contains(&n.kind()) {
            return if first_significant(&n).as_ref() == Some(token) {
                Place::DeclarationStart
            } else if in_field_initializer(token) {
                // javac saves a field's dangling comments at the end of its
                // signature, before the initializer, so one there waits in
                // its queue for the next declaration, as between two.
                Place::BetweenDeclarations
            } else {
                Place::Header
            };
        }
        if is_body(n.kind()) {
            if n.kind() != SyntaxKind::SOURCE_FILE && first_significant(&n).as_ref() == Some(token)
            {
                return Place::Header;
            }
            let ends_constants = n.kind() == SyntaxKind::ENUM_BODY
                && token.kind() == SyntaxKind::R_BRACE
                && previous.is_some_and(|p| {
                    p.parent_ancestors()
                        .any(|a| a.kind() == SyntaxKind::ENUM_CONSTANT)
                });
            return if ends_constants {
                Place::EnumConstantsEnd
            } else {
                Place::BetweenDeclarations
            };
        }
        node = n.parent();
    }
    Place::BetweenDeclarations
}

/// Whether a doc comment in a method, constructor, initializer or lambda
/// body, before `next`, dangles. javac's `blockStatements` drops the comments
/// queued in a statement once it ends, and only a local variable declaration
/// saves them first: its `variableDeclaratorRest` saves, once each
/// declarator's name and brackets are read, every comment queued since the
/// statement's first token. So a comment before the token after a
/// declarator's name dangles, and one before the statement, in the last
/// initializer or in another kind of statement doesn't.
fn dangles_in_block(next: &SyntaxToken) -> bool {
    let Some(statement) = next
        .parent_ancestors()
        .take_while(|n| n.kind() != SyntaxKind::BLOCK && !is_body(n.kind()))
        .filter(|n| n.kind() == SyntaxKind::LOCAL_VAR_DECL)
        .last()
    else {
        return false;
    };
    if !statement
        .parent()
        .is_some_and(|p| p.kind() == SyntaxKind::BLOCK)
    {
        return false;
    }
    // `localVariableDeclarations` saves the comments before the first token
    // under the declaration's own doc comment, which nothing reports for a
    // local variable.
    if first_significant(&statement).as_ref() == Some(next) {
        return false;
    }
    let declarators: Vec<SyntaxNode> = {
        let nested: Vec<SyntaxNode> = statement
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .collect();
        if nested.is_empty() {
            vec![statement]
        } else {
            nested
        }
    };
    let last_save = declarators.iter().filter_map(save_point).max();
    last_save.is_some_and(|save| next.text_range().start() <= save)
}

/// Where javac saves a declarator's dangling comments: the start of the
/// first token after its name and the brackets that follow it.
fn save_point(declarator: &SyntaxNode) -> Option<rowan::TextSize> {
    let name = declarator
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)?;
    let mut token = name.last_token()?.next_token();
    while let Some(t) = token.clone() {
        let in_dims = t
            .parent_ancestors()
            .any(|a| a.kind() == SyntaxKind::DIMENSIONS);
        if t.kind().is_trivia()
            || in_dims
            || matches!(t.kind(), SyntaxKind::L_BRACKET | SyntaxKind::R_BRACKET)
        {
            token = t.next_token();
        } else {
            return Some(t.text_range().start());
        }
    }
    None
}

/// Whether `token` is the name an enum constant declares.
fn is_enum_constant_name(token: &SyntaxToken) -> bool {
    if token.kind() != SyntaxKind::IDENT {
        return false;
    }
    let Some(parent) = token.parent() else {
        return false;
    };
    let owner = if parent.kind() == SyntaxKind::NAME {
        parent.parent()
    } else {
        Some(parent)
    };
    owner.is_some_and(|o| o.kind() == SyntaxKind::ENUM_CONSTANT)
}

/// Whether `token` stands in a field declarator's initializer, after its `=`.
fn in_field_initializer(token: &SyntaxToken) -> bool {
    token
        .parent_ancestors()
        .take_while(|a| a.kind() != SyntaxKind::FIELD_DECL)
        .find(|a| a.kind() == SyntaxKind::DECLARATOR)
        .is_some_and(|declarator| {
            declarator
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .any(|t| {
                    t.kind() == SyntaxKind::EQ && t.text_range().end() <= token.text_range().start()
                })
        })
}

/// Whether `token` is a `///` comment that starts the file and ends on its
/// first line, which javac never reports, because it acts as a Unix
/// shebang line (`JavacParser.shebang`).
fn is_shebang(token: &SyntaxToken) -> bool {
    let mut next = token.next_token();
    while let Some(t) = next
        .clone()
        .filter(|t| matches!(t.kind(), SyntaxKind::WHITESPACE | SyntaxKind::NEWLINE))
    {
        next = t.next_token();
    }
    let continued = next.is_some_and(|t| is_markdown_line(&t) && !starts_doc_comment(&t));
    is_markdown_line(token) && token.text_range().start() == 0.into() && !continued
}

fn dangling(file: &SyntaxNode) -> Vec<SyntaxToken> {
    if file.children().any(|c| c.kind() == SyntaxKind::MODULE_DECL) {
        return Vec::new();
    }
    let tokens: Vec<SyntaxToken> = file
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .collect();
    let declaration_starts: Vec<rowan::TextSize> = file
        .descendants()
        .filter(|n| DECLARATIONS.contains(&n.kind()) && !in_block(n.parent()))
        .filter_map(|n| first_significant(&n))
        .map(|t| t.text_range().start())
        .collect();
    let mut out = Vec::new();
    let mut previous: Option<SyntaxToken> = None;
    for (i, token) in tokens.iter().enumerate() {
        if !token.kind().is_trivia() {
            previous = Some(token.clone());
            continue;
        }
        if !starts_doc_comment(token) || is_shebang(token) {
            continue;
        }
        let rest = &tokens[i + 1..];
        let next = rest.iter().find(|t| !t.kind().is_trivia());
        let last_before_next = !rest
            .iter()
            .take_while(|t| t.kind().is_trivia())
            .any(starts_doc_comment);
        let Some(next) = next else {
            continue;
        };
        // A comment before a body's `{` stands in the declaration's header.
        let opens_block = next.kind() == SyntaxKind::L_BRACE
            && next.parent().is_some_and(|p| {
                p.kind() == SyntaxKind::BLOCK && first_significant(&p).as_ref() == Some(next)
            });
        let block_of_next = if opens_block {
            next.parent().and_then(|p| p.parent())
        } else {
            next.parent()
        };
        if in_block(block_of_next) {
            if dangles_in_block(next) {
                out.push(token.clone());
            }
            continue;
        }
        // javac's `enumeratorDeclaration` saves the comments it has queued
        // once it has read the constant's name, before the comment after the
        // name is queued, and nothing reports one there (`ONE/**c*/,`).
        if previous.as_ref().is_some_and(is_enum_constant_name) {
            continue;
        }
        let reported = match place(next, previous.as_ref()) {
            Place::DeclarationStart => !last_before_next,
            Place::Header => true,
            Place::BetweenDeclarations => {
                let at = next.text_range().start();
                declaration_starts.iter().any(|start| *start > at)
            }
            Place::EnumConstantsEnd => false,
        };
        if reported {
            out.push(token.clone());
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
        vlie_common::counters::record_check(DiagnosticKind::DanglingDocComment);
        for comment in dangling(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::DanglingDocComment,
                comment.text_range(),
            ));
        }
    }
}
