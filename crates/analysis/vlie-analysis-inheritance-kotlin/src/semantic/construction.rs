// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin construction semantic checks (theme `K24`): constructor delegation
//! cycles over the declarations.

use rustc_hash::FxHashMap;
use vlie_analysis_declarations_kotlin::semantic::cyclic_nodes;
use vlie_analysis_semantic_context::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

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
    /// The `this(...)` call of a secondary constructor and the number of
    /// its arguments.
    delegation: Option<(SyntaxNode, usize)>,
}

impl SemanticVisitor for KotlinCyclicConstructorDelegationVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let mut ctors: Vec<KtCtor> = Vec::new();

        if node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
        {
            let Some(arity) = kt_primary_param_list(node)
                .and_then(|list| kt_arity(&list, SyntaxKind::KT_CLASS_PARAM))
            else {
                return;
            };
            ctors.push(KtCtor {
                arity,
                delegation: None,
            });
        }

        for sec in kt_secondary_constructors(node) {
            let Some(arity) = kt_secondary_param_list(&sec)
                .and_then(|list| kt_arity(&list, SyntaxKind::KT_PARAM))
            else {
                return;
            };
            ctors.push(KtCtor {
                arity,
                delegation: kt_this_delegation(&sec),
            });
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
                let (_, arguments) = ctor.delegation.as_ref()?;
                targets.get(arguments).copied().flatten()
            })
            .collect();
        // kotlinc also reports the calls on the way into a cycle.
        let cyclic = cyclic_nodes(edges.len(), |index| edges[index]);
        for (ctor, cyclic) in ctors.iter().zip(cyclic) {
            if cyclic && let Some((call, _)) = &ctor.delegation {
                out.push(Diagnostic::new(
                    DiagnosticKind::KCyclicConstructorDelegation,
                    call.text_range(),
                ));
            }
        }
    }
}

/// The parameter list of the primary constructor of a class declaration.
pub(crate) fn kt_primary_param_list(class_node: &SyntaxNode) -> Option<SyntaxNode> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)?
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_PARAM_LIST)
}

/// The `KT_PARAM_LIST` of a secondary constructor's own value parameters.
pub(crate) fn kt_secondary_param_list(sec: &SyntaxNode) -> Option<SyntaxNode> {
    sec.children()
        .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
}

/// How many parameters of kind `param` the list has; `None` when a default
/// or a `vararg` lets a call pass another number of arguments.
fn kt_arity(list: &SyntaxNode, param: SyntaxKind) -> Option<usize> {
    list.children()
        .filter(|c| c.kind() == param)
        .try_fold(0, |count, param| {
            (!kt_param_is_ambiguous(&param)).then_some(count + 1)
        })
}

/// The secondary constructors a class declares.
pub(crate) fn kt_secondary_constructors(
    class_node: &SyntaxNode,
) -> impl Iterator<Item = SyntaxNode> {
    kt_class_body(class_node)
        .into_iter()
        .flat_map(|body| body.children())
        .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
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

/// The `this(...)` call a secondary constructor delegates with and the
/// number of its arguments; `None` while its argument list is missing.
fn kt_this_delegation(sec: &SyntaxNode) -> Option<(SyntaxNode, usize)> {
    let call = kt_delegation_call(sec).filter(|call| {
        call.children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::KT_THIS_KW)
    })?;
    let arguments = kt_call_args(&call)?
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .count();
    Some((call, arguments))
}

/// The `this(...)` or `super(...)` call of a secondary constructor.
pub(crate) fn kt_delegation_call(sec: &SyntaxNode) -> Option<SyntaxNode> {
    sec.children()
        .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)
}

/// The argument list written directly under `node`.
pub(crate) fn kt_call_args(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children()
        .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
}

/// The `KT_CLASS_BODY` of a Kotlin class declaration, if present.
pub(crate) fn kt_class_body(class_node: &SyntaxNode) -> Option<SyntaxNode> {
    class_node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
}
