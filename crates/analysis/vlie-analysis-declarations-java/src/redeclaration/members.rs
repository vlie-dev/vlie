// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Intra-class and intra-body member, local-variable, record-component, and
//! type-parameter-bound cycle redeclaration checks (JLS 6.3, 6.4, 8.3, 8.4).

use std::collections::hash_map::Entry;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::positioning::declaration_header;
use vlie_parse_queries::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use crate::class_kind::OBJECT_NO_ARG_METHODS;
use crate::semantic::common::ident_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

use super::TYPE_DECL_KINDS;
use super::signatures::{DeclarationSignatures, written_signature};

/// J05005 to J05008, J05014, J13001 — duplicate variables, fields, methods,
/// record components, type parameters, enclosing-type name clashes, and
/// cyclic type-variable bounds.
pub struct MemberRedeclarationCheck;

impl SemanticCheck for MemberRedeclarationCheck {
    fn name(&self) -> &'static str {
        "MemberRedeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::VariableAlreadyDefined,
            DiagnosticKind::FieldAlreadyDefined,
            DiagnosticKind::MethodAlreadyDefined,
            DiagnosticKind::ArrayAndVarargs,
            DiagnosticKind::DuplicateRecordComponent,
            DiagnosticKind::TypeParameterAlreadyDefined,
            DiagnosticKind::TypeAlreadyDefinedInUnit,
            DiagnosticKind::CyclicInheritance,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(MemberRedeclarationVisitor)
    }
}

struct MemberRedeclarationVisitor;

impl SemanticVisitor for MemberRedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_BODY,
            SyntaxKind::ENUM_BODY,
            SyntaxKind::TYPE_PARAM_LIST,
            SyntaxKind::METHOD_DECL,
            SyntaxKind::CONSTRUCTOR_DECL,
            SyntaxKind::INITIALIZER_BLOCK,
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        match node.kind() {
            SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY => {
                fields_and_methods(node, cx, out);
            }
            SyntaxKind::TYPE_PARAM_LIST => {
                bound_cycles(node, out);
                let mut seen = FxHashSet::default();
                for tp in node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM)
                {
                    let Some(name) = tp.children().find(|c| c.kind() == SyntaxKind::NAME) else {
                        continue;
                    };
                    let Some(text) = ident_text(&name) else {
                        continue;
                    };
                    if !seen.insert(text.clone()) {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::TypeParameterAlreadyDefined,
                            name.text_range(),
                            [SmolStr::new(text)],
                        ));
                    }
                }
            }
            SyntaxKind::METHOD_DECL
            | SyntaxKind::CONSTRUCTOR_DECL
            | SyntaxKind::INITIALIZER_BLOCK => local_variables(node, out),
            SyntaxKind::RECORD_DECL => {
                named_like_an_enclosing_type(node, out);
                record_components(node, out);
            }
            _ => named_like_an_enclosing_type(node, out),
        }
    }
}

fn bound_cycles(list: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let params: Vec<_> = list
        .children()
        .filter(|child| child.kind() == SyntaxKind::TYPE_PARAM)
        .filter_map(|param| {
            let name = param
                .children()
                .find(|child| child.kind() == SyntaxKind::NAME)?;
            Some((ident_text(&name)?, name.text_range(), param))
        })
        .collect();
    let mut names = FxHashMap::default();
    for (index, (name, _, _)) in params.iter().enumerate() {
        names.entry(name.as_str()).or_insert(index);
    }
    let edges: Vec<Vec<usize>> = params
        .iter()
        .map(|(_, _, param)| {
            param
                .children()
                .filter(|child| child.kind() == SyntaxKind::TYPE_BOUND)
                .flat_map(|bound| bound.children())
                .filter(|ty| ty.kind() == SyntaxKind::CLASS_TYPE)
                .filter_map(|ty| {
                    if ty
                        .children()
                        .any(|child| child.kind() == SyntaxKind::TYPE_ARG_LIST)
                    {
                        return None;
                    }
                    let mut refs = ty
                        .children()
                        .filter(|child| child.kind() == SyntaxKind::NAME_REF);
                    let name = ident_text(&refs.next()?)?;
                    refs.next()
                        .is_none()
                        .then(|| names.get(name.as_str()).copied())
                        .flatten()
                })
                .collect()
        })
        .collect();
    for (root, repeated) in bound_cycle_roots(edges.len(), |index| edges[index].iter().copied()) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::CyclicInheritance,
            params[root].1,
            [SmolStr::new(&params[repeated].0)],
        ));
    }
}

