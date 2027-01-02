// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generics & type-argument semantic checks (theme `EJ09`).
//!
//! These run over the resolved model: unlike the syntax analysis they may resolve
//! a type reference to its declaration and compare the supplied type-argument
//! count against the declaration's type-parameter count. Ranges come from the
//! CST (`cx.cst_root()`) since the diet item tree does not carry them.

mod selection;

pub use selection::{GenericThrowableCheck, NestedTypeSelectionCheck, TypeArgBoundsCheck};

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::{AstNode, SyntaxNode, ast::java::ClassType};
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::{
    ident_text, resolve_class_including_local, resolved_java_class_type, significant_text,
};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J09004 / J09005 — a parameterized type reference whose type-argument count
/// does not match the declaration's type-parameter count.
pub struct GenericsArityCheck;

impl SemanticCheck for GenericsArityCheck {
    fn name(&self) -> &'static str {
        "GenericsArityCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::TypeDoesNotTakeParameters,
            DiagnosticKind::WrongNumberOfTypeArguments,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(GenericsArityVisitor)
    }
}

struct GenericsArityVisitor;

impl SemanticVisitor for GenericsArityVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let supplied = count_type_args(node);
        if supplied == 0 {
            return;
        }
        let type_ref = vlie_item_tree::java_type_ref(node);
        let TypeRef::Named { name, .. } = type_ref.unannotated() else {
            return;
        };
        let Some(tid) = resolve_class_including_local(cx, node, &type_ref) else {
            return;
        };
        let declared = vlie_hir_queries::class_type_params(cx.db(), cx.view(), tid).len();
        if supplied == declared {
            return;
        }
        let (kind, args): (DiagnosticKind, Vec<SmolStr>) = if declared == 0 {
            (
                DiagnosticKind::TypeDoesNotTakeParameters,
                vec![SmolStr::new(name.as_str())],
            )
        } else {
            (
                DiagnosticKind::WrongNumberOfTypeArguments,
                vec![
                    SmolStr::new(name.as_str()),
                    SmolStr::new(declared.to_string()),
                ],
            )
        };
        out.push(Diagnostic::with_args(kind, node.text_range(), args));
    }
}

/// J09009 — a type parameter whose **first** bound is itself a type variable,
/// followed by additional bounds (`<T extends V & Comparable<T>>`, JLS 4.4).
pub struct MalformedBoundsCheck;

impl SemanticCheck for MalformedBoundsCheck {
    fn name(&self) -> &'static str {
        "MalformedBoundsCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::MalformedTypeParameterBounds]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(MalformedBoundsVisitor)
    }
}

struct MalformedBoundsVisitor;

impl SemanticVisitor for MalformedBoundsVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::TYPE_PARAM_LIST]
    }

    fn visit(&mut self, list: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        for tp in list
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        {
            let Some(bound) = tp.children().find(|c| c.kind() == SyntaxKind::TYPE_BOUND) else {
                continue;
            };
            let bounds: Vec<_> = bound
                .children()
                .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                .collect();
            if bounds.len() < 2 {
                continue;
            }
            let Some(first_name) = class_type_simple_name(&bounds[0]) else {
                continue;
            };
            if cx.names_type_variable(&bounds[0], &first_name) {
                let last = bounds
                    .last()
                    .map_or(bounds[0].text_range(), |b| b.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::MalformedTypeParameterBounds,
                    rowan::TextRange::new(bounds[0].text_range().start(), last.end()),
                    [SmolStr::new(&first_name)],
                ));
            }
        }
    }
}

/// J09006 — array creation whose element type is generic (`new Box<String>[5]`)
/// or a type variable (`new E[3]`, JLS 4.7, 15.10.1).
pub struct GenericArrayCreationCheck;

impl SemanticCheck for GenericArrayCreationCheck {
    fn name(&self) -> &'static str {
        "GenericArrayCreationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::GenericArrayCreation]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(GenericArrayCreationVisitor)
    }
}

struct GenericArrayCreationVisitor;

impl SemanticVisitor for GenericArrayCreationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_ARRAY_EXPR]
    }

    fn visit(&mut self, new_arr: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(elem) = new_arr
            .children()
            .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        else {
            return;
        };
        let is_diamond = elem
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST && c.children().next().is_none());
        let is_type_var =
            class_type_simple_name(&elem).is_some_and(|n| cx.names_type_variable(&elem, &n));
        let reference = vlie_item_tree::java_type_ref(&elem);
        let is_generic = is_diamond || is_type_var || non_reifiable_class(cx, &elem, &reference);
        if is_generic {
            out.push(Diagnostic::new(
                DiagnosticKind::GenericArrayCreation,
                new_arr.text_range(),
            ));
        }
    }
}

/// Constructor type-argument and anonymous-interface creation form checks
/// (J09018, J09019, J10001, J11010).
pub struct CreationFormCheck;

