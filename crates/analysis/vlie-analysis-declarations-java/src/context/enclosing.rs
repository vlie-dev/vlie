// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `this` assignment, local-class instantiation across static boundaries, and
//! inner-superclass enclosing-instance semantic checks (JLS 8.8.7.1, 15.8.3,
//! 15.9.2).

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::{
    java_declared_or_anonymous_class, java_inner_member_outer, resolve_class_including_local,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::{
    TYPE_DECL_KINDS, has_static_modifier, is_implicitly_static_type, is_interface_like,
    is_qualified_creation, is_static_scope, member_type, static_type_diagnostic,
};

fn body_of(type_decl: &SyntaxNode) -> Option<SyntaxNode> {
    type_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
}

fn class_type_simple_name(class_type: &SyntaxNode) -> Option<String> {
    if let vlie_item_tree::TypeRef::Named { name, .. } =
        vlie_item_tree::java_type_ref(class_type).unannotated()
    {
        let s = name.as_str().to_owned();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

fn creation_range(new_expr: &SyntaxNode) -> rowan::TextRange {
    let end = new_expr
        .children()
        .find(|c| c.kind() == SyntaxKind::ARG_LIST)
        .or_else(|| {
            new_expr
                .children()
                .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        })
        .map_or(new_expr.text_range().end(), |n| n.text_range().end());
    rowan::TextRange::new(new_expr.text_range().start(), end)
}

fn strip_parens(expr: SyntaxNode) -> SyntaxNode {
    let mut expr = expr;
    while expr.kind() == SyntaxKind::PAREN_EXPR {
        let Some(inner) = expr.children().next() else {
            break;
        };
        expr = inner;
    }
    expr
}

/// J07009 — `this`, plain or qualified, as the variable an assignment, a
/// compound assignment or an increment or decrement writes (JLS 15.8.3:
/// `this` is a value, not a variable).
pub struct AssignmentToThisCheck;

impl SemanticCheck for AssignmentToThisCheck {
    fn name(&self) -> &'static str {
        "AssignmentToThisCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::AssignmentToThis]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(AssignmentToThisVisitor)
    }
}

struct AssignmentToThisVisitor;

impl SemanticVisitor for AssignmentToThisVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::ASSIGN_EXPR,
            SyntaxKind::POSTFIX_EXPR,
            SyntaxKind::UNARY_EXPR,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::UNARY_EXPR
            && !node
                .children_with_tokens()
                .any(|t| matches!(t.kind(), SyntaxKind::PLUS_PLUS | SyntaxKind::MINUS_MINUS))
        {
            return;
        }
        let Some(target) = node.children().next().map(strip_parens) else {
            return;
        };
        if target.kind() == SyntaxKind::THIS_EXPR {
            out.push(Diagnostic::new(
                DiagnosticKind::AssignmentToThis,
                target.text_range(),
            ));
        }
    }
}

/// J07014 — `new L()` of a local class `L` from a static context nested in
/// `L`'s own scope: a static method or initializer of `L` or of a class
/// declared in it, or a static class between.
pub struct LocalClassStaticInstantiationCheck;

impl SemanticCheck for LocalClassStaticInstantiationCheck {
    fn name(&self) -> &'static str {
        "LocalClassStaticInstantiationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::LocalClassFromStaticContext]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(LocalClassStaticInstantiationVisitor)
    }
}

struct LocalClassStaticInstantiationVisitor;

impl SemanticVisitor for LocalClassStaticInstantiationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(type_node) = node.children().next() else {
            return;
        };
        if type_node.kind() != SyntaxKind::CLASS_TYPE
            || type_node
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .count()
                != 1
        {
            return;
        }
        let Some(name) = class_type_simple_name(&type_node) else {
            return;
        };
        if cx.names_type_variable(&type_node, &name) {
            return;
        }
        let mut crossed_static = false;
        let mut child = node.clone();
        for scope in node.ancestors().skip(1) {
            let in_body = matches!(child.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY);
            if TYPE_DECL_KINDS.contains(&scope.kind()) {
                if in_body && scope_provides_member_type(cx, &scope, &name) {
                    return;
                }
                if is_implicitly_static_type(&scope)
                    || has_static_modifier(&scope)
                    || scope
                        .parent()
                        .and_then(|b| b.parent())
                        .is_some_and(|p| is_interface_like(&p))
                {
                    crossed_static = true;
                }
            } else if in_body
                && matches!(
                    scope.kind(),
                    SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
                )
                && scope_provides_member_type(cx, &scope, &name)
            {
                return;
            } else if matches!(
                scope.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
            ) {
                if has_static_modifier(&scope) {
                    crossed_static = true;
                }
            } else if matches!(scope.kind(), SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE)
                && let Some(local) = cx.block_type_through(&scope, &name, &child)
            {
                if local == SyntaxKind::CLASS_DECL && crossed_static {
                    let at = node
                        .children_with_tokens()
                        .find(|t| t.kind() == SyntaxKind::NEW_KW)
                        .map_or_else(|| node.text_range(), |t| t.text_range());
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::LocalClassFromStaticContext,
                        at,
                        [SmolStr::new(&name)],
                    ));
                }
                return;
            }
            child = scope;
        }
    }
}

