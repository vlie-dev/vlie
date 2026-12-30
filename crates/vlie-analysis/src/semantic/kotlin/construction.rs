// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin construction semantic checks (theme `K24`): constructor delegation
//! cycles and instance access before the superclass constructor runs.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

// ── K24002 KCyclicConstructorDelegation (Kotlin) ─────────────────────────────

/// K24002 — Kotlin secondary constructors whose `this(...)` delegation chain
/// reaches a cycle.
///
/// The precise target of a `this(...)` call is chosen by overload resolution on
/// the argument types, which needs inference. But when every constructor in the
/// class has a **distinct required arity** (no default values, no `vararg`), the
/// argument *count* alone identifies the target unambiguously — enough to detect
/// the cycle soundly. A class that breaks that precondition, or a delegation whose
/// arity matches more than one constructor, yields no edge, so the check never
/// guesses.
pub struct KotlinCyclicConstructorDelegationCheck;

impl SemanticCheck for KotlinCyclicConstructorDelegationCheck {
    fn name(&self) -> &'static str {
        "KotlinCyclicConstructorDelegationCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCyclicConstructorDelegation]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinCyclicConstructorDelegationVisitor)
    }
}

struct KotlinCyclicConstructorDelegationVisitor;

struct KtCtor {
    arity: usize,
    /// `Some(arg_count)` when secondary and delegating via `this(...)`.
    this_args: Option<usize>,
    delegation: Option<SyntaxNode>,
}

impl SemanticVisitor for KotlinCyclicConstructorDelegationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut ctors: Vec<KtCtor> = Vec::new();

        if let Some(primary) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        {
            match kt_class_param_arity(&primary) {
                Some(arity) => ctors.push(KtCtor {
                    arity,
                    this_args: None,
                    delegation: None,
                }),
                None => return,
            }
        }

        for body in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        {
            for sec in body
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
            {
                let Some(arity) = kt_value_param_arity(&sec) else {
                    return;
                };
                let (this_args, delegation) = kt_delegation(&sec);
                ctors.push(KtCtor {
                    arity,
                    this_args,
                    delegation,
                });
            }
        }

        // A lone secondary constructor can still self-delegate (`this(...)`
        // targeting its own arity), which is a cycle.
        if ctors.is_empty() {
            return;
        }

        // An arity appearing twice or more has no unique target.
        let mut targets = FxHashMap::default();
        for (index, ctor) in ctors.iter().enumerate() {
            targets
                .entry(ctor.arity)
                .and_modify(|target| *target = None)
                .or_insert(Some(index));
        }
        let edges: Vec<_> = ctors
            .iter()
            .map(|ctor| {
                ctor.this_args
                    .and_then(|arity| targets.get(&arity).copied().flatten())
            })
            .collect();
        for (ctor, cyclic) in ctors.iter().zip(cyclic_delegations(&edges)) {
            if cyclic && let Some(deleg) = &ctor.delegation {
                out.push(Diagnostic::new(
                    DiagnosticKind::KCyclicConstructorDelegation,
                    deleg.text_range(),
                ));
            }
        }
    }
}

#[derive(Copy, Clone)]
enum DelegationState {
    Unvisited,
    Visiting,
    Acyclic,
    Cyclic,
}

/// Determine which constructor chains end in a cycle, including chains that
/// enter a cycle through another constructor. Every edge refers to an index in
/// the same constructor list. Each constructor is visited and finished once.
fn cyclic_delegations(edges: &[Option<usize>]) -> Vec<bool> {
    let mut states = vec![DelegationState::Unvisited; edges.len()];
    let mut path = Vec::new();
    for start in 0..edges.len() {
        let mut current = Some(start);
        let outcome = loop {
            let Some(index) = current else {
                break DelegationState::Acyclic;
            };
            match states[index] {
                DelegationState::Unvisited => {
                    states[index] = DelegationState::Visiting;
                    path.push(index);
                    current = edges[index];
                }
                DelegationState::Visiting | DelegationState::Cyclic => {
                    break DelegationState::Cyclic;
                }
                DelegationState::Acyclic => break DelegationState::Acyclic,
            }
        };
        for index in path.drain(..) {
            states[index] = outcome;
        }
    }
    states
        .into_iter()
        .map(|state| matches!(state, DelegationState::Cyclic))
        .collect()
}

