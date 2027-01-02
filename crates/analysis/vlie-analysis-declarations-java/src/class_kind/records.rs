// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Record canonical-constructor, non-canonical delegation, and explicit
//! accessor semantic checks (JLS 8.10.3, 8.10.4).

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::{Type, TypeArg, TypeKind};

use crate::semantic::common::declared_class;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::{
    decl_name, decl_name_from_name, has_modifier, has_throws, is_public, is_variable_arity,
    type_child_text, value_parameters,
};

/// J14012 (canonical constructor rules), J14026 (non-canonical constructor
/// delegation), and J14013 (explicit accessor rules), checked over the record
/// body. Canonical constructors are compact or have the same erased parameter
/// types as the record components.
pub struct RecordMemberCheck;

impl SemanticCheck for RecordMemberCheck {
    fn name(&self) -> &'static str {
        "RecordMemberCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::CanonicalConstructorParameterTypes,
            DiagnosticKind::CanonicalConstructorLessAccess,
            DiagnosticKind::CanonicalConstructorTypeParameters,
            DiagnosticKind::CanonicalConstructorThrows,
            DiagnosticKind::CanonicalConstructorInvokesConstructor,
            DiagnosticKind::CanonicalConstructorParameterNames,
            DiagnosticKind::CompactConstructorReturns,
            DiagnosticKind::InvalidRecordAccessor,
            DiagnosticKind::NonCanonicalConstructorWithoutDelegation,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RecordMemberVisitor)
    }
}

struct RecordMemberVisitor;

impl SemanticVisitor for RecordMemberVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::RECORD_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let components = record_components(cx, node);
        let mut by_name = rustc_hash::FxHashMap::default();
        for component in &components {
            by_name.entry(&component.name).or_insert(component);
        }
        let erasure_of = |n: &SyntaxNode| crate::semantic::declared_erasure(cx, n);
        let canonical_of = |n: &SyntaxNode| canonical_type_signature(cx, n);
        let resolved_of = |n: &SyntaxNode| resolved_record_type(cx, node, n);

        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY) else {
            return;
        };
        for member in body.children() {
            match member.kind() {
                SyntaxKind::CONSTRUCTOR_DECL => {
                    canonical_constructor_rules(cx, node, &member, &components, out);
                }
                SyntaxKind::METHOD_DECL => {
                    let Some(mname) = member
                        .children()
                        .find(|c| c.kind() == SyntaxKind::NAME)
                        .and_then(|n| decl_name_from_name(&n))
                    else {
                        continue;
                    };
                    if value_parameters(&member).next().is_some() {
                        continue;
                    }
                    let Some(component) = by_name.get(&mname) else {
                        continue;
                    };
                    let ret_ty = type_child_text(&member);
                    let bad = !ret_ty.as_deref().is_some_and(|ret| {
                        component.is_exactly(
                            cx.db(),
                            ret,
                            erasure_of(&member).as_deref(),
                            canonical_of(&member).as_deref(),
                            resolved_of(&member),
                        )
                    }) || !is_public(&member)
                        || has_throws(&member)
                        || has_modifier(&member, SyntaxKind::STATIC_KW)
                        || member
                            .children()
                            .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST);
                    if bad {
                        let range = member
                            .children()
                            .find(|c| c.kind() == SyntaxKind::NAME)
                            .map_or_else(|| member.text_range(), |n| n.text_range());
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::InvalidRecordAccessor,
                            range,
                            [mname],
                        ));
                    }
                }
                _ => {}
            }
        }
    }
}

/// One record component as the record rules compare it.
struct Component<'db> {
    name: SmolStr,
    ty: String,
    erasure: Option<String>,
    canonical: Option<String>,
    resolved: Option<Type<'db>>,
    variable_arity: bool,
}

/// The record components in declaration order, with the type and erasure
/// each signature comparison reads.
fn record_components<'db>(cx: &SemanticContext<'db>, record: &SyntaxNode) -> Vec<Component<'db>> {
    vlie_parse_queries::ast::java::RecordDecl::cast(record.clone())
        .into_iter()
        .flat_map(|record| record.components())
        .filter_map(|rc| {
            Some(Component {
                name: decl_name(&rc)?,
                ty: type_child_text(&rc)?,
                erasure: crate::semantic::declared_erasure(cx, &rc),
                canonical: canonical_type_signature(cx, &rc),
                resolved: resolved_record_type(cx, record, &rc),
                variable_arity: is_variable_arity(&rc),
            })
        })
        .collect()
}