/// Whether `scope` declares or inherits an accessible member type named `name`
/// (JLS 6.5.5.1, 8.5), shadowing any enclosing local class of the same name.
fn scope_provides_member_type(cx: &SemanticContext<'_>, scope: &SyntaxNode, name: &str) -> bool {
    member_type(scope, name).is_some()
        || java_declared_or_anonymous_class(cx, scope).is_some_and(|tid| {
            let db = cx.db();
            let view = cx.view();
            vlie_name_resolution::resolve_nested_type_in(db, view, tid, name)
                .type_id()
                .is_some()
                || !vlie_name_resolution::inherited_nested_types_in(db, view, tid, name).is_empty()
        })
}

fn enclosing_instance_sites(class_decl: &SyntaxNode) -> Vec<rowan::TextRange> {
    let ctors: Vec<SyntaxNode> = body_of(class_decl)
        .into_iter()
        .flat_map(|b| b.children())
        .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
        .collect();
    if ctors.is_empty() {
        return class_decl
            .children_with_tokens()
            .find(|t| t.kind() == SyntaxKind::CLASS_KW)
            .map(|t| t.text_range())
            .into_iter()
            .collect();
    }
    let mut sites = Vec::new();
    for ctor in ctors {
        let Some(block) = ctor.children().find(|c| c.kind() == SyntaxKind::BLOCK) else {
            continue;
        };
        let invocation = block
            .children()
            .filter(|s| s.kind() == SyntaxKind::EXPR_STMT)
            .filter_map(|s| s.children().find(|c| c.kind() == SyntaxKind::CALL_EXPR))
            .find_map(|call| constructor_invocation_shape(&call));
        match invocation {
            Some((keyword, qualified)) => {
                if keyword.kind() == SyntaxKind::SUPER_KW && !qualified {
                    sites.push(keyword.text_range());
                }
            }
            None => sites.extend(
                block
                    .children_with_tokens()
                    .find(|t| t.kind() == SyntaxKind::L_BRACE)
                    .map(|t| t.text_range()),
            ),
        }
    }
    sites
}

fn constructor_invocation_shape(
    call: &SyntaxNode,
) -> Option<(vlie_parse_queries::SyntaxToken, bool)> {
    let mut before = false;
    for element in call.children_with_tokens() {
        match element.kind() {
            SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW => {
                return element.into_token().map(|t| (t, before));
            }
            SyntaxKind::THIS_EXPR | SyntaxKind::SUPER_EXPR if !before => {
                let expr = element.into_node()?;
                let qualified = expr.children().next().is_some()
                    || expr
                        .children_with_tokens()
                        .any(|t| t.kind() == SyntaxKind::DOT);
                let keyword = expr
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| matches!(t.kind(), SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW))?;
                return Some((keyword, qualified));
            }
            SyntaxKind::ARG_LIST => return None,
            kind if kind.is_trivia() => {}
            _ => before = true,
        }
    }
    None
}

enum EnclosingInstance {
    Available,
    AcrossStaticClass,
    AcrossStaticCode,
    Missing,
    Unknown,
}

fn find_enclosing_instance<'db>(
    cx: &SemanticContext<'db>,
    start: &SyntaxNode,
    outer: TypeId<'db>,
    start_static: bool,
) -> EnclosingInstance {
    let mut across_class = start_static;
    let mut across_code = false;
    let mut child = start.clone();
    for scope in start.ancestors().skip(1) {
        let is_type = TYPE_DECL_KINDS.contains(&scope.kind());
        let is_anonymous_body = matches!(
            scope.kind(),
            SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
        ) && child.kind() == SyntaxKind::CLASS_BODY;
        child = scope.clone();
        if is_type || is_anonymous_body {
            let Some(tid) = java_declared_or_anonymous_class(cx, &scope) else {
                return EnclosingInstance::Unknown;
            };
            let Some(is_outer) = inherits_from(cx, tid, outer) else {
                return EnclosingInstance::Unknown;
            };
            if is_outer {
                return match (across_class, across_code) {
                    (_, true) => EnclosingInstance::AcrossStaticCode,
                    (true, false) => EnclosingInstance::AcrossStaticClass,
                    (false, false) => EnclosingInstance::Available,
                };
            }
            if is_type && is_static_scope(&scope) {
                across_class = true;
            }
        } else if matches!(
            scope.kind(),
            SyntaxKind::METHOD_DECL | SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
        ) && is_static_scope(&scope)
        {
            across_code = true;
        }
    }
    EnclosingInstance::Missing
}