/// The `KT_CLASS_PARAM_LIST` of a class's primary constructor. Accepts either
/// the `KT_PRIMARY_CONSTRUCTOR` node itself (a direct child) or the class
/// declaration node (a direct child, when there is no explicit `constructor`
/// keyword, or one nested under an explicit `KT_PRIMARY_CONSTRUCTOR` child)
/// — both shapes resolve through the same direct-child-first, nested-fallback
/// search, since a `KT_PRIMARY_CONSTRUCTOR` node never itself has a nested
/// `KT_PRIMARY_CONSTRUCTOR` child for the fallback branch to (harmlessly) miss.
fn kt_class_param_list(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
        .or_else(|| {
            node.children()
                .find(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
                .and_then(|pc| {
                    pc.children()
                        .find(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
                })
        })
}

/// The `KT_PARAM_LIST` of a secondary constructor's own value parameters.
fn kt_secondary_param_list(sec: &SyntaxNode) -> Option<SyntaxNode> {
    sec.children()
        .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
}

fn kt_class_param_arity(primary: &SyntaxNode) -> Option<usize> {
    let list = kt_class_param_list(primary)?;
    let mut n = 0;
    for param in list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
    {
        if kt_param_is_ambiguous(&param) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

fn kt_value_param_arity(sec: &SyntaxNode) -> Option<usize> {
    let list = kt_secondary_param_list(sec)?;
    let mut n = 0;
    for param in list.children().filter(|c| c.kind() == SyntaxKind::KT_PARAM) {
        if kt_param_is_ambiguous(&param) {
            return None;
        }
        n += 1;
    }
    Some(n)
}

fn kt_param_is_ambiguous(param: &SyntaxNode) -> bool {
    let has_default = param
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::EQ);
    let is_vararg = param
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .flat_map(|m| m.children_with_tokens())
        .filter_map(|c| c.into_token())
        .any(|t| t.kind() == SyntaxKind::IDENT && t.text() == "vararg");
    has_default || is_vararg
}

// ── K24005 KInstanceAccessBeforeSuperCall (Kotlin) ───────────────────────────

/// K24005 — an instance member of the class being constructed (a property or a
/// member function declared directly in its body) is referenced within the
/// arguments of its own super-constructor call, before the instance exists:
/// either the class header's supertype initializer (`class D : Base(args)`)
/// or a secondary constructor's `: super(args)` delegation.
///
/// Both call sites are evaluated in a scope where the enclosing constructor's
/// own value parameters (the primary constructor's parameters for the header,
/// or the secondary constructor's own parameters for its delegation) are
/// already in scope as plain locals — referencing one of those is always
/// legal, so parameter names shadow same-named members and are excluded from
/// the check. The argument expressions themselves can also introduce their own
/// local bindings that shadow a same-named member — a lambda parameter, a
/// `val`/`var` in a `run`/`let`/`also` block, a destructuring component, or a
/// `for`-loop variable — and those are excluded too. Purely structural: no
/// resolution or type facts are consulted, only name matching against the
/// class's own declared members. Compiler ref: FIR
/// `INSTANCE_ACCESS_BEFORE_SUPER_CALL`.
pub struct KotlinInstanceAccessBeforeSuperCallCheck;

impl SemanticCheck for KotlinInstanceAccessBeforeSuperCallCheck {
    fn name(&self) -> &'static str {
        "KotlinInstanceAccessBeforeSuperCallCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInstanceAccessBeforeSuperCall]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInstanceAccessBeforeSuperCallVisitor)
    }
}

struct KotlinInstanceAccessBeforeSuperCallVisitor;

impl SemanticVisitor for KotlinInstanceAccessBeforeSuperCallVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let members = kt_instance_member_names(node);
        if members.is_empty() {
            return;
        }

        // The class header's supertype-initializer args, only meaningful when
        // the class has a primary constructor (with or without an explicit
        // `constructor` keyword) — a class with only secondary constructors
        // can't carry header args at all (a distinct, already-flagged error).
        if kt_has_primary_ctor(node)
            && let Some(args) = kt_header_super_call_args(node)
        {
            let param_names = kt_primary_ctor_param_names(node);
            let blocked: Vec<&SmolStr> = members
                .iter()
                .filter(|m| !param_names.contains(*m))
                .collect();
            report_instance_reads(&args, &blocked, out);
        }

        // Each secondary constructor's `super(...)` delegation args.
        if let Some(body) = kt_class_body(node) {
            for sec in body
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
            {
                let Some(args) = kt_secondary_super_call_args(&sec) else {
                    continue;
                };
                let param_names = kt_value_param_names(&sec);
                let blocked: Vec<&SmolStr> = members
                    .iter()
                    .filter(|m| !param_names.contains(*m))
                    .collect();
                report_instance_reads(&args, &blocked, out);
            }
        }
    }
}

