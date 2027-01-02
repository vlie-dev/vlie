// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Context & receiver semantic checks (theme `EJ07`).
//!
//! Checks for inner-class and receiver misuse. They read nested-type
//! shape and modifiers from the CST, and resolve receiver type names in
//! the enclosing declaration scope.

mod enclosing;

pub use enclosing::{
    AssignmentToThisCheck, LocalClassStaticInstantiationCheck, SuperclassEnclosingInstanceCheck,
};

use smol_str::{SmolStr, format_smolstr};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::semantic::common::{declared_class, source_text};
use crate::semantic::{
    SemanticCheck, SemanticContext, SemanticVisitor, TypeNameAt, TypeVarAt, is_class_header_part,
    type_name_at,
};

/// The Java type-declaration syntax kinds.
pub(super) const TYPE_DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
];

/// J01097, J07012 and J07001 for a method's receiver parameter, and J07010,
/// J07011 and J07001 for a constructor's (JLS 8.4).
pub struct ReceiverParameterCheck;

impl SemanticCheck for ReceiverParameterCheck {
    fn name(&self) -> &'static str {
        "ReceiverParameterCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JIncorrectReceiverType,
            DiagnosticKind::IncorrectReceiverName,
            DiagnosticKind::NonStaticReferenceFromStaticContext,
            DiagnosticKind::ConstructorReceiverInTopLevelClass,
            DiagnosticKind::IncorrectConstructorReceiver,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(ReceiverParameterVisitor)
    }
}

struct ReceiverParameterVisitor;

fn receiver_qualifier(param: &SyntaxNode) -> Vec<SyntaxNode> {
    param
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .collect()
}

fn receiver_name_range(
    param: &SyntaxNode,
    this: &vlie_parse_queries::SyntaxToken,
) -> rowan::TextRange {
    let start = receiver_qualifier(param)
        .first()
        .map_or_else(|| this.text_range().start(), |q| q.text_range().start());
    rowan::TextRange::new(start, this.text_range().end())
}

fn receiver_type_matches(
    cx: &SemanticContext<'_>,
    ty: &SyntaxNode,
    expected: &SyntaxNode,
    varargs: bool,
) -> Option<bool> {
    let written = vlie_item_tree::java_type_ref(ty);
    let mut element = written.unannotated();
    let mut array = varargs;
    while let vlie_item_tree::TypeRef::Array { element: inner, .. } = element {
        array = true;
        element = inner.unannotated();
    }
    match element {
        vlie_item_tree::TypeRef::Named {
            qualifier, name, ..
        } => {
            if qualifier.is_empty()
                && matches!(
                    crate::semantic::type_name_at(cx.db(), &cx.import_map(), ty, name.as_str()),
                    crate::semantic::TypeNameAt::TypeVar(_)
                )
            {
                return Some(false);
            }
            if let Some(actual) = cx.lexical_type_declaration(ty, element) {
                return if array || actual != *expected {
                    Some(false)
                } else {
                    receiver_arguments_match(cx, ty, element, expected)
                };
            }
            if let Some(actual) = cx.resolve_type_ref_at(ty, element) {
                let indexed = !expected.ancestors().skip(1).any(|ancestor| {
                    matches!(
                        ancestor.kind(),
                        SyntaxKind::BLOCK | SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
                    )
                });
                return if array
                    || !indexed
                    || cx.class_at(&cx.import_map(), expected) != Some(actual)
                {
                    Some(false)
                } else {
                    receiver_arguments_match(cx, ty, element, expected)
                };
            }
            None
        }
        vlie_item_tree::TypeRef::Primitive(_) => Some(false),
        _ => None,
    }
}

