// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J14002 — RecordWithExtendsClause
//! J14003 — InterfaceWithConstructor
//! J14004 — AnnotationTypeWithBody
//! J14005 — RecordWithInstanceInitializer
//! J14006 — RecordInstanceField
//! J14028 — GenericEnum
//! J14029 — SealedLocalClass
//! J01025 — ExpectedEq, for an interface's field with no initializer

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_java::{HasBody, MethodDecl};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext, checked_after_construct};
use vlie_syntax::parser::{AstNode, SyntaxNode};
use vlie_syntax::positioning::{clause_keyword, clause_range};

pub(super) struct TypeDeclCheck;

impl SyntaxCheck for TypeDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JRecordWithExtendsClause,
            DiagnosticKind::GenericEnum,
            DiagnosticKind::SealedLocalClass,
        ]
    }

    fn name(&self) -> &'static str {
        "JavaTypeDeclCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        // J14028: an enum is never generic (JLS 8.9).
        if node.kind() == SyntaxKind::ENUM_DECL
            && let Some(params) = node
                .children()
                .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::GenericEnum,
                params.text_range(),
            ));
        }
        // J14029: a local class, enum or interface is never `sealed` or
        // `non-sealed` (JLS 14.3). A local annotation interface is no declaration
        // at all.
        if matches!(
            node.kind(),
            SyntaxKind::CLASS_DECL | SyntaxKind::INTERFACE_DECL | SyntaxKind::ENUM_DECL
        ) && parent_map
            .ancestors(node)
            .next()
            .is_some_and(|p| matches!(p.kind(), SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE))
            && let Some(range) = node
                .children()
                .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .and_then(|ml| {
                    let tokens: Vec<_> = ml
                        .children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .filter(|t| !t.kind().is_trivia())
                        .collect();
                    tokens.iter().enumerate().find_map(|(i, t)| {
                        if t.kind() == SyntaxKind::IDENT && t.text() == "sealed" {
                            Some(t.text_range())
                        } else if t.kind() == SyntaxKind::IDENT && t.text() == "non" {
                            if let Some(suffix) = tokens.get(i + 1..i + 3)
                                && suffix[0].kind() == SyntaxKind::MINUS
                                && suffix[1].kind() == SyntaxKind::IDENT
                                && suffix[1].text() == "sealed"
                            {
                                Some(t.text_range().cover(suffix[1].text_range()))
                            } else {
                                Some(t.text_range())
                            }
                        } else {
                            None
                        }
                    })
                })
        {
            out.push(Diagnostic::new(DiagnosticKind::SealedLocalClass, range));
        }
        if node.kind() != SyntaxKind::RECORD_DECL {
            return;
        }
        let Some(extends) = node
            .children()
            .find(|child| child.kind() == SyntaxKind::EXTENDS_LIST)
        else {
            return;
        };
        let diagnostic = Diagnostic::new(
            DiagnosticKind::JRecordWithExtendsClause,
            clause_range(&extends),
        );
        // javac reads a record's `extends` as the token where its body's `{`
        // is missing, and reports that at the end of the header before it.
        let diagnostic = match clause_keyword(&extends).and_then(|k| {
            std::iter::successors(k.prev_token(), |t| t.prev_token())
                .find(|t| !t.kind().is_trivia())
        }) {
            Some(before) => diagnostic.with_reported_at(before.text_range().end()),
            None => diagnostic,
        };
        out.push(diagnostic);
    }
}

pub(super) struct TypeMemberCheck;

impl SyntaxCheck for TypeMemberCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JInterfaceWithConstructor,
            DiagnosticKind::JAnnotationTypeWithBody,
            DiagnosticKind::JRecordWithInstanceInitializer,
            DiagnosticKind::RecordInstanceField,
            DiagnosticKind::JExpectedEq,
        ]
    }

    fn name(&self) -> &'static str {
        "JavaTypeMemberCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        match node.kind() {
            SyntaxKind::CONSTRUCTOR_DECL => {
                if matches!(
                    context.java_enclosing_type(),
                    Some(SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL)
                ) {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JInterfaceWithConstructor,
                        node.text_range(),
                    ));
                }
            }
            SyntaxKind::METHOD_DECL => {
                if context.java_enclosing_type() != Some(SyntaxKind::ANNOTATION_DECL) {
                    return;
                }
                if let Some(block) = MethodDecl::cast(node.clone()).and_then(|method| method.body())
                {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JAnnotationTypeWithBody,
                        block.syntax().text_range(),
                    ));
                }
            }
            SyntaxKind::INITIALIZER_BLOCK => {
                if context.java_enclosing_type() != Some(SyntaxKind::RECORD_DECL) {
                    return;
                }
                let is_static = node
                    .children_with_tokens()
                    .any(|element| element.kind() == SyntaxKind::STATIC_KW);
                if !is_static {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JRecordWithInstanceInitializer,
                        node.text_range(),
                    ));
                }
            }
            SyntaxKind::FIELD_DECL
                if matches!(
                    context.java_enclosing_type(),
                    Some(SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL)
                ) =>
            {
                // J01025: javac's `variableDeclaratorRest` requires an
                // initializer on an interface's field and reports the `=`
                // it expected at the `,` or `;` after the name. Another
                // token there is the parser's own J01049.
                for declarator in node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                {
                    if declarator
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::EQ)
                    {
                        continue;
                    }
                    let next = std::iter::successors(
                        declarator.last_token().and_then(|t| t.next_token()),
                        |t| t.next_token(),
                    )
                    .find(|t| !t.kind().is_trivia());
                    if let Some(next) = next
                        .filter(|t| matches!(t.kind(), SyntaxKind::COMMA | SyntaxKind::SEMICOLON))
                    {
                        out.push(Diagnostic::new(
                            DiagnosticKind::JExpectedEq,
                            next.text_range(),
                        ));
                    }
                }
            }
            SyntaxKind::FIELD_DECL => {
                if context.java_enclosing_type() != Some(SyntaxKind::RECORD_DECL) {
                    return;
                }
                let is_static = node
                    .children()
                    .filter(|child| child.kind() == SyntaxKind::MODIFIER_LIST)
                    .any(|modifier_list| {
                        modifier_list
                            .children_with_tokens()
                            .any(|element| element.kind() == SyntaxKind::STATIC_KW)
                    });
                // javac reports it at the first name, once it has read the
                // declaration and its `;`, so a missing `;` hides it.
                let ended = node
                    .children_with_tokens()
                    .any(|element| element.kind() == SyntaxKind::SEMICOLON);
                if !is_static && ended {
                    let name = node
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                        .find_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
                        .map_or(node.text_range(), |n| n.text_range());
                    out.push(checked_after_construct(
                        Diagnostic::new(DiagnosticKind::RecordInstanceField, name),
                        &node.clone().into(),
                    ));
                }
            }
            _ => {}
        }
    }
}
