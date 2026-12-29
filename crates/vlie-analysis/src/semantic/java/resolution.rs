// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Java resolution semantic checks (theme `J06`): a type named in a
//! declaration that resolves to nothing.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_def::TypeRef;
use vlie_parser::SyntaxNode;

use crate::semantic::common::source_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J06007 for a Java declaration: a class type in a field, method or
/// constructor signature, a record component, a supertype clause, a `throws`
/// clause or a type-parameter bound that names no type (javac's
/// `cant.resolve`). A type written inside a body is the inference walk's,
/// which reports it at the expression, and a type in a signature of a local
/// or anonymous class is the inference model's, which reads it through the
/// scopes around that class (`vlie_infer`'s `java_body_class_signature`);
/// both decide the code as [`vlie_resolve::unresolved_type_name`] does. A
/// name in scope as a type parameter is never reported.
pub struct JavaUnresolvedDeclarationTypeCheck;

impl SemanticCheck for JavaUnresolvedDeclarationTypeCheck {
    fn name(&self) -> &'static str {
        "JavaUnresolvedDeclarationTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::UnresolvedTypeRef,
            DiagnosticKind::UnresolvedQualifierSegment,
            DiagnosticKind::AmbiguousReference,
            DiagnosticKind::IllegalReferenceToRestrictedType,
            DiagnosticKind::SourceFileWithoutClass,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(JavaUnresolvedDeclarationTypeVisitor)
    }
}

struct JavaUnresolvedDeclarationTypeVisitor;

impl SemanticVisitor for JavaUnresolvedDeclarationTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_TYPE, SyntaxKind::VAR_TYPE]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let owner = type_reference_owner(node);
        // A type held in an erroneous operand, such as `a < b > [0]`, is
        // only part of parser recovery. javac never attributes its arguments.
        if owner.as_ref().is_some_and(|owner| {
            owner.kind() == SyntaxKind::ERROR
                && owner
                    .parent()
                    .is_some_and(|p| p.kind() == SyntaxKind::NAME_EXPR)
        }) {
            return;
        }
        if node.kind() == SyntaxKind::VAR_TYPE {
            report_var_below_10(node, cx, out);
            return;
        }
        // The outermost class type only: a qualifier is part of it.
        if node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::CLASS_TYPE)
        {
            return;
        }
        if super::in_unread_permits_clause(node, cx) {
            return;
        }
        if !in_declaration_position(node, owner.as_ref()) && !array_type_as_value(node) {
            return;
        }
        let type_ref = vlie_def::java_type_ref(node);
        let TypeRef::Named {
            qualifier, name, ..
        } = type_ref.unannotated()
        else {
            return;
        };
        if name.as_str().is_empty() || name.as_str() == "var" {
            return;
        }
        if qualifier.is_empty()
            && (type_parameter_in_scope(node, name.as_str())
                || cx.local_type_in_scope(node, name.as_str()))
        {
            return;
        }
        if cx.resolve_type_ref_at(node, &type_ref).is_some() {
            return;
        }
        if !qualifier.is_empty() {
            report_qualified(node, cx, qualifier, name, out);
            return;
        }
        let names = [name.as_str()];
        let segments = [node
            .children()
            .filter(|c| c.kind() == SyntaxKind::NAME_REF)
            .last()
            .map_or_else(|| node.text_range(), |r| r.text_range())];
        let written = vlie_resolve::WrittenTypeName {
            names: &names,
            segments: &segments,
            dots: &[],
        };
        let ambiguous = cx.member_type_is_ambiguous(node, name.as_str());
        out.extend(vlie_resolve::unresolved_type_name(
            cx.db(),
            &cx.import_map(),
            written,
            ambiguous,
        ));
    }
}