fn inherits_from<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
    target: TypeId<'db>,
) -> Option<bool> {
    let db = cx.db();
    let mut current = tid;
    let mut seen = FxHashSet::default();
    while seen.insert(current) && seen.len() <= crate::semantic::common::MAX_SUPERTYPE_NODES {
        if current == target {
            return Some(true);
        }
        let edges = vlie_name_resolution::direct_supertypes_in(db, cx.view(), current);
        match edges.superclass {
            Some(next) => current = next,
            None => return edges.complete.then_some(false),
        }
    }
    None
}

/// J07002, J07015 and J07001 for a class whose superclass is an inner class
/// or an unqualified creation of an inner class (JLS 8.8.7.1, 15.9.2).
pub struct SuperclassEnclosingInstanceCheck;

impl SemanticCheck for SuperclassEnclosingInstanceCheck {
    fn name(&self) -> &'static str {
        "SuperclassEnclosingInstanceCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::EnclosingInstanceRequired,
            DiagnosticKind::NoEnclosingInstanceInScope,
            DiagnosticKind::NonStaticReferenceFromStaticContext,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SuperclassEnclosingInstanceVisitor)
    }
}

struct SuperclassEnclosingInstanceVisitor;

impl SemanticVisitor for SuperclassEnclosingInstanceVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::NEW_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let (type_node, sites, start_static) = if node.kind() == SyntaxKind::CLASS_DECL {
            let Some(type_node) = node
                .children()
                .find(|c| c.kind() == SyntaxKind::SUPER_CLASS)
                .and_then(|s| s.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE))
            else {
                return;
            };
            let start_static = has_static_modifier(node)
                || node
                    .parent()
                    .and_then(|b| b.parent())
                    .is_some_and(|p| is_interface_like(&p));
            (type_node, enclosing_instance_sites(node), start_static)
        } else {
            let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            else {
                return;
            };
            if is_qualified_creation(node) {
                return;
            }
            let site = if node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
                node.children_with_tokens()
                    .find(|t| t.kind() == SyntaxKind::NEW_KW)
                    .map_or_else(|| creation_range(node), |t| t.text_range())
            } else {
                creation_range(node)
            };
            (type_node, vec![site], false)
        };
        if sites.is_empty() {
            return;
        }
        let type_ref = vlie_item_tree::java_type_ref(&type_node);
        let Some(sid) = resolve_class_including_local(cx, &type_node, &type_ref) else {
            return;
        };
        let Some(outer) = java_inner_member_outer(cx, sid) else {
            return;
        };
        let found = find_enclosing_instance(cx, node, outer, start_static);
        let name = vlie_parse_queries::positioning::type_text(&type_node);
        let name = name.split('<').next().unwrap_or(&name).trim().to_owned();
        let (kind, arg) = match found {
            EnclosingInstance::Missing => (DiagnosticKind::EnclosingInstanceRequired, name),
            EnclosingInstance::AcrossStaticCode | EnclosingInstance::AcrossStaticClass
                if node.kind() == SyntaxKind::NEW_EXPR =>
            {
                if static_type_diagnostic(&type_node, cx).is_some() {
                    return;
                }
                (DiagnosticKind::EnclosingInstanceRequired, name)
            }
            EnclosingInstance::AcrossStaticClass if node.kind() == SyntaxKind::CLASS_DECL => {
                let outer_name = outer
                    .fqn(cx.db())
                    .class_path
                    .last()
                    .map(|s| s.as_str().to_owned())
                    .unwrap_or_default();
                (DiagnosticKind::NoEnclosingInstanceInScope, outer_name)
            }
            EnclosingInstance::AcrossStaticCode if node.kind() == SyntaxKind::CLASS_DECL => (
                DiagnosticKind::NonStaticReferenceFromStaticContext,
                "this".to_owned(),
            ),
            _ => return,
        };
        for site in sites {
            out.push(Diagnostic::with_args(kind, site, [SmolStr::new(&arg)]));
        }
    }
}
