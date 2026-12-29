// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Context & receiver semantic checks (theme `EJ07`).
//!
//! Checks for inner-class and receiver misuse. They read nested-type
//! shape and modifiers from the CST, and resolve receiver type names in
//! the enclosing declaration scope.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_salsa::TypeId;

use crate::semantic::common::{significant_text, source_text};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// The Java type-declaration syntax kinds.
const TYPE_DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
];

/// J01097, J07012 and J07001 for a method's receiver parameter, and J07010,
/// J07011 and J07001 for a constructor's (JLS 8.4). A method's receiver
/// belongs to an instance method, so a static one has no `this` to declare
/// (J07001); its type is the class the method is declared in (J01097), and
/// a qualified name names that class (J07012). A constructor's receiver
/// stands for the enclosing instance of an inner class: a top-level class
/// has none (J07010), and the type and the qualified name both name the
/// class that immediately encloses the constructor's class (J07011); a
/// static nested class's constructor that writes them so has no such
/// instance (J07001).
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

/// The written receiver's qualifier, `Outer` in `Outer.this`: the name
/// references after the parameter's type, of which the last one names the
/// class.
fn receiver_qualifier(param: &SyntaxNode) -> Vec<SyntaxNode> {
    param
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .collect()
}

/// The receiver's name, `Outer.this` or `this`: javac reports a qualified one
/// at its `.`, so the range runs from the qualifier through `this`.
fn receiver_name_range(param: &SyntaxNode, this: &vlie_parser::SyntaxToken) -> rowan::TextRange {
    let start = receiver_qualifier(param)
        .first()
        .map_or_else(|| this.text_range().start(), |q| q.text_range().start());
    rowan::TextRange::new(start, this.text_range().end())
}

/// Compare a written receiver with its required enclosing declaration.
/// Missing types are reported by name resolution, not by this check.
fn receiver_type_matches(
    cx: &SemanticContext<'_>,
    ty: &SyntaxNode,
    expected: &SyntaxNode,
    varargs: bool,
) -> Option<bool> {
    let written = vlie_def::java_type_ref(ty);
    let mut element = written.unannotated();
    let mut array = varargs;
    while let vlie_def::TypeRef::Array { element: inner, .. } = element {
        array = true;
        element = inner.unannotated();
    }
    match element {
        vlie_def::TypeRef::Named {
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
                return Some(!array && actual == *expected);
            }
            if let Some(actual) = cx.resolve_type_ref_at(ty, element) {
                // An indexed declaration cannot be the unindexed source
                // declaration of a local or anonymous class member.
                let indexed = !expected.ancestors().skip(1).any(|ancestor| {
                    matches!(
                        ancestor.kind(),
                        SyntaxKind::BLOCK | SyntaxKind::NEW_EXPR | SyntaxKind::ENUM_CONSTANT
                    )
                });
                return Some(
                    !array && indexed && cx.class_at(&cx.import_map(), expected) == Some(actual),
                );
            }
            None
        }
        vlie_def::TypeRef::Primitive(_) => Some(false),
        _ => None,
    }
}

