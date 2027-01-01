// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class-kind semantic checks (theme `EJ14`) that need the resolved model:
//! enum, record, and sealed-hierarchy rules. The pure-syntax shape rules for
//! this theme live in the syntax analysis.

use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::positioning::{clause_range, declaration_header, declaration_keyword};
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::common::{class_item_of, declared_class, implied_permits_of, source_text};
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor, TypeNameAt, type_name_at};

/// The `NAME`-node identifier of a declaration node.
fn decl_name(node: &SyntaxNode) -> Option<SmolStr> {
    let name = node.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    name.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// `diagnostic`, an error about the declaration `decl` as a whole over its
/// header, recorded where javac reports it: at the keyword past the
/// modifiers, so a modifier's own error at the header's start stays apart.
fn at_declaration_keyword(diagnostic: Diagnostic, decl: &SyntaxNode) -> Diagnostic {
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

// ── J14011 InvalidRecordComponent ────────────────────────────────────────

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
        // The component name is the `NAME` child's identifier (the type appears
        // as a separate child, so a bare IDENT search would pick the type name).
        let Some(name) = decl_name(node) else {
            return;
        };
        if OBJECT_NO_ARG_METHODS.contains(&name.as_str()) {
            // javac reports it at the component's name, so a repeated
            // component's J05014, reported there first, takes the position.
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

// ── J14012 / J14013 record constructor & accessor rules ──────────────────

/// The whitespace-normalized text of a node's type child (the first `PRIMITIVE_TYPE`,
/// `CLASS_TYPE`, or `ARRAY_TYPE`), if any.
fn type_child_text(node: &SyntaxNode) -> Option<String> {
    node.children()
        .find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::PRIMITIVE_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::ARRAY_TYPE
            )
        })
        .map(|t| t.text().to_string().split_whitespace().collect())
}

/// Whether `method_or_ctor` declares a `throws` clause.
fn has_throws(node: &SyntaxNode) -> bool {
    node.children().any(|c| c.kind() == SyntaxKind::THROWS_LIST)
}

/// Whether a `MODIFIER_LIST` child of `node` contains the `public` keyword.
fn is_public(node: &SyntaxNode) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|ml| {
            ml.children_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::PUBLIC_KW)
        })
}

