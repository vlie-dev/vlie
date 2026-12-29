// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J14001 — EnumWithExtendsClause
//! J14002 — RecordWithExtendsClause
//! J14003 — InterfaceWithConstructor
//! J14004 — AnnotationTypeWithBody
//! J14005 — RecordWithInstanceInitializer
//! J14006 — RecordInstanceField
//! J14028 — GenericEnum
//! J14029 — SealedLocalClass
//! J01025 — ExpectedEq, for an interface's field with no initializer

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext, reported_after_construct};
use crate::ast::java::MethodDecl;
use crate::parser::{AstNode, SyntaxNode};
use crate::positioning::{clause_keyword, clause_range};

pub(super) struct TypeDeclCheck;

impl SyntaxCheck for TypeDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JEnumWithExtendsClause,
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
            .is_some_and(|p| p.kind() == SyntaxKind::BLOCK)
            && let Some(modifier) = node
                .children()
                .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .and_then(|ml| {
                    ml.children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .find(|t| {
                            t.kind() == SyntaxKind::IDENT && matches!(t.text(), "sealed" | "non")
                        })
                })
        {
            out.push(Diagnostic::new(
                DiagnosticKind::SealedLocalClass,
                modifier.text_range(),
            ));
        }
        let diagnostic_kind = match node.kind() {
            SyntaxKind::ENUM_DECL => DiagnosticKind::JEnumWithExtendsClause,
            SyntaxKind::RECORD_DECL => DiagnosticKind::JRecordWithExtendsClause,
            _ => return,
        };
        let Some(extends) = node
            .children()
            .find(|child| child.kind() == SyntaxKind::EXTENDS_LIST)
        else {
            return;
        };
        let diagnostic = Diagnostic::new(diagnostic_kind, clause_range(&extends));
        // javac reads a record's `extends` as the token where its body's `{`
        // is missing, and reports that at the end of the header before it.
        let diagnostic = match clause_keyword(&extends).and_then(|k| {
            std::iter::successors(k.prev_token(), |t| t.prev_token())
                .find(|t| !t.kind().is_trivia())
        }) {
            Some(before) if node.kind() == SyntaxKind::RECORD_DECL => {
                diagnostic.with_reported_at(before.text_range().end())
            }
            _ => diagnostic,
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

    fn visit(
        &self,
        _node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        _out: &mut Vec<Diagnostic>,
    ) {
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
                if context.java_enclosing_type() == Some(SyntaxKind::INTERFACE_DECL) {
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
                if !is_static {
                    // javac reports it at the first name, once it has read
                    // the declaration and its `;`.
                    let name = node
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                        .find_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
                        .map_or(node.text_range(), |n| n.text_range());
                    out.push(reported_after_construct(
                        Diagnostic::new(DiagnosticKind::RecordInstanceField, name),
                        &node.clone().into(),
                    ));
                }
            }
            _ => {}
        }
    }
}
