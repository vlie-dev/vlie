// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Operators & conventions semantic checks (theme `EK18`).
//!
//! Rules over the resolved model for Kotlin's operator conventions. The shipped
//! subset is decidable from a single declaration's `operator` modifier, name, and
//! **declared** return type — no call-site inference or member model needed.

use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_resolve::ConventionName;
use vlie_salsa::WellKnownType;

use crate::semantic::common::significant_text;
use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// Whether `name` is a compound-assignment convention. Kotlin requires each to
/// return `Unit` (they mutate the receiver in place). `modAssign` is the legacy
/// name for `remAssign`, still recognized by the compiler.
fn is_assign_operator(name: &str) -> bool {
    matches!(
        ConventionName::from_name(name),
        Some(
            ConventionName::PlusAssign
                | ConventionName::MinusAssign
                | ConventionName::TimesAssign
                | ConventionName::DivAssign
                | ConventionName::RemAssign
                | ConventionName::ModAssign
        )
    )
}

/// K18001 — a compound-assignment operator whose **explicitly declared** return
/// type resolves to a type other than `kotlin.Unit`.
///
/// Sound and zero-false-positive: it fires only on a declared operator whose name
/// is a fixed assign-convention name and whose written return type resolves to a
/// concrete non-`Unit` declaration. A missing return type (implicit `Unit`, or an
/// expression body we do not infer) and an unresolvable return type are both
/// skipped — never guessed.
pub struct KotlinAssignmentOperatorCheck;

impl SemanticCheck for KotlinAssignmentOperatorCheck {
    fn name(&self) -> &'static str {
        "KotlinAssignmentOperatorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KAssignmentOperatorReturnsUnit]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinAssignmentOperatorVisitor)
    }
}

struct KotlinAssignmentOperatorVisitor;

impl SemanticVisitor for KotlinAssignmentOperatorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        // Must be a declared `operator` whose name is an assign-convention name.
        if !has_operator_modifier(node) {
            return;
        }
        let Some(name) = fun_name(node) else {
            return;
        };
        if !is_assign_operator(&name) {
            return;
        }

        // Only an *explicitly written* return type participates. No declared
        // return type means a block body (implicit `Unit`, fine) or an
        // expression body whose type we do not infer here.
        let Some(ret) = return_type_node(node) else {
            return;
        };

        // Resolve the declared return type. If it does not resolve (unknown
        // alias, missing dependency), stay silent — the soundness bottom rule,
        // mirroring the supertype-list check.
        let type_ref = vlie_def::kotlin_type_ref(&ret);
        let Some(tid) = cx.resolve_type_ref_at(&ret, &type_ref) else {
            return;
        };

        // Fire only when the resolved return type is definitively not `kotlin.Unit`.
        if tid.is(cx.db(), WellKnownType::KotlinUnit) {
            return;
        }

        let shown = last_ident(&ret).unwrap_or_else(|| SmolStr::new(significant_text(&ret)));
        out.push(Diagnostic::with_args(
            DiagnosticKind::KAssignmentOperatorReturnsUnit,
            ret.text_range(),
            [name, shown],
        ));
    }
}

/// K18003 — an `operator fun compareTo` whose **explicitly declared** return type
/// resolves to a type other than `kotlin.Int`.
///
/// The declaration-site analogue of [`KotlinAssignmentOperatorCheck`], keyed on
/// `compareTo` / `kotlin.Int` instead of the assign family / `kotlin.Unit`. Sound
/// and zero-false-positive by the same argument: it fires only on a declared
/// `operator fun compareTo` whose written return type resolves to a concrete
/// non-`Int` declaration; a missing return type and an unresolvable one are both
/// skipped, never guessed.
pub struct KotlinCompareToOperatorCheck;

impl SemanticCheck for KotlinCompareToOperatorCheck {
    fn name(&self) -> &'static str {
        "KotlinCompareToOperatorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KCompareToOperatorReturnsInt]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinCompareToOperatorVisitor)
    }
}

struct KotlinCompareToOperatorVisitor;