/// Visit each bound edge once. A depth-first walk records the first back
/// edge it sees for that root; all reached variables are then settled.
/// Independent roots can report independent cycles without traversing
/// already settled bound chains. The successor provider is called once
/// per vertex, and yields neighboring vertex indices in declaration order.
///
/// # Panics
///
/// Panics if a successor is outside `0..vertex_count`.
pub fn bound_cycle_roots<I>(
    vertex_count: usize,
    mut successors: impl FnMut(usize) -> I,
) -> Vec<(usize, usize)>
where
    I: DoubleEndedIterator<Item = usize>,
{
    #[derive(Copy, Clone, PartialEq, Eq)]
    enum State {
        Unseen,
        Active,
        Done,
    }
    enum Step {
        Enter(usize),
        Leave(usize),
    }
    let mut states = vec![State::Unseen; vertex_count];
    let mut work = Vec::new();
    let mut cycles = Vec::new();
    for root in 0..vertex_count {
        if states[root] != State::Unseen {
            continue;
        }
        work.push(Step::Enter(root));
        let mut repeated = None;
        while let Some(step) = work.pop() {
            match step {
                Step::Leave(index) => states[index] = State::Done,
                Step::Enter(index) => match states[index] {
                    State::Done => {}
                    State::Active => {
                        repeated.get_or_insert(index);
                    }
                    State::Unseen => {
                        states[index] = State::Active;
                        work.push(Step::Leave(index));
                        work.extend(successors(index).rev().map(Step::Enter));
                    }
                },
            }
        }
        if let Some(repeated) = repeated {
            cycles.push((root, repeated));
        }
    }
    cycles
}

fn record_components(record: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut first = FxHashMap::default();
    let mut repeated = Vec::new();
    for component in vlie_parse_queries::ast::java::RecordDecl::cast(record.clone())
        .into_iter()
        .flat_map(|record| record.components())
    {
        let Some(name) = component.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            continue;
        };
        let Some(text) = ident_text(&name) else {
            continue;
        };
        match first.entry(text) {
            Entry::Vacant(slot) => {
                slot.insert(Some(component));
            }
            Entry::Occupied(mut entry) => {
                let text = SmolStr::new(entry.key());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::DuplicateRecordComponent,
                    name.text_range(),
                    [text.clone()],
                ));
                if let Some(component) = entry.get_mut().take() {
                    repeated.push((text, component));
                }
            }
        }
    }
    if repeated.is_empty() {
        return;
    }
    let accessors = accessor_names(record);
    for (text, component) in repeated {
        if OBJECT_NO_ARG_METHODS.contains(&text.as_str()) || accessors.contains(text.as_str()) {
            continue;
        }
        let Some(ty) = component.children().find(|c| is_type_node(c.kind())) else {
            continue;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::DuplicateRecordComponent,
            ty.text_range(),
            [text],
        ));
    }
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::ARRAY_TYPE | SyntaxKind::CLASS_TYPE | SyntaxKind::PRIMITIVE_TYPE
    )
}

fn accessor_names(record: &SyntaxNode) -> FxHashSet<String> {
    record
        .children()
        .filter(|child| child.kind() == SyntaxKind::CLASS_BODY)
        .flat_map(|body| body.children())
        .filter(|method| method.kind() == SyntaxKind::METHOD_DECL)
        .filter(|method| {
            method
                .children()
                .find(|child| child.kind() == SyntaxKind::PARAM_LIST)
                .is_some_and(|params| {
                    !params
                        .children()
                        .any(|param| param.kind() == SyntaxKind::PARAM)
                })
        })
        .filter_map(|method| {
            method
                .children()
                .find(|child| child.kind() == SyntaxKind::NAME)
        })
        .filter_map(|name| ident_text(&name))
        .collect()
}

