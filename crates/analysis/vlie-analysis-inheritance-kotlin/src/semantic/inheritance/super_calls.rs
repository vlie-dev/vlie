// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration-level constructor delegation to the primary constructor.

use super::*;
use crate::semantic::construction::kt_secondary_constructors;

/// K13019: a class with a primary constructor requires its secondary
/// constructor to delegate through `this(...)`. An enum's `super(...)`
/// delegation is also reported as K24003.
pub struct KotlinSuperCallErrorCheck;

impl SemanticCheck for KotlinSuperCallErrorCheck {
    fn name(&self) -> &'static str {
        "KotlinSuperCallErrorCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KPrimaryConstructorDelegationCallExpected]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinSuperCallErrorVisitor)
    }
}

struct KotlinSuperCallErrorVisitor;

impl SemanticVisitor for KotlinSuperCallErrorVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        check_constructor_delegation(node, out);
    }
}

/// A class with a primary constructor whose secondary constructor either lacks
/// a delegation call, or delegates via `super(...)` instead of `this(...)` —
/// only `this(...)` delegation to the primary constructor is legal once one
/// exists. Pure CST: no resolution needed.
fn check_constructor_delegation(class: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if !class
        .children()
        .any(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)
    {
        return;
    }
    let Some(class_name) = owner_name(class) else {
        return;
    };
    for secondary in kt_secondary_constructors(class) {
        let delegation = secondary
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL);
        let at = match delegation {
            None => secondary
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "constructor")
                .map(|keyword| keyword.text_range()),
            Some(call) => call
                .children_with_tokens()
                .any(|c| c.kind() == SyntaxKind::KT_SUPER_KW)
                .then(|| call.text_range()),
        };
        out.extend(at.map(|at| {
            Diagnostic::with_args(
                DiagnosticKind::KPrimaryConstructorDelegationCallExpected,
                at,
                [class_name.clone()],
            )
        }));
    }
}