/// J14012 (canonical constructor with `throws`) and J14013 (explicit accessor
/// with a wrong return type, missing `public`, or a `throws`), checked
/// structurally over the record body. Canonical constructors are compact
/// or have the same erased parameter types as the record components.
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
        // Components: name, normalized type text and the type's erasure as
        // `declared_erasure` resolves it, in declaration order.
        let components: Vec<Component> =
            vlie_parse_queries::ast::java::RecordDecl::cast(node.clone())
                .into_iter()
                .flat_map(|record| record.components())
                .filter_map(|rc| {
                    let name = decl_name(&rc)?;
                    let mut ty = type_child_text(&rc)?;
                    // A varargs component `String... xs` has type `String[]`.
                    if rc
                        .children_with_tokens()
                        .any(|c| c.kind() == SyntaxKind::ELLIPSIS)
                    {
                        ty.push_str("[]");
                    }
                    let erasure = crate::semantic::declared_erasure(cx, &rc);
                    let canonical = canonical_type_signature(cx, &rc);
                    Some(Component {
                        name,
                        ty,
                        erasure,
                        canonical,
                    })
                })
                .collect();
        let mut by_name = rustc_hash::FxHashMap::default();
        for component in &components {
            by_name.entry(&component.name).or_insert(component);
        }
        let erasure_of = |n: &SyntaxNode| crate::semantic::declared_erasure(cx, n);
        let canonical_of = |n: &SyntaxNode| canonical_type_signature(cx, n);

        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY) else {
            return;
        };
        for member in body.children() {
            match member.kind() {
                SyntaxKind::CONSTRUCTOR_DECL => {
                    canonical_constructor_rules(
                        node,
                        &member,
                        &components,
                        &erasure_of,
                        &canonical_of,
                        out,
                    );
                }
                SyntaxKind::METHOD_DECL => {
                    // Explicit accessor: zero-parameter method named like a component.
                    let Some(mname) = member
                        .children()
                        .find(|c| c.kind() == SyntaxKind::NAME)
                        .and_then(|n| decl_name_from_name(&n))
                    else {
                        continue;
                    };
                    let params_empty = member
                        .children()
                        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                        .is_none_or(|pl| !pl.children().any(|c| c.kind() == SyntaxKind::PARAM));
                    if !params_empty {
                        continue;
                    }
                    let Some(component) = by_name.get(&mname) else {
                        continue;
                    };
                    let ret_ty = type_child_text(&member);
                    let bad = !ret_ty.as_deref().is_some_and(|ret| {
                        component.is_exactly(
                            ret,
                            erasure_of(&member).as_deref(),
                            canonical_of(&member).as_deref(),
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
                            .map(|n| n.text_range())
                            .unwrap_or_else(|| member.text_range());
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
struct Component {
    name: SmolStr,
    /// Its type as written, whitespace removed, a varargs one as an array.
    ty: String,
    /// Its type's erasure (`declared_erasure`), `None` when a name doesn't
    /// resolve.
    erasure: Option<String>,
    /// Canonical resolved representation including resolved type arguments so
    /// differently-qualified references to the same type argument (e.g.
    /// `Outer.Item` vs an inherited `Item`) compare equal.
    canonical: Option<String>,
}

impl Component {
    /// Whether a declaration whose type is written `written` and erases to
    /// `erasure` has this component's erased type (JLS 8.10.4): by the
    /// resolved erasures where both resolve, however each is qualified, and
    /// by the written erasure's text otherwise.
    fn erases_alike(&self, written: &str, erasure: Option<&str>) -> bool {
        match (erasure, self.erasure.as_deref()) {
            (Some(own), Some(component)) => own == component,
            _ => erased_text(written) == erased_text(&self.ty),
        }
    }

    /// Whether that declaration's type is exactly this component's: the
    /// same canonical resolved type (including resolved type arguments) when
    /// both resolve, else same erasure and written type arguments.
    fn is_exactly(&self, written: &str, erasure: Option<&str>, canonical: Option<&str>) -> bool {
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
                        // The declaration identifies the variable even when a
                        // constructor declares a different one of the same name.
                        format!(
                            "<{}@{}>",
                            name.as_str(),
                            u32::from(var.declaration.text_range().start())
                        )
                    }
                    _ => return None,
                }
            };
            let Some(arg_list) = node
                .children()
                .filter(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
                .last()
            else {
                return Some(base);
            };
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
                        args.push(kw.to_string());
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
            Some(format!("{base}<{}>", args.join(",")))
        }
        _ => None,
    }
}

/// The text of a written type's type arguments, the part [`erased_text`]
/// takes off.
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

/// Whether a `MODIFIER_LIST` child of `node` holds the keyword `kind`.
fn has_modifier(node: &SyntaxNode, kind: SyntaxKind) -> bool {
    node.children()
        .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .is_some_and(|ml| ml.children_with_tokens().any(|t| t.kind() == kind))
}

/// The rank of the access a declaration's modifiers give it, `public`
/// highest.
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

/// J14012 for a record's canonical constructor (JLS 8.10.4): a compact one,
/// written without a parameter list, or one whose parameter types are the
/// components' in order. It must give no less access than the record, take
/// no type parameters, declare no `throws`, invoke no other constructor, and
/// name its parameters as the components are named; a compact one returns
/// nowhere. javac reports the first rule broken at the constructor's name,
/// and a parameter typed other than its component at that parameter.
fn canonical_constructor_rules(
    record: &SyntaxNode,
    ctor: &SyntaxNode,
    components: &[Component],
    erasure_of: &dyn Fn(&SyntaxNode) -> Option<String>,
    canonical_of: &dyn Fn(&SyntaxNode) -> Option<String>,
    out: &mut Vec<Diagnostic>,
) {
    let param_list = ctor.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST);
    let param_nodes: Vec<SyntaxNode> = param_list
        .iter()
        .flat_map(|pl| pl.children())
        .filter(|c| c.kind() == SyntaxKind::PARAM)
        .collect();
    let erasures: Vec<Option<String>> = param_nodes.iter().map(erasure_of).collect();
    let params: Option<Vec<(Option<SmolStr>, Option<String>)>> = param_list.as_ref().map(|_| {
        param_nodes
            .iter()
            .map(|p| {
                let mut ty = type_child_text(p);
                if p.children_with_tokens()
                    .any(|c| c.kind() == SyntaxKind::ELLIPSIS)
                    && let Some(t) = ty.as_mut()
                {
                    t.push_str("[]");
                }
                (decl_name(p), ty)
            })
            .collect()
    });
    let compact = params.is_none();
    let body = ctor.children().find(|c| c.kind() == SyntaxKind::BLOCK);
    let range = ctor
        .children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .map_or_else(|| ctor.text_range(), |n| n.text_range());
    // The first parameter whose type isn't exactly its component's, the
    // construct javac reports that rule at.
    let mut mistyped: Option<rowan::TextRange> = None;
    if let Some(params) = &params {
        // A constructor whose parameter types erase to the components' is
        // the canonical one (JLS 8.10.4), and must then give them exactly.
        let canonical = params.len() == components.len()
            && params.iter().zip(&erasures).zip(components).all(
                |(((_, ty), erasure), component)| {
                    ty.as_deref()
                        .is_some_and(|ty| component.erases_alike(ty, erasure.as_deref()))
                },
            );
        if !canonical {
            non_canonical_constructor_rules(record, body.as_ref(), range, out);
            return;
        }
        mistyped = params
            .iter()
            .zip(&erasures)
            .zip(&param_nodes)
            .zip(components)
            .find(|((((_, ty), erasure), node), component)| {
                !ty.as_deref().is_some_and(|ty| {
                    component.is_exactly(ty, erasure.as_deref(), canonical_of(node).as_deref())
                })
            })
            .map(|((_, node), _)| node.text_range());
    }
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
    } else if params.as_ref().is_some_and(|params| {
        params
            .iter()
            .zip(components)
            .any(|((name, _), component)| name.as_ref() != Some(&component.name))
    }) {
        Some(DiagnosticKind::CanonicalConstructorParameterNames)
    } else if compact && body.as_ref().is_some_and(returns_from) {
        Some(DiagnosticKind::CompactConstructorReturns)
    } else {
        None
    };
    let Some(kind) = kind else {
        return;
    };
    out.push(Diagnostic::new(kind, mistyped.unwrap_or(range)));
}

/// A type as written, with its type arguments taken off: the text of its
/// erasure for a class type.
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

/// J14026 for a record constructor that isn't canonical: its body must
/// begin by invoking another constructor with `this(...)` (JLS 8.10.4), so
/// the canonical one initializes every component.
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

/// Whether a constructor body holds a `return` of its own, outside lambdas
/// and nested class bodies.
fn returns_from(body: &SyntaxNode) -> bool {
    body.children().any(|c| match c.kind() {
        SyntaxKind::RETURN_STMT => true,
        SyntaxKind::LAMBDA_EXPR | SyntaxKind::CLASS_BODY => false,
        _ => returns_from(&c),
    })
}

/// The `IDENT` inside a `NAME` node.
fn decl_name_from_name(name_node: &SyntaxNode) -> Option<SmolStr> {
    name_node
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

// ── J14025 ImplicitClassWithoutMain ──────────────────────────────────────

/// Whether `method` is a main method a launcher can start (JLS 12.1.4): not
/// private, named `main`, returning `void`, taking nothing or one `String`
/// array.
fn is_launchable_main(method: &SyntaxNode) -> bool {
    // A compact source file's top-level method carries its name as a bare
    // identifier token, a member's as a `NAME` node.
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
        return false;
    }
    let params: Vec<SyntaxNode> = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .into_iter()
        .flat_map(|pl| pl.children())
        .filter(|c| c.kind() == SyntaxKind::PARAM)
        .collect();
    match params.as_slice() {
        [] => true,
        [param] => {
            let Some(ty) = type_child_text(param) else {
                return false;
            };
            let varargs = param
                .children_with_tokens()
                .any(|c| c.kind() == SyntaxKind::ELLIPSIS);
            let element = if varargs {
                Some(ty.as_str())
            } else {
                ty.strip_suffix("[]")
            };
            matches!(element, Some("String" | "java.lang.String"))
        }
        _ => false,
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

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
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
            .any(|m| is_launchable_main(&m))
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

// ── J14015, J14037–J14040 permits clause ──────────────────────────────────────────

/// J14015 — a `permits` entry that is the sealed type itself, or a type that
/// does not directly extend/implement it.
pub struct InvalidPermitsClauseCheck;

impl SemanticCheck for InvalidPermitsClauseCheck {
    fn name(&self) -> &'static str {
        "InvalidPermitsClauseCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PermitsClauseOnUnsealedType,
            DiagnosticKind::PermitsTypeVariable,
            DiagnosticKind::PermitsEntryDuplicated,
            DiagnosticKind::PermitsSelf,
            DiagnosticKind::PermitsNonSubtype,
            DiagnosticKind::PermittedSubtypeInOtherPackage,
            DiagnosticKind::PermittedSubtypeInOtherModule,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InvalidPermitsClauseVisitor)
    }
}

struct InvalidPermitsClauseVisitor;

impl SemanticVisitor for InvalidPermitsClauseVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::PERMITS_LIST]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // A release without sealed classes reads no clause, so nothing in it
        // is checked; the validator reports what javac does there.
        if !super::permits_clause_parsed(cx) {
            return;
        }
        // The sealed type is the declaration enclosing this permits list.
        let Some(owner_decl) = node.parent() else {
            return;
        };
        let Some(owner_name) = decl_name(&owner_decl) else {
            return;
        };
        // Only a sealed class or interface may list what it permits
        // (JLS 8.1.6), and javac reports the clause once.
        let Some(owner_tid) = declared_class(cx, &owner_decl) else {
            return;
        };
        // A member of a local class may itself be sealed. Its declaration
        // belongs to the enclosing body, outside the file's item tree.
        let Some(modifiers) = vlie_hir_queries::local_class_item(cx.db(), owner_tid)
            .map(|class| class.modifiers)
            .or_else(|| class_item_of(cx, owner_tid).map(|class| class.modifiers))
        else {
            return;
        };
        // The whole clause is out of place on a type that isn't sealed, and
        // javac reports it at `permits`.
        if !modifiers.is_sealed() {
            if node.children().any(|c| c.kind() == SyntaxKind::CLASS_TYPE) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::PermitsClauseOnUnsealedType,
                    clause_range(node),
                    [owner_name],
                ));
            }
            return;
        }
        let mut seen = rustc_hash::FxHashSet::default();
        for ty in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        {
            // The whole entry names the type, `Ingredient.Item` included, not
            // only its first identifier.
            let permitted = vlie_item_tree::java_type_ref(&ty);
            let vlie_item_tree::TypeRef::Named {
                name, qualifier, ..
            } = permitted.unannotated()
            else {
                continue;
            };
            let pname = SmolStr::new(name.as_str());
            if qualifier.is_empty()
                && let TypeNameAt::TypeVar(var) =
                    type_name_at(cx.db(), &cx.import_map(), &ty, &pname)
            {
                // One a static context cuts off is J07001's.
                if !super::context::is_cut_off(&ty, &var) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::PermitsTypeVariable,
                        ty.text_range(),
                        [pname],
                    ));
                }
                continue;
            }
            let Some(ptid) = cx.resolve_type_ref_at(&ty, &permitted) else {
                continue;
            };
            // A type permitted twice (javac's `is.duplicated`).
            let duplicated = !seen.insert(ptid);
            let invalid = if duplicated {
                Some(DiagnosticKind::PermitsEntryDuplicated)
            } else if ptid == owner_tid {
                Some(DiagnosticKind::PermitsSelf)
            } else if let Some(pitem) = class_item_of(cx, ptid) {
                // Must directly extend/implement the sealed owner.
                let direct = pitem
                    .superclass
                    .iter()
                    .chain(pitem.interfaces.iter())
                    .any(|sref| {
                        vlie_name_resolution::resolve_supertype_ref(cx.db(), ptid, sref)
                            == Some(owner_tid)
                    });
                (!direct).then_some(DiagnosticKind::PermitsNonSubtype)
            } else {
                None // unresolved permitted type — stay silent.
            };
            if let Some(kind) = invalid {
                out.push(Diagnostic::with_args(kind, ty.text_range(), [pname]));
            } else if let Some(kind) = permitted_elsewhere(cx, owner_tid, ptid) {
                out.push(Diagnostic::with_args(kind, ty.text_range(), [pname]));
            }
        }
    }
}