impl<'db> Component<'db> {
    fn erases_alike(&self, written: &str, erasure: Option<&str>) -> bool {
        match (erasure, self.erasure.as_deref()) {
            (Some(own), Some(component)) => own == component,
            _ => erased_text(written) == erased_text(&self.ty),
        }
    }

    fn is_exactly(
        &self,
        db: &'db dyn vlie_salsa::Db,
        written: &str,
        erasure: Option<&str>,
        canonical: Option<&str>,
        resolved: Option<Type<'db>>,
    ) -> bool {
        if let (Some(own), Some(component)) = (resolved, self.resolved) {
            return same_record_type(db, own, component);
        }
        if let (Some(own), Some(component)) = (canonical, self.canonical.as_deref()) {
            return own == component;
        }
        match (erasure, self.erasure.as_deref()) {
            (Some(own), Some(component)) => {
                own == component && type_arguments_text(written) == type_arguments_text(&self.ty)
            }
            _ => written == self.ty,
        }
    }
}

/// Attribute the whole written type in the record's lexical scope, including
/// inherited enclosing instance arguments.
fn resolved_record_type<'db>(
    cx: &SemanticContext<'db>,
    record: &SyntaxNode,
    declaration: &SyntaxNode,
) -> Option<Type<'db>> {
    if declaration
        .ancestors()
        .take_while(|n| n != record)
        .any(|n| {
            matches!(
                n.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
            ) && n
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        })
    {
        return None;
    }
    let ty = declaration.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    let reference = vlie_item_tree::java_type_ref(&ty);
    let reference =
        vlie_item_tree::java_variable_arity(&reference, declaration).unwrap_or(reference);
    let reference = vlie_item_tree::java_trailing_dimensions(reference, declaration);
    let local_type = |name: &str| {
        let local = cx.lexical_type_declaration(&ty, &crate::semantic::common::named_ref(name))?;
        declared_class(cx, &local)
    };
    let resolved = vlie_inference_bodies::resolve_java_type_in_scope(
        cx.db(),
        &cx.import_map(),
        &reference,
        declared_class(cx, record),
        &local_type,
    );
    (!resolved.has_error(cx.db())).then_some(resolved)
}

/// Record signature equality retains enclosing types and argument variance.
/// The Java wildcard `? extends Object` is exactly `?` (JLS 4.5.1).
fn same_record_type<'db>(db: &'db dyn vlie_salsa::Db, a: Type<'db>, b: Type<'db>) -> bool {
    if a == b {
        return true;
    }
    match (a.kind(db), b.kind(db)) {
        (TypeKind::Array(a), TypeKind::Array(b)) => same_record_type(db, *a, *b),
        (
            TypeKind::Applied {
                base: ab,
                args: aa,
                outer: ao,
            },
            TypeKind::Applied {
                base: bb,
                args: ba,
                outer: bo,
            },
        ) => {
            let same_outer = match (ao, bo) {
                (Some(a), Some(b)) => same_record_type(db, *a, *b),
                (None, None) => true,
                _ => false,
            };
            ab == bb
                && same_outer
                && aa.len() == ba.len()
                && aa.iter().zip(ba).all(|(a, b)| match (a, b) {
                    _ if a.is_unbounded_wildcard(db) && b.is_unbounded_wildcard(db) => true,
                    (TypeArg::Invariant(a), TypeArg::Invariant(b))
                    | (TypeArg::Covariant(a), TypeArg::Covariant(b))
                    | (TypeArg::Contravariant(a), TypeArg::Contravariant(b)) => {
                        same_record_type(db, *a, *b)
                    }
                    _ => false,
                })
        }
        _ => false,
    }
}

fn canonical_type_signature(cx: &SemanticContext<'_>, declaration: &SyntaxNode) -> Option<String> {
    let ty = declaration.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
        )
    })?;
    let mut out = canonical_type_node(cx, &ty)?;
    if declaration
        .children_with_tokens()
        .any(|t| t.kind() == SyntaxKind::ELLIPSIS)
    {
        out.push_str("[]");
    }
    let trailing_dims = declaration
        .children()
        .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
        .into_iter()
        .flat_map(|dims| dims.children_with_tokens())
        .filter(|t| t.kind() == SyntaxKind::L_BRACKET)
        .count();
    out.push_str(&"[]".repeat(trailing_dims));
    Some(out)
}