impl SemanticVisitor for KotlinCompareToOperatorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !has_operator_modifier(node) {
            return;
        }
        if fun_name(node).and_then(|name| ConventionName::from_name(&name))
            != Some(ConventionName::CompareTo)
        {
            return;
        }
        // Only an explicitly written return type participates.
        let Some(ret) = return_type_node(node) else {
            return;
        };
        // Resolve it; an unresolvable return type stays silent (soundness bottom).
        let type_ref = vlie_def::kotlin_type_ref(&ret);
        let Some(tid) = cx.resolve_type_ref_at(&ret, &type_ref) else {
            return;
        };
        if tid.is(cx.db(), WellKnownType::KotlinInt) {
            return;
        }
        let shown = last_ident(&ret).unwrap_or_else(|| SmolStr::new(significant_text(&ret)));
        out.push(Diagnostic::with_args(
            DiagnosticKind::KCompareToOperatorReturnsInt,
            ret.text_range(),
            [shown],
        ));
    }
}

/// The required value-parameter count (receiver excluded) for each fixed-arity
/// Kotlin operator convention. Returns `None` for variable-arity conventions
/// (`get`/`set`/`invoke`) and name-pattern ones (`componentN`), which are not
/// checked here.
fn required_operator_arity(name: &str) -> Option<usize> {
    use ConventionName as C;
    Some(match ConventionName::from_name(name)? {
        // Unary conventions take no value parameters.
        C::UnaryPlus | C::UnaryMinus | C::Not | C::Inc | C::Dec => 0,
        // Binary arithmetic / comparison / range / contains conventions take one,
        // as does each compound-assignment operator.
        C::Plus
        | C::Minus
        | C::Times
        | C::Div
        | C::Rem
        | C::Mod
        | C::RangeTo
        | C::RangeUntil
        | C::Contains
        | C::CompareTo
        | C::PlusAssign
        | C::MinusAssign
        | C::TimesAssign
        | C::DivAssign
        | C::RemAssign
        | C::ModAssign => 1,
        C::Get
        | C::Set
        | C::Invoke
        | C::Iterator
        | C::HasNext
        | C::Next
        | C::GetValue
        | C::SetValue
        | C::ProvideDelegate => return None,
    })
}

/// K18002 — an `operator` function of a fixed-arity convention declares the wrong
/// number of value parameters.
///
/// Purely CST-decidable (the `operator` modifier, the name, and the value-param
/// count), so it is sound and zero-false-positive. A `vararg` or defaulted
/// parameter makes the arity not statically pinned, so such declarations are
/// skipped — never guessed. Variable-arity (`get`/`set`/`invoke`) and
/// name-pattern (`componentN`) conventions are out of scope.
pub struct KotlinOperatorArityCheck;

impl SemanticCheck for KotlinOperatorArityCheck {
    fn name(&self) -> &'static str {
        "KotlinOperatorArityCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInapplicableOperatorModifier]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOperatorArityVisitor)
    }
}

struct KotlinOperatorArityVisitor;

impl SemanticVisitor for KotlinOperatorArityVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !has_operator_modifier(node) {
            return;
        }
        let Some(name) = fun_name(node) else {
            return;
        };
        let Some(required) = required_operator_arity(&name) else {
            return;
        };
        let Some(params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        else {
            return;
        };
        // A `vararg` or defaulted parameter makes the count not statically fixed —
        // skip, staying sound.
        if params_have_vararg_or_default(&params) {
            return;
        }
        let actual = params
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
            .count();
        if actual != required {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInapplicableOperatorModifier,
                params.text_range(),
                [
                    name,
                    SmolStr::new(required.to_string()),
                    SmolStr::new(actual.to_string()),
                ],
            ));
        }
    }
}

/// K18004 — an `infix` function that is not a member or extension taking exactly
/// one value parameter.
///
/// Purely CST-decidable: the `infix` modifier, the value-param count, an
/// extension `KT_RECEIVER_TYPE`, and the enclosing `KT_CLASS_BODY`. Sound and
/// zero-false-positive. A `vararg` or defaulted parameter (a real infix error in
/// kotlinc) is skipped to keep the arity facet trivially sound, mirroring K18002.
pub struct KotlinInfixModifierCheck;

impl SemanticCheck for KotlinInfixModifierCheck {
    fn name(&self) -> &'static str {
        "KotlinInfixModifierCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KInapplicableInfixModifier]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinInfixModifierVisitor)
    }
}

struct KotlinInfixModifierVisitor;