/// Follow a resolved type prefix through its member types (JLS 8.5).
/// Without one, let package lookup diagnose the qualified name.
fn report_qualified(
    node: &SyntaxNode,
    cx: &SemanticContext<'_>,
    qualifier: &[vlie_def::Name],
    name: &vlie_def::Name,
    out: &mut Vec<Diagnostic>,
) {
    let first = qualifier[0].as_str();
    if cx.local_type_in_scope(node, first) {
        return;
    }
    if type_parameter_in_scope(node, first) {
        report_missing_bound_member(node, name, out);
        return;
    }
    // A qualifier javac can't complete is that class file's error
    // (`ClassFileAccessCheck`), and the only one about the name.
    let file = cx.file().file_id(cx.db());
    if vlie_resolve::uncompletable_prefix(cx.db(), file, qualifier.len(), |end| {
        let prefix = TypeRef::named(&qualifier[..end - 1], qualifier[end - 1].clone());
        cx.resolve_type_ref_at(node, &prefix)
    })
    .is_some()
    {
        return;
    }
    let segments: Vec<rowan::TextRange> = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .map(|n| n.text_range())
        .collect();
    if segments.len() != qualifier.len() + 1 {
        return;
    }
    // Each `.` between two names, the last of which is the position of
    // javac's field-access tree.
    let dots: Vec<rowan::TextSize> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::DOT)
        .map(|t| t.text_range().start())
        .collect();
    for end in 1..=qualifier.len() {
        let prefix = TypeRef::named(&qualifier[..end - 1], qualifier[end - 1].clone());
        let Some(mut owner) = cx.resolve_type_ref_at(node, &prefix) else {
            continue;
        };
        for (segment, (offset, &range)) in qualifier[end..]
            .iter()
            .chain(std::iter::once(name))
            .zip(segments[end..].iter().enumerate())
        {
            let key = segment.as_str();
            if let Some(declared) =
                vlie_def::declared_nested_type_id_in(cx.db(), cx.view(), owner, key)
            {
                owner = declared;
                continue;
            }
            let inherited = vlie_resolve::inherited_nested_types_in(cx.db(), cx.view(), owner, key);
            match inherited.as_slice() {
                // javac can't find the name in the type the qualifier
                // names (`cant.resolve.location`).
                [] => {
                    let diagnostic = Diagnostic::with_args(
                        DiagnosticKind::UnresolvedTypeRef,
                        range,
                        [SmolStr::new(key)],
                    );
                    out.push(match dots.get(end + offset - 1) {
                        Some(&dot) => diagnostic.with_reported_at(dot),
                        None => diagnostic,
                    });
                    return;
                }
                [(ty, _)] => owner = *ty,
                _ => {
                    let start = dots.get(end + offset - 1).copied().unwrap_or(range.start());
                    out.push(Diagnostic::new(
                        DiagnosticKind::AmbiguousReference,
                        rowan::TextRange::new(start, range.end()),
                    ));
                    return;
                }
            }
        }
        return;
    }
    let names: Vec<&str> = qualifier
        .iter()
        .chain(std::iter::once(name))
        .map(|n| n.as_str())
        .collect();
    let written = vlie_resolve::WrittenTypeName {
        names: &names,
        segments: &segments,
        dots: &dots,
    };
    out.extend(vlie_resolve::unresolved_type_name(
        cx.db(),
        &cx.import_map(),
        written,
        false,
    ));
}

/// J06007 for `T.Member` with `T` a type variable whose bounds have no
/// member type `Member`: javac selects the member from `T`'s bounds and
/// reports `cant.resolve.location` in the bound at the `.` before the name.
/// In the `extends` or `implements` clause of the class declaring `T`, where
/// `T` has no bound yet, J09001 reports the selection instead.
fn report_missing_bound_member(
    node: &SyntaxNode,
    name: &vlie_def::Name,
    out: &mut Vec<Diagnostic>,
) {
    let Some(first) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME_REF)
        .and_then(|n| {
            n.descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
        })
    else {
        return;
    };
    if super::generics::in_own_supertype_clause(node, first.text()) {
        return;
    }
    let Some(last) = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .last()
    else {
        return;
    };
    let dot = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| {
            t.kind() == SyntaxKind::DOT && t.text_range().end() <= last.text_range().start()
        })
        .last()
        .map(|t| t.text_range().start());
    let diagnostic = Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        last.text_range(),
        [SmolStr::new(name.as_str())],
    );
    out.push(match dot {
        Some(dot) => diagnostic.with_reported_at(dot),
        None => diagnostic,
    });
}

/// J06007 for `var` as a local or lambda parameter type below release 10,
/// where `var` is an ordinary identifier (JLS 3.9 before Java 10): it names a
/// type called `var`, and with none in scope javac reports `cant.resolve`.
fn report_var_below_10(node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let versions = vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()));
    if versions.java >= vlie_common::JavaVersion(10) {
        // From Java 10 `var` names no type, so type arguments given to it
        // refer to a type that can't exist (JLS 3.9, 14.4).
        if node
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::IllegalReferenceToRestrictedType,
                node.text_range(),
                [SmolStr::new("var")],
            ));
        }
        return;
    }
    let as_type = TypeRef::named([], vlie_def::Name::new("var"));
    if cx.local_type_in_scope(node, "var") || cx.resolve_type_ref_at(node, &as_type).is_some() {
        return;
    }
    out.push(Diagnostic::with_args(
        DiagnosticKind::UnresolvedTypeRef,
        node.text_range(),
        [SmolStr::new("var")],
    ));
}