fn canonical_type_node(cx: &SemanticContext<'_>, node: &SyntaxNode) -> Option<String> {
    match node.kind() {
        SyntaxKind::PRIMITIVE_TYPE => Some(crate::semantic::common::significant_text(node)),
        SyntaxKind::ARRAY_TYPE => {
            let inner = node.children().find(|c| {
                matches!(
                    c.kind(),
                    SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
                )
            })?;
            let mut s = canonical_type_node(cx, &inner)?;
            let dims = node
                .children()
                .find(|c| c.kind() == SyntaxKind::DIMENSIONS)
                .into_iter()
                .flat_map(|dims| dims.children_with_tokens())
                .filter(|t| t.kind() == SyntaxKind::L_BRACKET)
                .count()
                .max(1);
            for _ in 0..dims {
                s.push_str("[]");
            }
            Some(s)
        }
        SyntaxKind::CLASS_TYPE => {
            let type_ref = vlie_item_tree::java_type_ref(node);
            let base = if let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) {
                let fqn = tid.fqn(cx.db());
                let joined: Vec<&str> = fqn.class_path.iter().map(|s| s.as_str()).collect();
                if fqn.package.is_empty() {
                    joined.join("$")
                } else {
                    format!("{}.{}", fqn.package, joined.join("$"))
                }
            } else {
                match type_ref.unannotated() {
                    vlie_item_tree::TypeRef::Named {
                        qualifier, name, ..
                    } if qualifier.is_empty() => {
                        let crate::semantic::TypeNameAt::TypeVar(var) =
                            crate::semantic::type_name_at(
                                cx.db(),
                                &cx.import_map(),
                                node,
                                name.as_str(),
                            )
                        else {
                            return None;
                        };
                        format!(
                            "<{}@{}>",
                            name.as_str(),
                            u32::from(var.declaration.text_range().start())
                        )
                    }
                    _ => return None,
                }
            };
            let mut arguments = Vec::new();
            for arg_list in node
                .children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
            {
                let mut args = Vec::new();
                for arg in arg_list
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::TYPE_ARG)
                {
                    if let Some(wc) = arg
                        .children()
                        .find(|c| c.kind() == SyntaxKind::WILDCARD_TYPE)
                    {
                        let kw = if wc
                            .children_with_tokens()
                            .any(|t| t.kind() == SyntaxKind::EXTENDS_KW)
                        {
                            "?extends "
                        } else if wc
                            .children_with_tokens()
                            .any(|t| t.kind() == SyntaxKind::SUPER_KW)
                        {
                            "?super "
                        } else {
                            "?"
                        };
                        if let Some(bound) = wc.children().find(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::CLASS_TYPE
                                    | SyntaxKind::ARRAY_TYPE
                                    | SyntaxKind::PRIMITIVE_TYPE
                            )
                        }) {
                            args.push(format!("{kw}{}", canonical_type_node(cx, &bound)?));
                        } else {
                            args.push(kw.to_owned());
                        }
                    } else {
                        let inner = arg.children().find(|c| {
                            matches!(
                                c.kind(),
                                SyntaxKind::CLASS_TYPE
                                    | SyntaxKind::ARRAY_TYPE
                                    | SyntaxKind::PRIMITIVE_TYPE
                            )
                        })?;
                        args.push(canonical_type_node(cx, &inner)?);
                    }
                }
                arguments.push(format!("<{}>", args.join(",")));
            }
            Some(format!("{base}{}", arguments.join("")))
        }
        _ => None,
    }
}

fn type_arguments_text(written: &str) -> String {
    let mut depth = 0u32;
    written
        .chars()
        .filter(|c| {
            let inside = depth > 0 || *c == '<';
            match c {
                '<' => depth += 1,
                '>' => depth = depth.saturating_sub(1),
                _ => {}
            }
            inside
        })
        .collect()
}

fn access_rank(node: &SyntaxNode) -> u8 {
    if has_modifier(node, SyntaxKind::PUBLIC_KW) {
        3
    } else if has_modifier(node, SyntaxKind::PROTECTED_KW) {
        2
    } else if has_modifier(node, SyntaxKind::PRIVATE_KW) {
        0
    } else {
        1
    }
}

struct CanonicalConstructor {
    compact: bool,
    mistyped: Option<rowan::TextRange>,
    mismatched_varargs: Option<rowan::TextRange>,
    mismatched_names: bool,
}