/// Where a permitted subtype `permitted` lies that a sealed type `sealed`
/// can't reach (JLS 8.1.6): in another named module, or, both being in the
/// unnamed module, in another package. `None` when it is reachable, or when
/// either type's module isn't known, as a class file's isn't.
fn permitted_elsewhere(
    cx: &SemanticContext<'_>,
    sealed: vlie_salsa::TypeId<'_>,
    permitted: vlie_salsa::TypeId<'_>,
) -> Option<DiagnosticKind> {
    let db = cx.db();
    let file_of = |tid: vlie_salsa::TypeId<'_>| match tid.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => db.lookup_file(file),
        _ => None,
    };
    let (sealed_file, permitted_file) = (file_of(sealed)?, file_of(permitted)?);
    let graph = crate::module_graph::module_graph(db);
    let named_module = |sf: vlie_salsa::SourceFile| -> Option<SmolStr> {
        if let Some(vlie_salsa::ModulePlacement::Patch { name }) = db
            .module_placements()
            .and_then(|p| p.by_file(db).get(&sf.file_id(db)))
        {
            return Some(name.clone());
        }
        graph
            .owning_module_index(db, sf)
            .map(|idx| graph.modules[idx].name.clone())
    };
    match (named_module(sealed_file), named_module(permitted_file)) {
        (Some(a), Some(b)) if a != b => Some(DiagnosticKind::PermittedSubtypeInOtherModule),
        (None, None) if sealed.fqn(db).package != permitted.fqn(db).package => {
            Some(DiagnosticKind::PermittedSubtypeInOtherPackage)
        }
        _ => None,
    }
}