fn receiver_arguments_match(
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
    written: &TypeRef,
    expected: &SyntaxNode,
) -> Option<bool> {
    let TypeRef::Named { type_args, .. } = written.unannotated() else {
        return Some(false);
    };
    let parameters: Vec<_> = expected
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .into_iter()
        .flat_map(|list| list.children())
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
        .collect();
    if !type_args
        .iter()
        .all(|arg| receiver_argument_resolves(cx, at, arg))
    {
        return None;
    }
    if type_args.len() != parameters.len() {
        return Some(false);
    }
    for (argument, parameter) in type_args.iter().zip(parameters) {
        let TypeRef::Named {
            qualifier,
            name,
            type_args,
            ..
        } = argument.unannotated()
        else {
            return Some(false);
        };
        if !qualifier.is_empty()
            || !type_args.is_empty()
            || !matches!(type_name_at(cx.db(), &cx.import_map(), at, name.as_str()),
                TypeNameAt::TypeVar(var) if var.declaration == parameter)
        {
            return Some(false);
        }
    }
    let Some(qualifier) = written.qualifier_type_ref() else {
        return Some(true);
    };
    if has_static_modifier(expected) || is_implicitly_static_type(expected) {
        return Some(true);
    }
    let Some(enclosing) = expected
        .ancestors()
        .skip(1)
        .find(|a| TYPE_DECL_KINDS.contains(&a.kind()))
    else {
        return Some(true);
    };
    if is_interface_like(&enclosing) {
        return Some(true);
    }
    let imports = cx.import_map();
    let enclosing_id = cx.class_at(&imports, &enclosing);
    if cx.lexical_type_declaration(at, &qualifier).as_ref() == Some(&enclosing)
        || enclosing_id.is_some() && cx.resolve_type_ref_at(at, &qualifier) == enclosing_id
    {
        return receiver_arguments_match(cx, at, &qualifier, &enclosing);
    }
    let ty = vlie_inference_bodies::resolve_type_ref_with_owner(
        cx.db(),
        &imports,
        written,
        cx.class_at(&imports, at),
    );
    let TypeKind::Applied { outer, .. } = ty.kind(cx.db()) else {
        return None;
    };
    Some(receiver_outer_matches(cx, enclosing_id?, *outer))
}

fn receiver_argument_resolves(
    cx: &SemanticContext<'_>,
    at: &SyntaxNode,
    argument: &TypeRef,
) -> bool {
    match argument.unannotated() {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            ..
        } => {
            (qualifier.is_empty() && cx.names_type_variable(at, name.as_str())
                || cx.resolve_type_ref_at(at, argument).is_some()
                || cx.lexical_type_declaration(at, argument).is_some())
                && type_args
                    .iter()
                    .chain(qualifier_args.iter().flat_map(|args| args.iter()))
                    .all(|arg| receiver_argument_resolves(cx, at, arg))
        }
        TypeRef::Array { element, .. } => receiver_argument_resolves(cx, at, element),
        TypeRef::Wildcard { bound } => bound
            .as_ref()
            .is_none_or(|(_, ty)| receiver_argument_resolves(cx, at, ty)),
        TypeRef::Primitive(_) => true,
        _ => false,
    }
}

fn receiver_outer_matches<'db>(
    cx: &SemanticContext<'db>,
    expected: TypeId<'db>,
    actual: Option<Type<'db>>,
) -> bool {
    let db = cx.db();
    let parameters = vlie_hir_queries::class_type_params(db, cx.view(), expected);
    let remaining = match actual.map(|ty| ty.kind(db)) {
        Some(TypeKind::Applied { base, args, outer }) if *base == expected => {
            if args.len() != parameters.len()
                || !args.iter().enumerate().all(|(index, arg)| {
                    matches!(arg, TypeArg::Invariant(ty) if matches!(ty.kind(db), TypeKind::TypeParam { owner, index: actual_index } if *owner == expected && usize::from(*actual_index) == index))
                })
            {
                return false;
            }
            *outer
        }
        None if parameters.is_empty() => None,
        _ => return false,
    };
    vlie_declaration_index::enclosing_instance_class_in(db, cx.view(), expected)
        .map_or(remaining.is_none(), |outer| {
            receiver_outer_matches(cx, outer, remaining)
        })
}

fn check_constructor_receiver(
    param: &SyntaxNode,
    this: &vlie_parse_queries::SyntaxToken,
    class_decl: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let mut crossed_static =
        has_static_modifier(class_decl) || is_implicitly_static_type(class_decl);
    let mut enclosing = None;
    for scope in class_decl.ancestors().skip(1) {
        if TYPE_DECL_KINDS.contains(&scope.kind()) {
            if is_interface_like(&scope) {
                crossed_static = true;
            }
            enclosing = Some(scope);
            break;
        }
        match scope.kind() {
            SyntaxKind::NEW_EXPR => return,
            SyntaxKind::METHOD_DECL | SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
                if has_static_modifier(&scope) =>
            {
                crossed_static = true;
            }
            _ => {}
        }
    }
    let Some(enclosing) = enclosing else {
        out.push(Diagnostic::new(
            DiagnosticKind::ConstructorReceiverInTopLevelClass,
            this.text_range(),
        ));
        return;
    };
    let Some(required) = type_decl_name(&enclosing) else {
        return;
    };
    let ty = param
        .children()
        .find(|c| c.kind() != SyntaxKind::MODIFIER_LIST);
    let varargs = param
        .children_with_tokens()
        .any(|token| token.kind() == SyntaxKind::ELLIPSIS);
    let type_matches = ty
        .as_ref()
        .and_then(|ty| receiver_type_matches(cx, ty, &enclosing, varargs));
    let qualifier = receiver_qualifier(param);
    let name_matches = qualifier.last().is_some_and(|q| source_text(q) == required);
    if type_matches == Some(false) {
        let at = ty
            .as_ref()
            .map_or_else(|| param.text_range(), |t| t.text_range());
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::IncorrectConstructorReceiver,
            at,
            [SmolStr::new(&required)],
        );
        out.push(match ty.as_ref() {
            Some(ty) => diagnostic.with_reported_at(
                vlie_parse_queries::positioning::javac_expression_position(ty),
            ),
            None => diagnostic,
        });
    }
    if !name_matches {
        out.push(Diagnostic::with_args(
            DiagnosticKind::IncorrectConstructorReceiver,
            receiver_name_range(param, this),
            [SmolStr::new(&required)],
        ));
    }
    if type_matches == Some(true) && name_matches && crossed_static {
        out.push(Diagnostic::with_args(
            DiagnosticKind::NonStaticReferenceFromStaticContext,
            receiver_name_range(param, this),
            [SmolStr::new("this")],
        ));
    }
}