/// A constructor's receiver parameter `param`, in `ctor` of the class
/// `class_decl`.
fn check_constructor_receiver(
    param: &SyntaxNode,
    this: &vlie_parser::SyntaxToken,
    class_decl: &SyntaxNode,
    cx: &SemanticContext<'_>,
    out: &mut Vec<Diagnostic>,
) {
    // The class whose instance encloses an instance of `class_decl`: the type
    // declaration around it, past a block for a local class.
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
            // An anonymous class's members: the enclosing class has no name
            // to write.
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
            Some(ty) => {
                diagnostic.with_reported_at(vlie_parser::positioning::javac_expression_position(ty))
            }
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
        let is_static = method
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|ml| {
                ml.children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::STATIC_KW)
            });
        if is_static {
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
        // A variable-arity receiver has an array type. For other named
        // receivers compare the resolved declaration, including qualifiers:
        // an unresolved name supplies no type to compare.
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
            // javac reports it at the type's own position: the `...` of a
            // variable arity receiver, the first dimension of an array type,
            // the `<` of a parameterized type.
            let reported = match (&ellipsis, &ty) {
                (Some(ellipsis), _) => Some(ellipsis.text_range().start()),
                (None, Some(ty)) => Some(vlie_parser::positioning::javac_expression_position(ty)),
                (None, None) => None,
            };
            out.push(match reported {
                Some(reported) => diagnostic.with_reported_at(reported),
                None => diagnostic,
            });
        }
        // `C.this` names the method's own class, by its simple name or
        // qualified, as `Outer.Inner.this` does.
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
/// (JLS 6.5.5.1, 8.1.3): a type variable of an enclosing class, or an inner
/// member class of a generic enclosing class, used inside a static member,
/// a static or implicitly static nested type, or a static initializer of
/// that class, and a type variable of an enclosing method used inside a
/// local record, enum or interface its body declares. A local or anonymous
/// class's signatures are read here too: the inference model, which reports
/// a type they name that resolves to nothing, reads the variable as the
/// variable, as javac finds it before it reports the static context.
///
/// The lookup walks the lexical scopes outward from the reference, so a
/// method's or nested type's own type parameter, a local class and a member
/// type declared closer in all shadow the outer name. Inherited member
/// types aren't seen, so a name one could shadow resolves to nothing here
/// and reports nothing.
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
        // A qualified creation `q.new Inner()` names `Inner` as a member of
        // `q`'s type, which also gives its enclosing instance (JLS 15.9.1),
        // so no simple name is looked up in scope: caffeine's
        // `cache.new UpdateTask(...)` in a static nested class is javac-clean.
        if node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::NEW_EXPR && is_qualified_creation(&p))
        {
            return;
        }
        let mut refs = node.children().filter(|c| c.kind() == SyntaxKind::NAME_REF);
        let (Some(name_ref), None) = (refs.next(), refs.next()) else {
            return;
        };
        let name = source_text(&name_ref);
        let mut crossed_static = false;
        let mut child = node.clone();
        for scope in node.ancestors().skip(1) {
            if TYPE_DECL_KINDS.contains(&scope.kind()) {
                if declares_type_param(&scope, &name) {
                    if crossed_static {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::NonStaticReferenceFromStaticContext,
                            name_ref.text_range(),
                            [SmolStr::new(&name)],
                        ));
                    }
                    return;
                }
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
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::NonStaticReferenceFromStaticContext,
                            name_ref.text_range(),
                            [SmolStr::new(format!("{owner}.{name}"))],
                        ));
                    }
                    return;
                }
                // A member type the class inherits is in scope in its body
                // before any enclosing class's (JLS 8.5, 6.4.1): `ForInlining<U>
                // extends Default<U>` names `Default`'s inner class through
                // its own superclass, not through the enclosing `Default`.
                if inherits_member_type(cx, &scope, &name) {
                    return;
                }
                // The class's own header is outside its static members, and a
                // static nested type cuts every enclosing instance off.
                if is_implicitly_static_type(&scope)
                    || has_static_modifier(&scope)
                    || scope
                        .parent()
                        .and_then(|b| b.parent())
                        .is_some_and(|p| is_interface_like(&p))
                {
                    crossed_static = true;
                }
            } else if matches!(
                scope.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL
            ) {
                // A method's type variable is as much an instance entity
                // to a local record, enum or interface declared in its body,
                // which is implicitly static (JLS 8.1.3).
                if declares_type_param(&scope, &name) {
                    if crossed_static {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::NonStaticReferenceFromStaticContext,
                            name_ref.text_range(),
                            [SmolStr::new(&name)],
                        ));
                    }
                    return;
                }
                if has_static_modifier(&scope) {
                    crossed_static = true;
                }
            } else if matches!(
                scope.kind(),
                SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
            ) {
                let in_interface = scope
                    .parent()
                    .and_then(|b| b.parent())
                    .is_some_and(|p| is_interface_like(&p));
                if has_static_modifier(&scope)
                    || (in_interface && scope.kind() == SyntaxKind::FIELD_DECL)
                {
                    crossed_static = true;
                }
            } else if scope.kind() == SyntaxKind::BLOCK
                && cx.block_declares_type_before(&scope, &name, &child)
            {
                // A local class declared before the reference shadows it.
                return;
            }
            child = scope;
        }
    }
}