// ── J14017 SealedTypeWithoutSubtypes, J14018 PermittedSubtypeNotClosed ──

/// The structural sealed rules of JLS 8.1.1.2 and 9.1.1.4, read from the
/// permitted list: a sealed type must permit a subtype (J14017), and a class
/// or interface it permits must close the hierarchy again as `final`,
/// `sealed` or `non-sealed` (J14018), a record or enum being implicitly
/// final and an interface never final.
pub struct SealedStructureCheck;

impl SemanticCheck for SealedStructureCheck {
    fn name(&self) -> &'static str {
        "SealedStructureCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::SealedTypeWithoutSubtypes,
            DiagnosticKind::PermittedSubtypeNotClosed,
            DiagnosticKind::NonSealedWithoutSealedSupertype,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SealedStructureVisitor)
    }
}

struct SealedStructureVisitor;

impl SemanticVisitor for SealedStructureVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(cname) = decl_name(node) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        // Each rule here is the declaration's.
        let header = declaration_header(node);
        let from = cx.file().file_id(cx.db());
        // Only a sealed type without a `permits` clause can permit nothing,
        // because javac infers its subtypes from the compilation unit; one
        // that names its subtypes has J14015 or J06007 for a name that is
        // wrong, never this.
        let declares_permits = node
            .children()
            .any(|c| c.kind() == SyntaxKind::PERMITS_LIST);
        let permits_nothing = if super::permits_clause_parsed(cx) {
            !declares_permits
                && vlie_name_resolution::permitted_subtypes(cx.db(), tid, from)
                    .is_some_and(|permitted| permitted.is_empty())
        } else {
            // javac reports the `sealed` modifier of such a release and still
            // keeps it, but reads no clause, so the type permits what its
            // compilation unit implies, whatever the clause names.
            cls.modifiers.is_sealed() && implied_permits_of(cx, tid).is_empty()
        };
        if permits_nothing {
            out.push(at_declaration_keyword(
                Diagnostic::with_args(
                    DiagnosticKind::SealedTypeWithoutSubtypes,
                    header,
                    [SmolStr::new(cname.as_str())],
                ),
                node,
            ));
        }
        // `non-sealed` needs a sealed direct supertype (JLS 8.1.1.2); one
        // that doesn't resolve could be sealed, so it reports nothing.
        if cls
            .modifiers
            .contains(vlie_item_tree::Modifiers::NON_SEALED)
        {
            let supers: Vec<Option<vlie_salsa::TypeId<'_>>> = cls
                .superclass
                .iter()
                .chain(cls.interfaces.iter())
                .map(|sref| vlie_name_resolution::resolve_supertype_ref(cx.db(), tid, sref))
                .collect();
            let none_sealed = supers.iter().all(|s| {
                s.is_some_and(|sid| {
                    vlie_name_resolution::permitted_subtypes(cx.db(), sid, from).is_none()
                })
            });
            if none_sealed {
                out.push(at_declaration_keyword(
                    Diagnostic::with_args(
                        DiagnosticKind::NonSealedWithoutSealedSupertype,
                        header,
                        [SmolStr::new(cname.as_str())],
                    ),
                    node,
                ));
            }
        }
        let closed = cls.modifiers.contains(vlie_item_tree::Modifiers::SEALED)
            || cls
                .modifiers
                .contains(vlie_item_tree::Modifiers::NON_SEALED)
            || (node.kind() == SyntaxKind::CLASS_DECL
                && cls.modifiers.contains(vlie_item_tree::Modifiers::FINAL));
        if closed {
            return;
        }
        let extends_permitting_sealed = cls
            .superclass
            .iter()
            .chain(cls.interfaces.iter())
            .filter_map(|sref| vlie_name_resolution::resolve_supertype_ref(cx.db(), tid, sref))
            .any(|sid| {
                vlie_name_resolution::permitted_subtypes(cx.db(), sid, from)
                    .is_some_and(|permitted| permitted.contains(&tid))
            });
        if extends_permitting_sealed {
            out.push(at_declaration_keyword(
                Diagnostic::with_args(
                    DiagnosticKind::PermittedSubtypeNotClosed,
                    header,
                    [SmolStr::new(cname.as_str())],
                ),
                node,
            ));
        }
    }
}

