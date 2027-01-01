// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! K02012 — KValWithSetter
//! K02013 — KConstWithoutInitializer
//! K02014 — KConstInWrongScope
//! K02015 — KAbstractPropertyWithInitializer
//! K02016 — KLateinitOnVal
//! K02017 — KLateinitWithInitializer
//! K02018 — KGetterWithExplicitParameters
//! K02019 — KAbstractPropertyInNonAbstractClass
//! K02025 — KInitializerRequiredForDestructuringDeclaration

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

#[derive(Default)]
struct PropertySummary {
    is_val: bool,
    has_const: bool,
    has_abstract: bool,
    has_lateinit: bool,
    has_initializer: bool,
    has_delegate: bool,
    has_destructuring: bool,
    has_getter: bool,
    has_getter_body: bool,
    has_setter_body: bool,
    has_type: bool,
    setter_ranges: Vec<rowan::TextRange>,
}

impl PropertySummary {
    fn from_node(node: &SyntaxNode) -> Self {
        let mut summary = Self::default();
        for element in node.children_with_tokens() {
            if let Some(token) = element.as_token() {
                match token.kind() {
                    SyntaxKind::KT_VAL_KW => summary.is_val = true,
                    SyntaxKind::EQ => summary.has_initializer = true,
                    // A `:` directly inside the property declaration introduces its
                    // type annotation (accessor return types sit inside KT_GETTER).
                    SyntaxKind::COLON => summary.has_type = true,
                    _ => {}
                }
                continue;
            }

            let Some(child) = element.into_node() else {
                continue;
            };
            match child.kind() {
                SyntaxKind::KT_MODIFIER_LIST => {
                    for modifier in child.children_with_tokens() {
                        let Some(token) = modifier.into_token() else {
                            continue;
                        };
                        if token.kind() != SyntaxKind::IDENT {
                            continue;
                        }
                        match token.text() {
                            "const" => summary.has_const = true,
                            "abstract" => summary.has_abstract = true,
                            "lateinit" => summary.has_lateinit = true,
                            _ => {}
                        }
                    }
                }
                SyntaxKind::KT_PROPERTY_DELEGATE => summary.has_delegate = true,
                SyntaxKind::KT_DESTRUCTURING_DECL => summary.has_destructuring = true,
                SyntaxKind::KT_GETTER => {
                    summary.has_getter = true;
                    summary.has_getter_body = accessor_has_body(&child);
                }
                SyntaxKind::KT_SETTER => {
                    summary.has_setter_body = accessor_has_body(&child);
                    summary.setter_ranges.push(child.text_range());
                }
                _ => {}
            }
        }
        summary
    }
}

fn accessor_has_body(node: &SyntaxNode) -> bool {
    node.children()
        .any(|child| child.kind() == SyntaxKind::KT_BLOCK)
        || node.children_with_tokens().any(|element| {
            element
                .into_token()
                .map(|token| token.kind() == SyntaxKind::EQ)
                .unwrap_or(false)
        })
}

pub(super) struct PropertyDeclCheck;