fn named_like_an_enclosing_type(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
        return;
    };
    let Some(name) = ident_text(&name_node) else {
        return;
    };
    let clashes = node.ancestors().skip(1).any(|a| {
        TYPE_DECL_KINDS.contains(&a.kind())
            && a.children()
                .find(|c| c.kind() == SyntaxKind::NAME)
                .and_then(|n| ident_text(&n))
                .is_some_and(|n| n == name)
    });
    if clashes {
        out.push(Diagnostic::with_args(
            DiagnosticKind::TypeAlreadyDefinedInUnit,
            declaration_header(node),
            [SmolStr::new(&name)],
        ));
    }
}

struct PriorSignature {
    node: SyntaxNode,
    written: String,
    varargs: bool,
}

fn fields_and_methods(body: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    let mut fields = FxHashSet::default();
    let mut methods: FxHashMap<(String, usize), Vec<PriorSignature>> = FxHashMap::default();
    let mut signatures = DeclarationSignatures::new(cx, body.parent());
    for member in body.children() {
        match member.kind() {
            SyntaxKind::ENUM_CONSTANT | SyntaxKind::FIELD_DECL => {
                let names: Vec<SyntaxNode> = if member.kind() == SyntaxKind::ENUM_CONSTANT {
                    member
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::NAME)
                        .take(1)
                        .collect()
                } else {
                    member
                        .children()
                        .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
                        .filter_map(|d| d.children().find(|c| c.kind() == SyntaxKind::NAME))
                        .collect()
                };
                for name in names {
                    let Some(text) = ident_text(&name) else {
                        continue;
                    };
                    if !fields.insert(text.clone()) {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::FieldAlreadyDefined,
                            name.text_range(),
                            [SmolStr::new(text)],
                        ));
                    }
                }
            }
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL => {
                let Some(name) = member.children().find(|c| c.kind() == SyntaxKind::NAME) else {
                    continue;
                };
                let Some(text) = ident_text(&name) else {
                    continue;
                };
                let Some(signature) = written_signature(&member, cx) else {
                    continue;
                };
                let arity = member
                    .children()
                    .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
                    .into_iter()
                    .flat_map(|list| list.children())
                    .filter(|p| {
                        p.kind() == SyntaxKind::PARAM
                            && !p
                                .children_with_tokens()
                                .any(|e| e.kind() == SyntaxKind::THIS_KW)
                    })
                    .count();
                let key = if member.kind() == SyntaxKind::CONSTRUCTOR_DECL {
                    "<init>".to_owned()
                } else {
                    text.clone()
                };
                let varargs = takes_varargs(&member);
                let prior = methods.entry((key, arity)).or_default();
                let implicit_enum = member.kind() == SyntaxKind::METHOD_DECL
                    && signatures.implicit_enum_conflict(&member, &text)
                        == Some(DiagnosticKind::MethodAlreadyDefined);
                let seen = if implicit_enum {
                    Some(false)
                } else {
                    prior
                        .iter()
                        .find(|earlier| {
                            signatures.matches(&earlier.node, &earlier.written, &member, &signature)
                        })
                        .map(|earlier| earlier.varargs)
                };
                if let Some(seen_varargs) = seen {
                    let kind = if seen_varargs != varargs {
                        DiagnosticKind::ArrayAndVarargs
                    } else {
                        DiagnosticKind::MethodAlreadyDefined
                    };
                    out.push(Diagnostic::with_args(
                        kind,
                        name.text_range(),
                        [SmolStr::new(&text)],
                    ));
                } else {
                    prior.push(PriorSignature {
                        node: member,
                        written: signature,
                        varargs,
                    });
                }
            }
            _ => {}
        }
    }
}

fn takes_varargs(method: &SyntaxNode) -> bool {
    method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)
        .and_then(|params| {
            params
                .children()
                .filter(|c| c.kind() == SyntaxKind::PARAM)
                .last()
        })
        .is_some_and(|last| {
            last.children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::ELLIPSIS)
        })
}

struct LocalDecl {
    name: String,
    at: rowan::TextRange,
    scope: rowan::TextRange,
}

