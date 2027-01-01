// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Redeclaration & conflict semantic checks (theme `EJ05`).
//!
//! Purely structural over the CST: two type declarations that share an enclosing
//! scope and a simple name collide, regardless of what they resolve to. No
//! resolution or type information is required, but the check lives in the
//! semantic analysis (not the syntax analysis) because it reasons about the
//! *set* of sibling declarations rather than a single node in isolation.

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

/// The Java type-declaration syntax kinds that introduce a named type into their
/// enclosing scope.
const TYPE_DECL_KINDS: &[SyntaxKind] = &[
    SyntaxKind::CLASS_DECL,
    SyntaxKind::INTERFACE_DECL,
    SyntaxKind::ENUM_DECL,
    SyntaxKind::RECORD_DECL,
    SyntaxKind::ANNOTATION_DECL,
];

/// J05002 — two type declarations in the same enclosing scope share a simple
/// name (`class A {} class A {}`, or two nested types named `Inner` in one
/// body). JLS §8.1 / §9.1: a type name must be unique among its siblings. The
/// first declaration is kept; every later duplicate is flagged.
pub struct RedeclarationCheck;

impl SemanticCheck for RedeclarationCheck {
    fn name(&self) -> &'static str {
        "RedeclarationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::TypeAlreadyDefinedInUnit]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(RedeclarationVisitor::default())
    }
}

/// Records, over the traversal, the name range of the first type declaration
/// per `(enclosing scope, simple name)`. The scope is keyed by the parent
/// node's start offset — siblings share a parent, so they land in the same
/// bucket; unrelated scopes never do. Pre-order visiting guarantees the first
/// declaration is recorded before any duplicate, so duplicates are flagged
/// inline, each pointing back at the first (REQ-3420).
#[derive(Default)]
struct RedeclarationVisitor {
    first: FxHashMap<(u32, String), rowan::TextRange>,
}

impl SemanticVisitor for RedeclarationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        TYPE_DECL_KINDS
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let Some(name) = ident_text(&name_node) else {
            return;
        };
        let scope = node
            .parent()
            .map(|p| u32::from(p.text_range().start()))
            .unwrap_or(0);
        match self.first.entry((scope, name.clone())) {
            Entry::Vacant(slot) => {
                slot.insert(name_node.text_range());
            }
            Entry::Occupied(first) => {
                out.push(
                    Diagnostic::with_args(
                        DiagnosticKind::TypeAlreadyDefinedInUnit,
                        declaration_header(node),
                        [SmolStr::new(&name)],
                    )
                    .with_related(
                        cx.file().file_id(cx.db()),
                        *first.get(),
                        "first declared here",
                    ),
                );
            }
        }
    }
}

/// J05013 — two member or top-level types of a file whose binary names
/// (JLS 13.1) are one, `Foo$Bar` beside `Foo { Bar }`, which javac can't
/// write as two class files. The later declaration is reported.
pub struct SameBinaryNameCheck;

impl SemanticCheck for SameBinaryNameCheck {
    fn name(&self) -> &'static str {
        "SameBinaryNameCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::SameBinaryName]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(SameBinaryNameVisitor)
    }
}

struct SameBinaryNameVisitor;

impl SemanticVisitor for SameBinaryNameVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::SOURCE_FILE]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Each member type's binary name with its declaration's name, in
        // document order; a type in a body has a numbered one of its own.
        let mut seen: FxHashMap<String, String> = FxHashMap::default();
        let mut work: Vec<(SyntaxNode, String)> = node
            .children()
            .filter(|c| TYPE_DECL_KINDS.contains(&c.kind()))
            .map(|c| (c, String::new()))
            .collect();
        work.reverse();
        while let Some((decl, outer)) = work.pop() {
            let Some(name_node) = decl.children().find(|c| c.kind() == SyntaxKind::NAME) else {
                continue;
            };
            let Some(name) = ident_text(&name_node) else {
                continue;
            };
            let binary = if outer.is_empty() {
                name.clone()
            } else {
                format!("{outer}${name}")
            };
            if let Some(first) = seen.get(&binary) {
                if *first != name {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::SameBinaryName,
                        declaration_header(&decl),
                        [SmolStr::new(&binary), SmolStr::new(&name)],
                    ));
                }
            } else {
                seen.insert(binary.clone(), name);
            }
            let members: Vec<_> = decl
                .children()
                .filter(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
                .flat_map(|body| body.children())
                .filter(|c| TYPE_DECL_KINDS.contains(&c.kind()))
                .collect();
            for member in members.into_iter().rev() {
                work.push((member, binary.clone()));
            }
        }
    }
}