/// Whether the named, non-local class `decl` inherits a member type `name`
/// from a supertype. A local class's declaration isn't in the declaration
/// index, so it answers `false`.
fn inherits_member_type(cx: &SemanticContext<'_>, decl: &SyntaxNode, name: &str) -> bool {
    if decl
        .ancestors()
        .skip(1)
        .any(|a| matches!(a.kind(), SyntaxKind::BLOCK | SyntaxKind::NEW_EXPR))
    {
        return false;
    }
    let Some(own_name) = decl_name(decl) else {
        return false;
    };
    let own = own_type_ref(own_name.as_str());
    let Some(class) = cx.resolve_type_ref_at(decl, &own) else {
        return false;
    };
    matches!(
        vlie_resolve::resolve_nested_type_in(cx.db(), cx.view(), class, name),
        vlie_def::NestedLookup::Inherited { .. }
    )
}

/// Enums, records, interfaces and annotation types are static wherever they
/// are declared (JLS 8.9, 8.10, 9.1, 14.3).
fn is_implicitly_static_type(decl: &SyntaxNode) -> bool {
    matches!(
        decl.kind(),
        SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ANNOTATION_DECL
    )
}

fn is_interface_like(decl: &SyntaxNode) -> bool {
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

fn declares_type_param(decl: &SyntaxNode, name: &str) -> bool {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|p| p.kind() == SyntaxKind::TYPE_PARAM)
        .any(|p| decl_name(&p).as_deref() == Some(name))
}

/// The member type `name` declared directly in `decl`'s body.
fn member_type(decl: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    decl.children()
        .filter(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
        .flat_map(|body| body.children())
        .find(|m| TYPE_DECL_KINDS.contains(&m.kind()) && decl_name(m).as_deref() == Some(name))
}

/// J07003 — a qualified `this` (`Outer.this`) whose qualifier is not the name of
/// a lexically enclosing class. JLS §15.8.4. Structural: a `THIS_EXPR` with a
/// `NAME_REF` qualifier whose identifier matches no enclosing type declaration.
pub struct NotAnEnclosingClassCheck;

impl SemanticCheck for NotAnEnclosingClassCheck {
    fn name(&self) -> &'static str {
        "NotAnEnclosingClassCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NotAnEnclosingClass]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NotAnEnclosingClassVisitor)
    }
}

struct NotAnEnclosingClassVisitor;

impl SemanticVisitor for NotAnEnclosingClassVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::THIS_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Qualified `this` (`Outer.this`) carries a qualifier expression before
        // the `this` keyword; bare `this` has no child node.
        let Some(qualifier) = node.children().next() else {
            return;
        };
        // The class name is the rightmost identifier of the qualifier.
        let Some(ident) = last_ident(&qualifier) else {
            return;
        };
        let qname = ident.text();
        let is_enclosing = node
            .ancestors()
            .filter(|a| TYPE_DECL_KINDS.contains(&a.kind()))
            .any(|a| type_decl_name(&a).as_deref() == Some(qname));
        // javac reports at the `.`, so the range is the whole qualified
        // `this` (ADR-0531).
        if !is_enclosing {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NotAnEnclosingClass,
                node.text_range(),
                [SmolStr::new(qname)],
            ));
        }
    }
}

/// The rightmost `IDENT` token anywhere under `node` (the simple name of a
/// possibly-qualified name expression).
fn last_ident(node: &SyntaxNode) -> Option<vlie_parser::SyntaxToken> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
}

/// The creation `new_expr`, `outer.new T(args)` or `new T(args)`, from its
/// receiver or `new` through its argument list, an anonymous class's body
/// left out: javac reports a creation's error at its start (ADR-0531).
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

/// Whether a declaration node carries an explicit `static` modifier, in its
/// modifier list or, for a static initializer, as its own keyword.
fn has_static_modifier(decl: &SyntaxNode) -> bool {
    decl.children_with_tokens()
        .any(|e| e.kind() == SyntaxKind::STATIC_KW)
        || decl
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .flat_map(|ml| ml.children_with_tokens())
            .filter_map(|e| e.into_token())
            .any(|t| t.kind() == SyntaxKind::STATIC_KW)
}