fn local_variables(owner: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut decls: Vec<LocalDecl> = Vec::new();
    collect_locals(owner, &mut decls);
    decls.sort_by_key(|d| d.at.start());
    let mut active: FxHashMap<&str, Vec<rowan::TextRange>> = FxHashMap::default();
    for later in &decls {
        let scopes = active.entry(later.name.as_str()).or_default();
        scopes.retain(|scope| scope.end() > later.at.start());
        let clashes = scopes
            .iter()
            .any(|scope| scope.start() <= later.at.start() && later.at.end() <= scope.end());
        scopes.push(later.scope);
        if clashes {
            out.push(Diagnostic::with_args(
                DiagnosticKind::VariableAlreadyDefined,
                later.at,
                [SmolStr::new(&later.name)],
            ));
        }
    }
}

fn for_each_body_start(for_each: &SyntaxNode) -> rowan::TextSize {
    for_each
        .children_with_tokens()
        .find(|e| e.kind() == SyntaxKind::R_PAREN)
        .map_or_else(|| for_each.text_range().end(), |rp| rp.text_range().end())
}

fn collect_locals(owner: &SyntaxNode, decls: &mut Vec<LocalDecl>) {
    use SyntaxKind::*;
    let mut walk = owner.preorder();
    walk.next();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(child) = event else {
            continue;
        };

        match child.kind() {
            CLASS_BODY | CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL
            | ANNOTATION_DECL => {
                walk.skip_subtree();
                continue;
            }
            LOCAL_VAR_DECL => {
                let scope_end = match child.parent().map(|p| p.kind()) {
                    Some(FOR_STMT) => child.parent().map(|p| p.text_range().end()),
                    Some(RESOURCE_LIST) => child
                        .parent()
                        .and_then(|p| p.parent())
                        .and_then(|t| t.children().find(|c| c.kind() == BLOCK))
                        .or_else(|| child.parent())
                        .map(|b| b.text_range().end()),
                    Some(SWITCH_CASE) => child
                        .parent()
                        .and_then(|p| p.parent())
                        .filter(|b| b.kind() == SWITCH_BODY)
                        .or_else(|| child.parent())
                        .map(|b| b.text_range().end()),
                    _ => child.parent().map(|p| p.text_range().end()),
                };
                for name in child
                    .children()
                    .filter(|c| c.kind() == DECLARATOR)
                    .filter_map(|d| d.children().find(|c| c.kind() == NAME))
                {
                    if let (Some(text), Some(end)) = (ident_text(&name), scope_end) {
                        let at = name.text_range();
                        push_local(decls, text, at, at.start(), end);
                    }
                }
            }
            PARAM => {
                if let Some(name) = child.children().find(|c| c.kind() == NAME)
                    && let Some(text) = ident_text(&name)
                    && let Some(scope_owner) = child.ancestors().skip(1).find(|a| {
                        matches!(a.kind(), LAMBDA_EXPR | FOR_EACH_STMT | CATCH_CLAUSE) || a == owner
                    })
                {
                    let at = name.text_range();
                    let start = if scope_owner.kind() == FOR_EACH_STMT {
                        for_each_body_start(&scope_owner)
                    } else {
                        at.start()
                    };
                    push_local(decls, text, at, start, scope_owner.text_range().end());
                }
            }
            FOR_EACH_STMT => {
                if let Some(name) = child.children().find(|c| c.kind() == NAME)
                    && let Some(text) = ident_text(&name)
                {
                    let at = name.text_range();
                    push_local(
                        decls,
                        text,
                        at,
                        for_each_body_start(&child),
                        child.text_range().end(),
                    );
                }
            }
            CATCH_CLAUSE | LAMBDA_EXPR => {
                if let Some(name) = child.children().find(|c| c.kind() == NAME)
                    && let Some(text) = ident_text(&name)
                {
                    let at = name.text_range();
                    push_local(decls, text, at, at.start(), child.text_range().end());
                }
            }
            _ => {}
        }
    }
}

fn push_local(
    decls: &mut Vec<LocalDecl>,
    name: String,
    at: rowan::TextRange,
    start: rowan::TextSize,
    end: rowan::TextSize,
) {
    if name == "_" {
        return;
    }
    decls.push(LocalDecl {
        name,
        at,
        scope: rowan::TextRange::new(start, end.max(start)),
    });
}