// ── J14022 EnumDeclaresFinalize, J14024 LocalClassExtendsSealed ──────────

/// J14022 for an enum's own `finalize()` (JLS 8.9.2), and J14024 for a local
/// or anonymous class whose direct supertype is sealed (JLS 8.1.1.2, 15.9.5).
/// A supertype that doesn't resolve reports nothing.
pub struct LocalAndEnumClassRulesCheck;

impl SemanticCheck for LocalAndEnumClassRulesCheck {
    fn name(&self) -> &'static str {
        "LocalAndEnumClassRulesCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::EnumDeclaresFinalize,
            DiagnosticKind::LocalClassExtendsSealed,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(LocalAndEnumClassRulesVisitor)
    }
}

struct LocalAndEnumClassRulesVisitor;

impl SemanticVisitor for LocalAndEnumClassRulesVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::ENUM_DECL,
            SyntaxKind::CLASS_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::NEW_EXPR,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.kind() == SyntaxKind::ENUM_DECL {
            enum_finalize(node, out);
        }
        // The supertype names this class or creation writes, and the class
        // declaration the rule is about, which javac reports at a local
        // class's `class` keyword and at an anonymous class's body.
        let (supertypes, at): (Vec<SyntaxNode>, rowan::TextRange) = match node.kind() {
            SyntaxKind::NEW_EXPR => {
                let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::CLASS_BODY)
                else {
                    return;
                };
                let supertypes = node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                    .take(1)
                    .collect();
                (supertypes, body.text_range())
            }
            _ if node.parent().is_some_and(|p| p.kind() == SyntaxKind::BLOCK) => {
                let supertypes = node
                    .children()
                    .filter(|c| {
                        matches!(
                            c.kind(),
                            SyntaxKind::SUPER_CLASS
                                | SyntaxKind::EXTENDS_LIST
                                | SyntaxKind::IMPLEMENTS_LIST
                        )
                    })
                    .flat_map(|l| l.children())
                    .filter(|c| c.kind() == SyntaxKind::CLASS_TYPE)
                    .collect();
                (supertypes, declaration_header(node))
            }
            _ => return,
        };
        let from = cx.file().file_id(cx.db());
        for ty in supertypes {
            let type_ref = vlie_item_tree::java_type_ref(&ty);
            let Some(sid) = cx.resolve_type_ref_at(&ty, &type_ref) else {
                continue;
            };
            if vlie_name_resolution::permitted_subtypes(cx.db(), sid, from).is_none() {
                continue;
            }
            let sname = sid
                .fqn(cx.db())
                .class_path
                .last()
                .cloned()
                .unwrap_or_default();
            // A local class's error stands at its keyword, an anonymous
            // class's at the start of its body.
            let diagnostic =
                Diagnostic::with_args(DiagnosticKind::LocalClassExtendsSealed, at, [sname]);
            out.push(if node.kind() == SyntaxKind::NEW_EXPR {
                diagnostic
            } else {
                at_declaration_keyword(diagnostic, node)
            });
        }
    }
}