/// The `CLASS_BODY` child of a type declaration, if any.
fn body_of(type_decl: &SyntaxNode) -> Option<SyntaxNode> {
    type_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_BODY)
}

/// The declared name of a type declaration (its `NAME` child's identifier).
fn type_decl_name(type_decl: &SyntaxNode) -> Option<String> {
    type_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|name| ident_text(&name))
}

/// The simple (unqualified) name of a `CLASS_TYPE` — the identifier of its last
/// `NAME_REF`, or a bare `IDENT` token.
fn class_type_simple_name(class_type: &SyntaxNode) -> Option<String> {
    if let vlie_def::TypeRef::Named { name, .. } = vlie_def::java_type_ref(class_type).unannotated()
    {
        let s = name.as_str().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

/// The identifier text under a node (first `IDENT` token, skipping trivia).
fn ident_text(node: &SyntaxNode) -> Option<String> {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text().to_string())
}

/// The expression `expr` is once its parentheses are taken off.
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

/// The type a parameter or local variable named `name` is declared with,
/// for the nearest such declaration enclosing `node` in its method or
/// lambda.
fn local_declared_type(node: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    for scope in node.ancestors() {
        if TYPE_DECL_KINDS.contains(&scope.kind()) {
            return None;
        }
        let declared = scope.children().find_map(|c| match c.kind() {
            SyntaxKind::PARAM_LIST => c
                .children()
                .filter(|p| p.kind() == SyntaxKind::PARAM)
                .find(|p| decl_name(p).as_deref() == Some(name))
                .and_then(|p| p.children().find(|t| t.kind() == SyntaxKind::CLASS_TYPE)),
            SyntaxKind::LOCAL_VAR_DECL
                if c.text_range().end() <= node.text_range().start()
                    && c.children()
                        .filter(|d| d.kind() == SyntaxKind::DECLARATOR)
                        .any(|d| decl_name(&d).as_deref() == Some(name)) =>
            {
                c.children().find(|t| t.kind() == SyntaxKind::CLASS_TYPE)
            }
            _ => None,
        });
        if declared.is_some() {
            return declared;
        }
    }
    None
}

/// J07018 — an anonymous class created with a qualified `new` whose
/// qualifier is a parameter or local variable declared with a wildcard
/// type argument, `outer.new Inner() {}` for `Outer<?> outer`. Reading the
/// variable captures the wildcard (JLS 5.1.10), so the anonymous class's
/// enclosing instance has a type no signature can write.
pub struct NonDenotableEnclosingTypeCheck;

impl SemanticCheck for NonDenotableEnclosingTypeCheck {
    fn name(&self) -> &'static str {
        "NonDenotableEnclosingTypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::NonDenotableEnclosingType]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(NonDenotableEnclosingTypeVisitor)
    }
}

struct NonDenotableEnclosingTypeVisitor;

