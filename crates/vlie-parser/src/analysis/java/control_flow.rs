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

use vlie_common::{Diagnostic, DiagnosticKind, FileId, Language, SyntaxKind};

use crate::analysis::{JumpTarget, ParentMap, SyntaxCheck, SyntaxContext};
use crate::parser::SyntaxNode;

#[cfg(test)]
fn is_loop(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::FOR_STMT
            | SyntaxKind::FOR_EACH_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::DO_WHILE_STMT
    )
}

#[cfg(test)]
fn is_loop_or_switch(kind: SyntaxKind) -> bool {
    is_loop(kind) || matches!(kind, SyntaxKind::SWITCH_STMT)
}

#[cfg(test)]
fn is_method_boundary(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::LAMBDA_EXPR
    )
}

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
    context.java_version() < vlie_common::JavaVersion(14)
        && node
            .children()
            .next()
            .is_some_and(|value| value.kind() == SyntaxKind::PAREN_EXPR)
}

#[cfg(test)]
pub(super) struct BreakOutsideSwitchOrLoop;

#[cfg(test)]
impl SyntaxCheck for BreakOutsideSwitchOrLoop {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JBreakOutsideSwitchOrLoop]
    }

    fn name(&self) -> &'static str {
        "BreakOutsideSwitchOrLoop"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::BREAK_STMT {
            return;
        }
        // Labeled break can target any enclosing labeled statement — skip.
        if node.children().any(|c| c.kind() == SyntaxKind::NAME) {
            return;
        }
        let mut saw_target = false;
        for ancestor in parent_map.ancestors(node) {
            if is_loop_or_switch(ancestor.kind()) {
                saw_target = true;
                break;
            }
            if is_method_boundary(ancestor.kind()) || ancestor.kind() == SyntaxKind::SOURCE_FILE {
                break;
            }
        }
        if !saw_target {
            out.push(Diagnostic::new(
                DiagnosticKind::JBreakOutsideSwitchOrLoop,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct BreakOutsideSwitchExpr;

#[cfg(test)]
impl SyntaxCheck for BreakOutsideSwitchExpr {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JBreakOutsideSwitchExpr]
    }

    fn name(&self) -> &'static str {
        "BreakOutsideSwitchExpr"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::BREAK_STMT {
            return;
        }
        // Labeled break — skip.
        if node.children().any(|c| c.kind() == SyntaxKind::NAME) {
            return;
        }
        let mut in_switch_expr = false;
        let mut in_loop = false;
        for ancestor in parent_map.ancestors(node) {
            if ancestor.kind() == SyntaxKind::SWITCH_EXPR {
                in_switch_expr = true;
            }
            if is_loop(ancestor.kind()) {
                in_loop = true;
                break;
            }
            if is_method_boundary(ancestor.kind()) || ancestor.kind() == SyntaxKind::SOURCE_FILE {
                break;
            }
        }
        if in_switch_expr && !in_loop {
            out.push(Diagnostic::new(
                DiagnosticKind::JBreakOutsideSwitchExpr,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct ContinueOutsideLoop;

#[cfg(test)]
impl SyntaxCheck for ContinueOutsideLoop {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JContinueOutsideLoop]
    }

    fn name(&self) -> &'static str {
        "ContinueOutsideLoop"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::CONTINUE_STMT {
            return;
        }
        // Labeled continue can target any enclosing labeled loop — skip.
        if node.children().any(|c| c.kind() == SyntaxKind::NAME) {
            return;
        }
        let mut saw_loop = false;
        for ancestor in parent_map.ancestors(node) {
            if is_loop(ancestor.kind()) {
                saw_loop = true;
                break;
            }
            if is_method_boundary(ancestor.kind()) || ancestor.kind() == SyntaxKind::SOURCE_FILE {
                break;
            }
        }
        if !saw_loop {
            out.push(Diagnostic::new(
                DiagnosticKind::JContinueOutsideLoop,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct ContinueOutsideSwitchExpr;

#[cfg(test)]
impl SyntaxCheck for ContinueOutsideSwitchExpr {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JContinueOutsideSwitchExpr]
    }

    fn name(&self) -> &'static str {
        "ContinueOutsideSwitchExpr"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::CONTINUE_STMT {
            return;
        }
        // Labeled continue — skip.
        if node.children().any(|c| c.kind() == SyntaxKind::NAME) {
            return;
        }
        let mut in_switch_expr = false;
        for ancestor in parent_map.ancestors(node) {
            if ancestor.kind() == SyntaxKind::SWITCH_EXPR {
                in_switch_expr = true;
            }
            if is_loop(ancestor.kind()) {
                return;
            }
            if is_method_boundary(ancestor.kind()) || ancestor.kind() == SyntaxKind::SOURCE_FILE {
                break;
            }
        }
        if in_switch_expr {
            out.push(Diagnostic::new(
                DiagnosticKind::JContinueOutsideSwitchExpr,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct YieldOutsideSwitchExpr;

#[cfg(test)]
impl SyntaxCheck for YieldOutsideSwitchExpr {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JYieldOutsideSwitchExpr]
    }

    fn name(&self) -> &'static str {
        "YieldOutsideSwitchExpr"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::YIELD_STMT {
            return;
        }
        let mut saw_switch_expr = false;
        for ancestor in parent_map.ancestors(node) {
            if ancestor.kind() == SyntaxKind::SWITCH_EXPR {
                saw_switch_expr = true;
                break;
            }
            if is_method_boundary(ancestor.kind()) || ancestor.kind() == SyntaxKind::SOURCE_FILE {
                break;
            }
        }
        if !saw_switch_expr {
            out.push(Diagnostic::new(
                DiagnosticKind::JYieldOutsideSwitchExpr,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
pub(super) struct ReturnOutsideMethod;

#[cfg(test)]
impl SyntaxCheck for ReturnOutsideMethod {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JReturnOutsideMethod]
    }

    fn name(&self) -> &'static str {
        "ReturnOutsideMethod"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::RETURN_STMT {
            return;
        }
        let mut saw_method = false;
        for ancestor in parent_map.ancestors(node) {
            if is_method_boundary(ancestor.kind()) {
                saw_method = true;
                break;
            }
            if ancestor.kind() == SyntaxKind::SOURCE_FILE {
                break;
            }
        }
        if !saw_method {
            out.push(Diagnostic::new(
                DiagnosticKind::JReturnOutsideMethod,
                node.text_range(),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_common::DiagnosticKind;

    use super::*;
    use crate::analysis::test_support::check_java;

    #[test]
    fn break_outside_loop_detected() {
        let diags = check_java("class T { void f() { break; } }", BreakOutsideSwitchOrLoop);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JBreakOutsideSwitchOrLoop);
    }

    #[test]
    fn break_inside_loop_ok() {
        let diags = check_java(
            "class T { void f() { for (;;) { break; } } }",
            BreakOutsideSwitchOrLoop,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn labeled_break_to_block_ok() {
        let diags = check_java(
            "class T { void f() { target: { break target; } } }",
            ControlFlowCheck,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn continue_outside_loop_detected() {
        let diags = check_java("class T { void f() { continue; } }", ContinueOutsideLoop);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JContinueOutsideLoop);
    }

    #[test]
    fn continue_inside_loop_ok() {
        let diags = check_java(
            "class T { void f() { for (;;) { continue; } } }",
            ContinueOutsideLoop,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn return_outside_method_detected() {
        let diags = check_java("class T { static { return; } }", ReturnOutsideMethod);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JReturnOutsideMethod);
    }

    #[test]
    fn return_inside_method_ok() {
        let diags = check_java("class T { void f() { return; } }", ReturnOutsideMethod);
        assert!(diags.is_empty());
    }

    #[test]
    fn break_in_switch_expr_detected() {
        let diags = check_java(
            "class T { void f() { int y = switch(x) { case 1 -> { break; 1; } default -> 0; }; } }",
            BreakOutsideSwitchExpr,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JBreakOutsideSwitchExpr);
    }

    #[test]
    fn break_in_loop_inside_switch_expr_ok() {
        let diags = check_java(
            "class T { void f(int x) { switch(x) { case 1 -> { for (;;) { break; } } } } }",
            BreakOutsideSwitchExpr,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn continue_in_switch_expr_detected() {
        let diags = check_java(
            "class T { void f() { int y = switch(x) { case 1 -> { continue; 1; } default -> 0; }; } }",
            ContinueOutsideSwitchExpr,
        );
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JContinueOutsideSwitchExpr);
    }

    #[test]
    fn continue_in_loop_inside_switch_expr_ok() {
        let diags = check_java(
            "class T { void f(int x) { switch(x) { case 1 -> { for (;;) { continue; } } } } }",
            ContinueOutsideSwitchExpr,
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn yield_outside_switch_expr_detected() {
        let diags = check_java("class T { void f() { yield 1; } }", YieldOutsideSwitchExpr);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].kind, DiagnosticKind::JYieldOutsideSwitchExpr);
    }
}