fn is_finalizer(name: &str, no_params: bool) -> bool {
    no_params && name == "finalize"
}

/// Class-kind errors take precedence over checking an illegal finalizer
/// or a synthesized accessor for an invalid component as an override.
pub fn valid_override_declaration(
    class: &vlie_item_tree::ClassItem,
    method: &vlie_item_tree::FunctionItem,
) -> bool {
    match class.kind {
        vlie_item_tree::ClassKind::Enum => {
            !is_finalizer(method.name.as_str(), method.params.is_empty())
        }
        vlie_item_tree::ClassKind::Record if method.ast_id == class.ast_id => {
            !OBJECT_NO_ARG_METHODS.contains(&method.name.as_str())
        }
        _ => true,
    }
}

/// J14022 for a `finalize()` declared in `enum_decl`'s own body.
fn enum_finalize(enum_decl: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let methods = enum_decl
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::ENUM_BODY | SyntaxKind::CLASS_BODY))
        .flat_map(|b| b.children())
        .filter(|m| m.kind() == SyntaxKind::METHOD_DECL);
    for method in methods {
        let Some(name) = method.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            continue;
        };
        let no_params = method
            .children()
            .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
            .is_none_or(|pl| !pl.children().any(|c| c.kind() == SyntaxKind::PARAM));
        if is_finalizer(&source_text(&name), no_params) {
            out.push(Diagnostic::new(
                DiagnosticKind::EnumDeclaresFinalize,
                name.text_range(),
            ));
        }
    }
}

