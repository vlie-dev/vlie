// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invalid `super` calls and constructor delegation.

use super::*;

// ── K13012 KSuperCallWithDefaultParameters ──────────────────

/// The effective member `super.member(...)` binds to in the type `super`
/// names, read from that type's override table.
struct SuperCallTarget {
    /// `true` once any matching candidate is not `abstract`. `super`
    /// dispatch is statically bound to the named supertype's own effective
    /// member, so a concrete candidate makes the call legal.
    any_concrete: bool,
    /// Per-parameter-position default-value flags, merged across every
    /// candidate. An overriding function may never restate a default
    /// (`K13011`), so at most one candidate in the whole chain sets one.
    default_positions: Vec<bool>,
}

/// The target of `super.name(...)` with `arguments` arguments on `start`:
/// the one signature arity that can take them by leaving defaults out.
/// `None` when a member could be hidden, a signature takes exactly that
/// many, or arity can't pick one.
fn super_call_target(
    cx: &SemanticContext<'_>,
    start: TypeId<'_>,
    name: &str,
    arguments: usize,
) -> Option<SuperCallTarget> {
    let table = vlie_infer::override_table(cx.db(), cx.view(), start);
    if !table.complete {
        return None;
    }
    let mut by_arity: Vec<SuperCallTarget> = Vec::new();
    for member in members_of(&table).filter(|m| !m.property && m.name.as_str() == name) {
        let arity = member.parameters.len();
        if member.parameters.iter().any(|p| p.vararg) {
            return None;
        }
        let found = by_arity
            .iter()
            .position(|t| t.default_positions.len() == arity);
        let at = found.unwrap_or_else(|| {
            by_arity.push(SuperCallTarget {
                any_concrete: false,
                default_positions: vec![false; arity],
            });
            by_arity.len() - 1
        });
        let target = &mut by_arity[at];
        for (position, parameter) in target.default_positions.iter_mut().zip(&member.parameters) {
            *position |= parameter.default;
        }
        target.any_concrete |= !member.is_abstract;
    }
    if by_arity
        .iter()
        .any(|t| t.default_positions.len() == arguments)
    {
        return None;
    }
    let mut applicable = by_arity.into_iter().filter(|t| {
        t.default_positions
            .get(arguments..)
            .is_some_and(|omitted| omitted.iter().all(|&default| default))
    });
    let target = applicable.next()?;
    applicable.next().is_none().then_some(target)
}

/// Whether a `KT_VALUE_ARG` is named (`f(x = 1)`) or spread (`f(*xs)`) — either
/// shape breaks the simple positional-index matching the default-parameter
/// condition relies on.
fn value_arg_is_named_or_spread(arg: &SyntaxNode) -> bool {
    arg.children().any(|c| c.kind() == SyntaxKind::KT_NAME)
        || arg
            .children_with_tokens()
            .any(|c| c.kind() == SyntaxKind::STAR)
}

/// K13012 and K13019 — an invalid `super` call or constructor-delegation
/// call, each condition under its own code:
///
/// - **K13012, `super.member(...)` with defaulted arguments**: the call omits
///   trailing arguments that only have a value through a default parameter —
///   `super` dispatch is statically bound and cannot use the `$default`
///   synthetic bridge a normal call would;
/// - **K13019, constructor delegation**: a class with a primary constructor whose
///   secondary constructor either has no delegation call at all, or delegates
///   via `super(...)` instead of `this(...)` — only `this(...)` delegation to
///   the primary constructor is legal once one exists. An enum class's
///   illegal `super(...)` delegation is left to
///   `DelegationSuperCallInEnumConstructor` (`K24003`)'s exclusive
///   CST-decidable slice, so this check skips that specific shape — a missing
///   delegation call still fires for enum classes.
///
/// The abstract-`super`-member condition this card's Detection paragraph also
/// names is **not** duplicated here: it is already sound and fully covered by
/// [`KAbstractMemberAccessedDirectly`](DiagnosticKind::KAbstractMemberAccessedDirectly)
/// (`K07005`), the Kotlin twin of `AbstractMemberAccessedDirectly` (`J07005`) —
/// both are emitted by `vlie-infer`'s shared call walk, which picks the kind
/// from the source file's language. Re-checking it here with this theme's
/// coarser item-tree walk would either duplicate the diagnostic or
/// under-report next to the type-inference version — this check defers to it
/// entirely.
///
/// Two remaining FIR conditions this card's compiler-ref list cites are
/// deferred: `PROTECTED_CONSTRUCTOR_NOT_IN_SUPER_CALL`, and the
/// no-primary-constructor `EXPLICIT_DELEGATION_CALL_REQUIRED` case (needs
/// supertype constructor resolution). Neither has the infrastructure this
/// theme currently builds.
pub struct KotlinSuperCallErrorCheck;

impl SemanticCheck for KotlinSuperCallErrorCheck {
    fn name(&self) -> &'static str {
        "KotlinSuperCallErrorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KSuperCallWithDefaultParameters,
            DiagnosticKind::KPrimaryConstructorDelegationCallExpected,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSuperCallErrorVisitor)
    }
}

