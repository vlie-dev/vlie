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

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{ParentMap, SyntaxCheck, SyntaxContext};
use crate::parser::SyntaxNode;

#[cfg(test)]
use crate::ast::kotlin::KtPropertyDecl;
#[cfg(test)]
use crate::parser::AstNode;

/// Returns true if the `KT_MODIFIER_LIST` of `node` contains a soft-keyword modifier
/// with the given text.
#[cfg(test)]
fn has_modifier(node: &SyntaxNode, keyword: &str) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .any(|ml| {
            ml.children_with_tokens().any(|e| {
                e.into_token()
                    .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == keyword)
                    .unwrap_or(false)
            })
        })
}

/// Returns true when the property was declared with `val` (not `var`).
#[cfg(test)]
fn is_val_property(node: &SyntaxNode) -> bool {
    // `node` is always a `KT_PROPERTY_DECL` here; the `val` keyword is a direct token child.
    KtPropertyDecl::cast(node.clone())
        .and_then(|property| property.val_token())
        .is_some()
}

/// Returns true when the property has an `= initializer` (an EQ token as a direct child).
#[cfg(test)]
fn has_initializer(node: &SyntaxNode) -> bool {
    // The parser emits an EQ token directly inside KT_PROPERTY_DECL before the initializer expr.
    node.children_with_tokens().any(|e| {
        e.into_token()
            .map(|t| t.kind() == SyntaxKind::EQ)
            .unwrap_or(false)
    })
}

/// Returns true if the enclosing type declaration is abstract (has `abstract` modifier)
/// or is an interface (uses `KT_INTERFACE_KW`).
#[cfg(test)]
fn enclosing_class_is_abstract_or_interface(node: &SyntaxNode, parent_map: &ParentMap) -> bool {
    for ancestor in parent_map.ancestors(node) {
        match ancestor.kind() {
            SyntaxKind::KT_CLASS_DECL => {
                // Interface: check for KT_INTERFACE_KW token
                let is_interface = ancestor.children_with_tokens().any(|e| {
                    e.into_token()
                        .map(|t| t.kind() == SyntaxKind::KT_INTERFACE_KW)
                        .unwrap_or(false)
                });
                if is_interface {
                    return true;
                }
                // Abstract class: check for `abstract` soft modifier
                return ancestor
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.into_token()
                                .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "abstract")
                                .unwrap_or(false)
                        })
                    });
            }
            SyntaxKind::KT_OBJECT_DECL => return false,
            SyntaxKind::KT_SOURCE_FILE => return false,
            _ => {}
        }
    }
    false
}

/// Returns true if the property is at top-level (direct child of `KT_SOURCE_FILE`)
/// or inside a companion object (`KT_OBJECT_DECL` with `companion` modifier).
#[cfg(test)]
fn is_const_valid_scope(node: &SyntaxNode, parent_map: &ParentMap) -> bool {
    for ancestor in parent_map.ancestors(node) {
        match ancestor.kind() {
            SyntaxKind::KT_SOURCE_FILE => return true,
            SyntaxKind::KT_OBJECT_DECL => {
                // Valid scope if this is a companion object.
                let is_companion = ancestor
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
                    .any(|ml| {
                        ml.children_with_tokens().any(|e| {
                            e.into_token()
                                .map(|t| t.kind() == SyntaxKind::IDENT && t.text() == "companion")
                                .unwrap_or(false)
                        })
                    });
                return is_companion;
            }
            SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_FUN_DECL
            | SyntaxKind::KT_ANONYMOUS_FUN_EXPR => return false,
            _ => {}
        }
    }
    false
}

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
        crate::analysis::kotlin::LANGUAGES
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
        parent_map: &ParentMap,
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
        if summary.has_const && !summary.has_initializer {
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
        if summary.has_abstract
            && (summary.has_initializer
                || summary.has_delegate
                || summary.has_getter_body
                || summary.has_setter_body)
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
        if !summary.has_destructuring
            && !summary.has_type
            && !summary.has_initializer
            && !summary.has_delegate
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
        if summary.has_initializer
            && !summary.has_abstract
            && enclosing_type_is_interface(node, parent_map)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KPropertyInitializerError,
                node.text_range(),
            ));
        }
    }
}

