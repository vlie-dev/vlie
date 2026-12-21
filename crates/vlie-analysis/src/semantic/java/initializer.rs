// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Initializer-block completion check (theme `EJ20`).
//!
//! An instance or static initializer block must be able to complete normally
//! (JLS §8.6, §8.7, §14.22) — it may not end on every path in a `throw` or an
//! infinite loop. This is a structural normal-completion analysis over the
//! block's statements; it is deliberately conservative (it only reports a block
//! it can *prove* cannot complete normally) so it never false-positives on a
//! loop that a `break` can exit or on a `try`/labeled statement whose completion
//! it does not fully model.

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_parser::SyntaxNode;

use crate::semantic::{SemanticCheck, SemanticContext, SemanticVisitor};

/// J20002 — an initializer block that cannot complete normally.
pub struct InitializerCompletionCheck;

impl SemanticCheck for InitializerCompletionCheck {
    fn name(&self) -> &'static str {
        "InitializerCompletionCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::InitializerCannotCompleteNormally]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(InitializerCompletionVisitor)
    }
}

struct InitializerCompletionVisitor;

impl SemanticVisitor for InitializerCompletionVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::INITIALIZER_BLOCK]
    }

    fn visit(&mut self, node: &SyntaxNode, _cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(block) = node.children().find(|c| c.kind() == SyntaxKind::BLOCK) else {
            return;
        };
        // Only report a block we can prove diverges — an empty/partial block or
        // one with a parse error is left alone.
        if block_has_error(&block) {
            return;
        }
        if !block_can_complete_normally(&block) {
            out.push(Diagnostic::new(
                DiagnosticKind::InitializerCannotCompleteNormally,
                node.text_range(),
            ));
        }
    }
}

/// Whether any `ERROR` node appears in the block's subtree (a broken parse).
fn block_has_error(block: &SyntaxNode) -> bool {
    block.descendants().any(|n| n.kind() == SyntaxKind::ERROR)
}

/// Whether the statements of a `BLOCK` node let control reach the block end
/// (JLS §14.22). A block completes normally iff **every** statement in it can
/// complete normally — the first statement that cannot makes the rest
/// unreachable and the block itself non-completing.
/// Whether a block can complete normally: whether its last statement can. A
/// statement after one that can't is unreachable (J20001), and javac takes it
/// as reachable again once reported, so only the last one decides.
fn block_can_complete_normally(block: &SyntaxNode) -> bool {
    block
        .children()
        .filter(|c| is_statement(c.kind()))
        .last()
        .is_none_or(|s| stmt_can_complete_normally(&s))
}

/// Whether a statement can complete normally. Conservative: any construct whose
/// completion this analysis does not model precisely returns `true`, so it can
/// only ever *fail* to report a genuine divergence, never invent one.
fn stmt_can_complete_normally(stmt: &SyntaxNode) -> bool {
    match stmt.kind() {
        // `throw` and `return` never complete normally. A `return` in an
        // initializer is also J19006, and javac reports both, the second from
        // flow analysis once it has marked the block dead.
        SyntaxKind::THROW_STMT | SyntaxKind::RETURN_STMT => false,
        // A nested block: recurse.
        SyntaxKind::BLOCK => block_can_complete_normally(stmt),
        // `if (c) t` completes normally (the no-branch path); `if (c) t else e`
        // completes iff either branch can.
        SyntaxKind::IF_STMT => {
            let branches: Vec<SyntaxNode> =
                stmt.children().filter(|c| is_statement(c.kind())).collect();
            match branches.as_slice() {
                [_then] => true,
                [t, e] => stmt_can_complete_normally(t) || stmt_can_complete_normally(e),
                _ => true,
            }
        }
        // `while (true) { … }` / `for (;;) { … }` / `do … while (true)` with no
        // `break` that could exit is an infinite loop. Presence of *any* `break`
        // in the body conservatively keeps it completing (a break might exit).
        SyntaxKind::WHILE_STMT => !while_is_infinite(stmt) || contains_break(stmt),
        SyntaxKind::FOR_STMT => !for_is_infinite(stmt) || contains_break(stmt),
        SyntaxKind::DO_WHILE_STMT => !do_while_is_infinite(stmt) || contains_break(stmt),
        SyntaxKind::SYNCHRONIZED_STMT | SyntaxKind::LABELED_STMT => stmt
            .children()
            .filter(|c| is_statement(c.kind()))
            .last()
            .map(|inner| {
                // A labeled statement whose body has a `break label` can still
                // complete; keep it completing when a break is present.
                if stmt.kind() == SyntaxKind::LABELED_STMT && contains_break(stmt) {
                    true
                } else {
                    stmt_can_complete_normally(&inner)
                }
            })
            .unwrap_or(true),
        // Expression statements, local declarations, empty statements, `try`,
        // `switch`, `break`/`continue`, etc.: treated as completing normally
        // (conservative — see the module note).
        _ => true,
    }
}