/// Flag every reference within `args` (a `KT_VALUE_ARG_LIST`) to a name in
/// `blocked`: a bare identifier read (`KT_NAME_EXPR`) or an explicit
/// `this.name` access (a `KT_DOT_EXPR` whose receiver is `KT_THIS_EXPR`).
///
/// A name-match alone isn't enough: the argument subtree can introduce its own
/// local bindings that shadow a same-named member — a lambda parameter, a
/// `val`/`var` in a block passed to `run`/`let`/`also`, a destructuring
/// component, or a `for`-loop variable inside a lambda body. `shadowed` tracks
/// every such binding currently in scope as we descend; scope-introducing
/// nodes push their names before recursing into the scope they cover and pop
/// them again afterwards, so a shadow never leaks to a sibling scope.
fn report_instance_reads(args: &SyntaxNode, blocked: &[&SmolStr], out: &mut Vec<Diagnostic>) {
    if blocked.is_empty() {
        return;
    }
    let mut shadowed = Vec::new();
    walk_instance_reads(args, blocked, &mut shadowed, out);
}

fn walk_instance_reads(
    node: &SyntaxNode,
    blocked: &[&SmolStr],
    shadowed: &mut Vec<SmolStr>,
    out: &mut Vec<Diagnostic>,
) {
    match node.kind() {
        SyntaxKind::KT_NAME_EXPR => {
            if let Some(name) = kt_ident_of(node) {
                report_if_blocked(&name, node, blocked, shadowed, out);
            }
            return;
        }
        SyntaxKind::KT_DOT_EXPR => {
            if let Some(receiver) = node.children().next()
                && receiver.kind() == SyntaxKind::KT_THIS_EXPR
                && let Some(name_ref) = node
                    .children()
                    .find(|c| c.kind() == SyntaxKind::KT_NAME_REF)
                && let Some(name) = kt_ident_of(&name_ref)
            {
                report_if_blocked(&name, &name_ref, blocked, shadowed, out);
            }
            // Fall through: a receiver chain (`this.list.map { ... }`) can still
            // contain further reads or nested scopes worth descending into.
        }
        SyntaxKind::KT_BLOCK => {
            // `val`/`var` declarations shadow same-named members for the rest of
            // the block (later statements), not for statements already visited.
            let mark = shadowed.len();
            for stmt in node.children() {
                walk_instance_reads(&stmt, blocked, shadowed, out);
                if stmt.kind() == SyntaxKind::KT_PROPERTY_DECL {
                    shadowed.extend(kt_property_decl_names(&stmt));
                }
            }
            shadowed.truncate(mark);
            return;
        }
        SyntaxKind::KT_LAMBDA_EXPR => {
            let mark = shadowed.len();
            match node
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_LAMBDA_PARAM_LIST)
            {
                Some(list) => shadowed.extend(kt_lambda_param_names(&list)),
                // No explicit parameter list: a single-arg lambda call binds the
                // implicit `it`. A class member literally named `it` is an
                // unrealistic clash, but excluding it is free here.
                None => shadowed.push(SmolStr::new("it")),
            }
            for child in node.children() {
                walk_instance_reads(&child, blocked, shadowed, out);
            }
            shadowed.truncate(mark);
            return;
        }
        SyntaxKind::KT_FOR_STMT => {
            // `KtForStmt = 'for' '(' KtParam 'in' KtExpr ')' KtStatement?` — only
            // reachable here via a lambda body block. The loop variable is not in
            // scope for the iterable expression it ranges over.
            let children: Vec<SyntaxNode> = node.children().collect();
            let mark = shadowed.len();
            if let Some(param) = children.first() {
                if let Some(iterable) = children.get(1) {
                    walk_instance_reads(iterable, blocked, shadowed, out);
                }
                shadowed.extend(kt_for_param_names(param));
                if let Some(body) = children.get(2) {
                    walk_instance_reads(body, blocked, shadowed, out);
                }
            }
            shadowed.truncate(mark);
            return;
        }
        _ => {}
    }
    for child in node.children() {
        walk_instance_reads(&child, blocked, shadowed, out);
    }
}

