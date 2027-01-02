// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-kind semantic checks (theme `EJ14`) that need the resolved model:
//! enum, record, and sealed-hierarchy rules. The pure-syntax shape rules for
//! this theme live in the syntax analysis.

mod records;
mod sealed;

pub use records::{RecordMemberCheck, record_constructor_matches_components};
pub use sealed::{
    IllegalSealedSubtypeCheck, InvalidPermitsClauseCheck, LocalAndEnumClassRulesCheck,
    SealedStructureCheck,
};

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::declaration_keyword;
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::source_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The `NAME`-node identifier of a declaration node.
pub(super) fn decl_name(node: &SyntaxNode) -> Option<SmolStr> {
    let name = node.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    decl_name_from_name(&name)
}

/// The `IDENT` inside a `NAME` node.
pub(super) fn decl_name_from_name(name_node: &SyntaxNode) -> Option<SmolStr> {
    name_node
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// `diagnostic`, an error about the declaration `decl` as a whole over its
/// header, recorded where javac reports it: at the keyword past the
/// modifiers, so a modifier's own error at the header's start stays apart.
pub(super) fn at_declaration_keyword(diagnostic: Diagnostic, decl: &SyntaxNode) -> Diagnostic {
    match declaration_keyword(decl) {
        Some(keyword) => diagnostic.with_reported_at(keyword.text_range().start()),
        None => diagnostic,
    }
}

/// The methods of `java.lang.Object` that take no argument: a record
/// component may not take one's name, as javac's `Attr.visitVarDef` checks,
/// and gets no accessor of its own, as `TypeEnter` skips such a name before
/// it adds the accessors. `equals` takes one, so a component may be named so.
pub(crate) const OBJECT_NO_ARG_METHODS: &[&str] = &[
    "clone",
    "finalize",
    "getClass",
    "hashCode",
    "notify",
    "notifyAll",
    "toString",
    "wait",
];

/// J14011 — a record component whose name collides with an `Object` method
/// (`record R(int hashCode) {}`).
pub struct InvalidRecordComponentCheck;

impl SemanticCheck for InvalidRecordComponentCheck {
    fn name(&self) -> &'static str {
        "InvalidRecordComponentCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::InvalidRecordComponent]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InvalidRecordComponentVisitor)
    }
}

struct InvalidRecordComponentVisitor;

impl SemanticVisitor for InvalidRecordComponentVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::RECORD_COMPONENT]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name) = decl_name(node) else {
            return;
        };
        if OBJECT_NO_ARG_METHODS.contains(&name.as_str()) {
            let mut diagnostic = Diagnostic::with_args(
                DiagnosticKind::InvalidRecordComponent,
                node.text_range(),
                [name],
            );
            if let Some(ident) = node
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| {
                    n.children_with_tokens()
                        .filter_map(|c| c.into_token())
                        .find(|t| t.kind() == SyntaxKind::IDENT)
                })
            {
                diagnostic = diagnostic.with_reported_at(ident.text_range().start());
            }
            out.push(diagnostic);
        }
    }
}

/// The whitespace-normalized text of a node's type child (the first `PRIMITIVE_TYPE`,
/// `CLASS_TYPE`, or `ARRAY_TYPE`), if any.
pub(super) fn type_child_text(node: &SyntaxNode) -> Option<String> {
    let ty = node.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    let mut written = vlie_parse_queries::positioning::type_text(&ty);
    if is_variable_arity(node) {
        written.push_str("[]");
    }
    let trailing_dims = node
        .children()
        .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
        .into_iter()
        .flat_map(|dims| dims.children_with_tokens())
        .filter(|t| t.kind() == SyntaxKind::L_BRACKET)
        .count();
    written.push_str(&"[]".repeat(trailing_dims));
    Some(written)
}

/// Value parameters of a Java method or constructor. An explicit receiver
/// describes its enclosing instance and contributes no signature parameter.
pub(super) fn value_parameters(declaration: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    declaration
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .into_iter()
        .flat_map(|list| list.children())
        .filter(|p| {
            p.kind() == SyntaxKind::PARAM
                && !p
                    .children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::THIS_KW)
        })
}

pub(super) fn is_variable_arity(node: &SyntaxNode) -> bool {
    node.children_with_tokens()
        .any(|token| token.kind() == SyntaxKind::ELLIPSIS)
}

pub(super) fn has_throws(node: &SyntaxNode) -> bool {
    node.children().any(|c| c.kind() == SyntaxKind::THROWS_LIST)
}