fn canonical_constructor<'db>(
    cx: &SemanticContext<'db>,
    record: &SyntaxNode,
    ctor: &SyntaxNode,
    components: &[Component<'db>],
) -> Option<CanonicalConstructor> {
    if !ctor.children().any(|c| c.kind() == SyntaxKind::PARAM_LIST) {
        return Some(CanonicalConstructor {
            compact: true,
            mistyped: None,
            mismatched_varargs: None,
            mismatched_names: false,
        });
    }
    let params: Vec<_> = value_parameters(ctor).collect();
    if params.len() != components.len() {
        return None;
    }
    let mut signature = CanonicalConstructor {
        compact: false,
        mistyped: None,
        mismatched_varargs: None,
        mismatched_names: false,
    };
    for (param, component) in params.iter().zip(components) {
        let written = type_child_text(param)?;
        let erasure = crate::semantic::declared_erasure(cx, param);
        if !component.erases_alike(&written, erasure.as_deref()) {
            return None;
        }
        if signature.mistyped.is_none()
            && !component.is_exactly(
                cx.db(),
                &written,
                erasure.as_deref(),
                canonical_type_signature(cx, param).as_deref(),
                resolved_record_type(cx, record, param),
            )
        {
            signature.mistyped = Some(param.text_range());
        }
        if signature.mismatched_varargs.is_none()
            && is_variable_arity(param) != component.variable_arity
        {
            signature.mismatched_varargs = Some(param.text_range());
        }
        signature.mismatched_names |= decl_name(param).as_ref() != Some(&component.name);
    }
    Some(signature)
}

/// Whether a record constructor is compact or its parameters have the
/// same resolved types and names as the record components. Documentation
/// inherits the component tags for such constructors, even when their
/// variable-arity syntax differs (javac's doclint checks the types).
pub fn record_constructor_matches_components(
    cx: &SemanticContext<'_>,
    record: &SyntaxNode,
    ctor: &SyntaxNode,
) -> bool {
    canonical_constructor(cx, record, ctor, &record_components(cx, record))
        .is_some_and(|signature| signature.mistyped.is_none() && !signature.mismatched_names)
}

fn canonical_constructor_rules<'db>(
    cx: &SemanticContext<'db>,
    record: &SyntaxNode,
    ctor: &SyntaxNode,
    components: &[Component<'db>],
    out: &mut Vec<Diagnostic>,
) {
    let body = ctor.children().find(|c| c.kind() == SyntaxKind::BLOCK);
    let range = ctor
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map_or_else(|| ctor.text_range(), |n| n.text_range());
    let Some(signature) = canonical_constructor(cx, record, ctor, components) else {
        non_canonical_constructor_rules(record, body.as_ref(), range, out);
        return;
    };
    let mistyped = signature.mistyped.or(signature.mismatched_varargs);
    let kind = if mistyped.is_some() {
        Some(DiagnosticKind::CanonicalConstructorParameterTypes)
    } else if access_rank(ctor) < access_rank(record) {
        Some(DiagnosticKind::CanonicalConstructorLessAccess)
    } else if ctor
        .children()
        .any(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
    {
        Some(DiagnosticKind::CanonicalConstructorTypeParameters)
    } else if has_throws(ctor) {
        Some(DiagnosticKind::CanonicalConstructorThrows)
    } else if body.as_ref().is_some_and(|b| {
        vlie_parse_queries::ast::java::Block::cast(b.clone())
            .and_then(|b| b.explicit_constructor_invocation())
            .is_some()
    }) {
        Some(DiagnosticKind::CanonicalConstructorInvokesConstructor)
    } else if signature.mismatched_names {
        Some(DiagnosticKind::CanonicalConstructorParameterNames)
    } else if signature.compact && body.as_ref().is_some_and(returns_from) {
        Some(DiagnosticKind::CompactConstructorReturns)
    } else {
        None
    };
    let Some(kind) = kind else {
        return;
    };
    out.push(Diagnostic::new(kind, mistyped.unwrap_or(range)));
}

fn erased_text(written: &str) -> String {
    let mut depth = 0u32;
    written
        .chars()
        .filter(|c| match c {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

fn non_canonical_constructor_rules(
    record: &SyntaxNode,
    body: Option<&SyntaxNode>,
    range: rowan::TextRange,
    out: &mut Vec<Diagnostic>,
) {
    let delegates = body.is_some_and(|b| {
        vlie_parse_queries::ast::java::Block::cast(b.clone())
            .and_then(|b| b.explicit_constructor_invocation())
            .and_then(|stmt| stmt.constructor_invocation())
            .and_then(|call| call.constructor_invocation_keyword())
            .is_some_and(|k| k.kind() == SyntaxKind::THIS_KW)
    });
    if !delegates {
        let record_name = record
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| decl_name_from_name(&n))
            .unwrap_or_default();
        out.push(Diagnostic::with_args(
            DiagnosticKind::NonCanonicalConstructorWithoutDelegation,
            range,
            [record_name],
        ));
    }
}

fn returns_from(body: &SyntaxNode) -> bool {
    body.children().any(|c| match c.kind() {
        SyntaxKind::RETURN_STMT => true,
        SyntaxKind::LAMBDA_EXPR | SyntaxKind::CLASS_BODY => false,
        _ => returns_from(&c),
    })
}
