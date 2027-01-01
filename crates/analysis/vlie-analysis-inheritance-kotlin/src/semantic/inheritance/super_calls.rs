// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Invalid `super` calls and constructor delegation.

use rustc_hash::FxHashMap;
use vlie_core::KotlincChange;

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

/// The target of `super.name(...)` on `start`, with `arguments` value
/// arguments and `lambdas` trailing lambdas, which fill the last parameters:
/// the one signature arity that can take them by leaving defaults out. A
/// `named` argument can fill any parameter, so only the number of defaults
/// then limits what the call leaves out.
/// `None` when a member could be hidden, a signature takes exactly that
/// many, or arity can't pick one.
///
/// A default an overridden function declares counts where the compiler has
/// [`KotlincChange::SuperCallInheritedDefault`].
fn super_call_target(
    cx: &SemanticContext<'_>,
    start: TypeId<'_>,
    name: &str,
    arguments: usize,
    lambdas: usize,
    named: bool,
) -> Option<SuperCallTarget> {
    let table = vlie_inference_bodies::override_table(cx.db(), cx.view(), start);
    if !table.complete {
        return None;
    }
    let inherits_defaults =
        vlie_salsa::resolve_target_versions(cx.db(), cx.file().file_id(cx.db()))
            .kotlinc_has(KotlincChange::SuperCallInheritedDefault);
    let mut effective = None;
    let mut by_arity = FxHashMap::default();
    for (inherited, member) in
        members_of(&table).filter(|(_, m)| !m.property && m.name.as_str() == name)
    {
        let arity = member.parameters.len();
        if arity == arguments + lambdas || member.parameters.iter().any(|p| p.vararg) {
            return None;
        }
        #[cfg(test)]
        ARITY_LOOKUPS.set(ARITY_LOOKUPS.get() + 1);
        let target = by_arity.entry(arity).or_insert_with(|| SuperCallTarget {
            any_concrete: false,
            default_positions: vec![false; arity],
        });
        target.any_concrete |= !member.is_abstract;
        // Before 2.1.20 a hidden inherited declaration contributes no
        // defaults. Index effective slots once, only on that path.
        if !inherits_defaults && let Some(index) = inherited {
            let visible = effective.get_or_insert_with(|| {
                let mut visible = vec![false; table.inherited.len()];
                for slot in table.slots.iter().filter(|s| !s.declared) {
                    for &position in &slot.members {
                        visible[position] = true;
                    }
                }
                visible
            });
            if !visible[index] {
                continue;
            }
        }
        for (position, parameter) in target.default_positions.iter_mut().zip(&member.parameters) {
            *position |= parameter.default;
        }
    }
    let mut applicable = by_arity.into_values().filter(|t| {
        let positions = &t.default_positions;
        if named {
            let defaults = positions.iter().filter(|&&default| default).count();
            return positions
                .len()
                .checked_sub(arguments + lambdas)
                .is_some_and(|omitted| omitted <= defaults);
        }
        positions
            .len()
            .checked_sub(lambdas)
            .and_then(|end| positions.get(arguments..end))
            .is_some_and(|omitted| omitted.iter().all(|&default| default))
    });
    let target = applicable.next()?;
    applicable.next().is_none().then_some(target)
}

/// Whether a `KT_VALUE_ARG` is named (`f(x = 1)`).
fn value_arg_is_named(arg: &SyntaxNode) -> bool {
    arg.children().any(|c| c.kind() == SyntaxKind::KT_NAME)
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
///   `super(...)` delegation is also `K24003`, as kotlinc reports both.
///
/// The abstract-`super`-member condition this card's Detection paragraph also
/// names is **not** duplicated here: it is already sound and fully covered by
/// [`KAbstractMemberAccessedDirectly`](DiagnosticKind::KAbstractMemberAccessedDirectly)
/// (`K07005`), the Kotlin twin of `AbstractMemberAccessedDirectly` (`J07005`) —
/// both are emitted by `vlie-inference-bodies`'s shared call walk, which picks the kind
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
    // Only an explicit call (`super.f(...)`) is in scope — property/field
    // access via `super` has no analogous default-argument or dispatch-bridge
    // hazard.
    let Some(call) = receivers::call_suffixes(&dot) else {
        return;
    };
    let Some(member_tok) = receivers::dot_selector_token(&dot) else {
        return;
    };
    let member = SmolStr::new(vlie_parse_queries::identifier_name(member_tok.text()));

    let arg_count = call.value_args().len();
    let named = call.value_args().iter().any(value_arg_is_named);

    let Some(class) = receivers::enclosing_classifier(node) else {
        return;
    };

    // A `super<Type>.member()` qualifier picks its resolved supertype directly.
    let qualifier_tid = node
        .children()
        .find(|c| c.kind() == SyntaxKind::KT_USER_TYPE)
        .and_then(|ty| {
            let type_ref = vlie_item_tree::kotlin_type_ref(&ty);
            cx.resolve_type_ref_at(node, &type_ref)
        });

    let target_tid = match qualifier_tid {
        Some(tid) => Some(tid),
        None => {
            // Two or more candidates are `KAmbiguousSuper`'s responsibility,
            // so this check stays silent rather than double-report.
            match receivers::super_candidates(
                cx,
                &class,
                &dot,
                &vlie_item_tree::Name::new(member.as_str()),
            )[..]
            {
                [only] => Some(only),
                _ => None,
            }
        }
    };
    let Some(target_tid) = target_tid else {
        return;
    };

    let Some(SuperCallTarget {
        any_concrete,
        default_positions,
    }) = super_call_target(
        cx,
        target_tid,
        member.as_str(),
        arg_count,
        call.trailing_lambdas(),
        named,
    )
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

    // A named call reaches here only when it leaves a parameter out.
    if named || default_positions[arg_count..].iter().any(|&d| d) {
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
                    let is_super = call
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

#[cfg(test)]
thread_local! {
    static ARITY_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::ARITY_LOOKUPS;
    use vlie_diagnostics::DiagnosticKind;
    use vlie_salsa::TestDb;

    #[test]
    fn super_defaults_bucket_each_candidate_once() {
        let (mut db, file) = TestDb::single_kotlin(
            "open class Base {
                fun f(a: Int = 1) {}
                fun f(a: Int, b: Int) {}
                fun f(a: Int, b: Int, c: Int) {}
                fun f(a: Int, b: Int, c: Int, d: Int) {}
            }
            class Derived : Base() { fun test() = super.f() }",
        );
        db.seal_workspace();
        ARITY_LOOKUPS.set(0);
        let diagnostics = vlie_analysis_semantic_context::semantic::run_semantic_checks(
            db.db(),
            file,
            &[Box::new(super::KotlinSuperCallErrorCheck)],
        );
        assert_eq!(
            diagnostics
                .iter()
                .filter(|d| d.kind == DiagnosticKind::KSuperCallWithDefaultParameters)
                .count(),
            1
        );
        assert_eq!(ARITY_LOOKUPS.get(), 4);
    }
}