/// J05005 to J05008 — a variable, field, method or type parameter declared
/// where JLS 6.4 and 8.3 to 8.4 forbid a second of its name: a local,
/// parameter, exception parameter or lambda parameter while an earlier one is
/// in scope, two fields of one name in one class, two methods with the same
/// name and parameter types, and a type parameter listed twice. A nested type
/// named like a type enclosing it is J05002, as two sibling types are.
/// Pattern variables, whose scopes follow from flow, belong to the HIR tier's
/// `PatternRedeclarationCheck`.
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

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        match node.kind() {
            SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY => {
                fields_and_methods(node, out);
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

/// J13001 for type parameters: follow direct variable bounds in declaration
/// order. A cycle is reported at the variable whose bound walk encounters
/// it, naming the repeated variable. A malformed parameterized or array
/// bound is handled by the type-form checks instead.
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
    for (root, repeated) in bound_cycle_roots(&edges) {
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
/// already settled bound chains.
fn bound_cycle_roots(edges: &[Vec<usize>]) -> Vec<(usize, usize)> {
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
    let mut states = vec![State::Unseen; edges.len()];
    let mut work = Vec::new();
    let mut cycles = Vec::new();
    for root in 0..edges.len() {
        if states[root] != State::Unseen {
            continue;
        }
        work.push(Step::Enter(root));
        let mut repeated = None;
        while let Some(step) = work.pop() {
            #[cfg(test)]
            BOUND_WALK_STEPS.set(BOUND_WALK_STEPS.get() + 1);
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
                        work.extend(edges[index].iter().rev().copied().map(Step::Enter));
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

#[cfg(test)]
thread_local! {
    static BOUND_WALK_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// J05014: a record header naming a second component like an earlier one
/// (JLS 8.10.1), and, once per repeated name, the accessor it gives the
/// record a second time.
///
/// javac's `TypeEnter` adds an accessor for each component that has no
/// declared one, and its uniqueness check then reports the second accessor
/// of a name as a method already defined, at the type of the name's first
/// component. A declared accessor, or a name of an argument-less `Object`
/// method, adds none.
fn record_components(record: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut first = FxHashMap::default();
    // Take the first component on its first repetition. The occupied
    // entry still identifies every later duplicate of that name.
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

/// Names of methods with no parameter declared in the record's body,
/// which javac takes as the components' accessors.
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

/// JLS 8.1: a nested type may not share the simple name of a type that
/// encloses it.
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

/// Two fields of one name (J05006), and two methods or constructors with the
/// same signature (J05007, JLS 8.4.2): the same name, type parameters with
/// the same bounds once renamed by position, and the same parameter types
/// written alike under that renaming. Methods whose parameters only erase
/// alike are J13009's. An enum's constants are its fields, and its implicit
/// `values()` and `valueOf(String)` are declared before its body (JLS 8.9.2,
/// 8.9.3), so a body method of either signature is already defined.
fn fields_and_methods(body: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut fields = FxHashSet::default();
    // Each signature seen, and whether its first declaration takes varargs.
    let mut methods = FxHashMap::default();
    if body.kind() == SyntaxKind::ENUM_BODY {
        for implicit in ["values()", "valueOf(String)", "valueOf(java.lang.String)"] {
            methods.insert(implicit.to_owned(), false);
        }
    }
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
                let Some(signature) = written_signature(&member) else {
                    continue;
                };
                // A constructor is no member method (JLS 8.8), so a method
                // named like its class never clashes with one: constructors
                // are keyed apart, by a name no identifier can spell.
                let key = if member.kind() == SyntaxKind::CONSTRUCTOR_DECL {
                    format!("<init>{signature}")
                } else {
                    format!("{text}{signature}")
                };
                let varargs = takes_varargs(&member);
                match methods.get(&key).copied() {
                    // `m(int[])` and `m(int...)` have one signature, which
                    // javac reports as its own error (JLS 8.4.1, 8.4.2).
                    Some(seen_varargs) if seen_varargs != varargs => {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::ArrayAndVarargs,
                            name.text_range(),
                            [SmolStr::new(&text)],
                        ));
                    }
                    Some(_) => {
                        out.push(Diagnostic::with_args(
                            DiagnosticKind::MethodAlreadyDefined,
                            name.text_range(),
                            [SmolStr::new(&text)],
                        ));
                    }
                    None => {
                        methods.insert(key, varargs);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether the method or constructor `method` declares a variable arity
/// parameter.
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

/// A method or constructor's signature as written, without its name: its
/// type parameters' bounds and its parameter types, each type parameter
/// named by its position, so two declarations JLS 8.4.2 gives the same
/// signature get the same text whatever their parameter and type parameter
/// names.
pub fn written_signature(method: &SyntaxNode) -> Option<String> {
    let params = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)?;
    let type_params = method
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST);
    let names: Vec<String> = type_params
        .iter()
        .flat_map(|list| list.children())
        .filter(|p| p.kind() == SyntaxKind::TYPE_PARAM)
        .filter_map(|p| p.children().find(|c| c.kind() == SyntaxKind::NAME))
        .filter_map(|n| ident_text(&n))
        .collect();
    let mut positions = FxHashMap::default();
    for (index, name) in names.iter().enumerate() {
        positions.entry(name.as_str()).or_insert(index);
    }
    let bounds = type_params
        .as_ref()
        .map(|list| renamed_text(list, &positions))
        .unwrap_or_default();
    Some(format!(
        "{bounds}({})",
        parameter_types_text(&params, &positions)
    ))
}

/// The parameter types of a parameter list, as written without white space,
/// with `...` read as `[]`, which declares the same type, and each of the
/// method's type parameters `type_params` named by its position.
fn parameter_types_text(params: &SyntaxNode, type_params: &FxHashMap<&str, usize>) -> String {
    params
        .children()
        .filter(|c| c.kind() == SyntaxKind::PARAM)
        .map(|p| {
            let mut text = String::new();
            for element in p.children_with_tokens() {
                match element.kind() {
                    SyntaxKind::NAME | SyntaxKind::MODIFIER_LIST => {}
                    SyntaxKind::ELLIPSIS => text.push_str("[]"),
                    k if k.is_trivia() => {}
                    _ => match element {
                        rowan::NodeOrToken::Node(node) => {
                            text.push_str(&renamed_text(&node, type_params));
                        }
                        rowan::NodeOrToken::Token(token) => text.push_str(token.text()),
                    },
                }
            }
            text
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// `node`'s tokens without trivia, each identifier naming one of
/// `type_params` replaced by `#` and its position.
fn renamed_text(node: &SyntaxNode, type_params: &FxHashMap<&str, usize>) -> String {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .map(|t| match type_params.get(t.text()) {
            Some(i) if t.kind() == SyntaxKind::IDENT => format!("#{i}"),
            _ => t.text().to_string(),
        })
        .collect()
}

/// One variable declaration found in a body: its name, the name's range and
/// the range its scope covers.
struct LocalDecl {
    name: String,
    at: rowan::TextRange,
    scope: rowan::TextRange,
}

/// J05005 over one method, constructor or initializer: every local
/// variable, parameter, exception parameter and lambda parameter, each in its
/// JLS 6.3 scope, and a second one of a name inside the first's scope.
/// Pattern variables are left to `pattern_variables`, because their scope
/// follows JLS 6.3.1 and 6.3.2 rather than the syntax around them.
fn local_variables(owner: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut decls: Vec<LocalDecl> = Vec::new();
    collect_locals(owner, &mut decls);
    decls.sort_by_key(|d| d.at.start());
    // Earlier scopes start at earlier declarations, so the greatest end
    // for a name is sufficient to tell whether any contains this range.
    let mut ends: FxHashMap<&str, rowan::TextSize> = FxHashMap::default();
    for later in &decls {
        let end = ends.entry(later.name.as_str()).or_default();
        let clashes = *end >= later.at.end();
        *end = (*end).max(later.scope.end());
        if clashes {
            out.push(Diagnostic::with_args(
                DiagnosticKind::VariableAlreadyDefined,
                later.at,
                [SmolStr::new(&later.name)],
            ));
        }
    }
}

fn collect_locals(owner: &SyntaxNode, decls: &mut Vec<LocalDecl>) {
    use SyntaxKind::*;
    let mut walk = owner.preorder();
    walk.next(); // The owner itself is not a local declaration.
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(child) = event else {
            continue;
        };

        match child.kind() {
            // A class body opens a new scope; its methods are visited alone.
            CLASS_BODY | CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL
            | ANNOTATION_DECL => {
                walk.skip_subtree();
                continue;
            }
            LOCAL_VAR_DECL => {
                let scope_end = match child.parent().map(|p| p.kind()) {
                    Some(FOR_STMT) => child.parent().map(|p| p.text_range().end()),
                    // A resource is in scope in the rest of the resource list
                    // and the try block, not in the catches or the finally
                    // (JLS 14.20.3), which javac attributes outside the
                    // resources' scope (`Attr.visitTry`).
                    Some(RESOURCE_LIST) => child
                        .parent()
                        .and_then(|p| p.parent())
                        .and_then(|t| t.children().find(|c| c.kind() == BLOCK))
                        .map(|b| b.text_range().end()),
                    // A local in a switch block statement group is in scope in
                    // the rest of the switch block, later groups included (JLS
                    // 6.3).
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
                        push_local(decls, text, name.text_range(), end);
                    }
                }
            }
            PARAM => {
                if let Some(name) = child.children().find(|c| c.kind() == NAME)
                    && let Some(text) = ident_text(&name)
                {
                    let scope_end = child
                        .ancestors()
                        .skip(1)
                        .find(|a| {
                            matches!(a.kind(), LAMBDA_EXPR | FOR_EACH_STMT | CATCH_CLAUSE)
                                || a == owner
                        })
                        .map(|a| a.text_range().end());
                    if let Some(end) = scope_end {
                        push_local(decls, text, name.text_range(), end);
                    }
                }
            }
            CATCH_CLAUSE | LAMBDA_EXPR => {
                if let Some(name) = child.children().find(|c| c.kind() == NAME)
                    && let Some(text) = ident_text(&name)
                {
                    push_local(decls, text, name.text_range(), child.text_range().end());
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
    end: rowan::TextSize,
) {
    // `_` declares nothing, so any number of them may share a scope.
    if name == "_" {
        return;
    }
    decls.push(LocalDecl {
        name,
        at,
        scope: rowan::TextRange::new(at.start(), end.max(at.end())),
    });
}

/// J05009 and J05010 — the file's name against what it declares: a public
/// top-level type lives in a file of its own name (JLS 7.6), and a compact
/// source file's name, which names its class, is a Java identifier (JLS 7.3).
/// Silent for a file with no path.
pub struct FileNameCheck;

impl SemanticCheck for FileNameCheck {
    fn name(&self) -> &'static str {
        "FileNameCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::PublicTypeInWrongFile,
            DiagnosticKind::BadSourceFileName,
            DiagnosticKind::PackageAnnotationOutsidePackageInfo,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(FileNameVisitor)
    }
}

struct FileNameVisitor;

impl SemanticVisitor for FileNameVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::PACKAGE_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if node.parent().map(|p| p.kind()) != Some(SyntaxKind::SOURCE_FILE) {
            return;
        }
        let path = cx.file().path(cx.db()).to_string();
        let Some(stem) = path
            .rsplit('/')
            .next()
            .and_then(|file| file.strip_suffix(".java"))
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        if node.kind() == SyntaxKind::PACKAGE_DECL {
            if stem != "package-info"
                && let Some(annotation) = node
                    .descendants()
                    .find(|d| d.kind() == SyntaxKind::ANNOTATION)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::PackageAnnotationOutsidePackageInfo,
                    annotation.text_range(),
                ));
            }
            return;
        }
        if stem == "module-info" || stem == "package-info" {
            return;
        }
        if super::is_implicit_class(node) {
            if !(vlie_core::is_java_identifier(stem) && vlie_salsa::is_java_name(stem)) {
                // javac reports at the class's first member, past the
                // comments that open the file.
                let at = node
                    .descendants_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| !t.kind().is_trivia())
                    .map_or_else(|| node.text_range(), |t| t.text_range());
                out.push(Diagnostic::new(DiagnosticKind::BadSourceFileName, at));
            }
            return;
        }
        match node.children().find(|c| c.kind() == SyntaxKind::NAME) {
            // A declaration whose name failed to parse names no file.
            None => {}
            Some(name_node) => {
                let public = node
                    .children()
                    .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                    .is_some_and(|ml| {
                        ml.children_with_tokens()
                            .any(|t| t.kind() == SyntaxKind::PUBLIC_KW)
                    });
                if public
                    && let Some(name) = ident_text(&name_node)
                    && name != stem
                {
                    // javac reports it at the keyword that opens the
                    // declaration after its modifiers, such as `class`.
                    let keyword = node
                        .children_with_tokens()
                        .filter_map(|e| e.into_token())
                        .find(|t| !t.kind().is_trivia())
                        .map_or_else(|| name_node.text_range(), |t| t.text_range());
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::PublicTypeInWrongFile,
                        keyword,
                        [SmolStr::new(&name)],
                    ));
                }
            }
        }
    }
}

/// Cross-unit conflicts detected against the workspace type index:
///
/// - **J05001 DuplicateClass** — the same fully-qualified name is declared as a
///   top-level type in two or more **different files** (`package p; class Widget`
///   declared twice). Same-*file* duplicates are [`RedeclarationCheck`]'s job
///   (J05002), so this only fires across distinct source files.
/// - **J05003 TypePackageNameClash** — a top-level type's fully-qualified name is
///   also a package name (some other type is declared *in* a package equal to
///   this type's FQN). JLS §7.1.
pub struct CrossUnitDuplicateCheck;

impl SemanticCheck for CrossUnitDuplicateCheck {
    fn name(&self) -> &'static str {
        "CrossUnitDuplicateCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::DuplicateClass,
            DiagnosticKind::DuplicatePackageInfo,
            DiagnosticKind::TypePackageNameClash,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(CrossUnitDuplicateVisitor)
    }
}

struct CrossUnitDuplicateVisitor;

impl SemanticVisitor for CrossUnitDuplicateVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::PACKAGE_DECL,
        ]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // J05003 from the package's side: a package whose name is also the
        // fully-qualified name of a type (JLS 7.1), which javac reports at
        // each declaration of the package as well as at the type.
        if node.kind() == SyntaxKind::PACKAGE_DECL {
            let package = current_package(cx);
            let kind = DiagnosticKind::DuplicatePackageInfo;
            let enabled = cx.check_enabled(kind);
            if enabled {
                vlie_runtime::counters::record_check(kind);
            }
            if enabled && package_info_seen_before(cx, &package) {
                // The qualified name between `package` and `;`, which holds
                // the last dot javac reports a qualified name at.
                let name_tokens: Vec<_> = node
                    .children_with_tokens()
                    .skip_while(|e| e.kind() != SyntaxKind::PACKAGE_KW)
                    .skip(1)
                    .take_while(|e| e.kind() != SyntaxKind::SEMICOLON)
                    .filter(|e| !e.kind().is_trivia())
                    .collect();
                let name = match (name_tokens.first(), name_tokens.last()) {
                    (Some(first), Some(last)) => first.text_range().cover(last.text_range()),
                    _ => node.text_range(),
                };
                out.push(Diagnostic::with_args(
                    DiagnosticKind::DuplicatePackageInfo,
                    name,
                    [SmolStr::new(&package)],
                ));
            }
            if let Some((outer, simple)) = package.rsplit_once('.')
                && vlie_declaration_index::workspace_type_index(cx.db())
                    .lookup(outer, simple)
                    .iter()
                    .any(|tid| matches!(tid.origin(cx.db()), vlie_salsa::DeclOrigin::Source(_)))
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::TypePackageNameClash,
                    node.text_range(),
                ));
            }
            return;
        }
        // Top-level only: a member/nested type is scoped to its enclosing type,
        // not the package.
        if node.parent().map(|p| p.kind()) != Some(SyntaxKind::SOURCE_FILE) {
            return;
        }
        let Some(name_node) = node.children().find(|c| c.kind() == SyntaxKind::NAME) else {
            return;
        };
        let Some(name) = ident_text(&name_node) else {
            return;
        };
        let package = current_package(cx);
        let index = vlie_declaration_index::workspace_type_index(cx.db());

        // J05001: same FQN declared in two or more distinct source files.
        // javac compiles the Java files alone; a Kotlin file's class reaches
        // it as the class file kotlinc writes, which a source class of the
        // same name shadows without error, as spring's `framework-docs`
        // declares each example in Java and in Kotlin.
        let is_java = |f: vlie_salsa::FileId| {
            cx.db()
                .lookup_file(f)
                .is_some_and(|sf| sf.language(cx.db()) == vlie_salsa::Language::Java)
        };
        let mut files: Vec<vlie_salsa::FileId> = Vec::new();
        for tid in index.lookup(&package, &name) {
            if let vlie_salsa::DeclOrigin::Source(f) = tid.origin(cx.db())
                && !files.contains(&f)
                && is_java(f)
            {
                files.push(f);
            }
        }
        // JLS §7.6 makes this an error within *one* compilation. Two build
        // modules that each declare the type are two compilations, and copying
        // a test utility between them is ordinary: byte-buddy carries the same
        // `net.bytebuddy.test.utility.IntegrationRule` in `byte-buddy-dep` and
        // in `byte-buddy-gradle-plugin`, and javac compiles each module
        // without complaint. Only files sharing the same `CompilationScope`
        // (recorded compilation, else build module, else workspace) are
        // compared, so a file in a recorded compilation or known build module
        // never matches an unassigned file, while an unsynced workspace with
        // neither keeps workspace-wide comparison.
        let files = filter_same_compilation(cx, &files);
        // javac's `Enter.visitClassDef` reports `duplicate.class` at each
        // copy after the first it enters, in the order of its command line,
        // which the workspace's file order stands for (as for J05015).
        if files.len() >= 2 && !is_first_in_workspace_order(cx, &files) {
            out.push(Diagnostic::new(
                DiagnosticKind::DuplicateClass,
                declaration_header(node),
            ));
        }

        // J05003: this type's FQN is also a package name — i.e. some type is
        // declared *in* a package equal to this type's fully-qualified name.
        let fqn = if package.is_empty() {
            name
        } else {
            format!("{package}.{name}")
        };
        // A type of a source path file is compiled by no compilation
        // (ADR-0570).
        let compiled = |tid: &vlie_salsa::TypeId<'_>| match tid.origin(cx.db()) {
            vlie_salsa::DeclOrigin::Source(f) => !vlie_salsa::is_source_path_file(cx.db(), f),
            _ => true,
        };
        if index
            .types_in_package(&fqn)
            .iter()
            .any(|(_, tid)| compiled(tid))
        {
            out.push(Diagnostic::new(
                DiagnosticKind::TypePackageNameClash,
                declaration_header(node),
            ));
        }
    }
}