/// Report `name` at `at` unless it is currently shadowed by a local binding.
fn report_if_blocked(
    name: &SmolStr,
    at: &SyntaxNode,
    blocked: &[&SmolStr],
    shadowed: &[SmolStr],
    out: &mut Vec<Diagnostic>,
) {
    if shadowed.iter().any(|s| s == name) {
        return;
    }
    if blocked.iter().any(|b| **b == *name) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::KInstanceAccessBeforeSuperCall,
            at.text_range(),
            [name.clone()],
        ));
    }
}

/// The names bound by a `KT_DESTRUCTURING_DECL`'s components.
fn kt_destructuring_names(destr: &SyntaxNode) -> Vec<SmolStr> {
    destr
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_COMPONENT)
        .filter_map(|c| c.children().find(|n| n.kind() == SyntaxKind::KT_NAME))
        .filter_map(|n| kt_ident_of(&n))
        .collect()
}

/// The name(s) declared by a `KT_PROPERTY_DECL`: either its single `KT_NAME`,
/// or every component of a nested `KT_DESTRUCTURING_DECL` (`val (a, b) = ...`).
fn kt_property_decl_names(prop: &SyntaxNode) -> Vec<SmolStr> {
    if let Some(destr) = prop
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
    {
        return kt_destructuring_names(&destr);
    }
    prop.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| kt_ident_of(&n))
        .into_iter()
        .collect()
}

/// The name(s) bound by a `for`-loop's `KT_PARAM`: either its single
/// `KT_NAME`, or every component of a nested `KT_DESTRUCTURING_DECL`.
fn kt_for_param_names(param: &SyntaxNode) -> Vec<SmolStr> {
    if let Some(destr) = param
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
    {
        return kt_destructuring_names(&destr);
    }
    param
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| kt_ident_of(&n))
        .into_iter()
        .collect()
}

/// The names bound by a `KT_LAMBDA_PARAM_LIST`'s parameters, including
/// destructured components (`{ (a, b) -> ... }`).
fn kt_lambda_param_names(list: &SyntaxNode) -> Vec<SmolStr> {
    let mut names = Vec::new();
    for param in list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_LAMBDA_PARAM)
    {
        if let Some(destr) = param
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_DESTRUCTURING_DECL)
        {
            names.extend(kt_destructuring_names(&destr));
        } else if let Some(name) = param
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_NAME)
            .and_then(|n| kt_ident_of(&n))
        {
            names.push(name);
        }
    }
    names
}

/// The first `IDENT` token under a name-bearing node (`KT_NAME` / `KT_NAME_REF`).
fn kt_ident_of(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
}

/// The `KT_CLASS_BODY` of a Kotlin class declaration, if present.
fn kt_class_body(class_node: &SyntaxNode) -> Option<SyntaxNode> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
}

/// The names of `class_node`'s own instance properties (primary-constructor
/// `val`/`var` parameters and class-body property declarations) and instance
/// member functions declared directly in its body. Excludes companion-object
/// and nested-class members, which live under their own `KT_CLASS_BODY`.
fn kt_instance_member_names(class_node: &SyntaxNode) -> rustc_hash::FxHashSet<SmolStr> {
    let mut names = rustc_hash::FxHashSet::default();
    for param in kt_primary_ctor_params(class_node) {
        if kt_class_param_is_property(&param)
            && let Some(name_node) = param.children().find(|c| c.kind() == SyntaxKind::KT_NAME)
            && let Some(name) = kt_ident_of(&name_node)
        {
            names.insert(name);
        }
    }
    if let Some(body) = kt_class_body(class_node) {
        for member in body.children().filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_FUN_DECL
            )
        }) {
            if let Some(name_node) = member.children().find(|c| c.kind() == SyntaxKind::KT_NAME)
                && let Some(name) = kt_ident_of(&name_node)
            {
                names.insert(name);
            }
        }
    }
    names
}