impl SemanticVisitor for KotlinInfixModifierVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !has_modifier(node, "infix") {
            return;
        }
        let Some(name) = fun_name(node) else {
            return;
        };
        let Some(params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
        else {
            return;
        };
        // A `vararg` or defaulted parameter makes the arity not statically fixed —
        // skip, staying sound (kotlinc also errors here, but this keeps the subset
        // unambiguous).
        if params_have_vararg_or_default(&params) {
            return;
        }
        let count = params
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
            .count();

        // Arity facet: an infix function must take exactly one value parameter.
        if count != 1 {
            out.push(Diagnostic::with_args(
                DiagnosticKind::KInapplicableInfixModifier,
                params.text_range(),
                [name],
            ));
            return;
        }

        // Member-or-extension facet: with the right arity, the function must still
        // be a member or an extension. An extension has a `KT_RECEIVER_TYPE` child;
        // a member's nearest enclosing declaration body is a `KT_CLASS_BODY`.
        let is_extension = node
            .children()
            .any(|c| c.kind() == SyntaxKind::KT_RECEIVER_TYPE);
        if is_extension || is_class_member(node) {
            return;
        }
        // Top-level or local non-extension `infix fun`.
        out.push(Diagnostic::with_args(
            DiagnosticKind::KInapplicableInfixModifier,
            params.text_range(),
            [name],
        ));
    }
}

/// Whether the function's nearest enclosing block-like ancestor is a class body
/// (making it a member) rather than a function body / lambda (making it local) or
/// the file root (making it top-level).
fn is_class_member(fun: &SyntaxNode) -> bool {
    for anc in fun.ancestors().skip(1) {
        match anc.kind() {
            SyntaxKind::KT_CLASS_BODY => return true,
            // A function body is a bare `KT_BLOCK`; a lambda body is a
            // `KT_LAMBDA_EXPR`. Either means the function is local, not a member.
            SyntaxKind::KT_BLOCK | SyntaxKind::KT_LAMBDA_EXPR => return false,
            _ => {}
        }
    }
    false
}

/// Whether any parameter in the list is `vararg` or carries a default value
/// (`= expr`), either of which makes the fixed-arity check inapplicable.
fn params_have_vararg_or_default(param_list: &SyntaxNode) -> bool {
    param_list
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PARAM)
        .any(|p| {
            p.descendants_with_tokens().any(|c| {
                c.as_token()
                    .is_some_and(|t| t.kind() == SyntaxKind::EQ || t.text() == "vararg")
            })
        })
}

/// Whether the function declaration carries the `operator` modifier.
fn has_operator_modifier(fun: &SyntaxNode) -> bool {
    has_modifier(fun, "operator")
}

/// Whether the function declaration carries a modifier with the given soft-keyword
/// text (`operator`, `infix`, …), kept as a token in the `KT_MODIFIER_LIST`.
fn has_modifier(fun: &SyntaxNode, modifier: &str) -> bool {
    fun.children()
        .find(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .is_some_and(|ml| {
            ml.descendants_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.text() == modifier)
        })
}

/// The declared function name — the `IDENT` inside the `KT_NAME` child.
fn fun_name(fun: &SyntaxNode) -> Option<SmolStr> {
    fun.children()
        .find(|c| c.kind() == SyntaxKind::KT_NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
        })
}

/// The declared return-type node: the first type-kind child that appears after
/// the parameter list. The receiver is wrapped in `KT_RECEIVER_TYPE` and type
/// parameters in `KT_TYPE_PARAM_LIST`, so neither is mistaken for the return type.
fn return_type_node(fun: &SyntaxNode) -> Option<SyntaxNode> {
    let mut after_params = false;
    for child in fun.children() {
        if child.kind() == SyntaxKind::KT_PARAM_LIST {
            after_params = true;
            continue;
        }
        if after_params && is_type_node(child.kind()) {
            return Some(child);
        }
    }
    None
}

fn is_type_node(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_NULLABLE_TYPE | SyntaxKind::KT_FUNCTION_TYPE
    )
}

/// The last `IDENT` token in `node` — the simple name of a (possibly qualified)
/// type reference.
fn last_ident(node: &SyntaxNode) -> Option<SmolStr> {
    node.descendants_with_tokens()
        .filter_map(|c| c.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
        .last()
        .map(|t| SmolStr::new(vlie_parser::identifier_name(t.text())))
}
