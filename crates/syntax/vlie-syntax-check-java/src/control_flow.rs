// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J19001 — BreakOutsideSwitchOrLoop
//! J19002 — BreakOutsideSwitchExpr
//! J19003 — ContinueOutsideLoop
//! J19004 — ContinueOutsideSwitchExpr
//! J19005 — YieldOutsideSwitchExpr
//! J19006 — ReturnOutsideMethod
//! J19008 — ReturnOutsideSwitchExpr
//! J19009 — NotLoopLabel

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{JumpTarget, ParentMap, SyntaxCheck, SyntaxContext};
use vlie_syntax::parser::SyntaxNode;

fn has_label(node: &SyntaxNode) -> bool {
    node.children()
        .any(|child| matches!(child.kind(), SyntaxKind::NAME | SyntaxKind::NAME_REF))
        || node
            .children_with_tokens()
            .filter_map(|child| child.into_token())
            .any(|token| token.kind() == SyntaxKind::IDENT)
}

pub(super) struct ControlFlowCheck;

impl SyntaxCheck for ControlFlowCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JBreakOutsideSwitchOrLoop,
            DiagnosticKind::JBreakOutsideSwitchExpr,
            DiagnosticKind::JContinueOutsideLoop,
            DiagnosticKind::JContinueOutsideSwitchExpr,
            DiagnosticKind::JYieldOutsideSwitchExpr,
            DiagnosticKind::JReturnOutsideMethod,
            DiagnosticKind::JReturnOutsideSwitchExpr,
            DiagnosticKind::JNotLoopLabel,
        ]
    }

    fn name(&self) -> &'static str {
        "ControlFlow"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        _node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        _out: &mut Vec<Diagnostic>,
    ) {
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        match node.kind() {
            SyntaxKind::BREAK_STMT | SyntaxKind::CONTINUE_STMT => {
                if let Some(diagnostic) = jump_diagnostic(node, context) {
                    out.push(diagnostic);
                }
            }
            SyntaxKind::YIELD_STMT => {
                // Below Java 14 `yield(...)` calls a method named `yield`,
                // which `J27018` reports.
                if !context.java_has_switch_expression() && !is_call_below_release_14(node, context)
                {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JYieldOutsideSwitchExpr,
                        node.text_range(),
                    ));
                }
            }
            // javac checks for a method first, so a `return` in a switch
            // expression of an initializer is `ret.outside.meth`.
            SyntaxKind::RETURN_STMT if !context.java_return_allowed() => {
                out.push(Diagnostic::new(
                    DiagnosticKind::JReturnOutsideMethod,
                    node.text_range(),
                ));
            }
            SyntaxKind::RETURN_STMT if context.java_has_switch_expression() => {
                out.push(Diagnostic::new(
                    DiagnosticKind::JReturnOutsideSwitchExpr,
                    node.text_range(),
                ));
            }
            _ => {}
        }
    }
}

/// The error a `break` or `continue` statement makes, as javac 25 decides
/// it by walking out from the jump (JLS 14.15, 14.16).
///
/// A labeled jump looks for its label first: a missing label is
/// `J06002`, reported elsewhere, and a `continue` whose label names no loop
/// is `J19009`, even across a switch expression. An unlabeled `break`
/// stops at the innermost loop or switch statement and an unlabeled
/// `continue` at the innermost loop. A switch expression between the jump
/// and its target makes the jump leave the switch expression, and no target
/// at all makes it a jump outside a loop.
fn jump_diagnostic(node: &SyntaxNode, context: &SyntaxContext) -> Option<Diagnostic> {
    let is_break = node.kind() == SyntaxKind::BREAK_STMT;
    let outside_switch_expression = if is_break {
        DiagnosticKind::JBreakOutsideSwitchExpr
    } else {
        DiagnosticKind::JContinueOutsideSwitchExpr
    };
    let mut crossed_switch_expression = false;
    if has_label(node) {
        let name = super::label::label_name(node)?;
        for target in context.java_jump_targets() {
            match target {
                JumpTarget::SwitchExpression => crossed_switch_expression = true,
                JumpTarget::Labeled { label, is_loop } if *label == name => {
                    return if !is_break && !is_loop {
                        Some(Diagnostic::with_args(
                            DiagnosticKind::JNotLoopLabel,
                            node.text_range(),
                            [name],
                        ))
                    } else if crossed_switch_expression {
                        Some(Diagnostic::new(
                            outside_switch_expression,
                            node.text_range(),
                        ))
                    } else {
                        None
                    };
                }
                _ => {}
            }
        }
        return None;
    }
    for target in context.java_jump_targets() {
        match target {
            JumpTarget::Loop => return None,
            JumpTarget::SwitchStatement if is_break => return None,
            JumpTarget::SwitchExpression => {
                return Some(Diagnostic::new(
                    outside_switch_expression,
                    node.text_range(),
                ));
            }
            _ => {}
        }
    }
    let outside = if is_break {
        DiagnosticKind::JBreakOutsideSwitchOrLoop
    } else {
        DiagnosticKind::JContinueOutsideLoop
    };
    Some(Diagnostic::new(outside, node.text_range()))
}

/// Whether a `yield` statement is, at the target release, the method call
/// `yield(...)`: below Java 14 there is no `yield` statement, and javac
/// reads one whose value is parenthesized as an unqualified call.
pub(super) fn is_call_below_release_14(node: &SyntaxNode, context: &SyntaxContext) -> bool {
    context.java_version() < vlie_core::JavaVersion(14)
        && node
            .children()
            .next()
            .is_some_and(|value| value.kind() == SyntaxKind::PAREN_EXPR)
}