/// Returns true if the nearest enclosing type declaration of `node` is an
/// interface (its `KT_CLASS_DECL` carries a `KT_INTERFACE_KW`).
fn enclosing_type_is_interface(node: &SyntaxNode, parent_map: &ParentMap) -> bool {
    for ancestor in parent_map.ancestors(node) {
        match ancestor.kind() {
            SyntaxKind::KT_CLASS_DECL => {
                return ancestor.children_with_tokens().any(|e| {
                    e.into_token()
                        .map(|t| t.kind() == SyntaxKind::KT_INTERFACE_KW)
                        .unwrap_or(false)
                });
            }
            SyntaxKind::KT_OBJECT_DECL | SyntaxKind::KT_FUN_DECL => return false,
            _ => {}
        }
    }
    false
}

#[cfg(test)]
pub(super) struct ValWithSetter;

#[cfg(test)]
impl SyntaxCheck for ValWithSetter {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KValWithSetter]
    }

    fn name(&self) -> &'static str {
        "KValWithSetter"
    }

    fn languages(&self) -> &'static [Language] {
        crate::analysis::kotlin::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        if !is_val_property(node) {
            return;
        }
        for setter in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_SETTER)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KValWithSetter,
                setter.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct ConstWithoutInitializer;

#[cfg(test)]
impl SyntaxCheck for ConstWithoutInitializer {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KConstWithoutInitializer]
    }

    fn name(&self) -> &'static str {
        "KConstWithoutInitializer"
    }

    fn languages(&self) -> &'static [Language] {
        crate::analysis::kotlin::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        if !has_modifier(node, "const") {
            return;
        }
        if !has_initializer(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KConstWithoutInitializer,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct ConstInWrongScope;

#[cfg(test)]
impl SyntaxCheck for ConstInWrongScope {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KConstInWrongScope]
    }

    fn name(&self) -> &'static str {
        "KConstInWrongScope"
    }

    fn languages(&self) -> &'static [Language] {
        crate::analysis::kotlin::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        if !has_modifier(node, "const") {
            return;
        }
        if !is_const_valid_scope(node, parent_map) {
            out.push(Diagnostic::new(
                DiagnosticKind::KConstInWrongScope,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct LateinitOnVal;

#[cfg(test)]
impl SyntaxCheck for LateinitOnVal {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLateinitOnVal]
    }

    fn name(&self) -> &'static str {
        "KLateinitOnVal"
    }

    fn languages(&self) -> &'static [Language] {
        crate::analysis::kotlin::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        if !has_modifier(node, "lateinit") {
            return;
        }
        if is_val_property(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KLateinitOnVal,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct LateinitWithInitializer;

#[cfg(test)]
impl SyntaxCheck for LateinitWithInitializer {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KLateinitWithInitializer]
    }

    fn name(&self) -> &'static str {
        "KLateinitWithInitializer"
    }

    fn languages(&self) -> &'static [Language] {
        crate::analysis::kotlin::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        if !has_modifier(node, "lateinit") {
            return;
        }
        if has_initializer(node) {
            out.push(Diagnostic::new(
                DiagnosticKind::KLateinitWithInitializer,
                node.text_range(),
            ));
        }
    }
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
        crate::analysis::kotlin::LANGUAGES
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
        // A getter cannot have explicit parameters. The Kotlin parser rejects parameters in
        // getter param lists as errors; detect any non-whitespace token inside the KT_PARAM_LIST
        // that isn't the parentheses themselves.
        for param_list in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        {
            let has_content = param_list.children_with_tokens().any(|e| {
                match e.into_token() {
                    Some(tok) => !matches!(
                        tok.kind(),
                        SyntaxKind::L_PAREN
                            | SyntaxKind::R_PAREN
                            | SyntaxKind::WHITESPACE
                            | SyntaxKind::NEWLINE
                    ),
                    None => true, // child nodes (KT_PARAM or ERROR) also count
                }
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

#[cfg(test)]
pub(super) struct AbstractPropertyInNonAbstractClass;

#[cfg(test)]
impl SyntaxCheck for AbstractPropertyInNonAbstractClass {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAbstractPropertyInNonAbstractClass]
    }

    fn name(&self) -> &'static str {
        "KAbstractPropertyInNonAbstractClass"
    }

    fn languages(&self) -> &'static [Language] {
        crate::analysis::kotlin::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_PROPERTY_DECL {
            return;
        }
        if !has_modifier(node, "abstract") {
            return;
        }
        if !enclosing_class_is_abstract_or_interface(node, parent_map) {
            out.push(Diagnostic::new(
                DiagnosticKind::KAbstractPropertyInNonAbstractClass,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
mod tests;
