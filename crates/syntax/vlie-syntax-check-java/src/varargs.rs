// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J09015 — PossibleHeapPollutionVarargs
//! J15018 — RedundantSafeVarargs
//!
//! javac's lint warnings about varargs heap pollution (JLS 9.6.4.7). Whether a
//! varargs element type is reifiable (JLS 4.7) is read from the tree: a type
//! variable in scope, or a class type with an argument other than `?`,
//! isn't; a primitive, a class type with no arguments or only `?` is.

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_ast_java::modifier_annotations;
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{AstNode, SyntaxNode, SyntaxToken};

fn ident_of(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// The simple names of a declaration's annotations, `java.lang.X` read as
/// `X`.
fn annotated(decl: &SyntaxNode, simple: &str) -> bool {
    modifier_annotations(decl).any(|a| {
        let names: Vec<String> = a
            .syntax()
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .filter_map(|n| ident_of(&n).map(|t| t.text().to_string()))
            .collect();
        names.join(".") == simple || names.join(".") == format!("java.lang.{simple}")
    })
}

/// A method's or constructor's varargs parameter, with its element type.
fn varargs_parameter(method: &SyntaxNode) -> Option<(SyntaxNode, SyntaxNode)> {
    let param = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::PARAM)
        .last()
        .filter(|p| {
            p.children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::ELLIPSIS)
        })?;
    let element = param.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    Some((param, element))
}

/// Whether `node` carries a `static` modifier in its `MODIFIER_LIST`.
fn has_static_modifier(node: &SyntaxNode) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|m| {
            m.children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::STATIC_KW)
        })
}

/// Collect type parameter names declared directly on `node`.
fn collect_type_params(node: &SyntaxNode, out: &mut Vec<String>) {
    for list in node
        .children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
    {
        for param in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        {
            if let Some(ident) = param
                .children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| ident_of(&n))
            {
                out.push(ident.text().to_string());
            }
        }
    }
}

/// The type variables in scope at a method: its own and its enclosing
/// non-static classes' (JLS 6.5.5.1, 8.1.3).
fn type_variables(method: &SyntaxNode) -> Vec<String> {
    let mut vars = Vec::new();
    collect_type_params(method, &mut vars);
    if has_static_modifier(method) {
        return vars;
    }
    for ancestor in method.ancestors().skip(1) {
        match ancestor.kind() {
            SyntaxKind::CLASS_DECL => {
                collect_type_params(&ancestor, &mut vars);
                let in_interface = ancestor.parent().and_then(|b| b.parent()).is_some_and(|o| {
                    matches!(
                        o.kind(),
                        SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
                    )
                });
                if has_static_modifier(&ancestor) || in_interface {
                    break;
                }
            }
            SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL => {
                collect_type_params(&ancestor, &mut vars);
                break;
            }
            SyntaxKind::METHOD_DECL => {
                collect_type_params(&ancestor, &mut vars);
                if has_static_modifier(&ancestor) {
                    break;
                }
            }
            SyntaxKind::CONSTRUCTOR_DECL => {
                collect_type_params(&ancestor, &mut vars);
            }
            SyntaxKind::INITIALIZER_BLOCK
                if ancestor
                    .children_with_tokens()
                    .any(|e| e.kind() == SyntaxKind::STATIC_KW) =>
            {
                break;
            }
            _ => {}
        }
    }
    vars
}

/// Whether a type is reifiable, as far as its spelling shows (JLS 4.7).
fn reifiable(ty: &SyntaxNode, variables: &[String]) -> bool {
    match ty.kind() {
        SyntaxKind::PRIMITIVE_TYPE => true,
        SyntaxKind::ARRAY_TYPE => ty
            .children()
            .next()
            .is_some_and(|e| reifiable(&e, variables)),
        SyntaxKind::CLASS_TYPE => {
            let names: Vec<SyntaxNode> = ty
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .collect();
            let is_variable = matches!(names.as_slice(), [only]
                if ident_of(only).is_some_and(|t| variables.iter().any(|v| v == t.text())));
            let arguments_unbounded = ty
                .children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
                .flat_map(|l| {
                    l.children()
                        .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
                        .collect::<Vec<_>>()
                })
                .all(|arg| {
                    let non_annotations: Vec<_> = arg
                        .children()
                        .filter(|c| c.kind() != SyntaxKind::ANNOTATION)
                        .collect();
                    matches!(
                        non_annotations.as_slice(),
                        [only] if only.kind() == SyntaxKind::WILDCARD_TYPE
                            && only.children().next().is_none()
                    )
                });
            !is_variable && arguments_unbounded
        }
        _ => true,
    }
}

fn param_name(param: &SyntaxNode) -> Option<SyntaxToken> {
    param
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| ident_of(&n))
}