struct KotlinSuperCallErrorVisitor;

impl SemanticVisitor for KotlinSuperCallErrorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_SUPER_EXPR, SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        match node.kind() {
            SyntaxKind::KT_SUPER_EXPR => check_super_call(node, cx, out),
            SyntaxKind::KT_CLASS_DECL => check_constructor_delegation(node, out),
            _ => {}
        }
    }
}

fn check_super_call(node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
    if !receivers::is_super_dot_receiver(node) {
        return;
    }
    let Some(dot) = node.parent() else { return };
    let Some(call) = dot.parent() else { return };
    // Only an explicit call (`super.f(...)`) is in scope — property/field
    // access via `super` has no analogous default-argument or dispatch-bridge
    // hazard.
    if call.kind() != SyntaxKind::KT_CALL_EXPR || call.children().next().as_ref() != Some(&dot) {
        return;
    }
    let Some(member_tok) = receivers::dot_selector_token(&dot) else {
        return;
    };
    let member = SmolStr::new(vlie_parser::identifier_name(member_tok.text()));

    let Some(arg_list) = call
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
    else {
        return;
    };
    let args: Vec<SyntaxNode> = arg_list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
        .collect();
    let arg_count = args.len();
    let has_named_or_spread = args.iter().any(value_arg_is_named_or_spread);

    let Some(class) = node.ancestors().find(|a| {
        matches!(
            a.kind(),
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
        )
    }) else {
        return;
    };

    // A `super<Type>.member()` qualifier picks its resolved supertype directly.
    let qualifier_tid = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
        .and_then(|ty| {
            let type_ref = vlie_def::kotlin_type_ref(&ty);
            cx.resolve_type_ref_at(node, &type_ref)
        });

    let target_tid = match qualifier_tid {
        Some(tid) => Some(tid),
        None => {
            // Exactly one direct supertype whose closure declares this name —
            // two or more is `KAmbiguousSuper`'s responsibility, so this check
            // stays silent on that shape rather than double-report.
            let mut matches = Vec::new();
            for super_type in receivers::direct_supertype_nodes(&class) {
                let type_ref = vlie_def::kotlin_type_ref(&super_type);
                let Some(tid) = cx.resolve_type_ref_at(node, &type_ref) else {
                    continue;
                };
                let table = vlie_infer::override_table(cx.db(), cx.view(), tid);
                if members_of(&table).any(|m| m.name.as_str() == member.as_str()) {
                    matches.push(tid);
                }
            }
            if matches.len() == 1 {
                Some(matches[0])
            } else {
                None
            }
        }
    };
    let Some(target_tid) = target_tid else {
        return;
    };

    let Some(SuperCallTarget {
        any_concrete,
        default_positions,
    }) = super_call_target(cx, target_tid, member.as_str(), arg_count)
    else {
        return;
    };

    // An abstract-only target is already flagged by
    // `KAbstractMemberAccessedDirectly` (K07005, a cross-language type-inference
    // by-product), and an abstract function can never declare a default value
    // (`K14017`) — so there is nothing left to check here either way.
    if !any_concrete {
        return;
    }

    if has_named_or_spread {
        return;
    }
    if default_positions[arg_count..].iter().any(|&d| d) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::KSuperCallWithDefaultParameters,
            member_tok.text_range(),
            [SmolStr::new(member)],
        ));
    }
}

/// A class with a primary constructor whose secondary constructor either lacks
/// a delegation call, or delegates via `super(...)` instead of `this(...)` —
/// only `this(...)` delegation to the primary constructor is legal once one
/// exists. Pure CST: no resolution needed.
fn check_constructor_delegation(class: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if class.kind() != SyntaxKind::KT_CLASS_DECL {
        return;
    }
    if !class
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
    {
        return;
    }
    // An enum class's illegal `super(...)` delegation is
    // `DelegationSuperCallInEnumConstructor` (K24003)'s exclusive CST-decidable
    // slice — skip that specific shape here so the two checks never
    // double-report the same node. A missing delegation call is not that
    // card's concern, so it still fires for enum classes below.
    let is_enum = class_is_enum(class);
    let Some(class_name) = class
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| last_ident(&n))
    else {
        return;
    };
    for body in class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
    {
        for sec in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        {
            let deleg = sec
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL);
            let (anchor, flag) = match &deleg {
                None => {
                    let anchor = sec
                        .children_with_tokens()
                        .filter_map(|c| c.into_token())
                        .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "constructor")
                        .map(|t| t.text_range())
                        .unwrap_or_else(|| sec.text_range());
                    (anchor, true)
                }
                Some(call) => {
                    let is_super = !is_enum
                        && call
                            .children_with_tokens()
                            .any(|c| c.kind() == SyntaxKind::KT_SUPER_KW);
                    (call.text_range(), is_super)
                }
            };
            if flag {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KPrimaryConstructorDelegationCallExpected,
                    anchor,
                    [class_name.clone()],
                ));
            }
        }
    }
}