/// Whether `kind` is a statement node (participates in block flow).
fn is_statement(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BLOCK
            | SyntaxKind::EXPR_STMT
            | SyntaxKind::LOCAL_VAR_DECL
            | SyntaxKind::IF_STMT
            | SyntaxKind::WHILE_STMT
            | SyntaxKind::FOR_STMT
            | SyntaxKind::DO_WHILE_STMT
            | SyntaxKind::SWITCH_STMT
            | SyntaxKind::RETURN_STMT
            | SyntaxKind::THROW_STMT
            | SyntaxKind::BREAK_STMT
            | SyntaxKind::CONTINUE_STMT
            | SyntaxKind::SYNCHRONIZED_STMT
            | SyntaxKind::LABELED_STMT
            | SyntaxKind::TRY_STMT
            | SyntaxKind::YIELD_STMT
            | SyntaxKind::ASSERT_STMT
            | SyntaxKind::EMPTY_STMT
    )
}

/// Whether a `WHILE_STMT`'s condition is the constant `true`.
fn while_is_infinite(node: &SyntaxNode) -> bool {
    condition_is_true(node)
}

/// Whether a `DO_WHILE_STMT`'s condition is the constant `true`.
fn do_while_is_infinite(node: &SyntaxNode) -> bool {
    condition_is_true(node)
}

/// Whether the (first) `LITERAL_EXPR` condition child is the boolean `true`.
fn condition_is_true(node: &SyntaxNode) -> bool {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::LITERAL_EXPR)
        .any(|lit| {
            lit.children_with_tokens()
                .filter_map(|c| c.into_token())
                .any(|t| t.kind() == SyntaxKind::BOOL_LITERAL && t.text() == "true")
        })
}

/// Whether a `FOR_STMT` has no loop condition (`for (;;)`), which is infinite.
/// A classic `for` has three optional clause slots separated by `;`; a missing
/// condition slot means no exit test.
fn for_is_infinite(node: &SyntaxNode) -> bool {
    // Enhanced-for (`for (T x : c)`) always terminates; only classic `for`
    // with an absent condition expression is infinite. A condition would appear
    // as an expression node between the two semicolons — approximate by the
    // absence of any boolean-valued expression among the header expressions:
    // conservatively, treat a `for` with a condition present as terminating.
    !for_has_condition(node)
}

/// Whether a classic `for` header carries a condition expression (any node
/// sitting between the first and second header `;`). An enhanced-for (`for (T x
/// : c)`) has no two header semicolons and always terminates.
fn for_has_condition(node: &SyntaxNode) -> bool {
    let mut semicolons = 0;
    let mut saw_node_after_first_semi = false;
    for child in node.children_with_tokens() {
        if let Some(t) = child.as_token() {
            if t.kind() == SyntaxKind::SEMICOLON {
                semicolons += 1;
                if semicolons >= 2 {
                    break;
                }
            }
        } else if semicolons == 1 {
            saw_node_after_first_semi = true;
        }
    }
    // Fewer than two header semicolons → enhanced-for; treat as terminating.
    if semicolons < 2 {
        return true;
    }
    saw_node_after_first_semi
}

/// Whether the loop subtree contains a `break` that is not confined to a nested
/// loop or switch — conservatively, *any* `break` anywhere in the body keeps the
/// loop "possibly completing" so an exitable loop is never flagged.
fn contains_break(node: &SyntaxNode) -> bool {
    node.descendants()
        .any(|n| n.kind() == SyntaxKind::BREAK_STMT)
}