macro_rules! check_impl {
    ($check:ident, $kind:ident, $name:literal, [$($scope:ident),*], $body:ident) => {
        impl SyntaxCheck for $check {
            fn codes(&self) -> &'static [DiagnosticKind] {
                &[DiagnosticKind::$kind]
            }

            fn name(&self) -> &'static str {
                $name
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
                if !matches!(node.kind(), $(SyntaxKind::$scope)|*) {
                    return;
                }
                vlie_runtime::counters::record_check(DiagnosticKind::$kind);
                $body(node, out);
            }
        }
    };
}

/// A varargs method without `@SafeVarargs` whose element type isn't
/// reifiable, so each call may pollute the heap, which javac reports at the
/// parameter in its `unchecked` category, off by default.
pub(super) struct PossibleHeapPollutionVarargs;

fn heap_pollution(method: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if annotated(method, "SafeVarargs") {
        return;
    }
    // javac's `Check.checkVarargsMethodDecl` reports at the first formal
    // parameter, the varargs one only when it is alone; a receiver
    // parameter is no formal parameter.
    let first_param = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .and_then(|list| {
            list.children().find(|p| {
                p.kind() == SyntaxKind::PARAM
                    && !p
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::THIS_KW)
            })
        });
    if let Some((_, element)) = varargs_parameter(method)
        && !reifiable(&element, &type_variables(method))
        && let Some(name) = first_param.as_ref().and_then(param_name)
    {
        out.push(Diagnostic::new(
            DiagnosticKind::PossibleHeapPollutionVarargs,
            name.text_range(),
        ));
    }
}

check_impl!(
    PossibleHeapPollutionVarargs,
    PossibleHeapPollutionVarargs,
    "JPossibleHeapPollutionVarargs",
    [METHOD_DECL, CONSTRUCTOR_DECL],
    heap_pollution
);

/// `@SafeVarargs` on a method whose varargs element type is reifiable, where
/// it asserts nothing, which javac reports at the method's name in its
/// `varargs` category, off by default.
pub(super) struct RedundantSafeVarargs;

fn redundant_safe_varargs(method: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if !annotated(method, "SafeVarargs") {
        return;
    }
    if let Some((_, element)) = varargs_parameter(method)
        && reifiable(&element, &type_variables(method))
        && let Some(name) = method
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| ident_of(&n))
    {
        out.push(Diagnostic::new(
            DiagnosticKind::RedundantSafeVarargs,
            name.text_range(),
        ));
    }
}

check_impl!(
    RedundantSafeVarargs,
    RedundantSafeVarargs,
    "JRedundantSafeVarargs",
    [METHOD_DECL, CONSTRUCTOR_DECL],
    redundant_safe_varargs
);

/// `@SafeVarargs` where JLS 9.6.4.7 forbids it: on a method or constructor
/// with no varargs parameter, on a varargs method that is neither `static`,
/// `final` nor `private`, and so can be overridden, and on a record
/// component, whose accessor takes no varargs. A `private` method below Java
/// 9 is J27014's.
pub(super) struct SafeVarargsOnInvalidMethod;

fn invalid_safe_varargs(decl: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if decl.kind() == SyntaxKind::RECORD_COMPONENT {
        let on_component = decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
            .find(|a| {
                let names: Vec<String> = a
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                    .filter_map(|n| ident_of(&n).map(|t| t.text().to_string()))
                    .collect();
                let name = names.join(".");
                name == "SafeVarargs" || name == "java.lang.SafeVarargs"
            });
        if let Some(annotation) = on_component {
            out.push(Diagnostic::new(
                DiagnosticKind::SafeVarargsOnRecordComponent,
                annotation.text_range(),
            ));
        }
        return;
    }
    if !annotated(decl, "SafeVarargs") {
        return;
    }
    let Some(name) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| ident_of(&n))
    else {
        return;
    };
    let constructor = decl.kind() == SyntaxKind::CONSTRUCTOR_DECL;
    let kind = if varargs_parameter(decl).is_none() {
        DiagnosticKind::SafeVarargsOnNonVarargs
    } else if constructor {
        return;
    } else {
        let modifier = |kind: SyntaxKind| {
            decl.children()
                .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .is_some_and(|m| m.children_with_tokens().any(|e| e.kind() == kind))
        };
        if modifier(SyntaxKind::STATIC_KW)
            || modifier(SyntaxKind::FINAL_KW)
            || modifier(SyntaxKind::PRIVATE_KW)
        {
            return;
        }
        DiagnosticKind::SafeVarargsOnOverridableMethod
    };
    out.push(Diagnostic::new(kind, name.text_range()));
}

impl SyntaxCheck for SafeVarargsOnInvalidMethod {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::SafeVarargsOnNonVarargs,
            DiagnosticKind::SafeVarargsOnOverridableMethod,
            DiagnosticKind::SafeVarargsOnRecordComponent,
        ]
    }

    fn name(&self) -> &'static str {
        "JSafeVarargsOnInvalidMethod"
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
        if !matches!(
            node.kind(),
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::RECORD_COMPONENT
        ) {
            return;
        }
        for code in self.codes() {
            vlie_runtime::counters::record_check(*code);
        }
        invalid_safe_varargs(node, out);
    }
}