/// Whether `node` is the element type of an array type standing where a
/// value belongs, `Nope[] + 1`, which javac's parser reads as a type and
/// attribution resolves as one (`Attr.visitTypeArray`) before it reports the
/// type where a value is required. The body lowering drops the type, so the
/// inference walk never sees it.
fn array_type_as_value(node: &SyntaxNode) -> bool {
    node.parent()
        .filter(|p| p.kind() == SyntaxKind::ARRAY_TYPE)
        .and_then(|array| array.parent())
        .is_some_and(|expr| {
            expr.kind() == SyntaxKind::NAME_EXPR
                && expr.parent().is_some_and(|p| {
                    !matches!(
                        p.kind(),
                        SyntaxKind::CLASS_LITERAL_EXPR | SyntaxKind::METHOD_REF_EXPR
                    )
                })
        })
}

/// Whether `node` is written in a declaration's signature, outside any body.
/// A member of an anonymous or local class is left out: such a class takes
/// member types from its supertypes, which the class-scope lookup of a named
/// class doesn't follow (`Collector.Characteristics` in an anonymous
/// `Collector`), so the inference model reports its signatures instead.
fn in_declaration_position(node: &SyntaxNode, owner: Option<&SyntaxNode>) -> bool {
    let in_anonymous_or_local = node.ancestors().any(|a| {
        (a.kind() == SyntaxKind::CLASS_BODY
            && a.parent().is_some_and(|p| p.kind() == SyntaxKind::NEW_EXPR))
            || (matches!(
                a.kind(),
                SyntaxKind::CLASS_DECL
                    | SyntaxKind::INTERFACE_DECL
                    | SyntaxKind::ENUM_DECL
                    | SyntaxKind::RECORD_DECL
            ) && a.parent().is_some_and(|p| p.kind() == SyntaxKind::BLOCK))
    });
    if in_anonymous_or_local {
        return false;
    }
    if declares_local(node, owner) {
        return true;
    }
    for ancestor in node.ancestors().skip(1) {
        match ancestor.kind() {
            // A body: expressions and locals there are the inference walk's.
            SyntaxKind::BLOCK
            | SyntaxKind::LAMBDA_EXPR
            | SyntaxKind::ANNOTATION
            | SyntaxKind::NEW_EXPR
            | SyntaxKind::NEW_ARRAY_EXPR => return false,
            // An enum or a record extends nothing: javac's parser rejects
            // the clause (J14001, J14002) and never resolves what it names.
            SyntaxKind::EXTENDS_LIST
                if ancestor.parent().is_some_and(|p| {
                    matches!(p.kind(), SyntaxKind::ENUM_DECL | SyntaxKind::RECORD_DECL)
                }) =>
            {
                return false;
            }
            SyntaxKind::FIELD_DECL
            | SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::RECORD_COMPONENT
            | SyntaxKind::SUPER_CLASS
            | SyntaxKind::EXTENDS_LIST
            | SyntaxKind::IMPLEMENTS_LIST
            | SyntaxKind::PERMITS_LIST
            | SyntaxKind::TYPE_PARAM => return true,
            SyntaxKind::CLASS_BODY | SyntaxKind::SOURCE_FILE => return false,
            _ => {}
        }
    }
    false
}

/// Whether `node` is the declared type of a local variable, a resource, a
/// catch or enhanced `for` parameter, or an explicit lambda parameter, or a
/// type argument anywhere. The inference walk types locals from their
/// declarations and reports only the outermost name of a type written inside
/// an expression (a cast, `new`, `instanceof`).
fn declares_local(node: &SyntaxNode, owner: Option<&SyntaxNode>) -> bool {
    if node.parent().is_some_and(|p| {
        matches!(
            p.kind(),
            SyntaxKind::TYPE_ARG | SyntaxKind::TYPE_ARG_LIST | SyntaxKind::WILDCARD_TYPE
        )
    }) {
        return true;
    }
    let Some(owner) = owner else {
        return false;
    };
    match owner.kind() {
        SyntaxKind::LOCAL_VAR_DECL | SyntaxKind::CATCH_CLAUSE | SyntaxKind::FOR_EACH_STMT => true,
        SyntaxKind::PARAM => owner
            .parent()
            .and_then(|list| list.parent())
            .is_some_and(|l| l.kind() == SyntaxKind::LAMBDA_EXPR),
        _ => false,
    }
}

/// The first enclosing construct outside a type and its type arguments.
fn type_reference_owner(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.ancestors().skip(1).find(|a| {
        !matches!(
            a.kind(),
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::TYPE_ARG
                | SyntaxKind::TYPE_ARG_LIST
                | SyntaxKind::WILDCARD_TYPE
        )
    })
}

/// Whether `name` is a type parameter of a method, constructor or class
/// enclosing `node`, the declaration it sits in included.
fn type_parameter_in_scope(node: &SyntaxNode, name: &str) -> bool {
    crate::semantic::type_param_owners(node).any(|(a, _)| {
        a.children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .flat_map(|list| {
                list.children()
                    .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
            })
            .filter_map(|tp| tp.children().find(|c| c.kind() == SyntaxKind::NAME))
            .any(|n| source_text(&n) == name)
    })
}