/// Whether the analyzed file comes first among `files` in the workspace's
/// file order.
fn is_first_in_workspace_order(cx: &SemanticContext<'_>, files: &[vlie_salsa::FileId]) -> bool {
    let db = cx.db();
    let own = cx.file().file_id(db);
    let Some(workspace) = db.workspace() else {
        return false;
    };
    workspace
        .files(db)
        .iter()
        .find(|f| files.contains(f))
        .is_some_and(|&first| first == own)
}

/// Each `package-info.java` of the workspace with the package it declares,
/// in the workspace's file order, which is the order a build hands the files
/// to javac as far as Vlie knows it.
#[salsa::tracked(returns(clone))]
fn package_info_files(db: &dyn vlie_salsa::Db) -> std::sync::Arc<[(SmolStr, vlie_salsa::FileId)]> {
    let Some(workspace) = db.workspace() else {
        return Default::default();
    };
    let mut found = Vec::new();
    for &file_id in workspace.files(db).iter() {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != vlie_core::Language::Java
            || sf.path(db).rsplit('/').next() != Some("package-info.java")
        {
            continue;
        }
        let package = vlie_item_tree::queries::item_tree(db, sf)
            .package
            .as_ref()
            .map(|p| {
                p.segments()
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .unwrap_or_default();
        found.push((SmolStr::new(package), file_id));
    }
    std::sync::Arc::from(found)
}

/// J05015 — whether the analyzed file is a `package-info.java` of
/// `package` that another one of the same package, module and compilation
/// comes before. javac's `Enter.visitTopLevel` warns
/// `pkg-info.already.seen` at the second such file it enters, in the order
/// of its command line.
fn package_info_seen_before(cx: &SemanticContext<'_>, package: &str) -> bool {
    let db = cx.db();
    let file = cx.file();
    if file.path(db).rsplit('/').next() != Some("package-info.java") {
        return false;
    }
    let own = file.file_id(db);
    let earlier: Vec<vlie_salsa::FileId> = package_info_files(db)
        .iter()
        .take_while(|(_, f)| *f != own)
        .filter(|(p, _)| p == package)
        .map(|(_, f)| *f)
        .collect();
    if earlier.is_empty() {
        return false;
    }
    // A package of another named module is another package.
    let graph = crate::module_graph::module_graph(db);
    let module_of = |f: vlie_salsa::FileId| {
        db.lookup_file(f)
            .and_then(|sf| graph.owning_module_index(db, sf))
    };
    let own_module = module_of(own);
    filter_same_compilation(cx, &earlier)
        .into_iter()
        .any(|f| module_of(f) == own_module)
}

/// Keep only the files that share the analyzed file's [`vlie_item_tree::CompilationScope`]:
/// its recorded compilation, else its build module, else the workspace.
///
/// A module's `main` and `test` compile separately, so a test class may share a
/// main class's name, two views of one shared file are one declaration compiled
/// twice, and a file in a recorded compilation never matches a file outside it.
///
/// Without a synced project model (every gold fixture, a single loose
/// directory), every file has workspace scope, so workspace-wide comparison
/// still reports real duplicates.
fn filter_same_compilation(
    cx: &SemanticContext<'_>,
    files: &[vlie_salsa::FileId],
) -> Vec<vlie_salsa::FileId> {
    let db = cx.db();
    let own_file = cx.file().file_id(db);
    files
        .iter()
        .copied()
        // A source path file is compiled by no compilation (ADR-0570).
        .filter(|&f| !vlie_salsa::is_source_path_file(db, f))
        .filter(|&f| vlie_item_tree::same_compilation(db, own_file, f))
        .collect()
}

/// The `package` of the file under analysis as a dotted string (empty = default
/// package).
fn current_package(cx: &SemanticContext<'_>) -> String {
    cx.import_map()
        .package
        .as_ref()
        .map(|p| {
            p.segments()
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(".")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments, TestDb};

    #[test]
    fn bound_cycle_walk_visits_each_edge_once() {
        let size = 10_000;
        let mut edges: Vec<Vec<usize>> = (1..size).map(|next| vec![next]).collect();
        edges.push(vec![size - 2]);
        super::BOUND_WALK_STEPS.set(0);
        assert_eq!(super::bound_cycle_roots(&edges), [(0, size - 2)]);
        assert_eq!(super::BOUND_WALK_STEPS.get(), 2 * size + 1);
    }

    fn compilation(name: &str) -> CompilationId {
        CompilationId {
            module: ":app".into(),
            name: name.into(),
        }
    }

    fn duplicates(db: &TestDb, file: vlie_salsa::SourceFile) -> usize {
        crate::semantic::run_semantic_checks(
            db.db(),
            file,
            &[Box::new(super::CrossUnitDuplicateCheck)],
        )
        .iter()
        .filter(|d| d.kind == DiagnosticKind::DuplicateClass)
        .count()
    }

    fn duplicate_package_infos(db: &TestDb, file: vlie_salsa::SourceFile) -> usize {
        crate::semantic::run_semantic_checks(
            db.db(),
            file,
            &[Box::new(super::CrossUnitDuplicateCheck)],
        )
        .iter()
        .filter(|d| d.kind == DiagnosticKind::DuplicatePackageInfo)
        .count()
    }

    /// ADR-0437: javac compiles a module's `main` and `test` apart, so a
    /// test class may share a main class's name, while two files of one
    /// compilation still collide.
    #[test]
    fn duplicate_class_is_per_compilation() {
        let mut db = TestDb::new();
        let (main, main_id) = db.add_java("package p; public class Clock {}");
        let (test, test_id) = db.add_java("package p; public class Clock {}");
        let (second, second_id) = db.add_java("package q; public class Twin {}");
        let (third, third_id) = db.add_java("package q; public class Twin {}");
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (main_id, compilation("main")),
            (test_id, compilation("test")),
            (second_id, compilation("main")),
            (third_id, compilation("main")),
        ]);
        let table = BTreeMap::from([
            (
                compilation("main"),
                Compilation {
                    archives: None,
                    depends_on: Vec::new(),
                    platform: None,
                    patches: Default::default(),
                    ..Default::default()
                },
            ),
            (
                compilation("test"),
                Compilation {
                    archives: None,
                    depends_on: vec![compilation("main")],
                    platform: None,
                    patches: Default::default(),
                    ..Default::default()
                },
            ),
        ]);
        let input = FileCompilations::new(db.db(), by_file, table);
        db.db_mut().set_file_compilations(input);

        assert_eq!(duplicates(&db, main), 0);
        assert_eq!(duplicates(&db, test), 0);
        // javac reports the copy it enters second, not the first.
        assert_eq!(duplicates(&db, second), 0);
        assert_eq!(duplicates(&db, third), 1);
    }

    /// A file in a recorded compilation never shares a javac run with a file
    /// outside any recorded compilation, whether or not both share a build
    /// module assignment, and regardless of workspace file order.
    #[test]
    fn duplicate_class_recorded_compilation_does_not_match_unrecorded() {
        for with_same_module in [false, true] {
            let mut db = TestDb::new();
            let (rec_first, rec_first_id) = db.add_file_at(
                "/w/a/p/A.java",
                "package p; public class A {}",
                vlie_salsa::Language::Java,
            );
            let (unrec_second, unrec_second_id) = db.add_file_at(
                "/w/b/p/A.java",
                "package p; public class A {}",
                vlie_salsa::Language::Java,
            );
            let (unrec_first, unrec_first_id) = db.add_file_at(
                "/w/c/p/B.java",
                "package p; public class B {}",
                vlie_salsa::Language::Java,
            );
            let (rec_second, rec_second_id) = db.add_file_at(
                "/w/d/p/B.java",
                "package p; public class B {}",
                vlie_salsa::Language::Java,
            );
            db.seal_workspace();

            let by_file = BTreeMap::from([
                (rec_first_id, compilation("main")),
                (rec_second_id, compilation("main")),
            ]);
            let table = BTreeMap::from([(compilation("main"), Compilation::default())]);
            let input = FileCompilations::new(db.db(), by_file, table);
            db.db_mut().set_file_compilations(input);

            if with_same_module {
                let modules = ModuleAssignments::new(
                    db.db(),
                    BTreeMap::from([
                        (rec_first_id, ":app".into()),
                        (unrec_second_id, ":app".into()),
                        (unrec_first_id, ":app".into()),
                        (rec_second_id, ":app".into()),
                    ]),
                    BTreeMap::new(),
                );
                db.db_mut().set_module_assignments(modules);
            }

            assert_eq!(
                duplicates(&db, rec_first),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicates(&db, unrec_second),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicates(&db, unrec_first),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicates(&db, rec_second),
                0,
                "with_same_module={with_same_module}"
            );
        }
    }

    /// Two `package-info.java` files for one package report J05015 only when
    /// both belong to the same compilation scope; a recorded compilation never
    /// matches an unrecorded file.
    #[test]
    fn duplicate_package_info_recorded_compilation_does_not_match_unrecorded() {
        for with_same_module in [false, true] {
            let mut db = TestDb::new();
            let (rec_first, rec_first_id) = db.add_file_at(
                "/w/a/p/package-info.java",
                "package p;",
                vlie_salsa::Language::Java,
            );
            let (unrec_second, unrec_second_id) = db.add_file_at(
                "/w/b/p/package-info.java",
                "package p;",
                vlie_salsa::Language::Java,
            );
            let (unrec_first, unrec_first_id) = db.add_file_at(
                "/w/c/q/package-info.java",
                "package q;",
                vlie_salsa::Language::Java,
            );
            let (rec_second, rec_second_id) = db.add_file_at(
                "/w/d/q/package-info.java",
                "package q;",
                vlie_salsa::Language::Java,
            );
            let (same_first, same_first_id) = db.add_file_at(
                "/w/e/r/package-info.java",
                "package r;",
                vlie_salsa::Language::Java,
            );
            let (same_second, same_second_id) = db.add_file_at(
                "/w/f/r/package-info.java",
                "package r;",
                vlie_salsa::Language::Java,
            );
            db.seal_workspace();

            let by_file = BTreeMap::from([
                (rec_first_id, compilation("main")),
                (rec_second_id, compilation("main")),
                (same_first_id, compilation("main")),
                (same_second_id, compilation("main")),
            ]);
            let table = BTreeMap::from([(compilation("main"), Compilation::default())]);
            let input = FileCompilations::new(db.db(), by_file, table);
            db.db_mut().set_file_compilations(input);

            if with_same_module {
                let modules = ModuleAssignments::new(
                    db.db(),
                    BTreeMap::from([
                        (rec_first_id, ":app".into()),
                        (unrec_second_id, ":app".into()),
                        (unrec_first_id, ":app".into()),
                        (rec_second_id, ":app".into()),
                        (same_first_id, ":app".into()),
                        (same_second_id, ":app".into()),
                    ]),
                    BTreeMap::new(),
                );
                db.db_mut().set_module_assignments(modules);
            }

            assert_eq!(
                duplicate_package_infos(&db, rec_first),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicate_package_infos(&db, unrec_second),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicate_package_infos(&db, unrec_first),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicate_package_infos(&db, rec_second),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicate_package_infos(&db, same_first),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                duplicate_package_infos(&db, same_second),
                1,
                "with_same_module={with_same_module}"
            );
        }
    }
}