impl SemanticVisitor for NonDenotableEnclosingTypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::NEW_EXPR]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !node.children().any(|c| c.kind() == SyntaxKind::CLASS_BODY) {
            return;
        }
        let Some(qualifier) = node
            .children_with_tokens()
            .take_while(|e| e.kind() != SyntaxKind::NEW_KW)
            .find_map(|e| e.into_node())
            .map(strip_parens)
        else {
            return;
        };
        if qualifier.kind() != SyntaxKind::NAME_EXPR {
            return;
        }
        let name = source_text(&qualifier);
        let Some(declared) = local_declared_type(node, &name) else {
            return;
        };
        let wildcard = declared
            .children()
            .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
            .flat_map(|l| l.children_with_tokens())
            // Only a wildcard argument of the type itself is captured, not
            // one nested in an argument, as in `Outer<List<?>>`.
            .any(|arg| {
                matches!(arg.kind(), SyntaxKind::QUESTION | SyntaxKind::WILDCARD_TYPE)
                    || arg.as_node().is_some_and(|a| {
                        a.children_with_tokens().any(|e| {
                            matches!(e.kind(), SyntaxKind::QUESTION | SyntaxKind::WILDCARD_TYPE)
                        })
                    })
            });
        if wildcard {
            out.push(Diagnostic::with_args(
                DiagnosticKind::NonDenotableEnclosingType,
                qualifier.text_range(),
                [SmolStr::new(significant_text(&declared))],
            ));
        }
    }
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
/// declared in it, or a static class between. A local class is inner, and
/// a static context has no instance to enclose the new one (JLS 15.9.2).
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
        let mut crossed_static = false;
        let mut child = node.clone();
        for scope in node.ancestors().skip(1) {
            if TYPE_DECL_KINDS.contains(&scope.kind()) {
                // A member type of that name, declared closer in, is the one
                // the name denotes.
                if member_type(&scope, &name).is_some() {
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
            } else if matches!(
                scope.kind(),
                SyntaxKind::METHOD_DECL | SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
            ) {
                if has_static_modifier(&scope) {
                    crossed_static = true;
                }
            } else if scope.kind() == SyntaxKind::BLOCK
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

/// Where a class's construction must pass an enclosing instance to its
/// inner superclass: each constructor with no `this(...)` and no qualified
/// `o.super(...)` call, at its `super(...)` or, when it calls none, at its
/// body; with no constructor, the default one, at the `class` keyword.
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

/// The keyword of the explicit constructor invocation `call` is, `this` or
/// `super`, and whether an expression qualifies it, `o.super()`.
fn constructor_invocation_shape(call: &SyntaxNode) -> Option<(vlie_parser::SyntaxToken, bool)> {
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

/// What a search of the enclosing classes for an instance of a class found.
enum EnclosingInstance {
    /// A lexically enclosing class is a subclass of it, reached with no
    /// static code or static class between.
    Available,
    /// One is, but a static class lies between.
    AcrossStaticClass,
    /// One is, but static code lies between.
    AcrossStaticCode,
    /// No enclosing class is one.
    Missing,
    /// An enclosing class that can't be resolved, such as an anonymous one,
    /// leaves the answer open.
    Unknown,
}

/// Searches the classes lexically enclosing `start` for one that is `outer`
/// or a subclass of it, whose instance a creation at `start` can pass as the
/// enclosing instance (JLS 8.8.7.1, 15.9.2). `start_static` says `start`
/// itself is a static class.
fn find_enclosing_instance<'db>(
    cx: &SemanticContext<'db>,
    start: &SyntaxNode,
    outer: TypeId<'db>,
    start_static: bool,
) -> EnclosingInstance {
    let mut across_class = start_static;
    let mut across_code = false;
    for scope in start.ancestors().skip(1) {
        if scope.kind() == SyntaxKind::NEW_EXPR {
            return EnclosingInstance::Unknown;
        }
        if TYPE_DECL_KINDS.contains(&scope.kind()) {
            let Some(name) = decl_name(&scope) else {
                return EnclosingInstance::Unknown;
            };
            let local = scope
                .ancestors()
                .skip(1)
                .any(|a| a.kind() == SyntaxKind::BLOCK);
            if local {
                return EnclosingInstance::Unknown;
            }
            let Some(tid) = cx.resolve_type_ref_at(&scope, &own_type_ref(&name)) else {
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
            if is_implicitly_static_type(&scope)
                || has_static_modifier(&scope)
                || scope
                    .parent()
                    .and_then(|b| b.parent())
                    .is_some_and(|p| is_interface_like(&p))
            {
                across_class = true;
            }
        } else if matches!(
            scope.kind(),
            SyntaxKind::METHOD_DECL | SyntaxKind::FIELD_DECL | SyntaxKind::INITIALIZER_BLOCK
        ) && has_static_modifier(&scope)
        {
            across_code = true;
        }
    }
    EnclosingInstance::Missing
}

/// A bare reference to the type named `name`.
fn own_type_ref(name: &str) -> vlie_def::TypeRef {
    vlie_def::TypeRef::named([], vlie_def::Name::new(name))
}

/// Whether `tid` is `target` or has it among its superclasses, read from the
/// declarations. `None` when a superclass on the way doesn't resolve.
fn inherits_from<'db>(
    cx: &SemanticContext<'db>,
    tid: TypeId<'db>,
    target: TypeId<'db>,
) -> Option<bool> {
    let db = cx.db();
    let mut current = tid;
    for _ in 0..crate::semantic::common::MAX_SUPERTYPE_NODES {
        if current == target {
            return Some(true);
        }
        if cx.type_decl(current).kind(db) == vlie_def::DeclKind::Error {
            return None;
        }
        match vlie_resolve::resolved_superclass_in(db, cx.view(), current) {
            Some(next) => current = next,
            None => return Some(false),
        }
    }
    None
}

/// The class `sid` is an inner member class of, when it is one.
fn inner_class_outer<'db>(cx: &SemanticContext<'db>, sid: TypeId<'db>) -> Option<TypeId<'db>> {
    let db = cx.db();
    if !cx.type_decl(sid).is_inner_class(db) {
        return None;
    }
    let fqn = sid.fqn(db);
    let (_, outer_path) = fqn.class_path.split_last()?;
    if outer_path.is_empty() {
        return None;
    }
    Some(TypeId::new(
        db,
        sid.origin(db),
        vlie_salsa::FqName::new(fqn.package, outer_path.into()),
    ))
}

/// Whether the class instance creation `new_expr` is qualified, `q.new
/// Inner()`: a node, the qualifier, precedes its `new` keyword (JLS 15.9).
fn is_qualified_creation(new_expr: &SyntaxNode) -> bool {
    new_expr
        .children_with_tokens()
        .take_while(|e| e.kind() != SyntaxKind::NEW_KW)
        .any(|e| e.as_node().is_some())
}

/// J07002, J07015 and J07001 for a class whose superclass is an inner class:
/// each of its constructors that calls the superclass's constructor without
/// a qualifying instance passes the innermost enclosing instance of the
/// superclass's outer class `O` (JLS 8.8.7.1). No lexically enclosing class
/// being `O` or a subclass is J07002; one being so behind a static class is
/// J07015, and behind static code J07001. A creation `new O.Inner()` with no
/// enclosing `O` at all is J07002 too.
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
            // An unqualified creation only: a qualified one names its instance.
            let Some(type_node) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
            else {
                return;
            };
            if is_qualified_creation(node) {
                return;
            }
            // javac reports an anonymous class's superclass constructor
            // call at `new`, and any other creation from its `new` through
            // its arguments (ADR-0531).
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
        let type_ref = vlie_def::java_type_ref(&type_node);
        let Some(sid) = cx.resolve_type_ref_at(&type_node, &type_ref) else {
            return;
        };
        let Some(outer) = inner_class_outer(cx, sid) else {
            return;
        };
        let found = find_enclosing_instance(cx, node, outer, start_static);
        let name = vlie_parser::positioning::type_text(&type_node);
        let name = name.split('<').next().unwrap_or(&name).trim().to_string();
        let (kind, arg) = match found {
            EnclosingInstance::Missing => (DiagnosticKind::EnclosingInstanceRequired, name),
            // A creation in static code that an enclosing class would
            // otherwise enclose has no `this` to pass (JLS 15.9.2).
            EnclosingInstance::AcrossStaticCode if node.kind() == SyntaxKind::NEW_EXPR => {
                (DiagnosticKind::EnclosingInstanceRequired, name)
            }
            // A creation across a static class is J07001's simple-name rule;
            // only a declaration's is reported here.
            EnclosingInstance::AcrossStaticClass if node.kind() == SyntaxKind::CLASS_DECL => {
                let outer_name = outer
                    .fqn(cx.db())
                    .class_path
                    .last()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                (DiagnosticKind::NoEnclosingInstanceInScope, outer_name)
            }
            EnclosingInstance::AcrossStaticCode if node.kind() == SyntaxKind::CLASS_DECL => (
                DiagnosticKind::NonStaticReferenceFromStaticContext,
                "this".to_string(),
            ),
            _ => return,
        };
        for site in sites {
            out.push(Diagnostic::with_args(kind, site, [SmolStr::new(&arg)]));
        }
    }
}