impl SemanticCheck for CreationFormCheck {
    fn name(&self) -> &'static str {
        "CreationFormCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::CannotCreateArrayWithTypeArguments,
            DiagnosticKind::AnonymousInterfaceWithTypeArguments,
            DiagnosticKind::AnonymousInterfaceWithArguments,
            DiagnosticKind::DiamondInferenceFailure,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CreationFormVisitor)
    }
}

struct CreationFormVisitor;

impl SemanticVisitor for CreationFormVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR, SyntaxKind::NEW_ARRAY_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let type_args = node
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST);
        if node.kind() == SyntaxKind::NEW_ARRAY_EXPR {
            if let Some(type_args) = type_args {
                out.push(Diagnostic::new(
                    DiagnosticKind::CannotCreateArrayWithTypeArguments,
                    type_args.text_range(),
                ));
            }
            return;
        }
        let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE) else {
            return;
        };
        let diamond = count_type_args(&type_node) == 0
            && type_node
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST);
        if type_args.is_some() && diamond {
            out.push(Diagnostic::new(
                DiagnosticKind::DiamondInferenceFailure,
                type_node.text_range(),
            ));
            return;
        }
        if !node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
            return;
        }
        let first_arg = node
            .children()
            .find(|c| c.kind() == SyntaxKind::ARG_LIST)
            .and_then(|args| args.children().next());
        if type_args.is_none() && first_arg.is_none() {
            return;
        }
        let Some(at) = vlie_analysis_semantic_context::semantic::anonymous_class_position(node)
        else {
            return;
        };
        let Some(anonymous) = vlie_analysis_semantic_context::semantic::anonymous_class_at(cx, at)
        else {
            return;
        };
        let db = cx.db();
        if !vlie_inference_bodies::direct_supertypes(db, cx.view(), anonymous.class)
            .into_iter()
            .any(|s| cx.type_decl(s).kind(db).is_interface_like())
        {
            return;
        }
        if let Some(type_args) = type_args {
            out.push(Diagnostic::new(
                DiagnosticKind::AnonymousInterfaceWithTypeArguments,
                type_args.text_range(),
            ));
        }
        if let Some(first_arg) = first_arg {
            out.push(Diagnostic::new(
                DiagnosticKind::AnonymousInterfaceWithArguments,
                first_arg.text_range(),
            ));
        }
    }
}

/// J09001 — a member selected from a type variable (`T.class`, `T.field`,
/// `T.method()`, `T.Member`) that no bound of the variable has.
pub struct SelectFromTypeVarCheck;

impl SemanticCheck for SelectFromTypeVarCheck {
    fn name(&self) -> &'static str {
        "SelectFromTypeVarCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::CannotSelectFromTypeVariable]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SelectFromTypeVarVisitor)
    }
}

struct SelectFromTypeVarVisitor;

impl SemanticVisitor for SelectFromTypeVarVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::FIELD_ACCESS_EXPR,
            SyntaxKind::CLASS_LITERAL_EXPR,
            SyntaxKind::CLASS_TYPE,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::CLASS_TYPE {
            let segments: Vec<SyntaxNode> = node
                .children()
                .filter(|c| c.kind() == SyntaxKind::NAME_REF)
                .collect();
            if let [first, selected, ..] = segments.as_slice()
                && let Some(name) = ident_text(first)
                && in_own_supertype_clause(node, &name)
            {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::CannotSelectFromTypeVariable,
                    rowan::TextRange::new(first.text_range().start(), selected.text_range().end()),
                    [SmolStr::new(&name)],
                ));
            }
            return;
        }
        let Some(qualifier) = node.children().next() else {
            return;
        };
        if qualifier.kind() != SyntaxKind::NAME_EXPR {
            return;
        }
        let Some(name) = qualifier
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::IDENT)
            .map(|t| t.text().to_owned())
        else {
            return;
        };
        if cx.names_type_variable(node, &name) && !selects_bound_member(node, &name, cx) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::CannotSelectFromTypeVariable,
                node.text_range(),
                [SmolStr::new(&name)],
            ));
        }
    }
}

fn selects_bound_member(node: &SyntaxNode, var: &str, cx: &SemanticContext<'_>) -> bool {
    if node.kind() != SyntaxKind::FIELD_ACCESS_EXPR {
        return false;
    }
    let Some(member) = node
        .children_with_tokens()
        .skip_while(|e| e.kind() != SyntaxKind::DOT)
        .skip(1)
        .find_map(|e| match e {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                Some(t.text().to_owned())
            }
            rowan::NodeOrToken::Node(n) => ident_text(&n),
            rowan::NodeOrToken::Token(_) => None,
        })
    else {
        return false;
    };
    let invoked = node.parent().is_some_and(|parent| {
        parent.kind() == SyntaxKind::CALL_EXPR && parent.children().next().as_ref() == Some(node)
    });
    let member_use = if invoked {
        vlie_name_resolution::MemberUse::Invocation
    } else {
        vlie_name_resolution::MemberUse::Access
    };
    let import_map = cx.import_map();
    let crate::semantic::TypeNameAt::TypeVar(type_var) =
        crate::semantic::type_name_at(cx.db(), &import_map, node, var)
    else {
        return false;
    };
    vlie_name_resolution::type_var_offers_member(
        cx.db(),
        &import_map,
        &type_var.class_path,
        &type_var.method_params,
        &type_var.bounds,
        &member,
        member_use,
    )
}

