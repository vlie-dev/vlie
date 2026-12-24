// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Redundant-declaration warnings (theme `EK29`) that kotlinc reports only
//! under `-Wextra`: a `: Unit` return type that a function has anyway, and a
//! setter parameter type that the property already fixes.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::{ExpandedType, Name, expand_kotlin_type};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, enclosing_class_path};

/// K29005 — a named function whose written return type is `kotlin.Unit`, once
/// typealiases are expanded, and whose body is not an expression.
///
/// An expression body (`fun f(): Unit = g()`) states the type of the
/// expression, and a type that carries an annotation is not just `Unit`, so
/// neither is reported. A bodiless declaration (an interface or abstract
/// member) is, as kotlinc reports it. A return type that doesn't resolve is
/// never guessed at.
pub struct KotlinRedundantReturnUnitTypeCheck;

impl SemanticCheck for KotlinRedundantReturnUnitTypeCheck {
    fn name(&self) -> &'static str {
        "KotlinRedundantReturnUnitTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KRedundantReturnUnitType]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RedundantReturnUnitVisitor)
    }
}

struct RedundantReturnUnitVisitor;

impl SemanticVisitor for RedundantReturnUnitVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::KRedundantReturnUnitType;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_common::counters::record_check(kind);
        // An anonymous function is not a named one.
        if !node.children().any(|c| c.kind() == SyntaxKind::KT_NAME) {
            return;
        }
        if node
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::EQ)
        {
            return;
        }
        let mut after_params = false;
        let mut ret = None;
        let mut annotated = false;
        for child in node.children() {
            if child.kind() == SyntaxKind::KT_PARAM_LIST {
                after_params = true;
            } else if after_params && child.kind() == SyntaxKind::KT_ANNOTATION {
                // An annotation on a plain type is a sibling written before it.
                annotated = true;
            } else if after_params && is_type_node(child.kind()) {
                ret = Some(child);
                break;
            }
        }
        let Some(ret) = ret else {
            return;
        };
        if annotated
            || ret
                .descendants()
                .any(|d| d.kind() == SyntaxKind::KT_ANNOTATION)
        {
            return;
        }
        let path: Vec<Name> = enclosing_class_path(cx.db(), cx.file().file_id(cx.db()), &ret)
            .iter()
            .map(|n| Name::new(n.as_str()))
            .collect();
        let type_ref = vlie_def::kotlin_type_ref(&ret);
        // A type parameter of the function itself shadows every type name.
        if let vlie_def::TypeRef::Named {
            qualifier, name, ..
        } = &type_ref
            && qualifier.is_empty()
            && declares_type_parameter(node, name.as_str())
        {
            return;
        }
        if expand_kotlin_type(cx.db(), cx.file().file_id(cx.db()), &path, &type_ref)
            == ExpandedType::Unit
        {
            out.push(Diagnostic::new(kind, ret.text_range()));
        }
    }
}

/// Whether the function `fun_decl` declares a type parameter named `name`.
fn declares_type_parameter(fun_decl: &SyntaxNode, name: &str) -> bool {
    fun_decl
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM)
        .any(|param| {
            param
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .chain(
                    param
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::KT_NAME)
                        .flat_map(|n| n.children_with_tokens().filter_map(|c| c.into_token())),
                )
                .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == name)
        })
}

/// Whether `kind` is a Kotlin type node.
fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE
            | SyntaxKind::KT_NULLABLE_TYPE
            | SyntaxKind::KT_FUNCTION_TYPE
            | SyntaxKind::KT_PAREN_TYPE
            | SyntaxKind::KT_DEFINITELY_NON_NULL_TYPE
    )
}

/// K29006 — a setter parameter that writes a type. The parameter's type is
/// the property's, so a written one restates it (and a different one is an
/// error of its own).
pub struct KotlinRedundantSetterParameterTypeCheck;

impl SemanticCheck for KotlinRedundantSetterParameterTypeCheck {
    fn name(&self) -> &'static str {
        "KotlinRedundantSetterParameterTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KRedundantSetterParameterType]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RedundantSetterParameterVisitor)
    }
}

struct RedundantSetterParameterVisitor;

impl SemanticVisitor for RedundantSetterParameterVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_SETTER]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let kind = DiagnosticKind::KRedundantSetterParameterType;
        if !cx.check_enabled(kind) {
            return;
        }
        vlie_common::counters::record_check(kind);
        let Some(param) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
            .and_then(|list| list.children().find(|c| c.kind() == SyntaxKind::KT_PARAM))
        else {
            return;
        };
        let Some(ty) = param.children().find(|c| is_type_node(c.kind())) else {
            return;
        };
        let name = param
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME)
            .map_or_else(SmolStr::default, |n| {
                SmolStr::new(n.text().to_string().trim())
            });
        out.push(Diagnostic::with_args(kind, ty.text_range(), [name]));
    }
}