pub(super) fn is_public(node: &SyntaxNode) -> bool {
    has_modifier(node, SyntaxKind::PUBLIC_KW)
}

pub(super) fn has_modifier(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|ml| ml.children_with_tokens().any(|t| t.kind() == kind))
}

/// Whether `method` is a main method a launcher can start (JLS 12.1.4): not
/// private, named `main`, returning `void`, taking nothing or one `String`
/// array of the platform `java.lang.String`. An unresolved parameter
/// type leaves the signature undecided.
fn launchable_main(method: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<bool> {
    let name = method
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| decl_name_from_name(&n))
        .or_else(|| {
            method
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(t.text()))
        });
    let named_main = name.is_some_and(|n| n == "main");
    let returns_void = method
        .children()
        .take_while(|c| c.kind() != SyntaxKind::NAME)
        .any(|c| c.kind() == SyntaxKind::PRIMITIVE_TYPE && source_text(&c) == "void")
        || method
            .children_with_tokens()
            .take_while(|e| e.kind() != SyntaxKind::NAME)
            .any(|e| e.kind() == SyntaxKind::VOID_KW);
    if !named_main || !returns_void || has_modifier(method, SyntaxKind::PRIVATE_KW) {
        return Some(false);
    }
    let params: Vec<SyntaxNode> = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .into_iter()
        .flat_map(|pl| pl.children())
        .filter(|c| c.kind() == SyntaxKind::PARAM)
        .collect();
    match params.as_slice() {
        [] => Some(true),
        [param] => {
            use vlie_item_tree::TypeRef;
            let node = param.children().find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
                )
            })?;
            let ty = vlie_item_tree::java_type_ref(&node);
            let ty = vlie_item_tree::java_trailing_dimensions(ty, param);
            let ty = vlie_item_tree::java_variable_arity(&ty, param).unwrap_or(ty);
            let element = ty.innermost_element();
            let TypeRef::Named {
                qualifier, name, ..
            } = element
            else {
                return Some(false);
            };
            if qualifier.is_empty() && cx.names_type_variable(&node, name.as_str()) {
                return Some(false);
            }
            let resolved = cx.resolve_type_ref_at(&node, element)?;
            let one_dimension = matches!(ty.unannotated(), TypeRef::Array { element, .. }
                if matches!(element.unannotated(), TypeRef::Named { .. }));
            Some(one_dimension && resolved.is(cx.db(), vlie_salsa::WellKnownType::JavaLangString))
        }
        _ => Some(false),
    }
}

/// J14025 — a compact source file whose implicitly declared class has no
/// main method a launcher can start (JLS 7.3, 12.1.4), reported at the
/// class's first member as javac reports it.
pub struct ImplicitClassMainCheck;

impl SemanticCheck for ImplicitClassMainCheck {
    fn name(&self) -> &'static str {
        "ImplicitClassMainCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::ImplicitClassWithoutMain]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ImplicitClassMainVisitor)
    }
}

struct ImplicitClassMainVisitor;

impl SemanticVisitor for ImplicitClassMainVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !super::is_implicit_class(node) {
            return;
        }
        let members = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .flat_map(|b| b.children())
            .chain(
                node.children()
                    .filter(|c| c.kind() == SyntaxKind::METHOD_DECL),
            );
        if members
            .filter(|m| m.kind() == SyntaxKind::METHOD_DECL)
            .any(|m| launchable_main(&m, cx) != Some(false))
        {
            return;
        }
        let at = node
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia())
            .map_or_else(|| node.text_range(), |t| t.text_range());
        out.push(Diagnostic::new(
            DiagnosticKind::ImplicitClassWithoutMain,
            at,
        ));
    }
}

pub(super) fn is_finalizer(name: &str, no_params: bool) -> bool {
    no_params && name == "finalize"
}

/// Class-kind errors take precedence over checking an illegal finalizer
/// or a synthesized accessor for an invalid component as an override.
pub fn valid_override_declaration(
    class: vlie_item_tree::ClassKind,
    synthesized: bool,
    method: &vlie_item_tree::FunctionItem,
) -> bool {
    match class {
        vlie_item_tree::ClassKind::Enum => {
            !is_finalizer(method.name.as_str(), method.params.is_empty())
        }
        vlie_item_tree::ClassKind::Record if synthesized => {
            !OBJECT_NO_ARG_METHODS.contains(&method.name.as_str())
        }
        _ => true,
    }
}