impl SyntaxCheck for PropertyDeclCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KValWithSetter,
            DiagnosticKind::KConstWithoutInitializer,
            DiagnosticKind::KConstInWrongScope,
            DiagnosticKind::KAbstractPropertyWithInitializer,
            DiagnosticKind::KLateinitOnVal,
            DiagnosticKind::KLateinitWithInitializer,
            DiagnosticKind::KAbstractPropertyInNonAbstractClass,
            DiagnosticKind::KInitializerRequiredForDestructuringDeclaration,
            DiagnosticKind::KVariableWithNoTypeNoInitializer,
            DiagnosticKind::KPropertyInitializerError,
        ]
    }

    fn name(&self) -> &'static str {
        "KotlinPropertyDeclCheck"
    }

    fn languages(&self) -> &'static [Language] {
        crate::LANGUAGES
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
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }

        let summary = PropertySummary::from_node(node);
        if summary.is_val {
            for setter_range in summary.setter_ranges {
                out.push(Diagnostic::new(
                    DiagnosticKind::KValWithSetter,
                    setter_range,
                ));
            }
        }
        if summary.has_const && !summary.has_initializer && !summary.has_delegate {
            out.push(Diagnostic::new(
                DiagnosticKind::KConstWithoutInitializer,
                node.text_range(),
            ));
        }
        if summary.has_const && !context.kotlin_const_scope_valid() {
            out.push(Diagnostic::new(
                DiagnosticKind::KConstInWrongScope,
                node.text_range(),
            ));
        }
        // A delegated declaration has its own diagnostic (K16008).
        if summary.has_abstract
            && !summary.has_delegate
            && (summary.has_initializer || summary.has_getter_body || summary.has_setter_body)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractPropertyWithInitializer,
                node.text_range(),
            ));
        }
        if summary.has_lateinit && summary.is_val {
            out.push(Diagnostic::new(
                DiagnosticKind::KLateinitOnVal,
                node.text_range(),
            ));
        }
        if summary.has_lateinit && summary.has_initializer {
            out.push(Diagnostic::new(
                DiagnosticKind::KLateinitWithInitializer,
                node.text_range(),
            ));
        }
        if summary.has_abstract && !context.kotlin_abstract_or_interface_scope() {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractPropertyInNonAbstractClass,
                node.text_range(),
            ));
        }
        // `by` delegation does not satisfy a destructuring declaration's initializer
        // requirement — Kotlin destructuring cannot be delegated.
        if summary.has_destructuring && !summary.has_initializer {
            out.push(Diagnostic::new(
                DiagnosticKind::KInitializerRequiredForDestructuringDeclaration,
                node.text_range(),
            ));
        }
        // K02026: a non-destructuring `val`/`var` with neither a declared type nor a
        // value source (initializer, delegate, or getter) has no way to be typed.
        // A `when` subject can't be delegated, so its delegate gives it no type.
        if !summary.has_destructuring
            && !summary.has_type
            && !summary.has_initializer
            && !(summary.has_delegate && !is_when_subject(node))
            && !summary.has_getter
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KVariableWithNoTypeNoInitializer,
                node.text_range(),
            ));
        }
        // K02027: an interface property has no backing field, so it cannot carry an
        // initializer. The explicitly-`abstract` case is the canonical
        // KAbstractPropertyWithInitializer above; this covers the (implicitly
        // abstract) interface property that is not marked `abstract`.
        if summary.has_initializer && !summary.has_abstract && is_interface_member(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KPropertyInitializerError,
                node.text_range(),
            ));
        }
    }
}

fn is_when_subject(node: &SyntaxNode) -> bool {
    node.parent()
        .is_some_and(|parent| parent.kind() == SyntaxKind::KT_WHEN_SUBJECT)
}

/// Only a property directly owned by an interface body lacks a backing
/// field for this reason. Locals in accessors and lambdas and properties
/// in nested object literals have their own storage.
fn is_interface_member(node: &SyntaxNode) -> bool {
    node.parent()
        .filter(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY)
        .and_then(|body| body.parent())
        .is_some_and(|owner| super::is_interface(&owner))
}

pub(super) struct GetterWithExplicitParameters;

impl SyntaxCheck for GetterWithExplicitParameters {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KGetterWithExplicitParameters]
    }

    fn name(&self) -> &'static str {
        "KGetterWithExplicitParameters"
    }

    fn languages(&self) -> &'static [Language] {
        crate::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_GETTER {
            return;
        }
        // The parser leaves whatever stands between the parentheses to this check, in an
        // `ERROR` node.
        for param_list in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        {
            let has_content = param_list.children_with_tokens().any(|e| {
                let kind = e.kind();
                !kind.is_trivia() && !matches!(kind, SyntaxKind::L_PAREN | SyntaxKind::R_PAREN)
            });
            if has_content {
                out.push(Diagnostic::new(
                    DiagnosticKind::KGetterWithExplicitParameters,
                    param_list.text_range(),
                ));
            }
        }
    }
}