/// Primitive type-argument (`List<int>`, J08030) and parameterized
/// type-variable (`T<Integer>`, J08031) checks.
pub struct TypeFormCheck;

impl SemanticCheck for TypeFormCheck {
    fn name(&self) -> &'static str {
        "TypeFormCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PrimitiveTypeArgument,
            DiagnosticKind::TypeVariableWithTypeArguments,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(TypeFormVisitor)
    }
}

struct TypeFormVisitor;

impl SemanticVisitor for TypeFormVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PRIMITIVE_TYPE, SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::PRIMITIVE_TYPE {
            let argument = node.parent().is_some_and(|p| {
                matches!(
                    p.kind(),
                    SyntaxKind::TYPE_ARG | SyntaxKind::TYPE_ARG_LIST | SyntaxKind::WILDCARD_TYPE
                )
            });
            if argument {
                let range = node
                    .parent()
                    .filter(|p| p.kind() == SyntaxKind::WILDCARD_TYPE)
                    .map_or_else(|| node.text_range(), |wildcard| wildcard.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::PrimitiveTypeArgument,
                    range,
                    [SmolStr::new(significant_text(node))],
                ));
            }
            return;
        }
        let segments: Vec<SyntaxNode> = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .collect();
        let Some(first) = segments.first() else {
            return;
        };
        let Some(name) = ident_text(first) else {
            return;
        };
        if segments.len() == 1 && count_type_args(node) > 0 && cx.names_type_variable(node, &name) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::TypeVariableWithTypeArguments,
                node.text_range(),
                [SmolStr::new(&name)],
            ));
        }
    }
}

/// Whether `node` lies in the `extends` or `implements` clause of the class
/// or interface that declares the type variable `var`.
pub(crate) fn in_own_supertype_clause(node: &SyntaxNode, var: &str) -> bool {
    node.ancestors()
        .find(|a| {
            matches!(
                a.kind(),
                SyntaxKind::SUPER_CLASS | SyntaxKind::EXTENDS_LIST | SyntaxKind::IMPLEMENTS_LIST
            )
        })
        .and_then(|clause| clause.parent())
        .is_some_and(|decl| {
            decl.kind() != SyntaxKind::TYPE_PARAM
                && decl
                    .children()
                    .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
                    .is_some_and(|list| {
                        list.children()
                            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
                            .filter_map(|tp| type_param_name(&tp))
                            .any(|name| name == var)
                    })
        })
}

fn type_param_name(tp: &SyntaxNode) -> Option<String> {
    tp.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|name| ident_text(&name))
}

fn class_type_simple_name(class_type: &SyntaxNode) -> Option<String> {
    match vlie_item_tree::java_type_ref(class_type).unannotated() {
        TypeRef::Named {
            qualifier, name, ..
        } if qualifier.is_empty() && !name.as_str().is_empty() => Some(name.as_str().to_owned()),
        _ => None,
    }
}

fn non_reifiable_class(cx: &SemanticContext<'_>, node: &SyntaxNode, reference: &TypeRef) -> bool {
    let Some((_, ty)) = resolved_java_class_type(cx, node, reference) else {
        return cx.lexical_type_declaration(node, reference).is_some()
            && matches!(reference.unannotated(), TypeRef::Named { type_args, .. }
                if type_args.iter().any(|arg| !matches!(arg.unannotated(), TypeRef::Wildcard { bound: None })));
    };
    if ty.is_reifiable(cx.db()) {
        return false;
    }
    let mut invalid = Vec::new();
    selection::nested_type_selection_errors(node, cx, reference.clone(), &mut invalid);
    invalid.is_empty()
}

pub(super) fn count_type_args(class_type: &SyntaxNode) -> usize {
    let Some(list) =
        ClassType::cast(class_type.clone()).and_then(|ty| ty.referenced_type_arguments())
    else {
        return 0;
    };
    list.syntax()
        .children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_ARG
                    | SyntaxKind::CLASS_TYPE
                    | SyntaxKind::PRIMITIVE_TYPE
                    | SyntaxKind::ARRAY_TYPE
                    | SyntaxKind::WILDCARD_TYPE
                    | SyntaxKind::VAR_TYPE
            )
        })
        .count()
}