// ── J14016 IllegalSealedSubtype ──────────────────────────────────────────

/// J14016 — a class whose `extends`/`implements` reaches a `sealed` supertype
/// that does not list it in its `permits` clause.
pub struct IllegalSealedSubtypeCheck;

impl SemanticCheck for IllegalSealedSubtypeCheck {
    fn name(&self) -> &'static str {
        "IllegalSealedSubtypeCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::IllegalSealedSubtype]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(IllegalSealedSubtypeVisitor)
    }
}

struct IllegalSealedSubtypeVisitor;

impl SemanticVisitor for IllegalSealedSubtypeVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::CLASS_DECL, SyntaxKind::INTERFACE_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(cname) = decl_name(node) else {
            return;
        };
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(cls) = class_item_of(cx, tid) else {
            return;
        };
        // The declaration may not extend the sealed type.
        let header = declaration_header(node);
        for sref in cls.superclass.iter().chain(cls.interfaces.iter()) {
            let Some(sid) = vlie_name_resolution::resolve_supertype_ref(cx.db(), tid, sref) else {
                continue;
            };
            let from = cx.file().file_id(cx.db());
            let Some(permitted) = vlie_name_resolution::permitted_subtypes(cx.db(), sid, from)
            else {
                continue;
            };
            if !permitted.contains(&tid) {
                let sname = sid
                    .fqn(cx.db())
                    .class_path
                    .last()
                    .cloned()
                    .unwrap_or_else(|| SmolStr::new("<sealed>"));
                out.push(at_declaration_keyword(
                    Diagnostic::with_args(
                        DiagnosticKind::IllegalSealedSubtype,
                        header,
                        [SmolStr::new(cname.as_str()), sname],
                    ),
                    node,
                ));
            }
        }
    }
}