impl SemanticVisitor for ReceiverParameterVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PARAM]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(this) = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::THIS_KW)
        else {
            return;
        };
        let Some(owner) = node.parent().and_then(|list| list.parent()) else {
            return;
        };
        if owner.kind() == SyntaxKind::CONSTRUCTOR_DECL {
            if let Some(class_decl) = owner
                .ancestors()
                .skip(1)
                .find(|a| TYPE_DECL_KINDS.contains(&a.kind()))
            {
                check_constructor_receiver(node, &this, &class_decl, cx, out);
            }
            return;
        }
        if owner.kind() != SyntaxKind::METHOD_DECL {
            return;
        }
        let method = owner;
        if has_static_modifier(&method) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonStaticReferenceFromStaticContext,
                receiver_name_range(node, &this),
                [SmolStr::new("this")],
            ));
            return;
        }
        let Some(declaring) = method
            .ancestors()
            .skip(1)
            .find(|a| TYPE_DECL_KINDS.contains(&a.kind()))
        else {
            return;
        };
        let Some(class_name) = type_decl_name(&declaring) else {
            return;
        };
        let ty = node
            .children()
            .find(|c| c.kind() != SyntaxKind::MODIFIER_LIST);
        let ellipsis = node
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::ELLIPSIS);
        let mismatch = ty
            .as_ref()
            .and_then(|ty| receiver_type_matches(cx, ty, &declaring, ellipsis.is_some()))
            == Some(false);
        if mismatch {
            let at = ty
                .as_ref()
                .map_or_else(|| node.text_range(), |c| c.text_range());
            let diagnostic = Diagnostic::with_args(
                DiagnosticKind::JIncorrectReceiverType,
                at,
                [SmolStr::new(&class_name)],
            );
            let reported = match (&ellipsis, &ty) {
                (Some(ellipsis), _) => Some(ellipsis.text_range().start()),
                (None, Some(ty)) => Some(
                    vlie_parse_queries::positioning::javac_expression_position(ty),
                ),
                (None, None) => None,
            };
            out.push(match reported {
                Some(reported) => diagnostic.with_reported_at(reported),
                None => diagnostic,
            });
        }
        let qualifier = receiver_qualifier(node);
        if let Some(last) = qualifier.last()
            && source_text(last) != class_name
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::IncorrectReceiverName,
                receiver_name_range(node, &this),
                [SmolStr::new(&class_name)],
            ));
        }
    }
}

/// J07001 for a type named by its simple name across a static boundary
/// (JLS 6.5.5.1, 8.1.3).
pub struct StaticContextTypeCheck;

impl SemanticCheck for StaticContextTypeCheck {
    fn name(&self) -> &'static str {
        "StaticContextTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NonStaticReferenceFromStaticContext]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(StaticContextTypeVisitor)
    }
}

struct StaticContextTypeVisitor;

impl SemanticVisitor for StaticContextTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if let Some(diagnostic) = static_type_diagnostic(node, cx) {
            out.push(diagnostic);
        }
    }
}