/// Whether a `KT_CLASS_PARAM` carries `val` or `var` (is promoted to a
/// property), as opposed to a plain constructor parameter.
fn kt_class_param_is_property(param: &SyntaxNode) -> bool {
    param
        .children_with_tokens()
        .filter_map(|c| c.into_token())
        .any(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

/// The primary-constructor parameters (`KT_CLASS_PARAM`) of a class node —
/// either a direct `KT_CLASS_PARAM_LIST` child or one nested under a
/// `KT_PRIMARY_CONSTRUCTOR`. Empty when the class has no primary constructor.
fn kt_primary_ctor_params(class_node: &SyntaxNode) -> Vec<SyntaxNode> {
    kt_class_param_list(class_node)
        .map(|pl| {
            pl.children()
                .filter(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM)
                .collect()
        })
        .unwrap_or_default()
}

/// The names of the primary constructor's parameters (`val`/`var` or plain),
/// in scope as locals at the class header's supertype-initializer call site.
fn kt_primary_ctor_param_names(class_node: &SyntaxNode) -> rustc_hash::FxHashSet<SmolStr> {
    kt_primary_ctor_params(class_node)
        .iter()
        .filter_map(|p| {
            p.children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME)
                .and_then(|n| kt_ident_of(&n))
        })
        .collect()
}

/// Whether a class declaration has a primary constructor: explicit
/// (`KT_PRIMARY_CONSTRUCTOR` or a direct `KT_CLASS_PARAM_LIST`), or implicit —
/// a class with no constructors at all has an implicit no-arg primary
/// constructor, but a class with only secondary constructors does not.
fn kt_has_primary_ctor(class_node: &SyntaxNode) -> bool {
    let explicit = class_node.children().any(|c| {
        matches!(
            c.kind(),
            SyntaxKind::KT_PRIMARY_CONSTRUCTOR | SyntaxKind::KT_CLASS_PARAM_LIST
        )
    });
    if explicit {
        return true;
    }
    let has_secondary = kt_class_body(class_node).is_some_and(|body| {
        body.children()
            .any(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
    });
    !has_secondary
}

/// The `KT_VALUE_ARG_LIST` of the class header's supertype-initializer call
/// (`class D : Base(args)`), if any delegation specifier in the class's
/// `KT_SUPER_TYPE_LIST` carries one.
fn kt_header_super_call_args(class_node: &SyntaxNode) -> Option<SyntaxNode> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_SUPER_TYPE_LIST)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        .find_map(|ds| {
            ds.children()
                .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
        })
}

/// The `KT_VALUE_ARG_LIST` of a secondary constructor's `super(...)`
/// delegation call, or `None` when it delegates with `this(...)` instead (a
/// distinct call site, not covered here).
fn kt_secondary_super_call_args(sec: &SyntaxNode) -> Option<SyntaxNode> {
    let call = sec
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)?;
    let is_super = call
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::KT_SUPER_KW);
    if !is_super {
        return None;
    }
    call.children()
        .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
}

/// The names of a secondary constructor's own value parameters, in scope as
/// locals at its `super(...)`/`this(...)` delegation call site.
fn kt_value_param_names(sec: &SyntaxNode) -> rustc_hash::FxHashSet<SmolStr> {
    let Some(list) = kt_secondary_param_list(sec) else {
        return rustc_hash::FxHashSet::default();
    };
    list.children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
        .filter_map(|p| {
            p.children()
                .find(|c| c.kind() == SyntaxKind::KT_NAME)
                .and_then(|n| kt_ident_of(&n))
        })
        .collect()
}

fn kt_delegation(sec: &SyntaxNode) -> (Option<usize>, Option<SyntaxNode>) {
    let Some(call) = sec
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)
    else {
        return (None, None);
    };
    let is_this = call
        .children_with_tokens()
        .any(|c| c.kind() == SyntaxKind::KT_THIS_KW);
    if !is_this {
        return (None, None);
    }
    let Some(list) = call
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
    else {
        return (None, None);
    };
    let args = list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .count();
    (Some(args), Some(call))
}

#[cfg(test)]
mod tests {
    use super::cyclic_delegations;

    #[test]
    fn constructor_delegation_long_chains_and_cycles() {
        const LENGTH: usize = 100_000;
        let mut edges: Vec<_> = (1..LENGTH).map(Some).collect();
        edges.push(None);
        assert!(cyclic_delegations(&edges).into_iter().all(|cyclic| !cyclic));

        edges[LENGTH - 1] = Some(LENGTH / 2);
        edges.push(Some(LENGTH - 1));
        edges.push(None);
        edges.push(Some(LENGTH + 1));
        let cyclic = cyclic_delegations(&edges);
        assert!(cyclic[..=LENGTH].iter().all(|flag| *flag));
        assert!(!cyclic[LENGTH + 1]);
        assert!(!cyclic[LENGTH + 2]);
    }
}