pub(super) fn static_type_diagnostic(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
) -> Option<Diagnostic> {
    if node
        .parent()
        .is_some_and(|p| p.kind() == SyntaxKind::NEW_EXPR && is_qualified_creation(&p))
    {
        return None;
    }
    let mut refs = node.children().filter(|c| c.kind() == SyntaxKind::NAME_REF);
    let (Some(name_ref), None) = (refs.next(), refs.next()) else {
        return None;
    };
    let name = source_text(&name_ref);
    match type_name_at(cx.db(), &cx.import_map(), node, &name) {
        TypeNameAt::TypeVar(var) => {
            if is_cut_off(node, &var) {
                return Some(Diagnostic::with_args(
                    DiagnosticKind::NonStaticReferenceFromStaticContext,
                    name_ref.text_range(),
                    [SmolStr::new(&name)],
                ));
            }
            return None;
        }
        TypeNameAt::LocalType => return None,
        TypeNameAt::Other => {}
    }
    let mut crossed_static = false;
    let mut child = node.clone();
    for scope in node.ancestors().skip(1) {
        if TYPE_DECL_KINDS.contains(&scope.kind()) && !is_class_header_part(child.kind()) {
            if let Some(member) = member_type(&scope, &name) {
                let inner_of_generic = !is_implicitly_static_type(&member)
                    && !has_static_modifier(&member)
                    && !is_interface_like(&scope)
                    && scope
                        .children()
                        .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
                    && !member.text_range().contains_range(node.text_range());
                if crossed_static && inner_of_generic {
                    let owner = decl_name(&scope).unwrap_or_default();
                    return Some(Diagnostic::with_args(
                        DiagnosticKind::NonStaticReferenceFromStaticContext,
                        name_ref.text_range(),
                        [format_smolstr!("{owner}.{name}")],
                    ));
                }
                return None;
            }
            if inherits_member_type(cx, &scope, &name) {
                return None;
            }
        } else if matches!(scope.kind(), SyntaxKind::BLOCK | SyntaxKind::SWITCH_CASE)
            && cx.block_declares_type_before(&scope, &name, &child)
        {
            return None;
        }
        crossed_static |= is_static_scope(&scope);
        child = scope;
    }
    None
}

/// Whether a static context lies between `node` and the declaration of the
/// type variable `var` it names, which it can't be named across (JLS
/// 6.5.5.1, 8.1.3).
pub(crate) fn is_cut_off(node: &SyntaxNode, var: &TypeVarAt) -> bool {
    node.ancestors()
        .skip(1)
        .take_while(|scope| {
            !(scope.kind().owns_type_param_list()
                && scope
                    .text_range()
                    .contains_range(var.declaration.text_range()))
        })
        .any(|scope| is_static_scope(&scope))
}

pub(super) fn is_static_scope(scope: &SyntaxNode) -> bool {
    let in_interface = || {
        scope
            .parent()
            .and_then(|b| b.parent())
            .is_some_and(|p| is_interface_like(&p))
    };
    match scope.kind() {
        kind if TYPE_DECL_KINDS.contains(&kind) => {
            is_implicitly_static_type(scope) || has_static_modifier(scope) || in_interface()
        }
        SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::INITIALIZER_BLOCK => {
            has_static_modifier(scope)
        }
        SyntaxKind::FIELD_DECL => has_static_modifier(scope) || in_interface(),
        _ => false,
    }
}

fn inherits_member_type(cx: &SemanticContext<'_>, decl: &SyntaxNode, name: &str) -> bool {
    let Some(class) = declared_class(cx, decl) else {
        return false;
    };
    if vlie_hir_queries::is_local_or_anonymous(cx.db(), class) {
        return vlie_inference_bodies::nested_type_in(cx.db(), cx.view(), class, name).is_some();
    }
    matches!(
        vlie_name_resolution::resolve_nested_type_in(cx.db(), cx.view(), class, name),
        vlie_declaration_index::NestedLookup::Inherited { .. }
    )
}

pub(super) fn is_implicitly_static_type(decl: &SyntaxNode) -> bool {
    matches!(
        decl.kind(),
        SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
}

pub(super) fn is_interface_like(decl: &SyntaxNode) -> bool {
    matches!(
        decl.kind(),
        SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
    )
}

fn decl_name(decl: &SyntaxNode) -> Option<String> {
    decl.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map(|n| source_text(&n))
}

pub(super) fn member_type(decl: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    decl.children()
        .filter(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
        .flat_map(|body| body.children())
        .find(|m| TYPE_DECL_KINDS.contains(&m.kind()) && decl_name(m).as_deref() == Some(name))
}

pub(super) fn has_static_modifier(decl: &SyntaxNode) -> bool {
    decl.children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::STATIC_KW)
        || decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|ml| ml.children_with_tokens())
            .filter_map(|e| e.into_token())
            .any(|t| t.kind() == SyntaxKind::STATIC_KW)
}

fn type_decl_name(type_decl: &SyntaxNode) -> Option<String> {
    type_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|name| ident_text(&name))
}

fn ident_text(node: &SyntaxNode) -> Option<String> {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text().to_owned())
}

pub(super) fn is_qualified_creation(new_expr: &SyntaxNode) -> bool {
    new_expr
        .children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::NEW_KW)
        .any(|e| e.as_node().is_some())
}
