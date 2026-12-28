// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin jumps out of lambdas and functions: `break` and `continue` across a
//! lambda, and a `return` its lambda doesn't allow.

use vlie_common::{Diagnostic, DiagnosticKind, SyntaxKind};
use vlie_hir::{
    BodyWithSourceMap, Expr, ExprId, FunctionLoc, HirNode, InferenceResult, LabelId, StmtId,
    each_child,
};
use vlie_salsa::{Db, resolve_target_versions};

use crate::flow::unannotated;

/// Report the jumps of `bwsm` that a lambda or a function around them forbids.
pub(crate) fn collect<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    infer: &InferenceResult<'db>,
    clean_parse: bool,
    out: &mut Vec<Diagnostic>,
) {
    Walker {
        db,
        func,
        bwsm,
        infer,
        clean_parse,
        out,
    }
    .walk();
}

/// A frame on the jump-resolution stack: an enclosing loop, or a lambda /
/// anonymous-function boundary.
enum Frame {
    Loop(Option<LabelId>),
    /// A lambda-literal boundary. `true` when the lambda is passed to an
    /// inline-transparent parameter, so jumps may cross it.
    Lambda {
        transparent: bool,
    },
    /// A local named function (`fun a() { ... }` as a block statement) or an
    /// anonymous function-expression (`fun() { ... }`) boundary — both lower
    /// to the same `Expr::Lambda` shape (see [`Walker::is_local_function_literal`]).
    /// Kotlin never inlines either literal form regardless of the parameter
    /// or scope it sits in, so this frame is never transparent: an unlabeled
    /// `return` inside it always targets that function itself (see
    /// [`DiagnosticKind::KReturnNotAllowed`]), and a `break`/`continue` can
    /// never cross it to reach a loop outside.
    LocalFunction,
}

enum Task<'db> {
    Visit(ExprId<'db>),
    VisitStmt(StmtId<'db>),
    VisitArgument {
        expr: ExprId<'db>,
        call: ExprId<'db>,
        index: usize,
    },
    PushFrame(Frame),
    PopFrame,
    CheckJump {
        expr: ExprId<'db>,
        label: Option<LabelId>,
        is_break: bool,
    },
    CheckReturn(ExprId<'db>),
}

struct Walker<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    bwsm: &'a BodyWithSourceMap<'db>,
    infer: &'a InferenceResult<'db>,
    /// Whether the body holds no `Expr::Missing`. A call that recovery
    /// changed can resolve to no callee, which makes its lambda look like one
    /// a `return` can't leave, so [`DiagnosticKind::KReturnNotAllowed`] reads
    /// a clean body only (REQ-2723).
    clean_parse: bool,
    out: &'a mut Vec<Diagnostic>,
}

impl<'a, 'db> Walker<'a, 'db> {
    fn walk(&mut self) {
        let mut tasks: Vec<_> = self.bwsm.body.roots().map(Task::Visit).collect();
        tasks.reverse();
        let mut frames = Vec::new();
        while let Some(task) = tasks.pop() {
            match task {
                Task::Visit(expr) => self.schedule_expr(expr, &mut tasks),
                Task::VisitStmt(stmt) => self.schedule_children(HirNode::Stmt(stmt), &mut tasks),
                Task::VisitArgument { expr, call, index } => {
                    let literal = unannotated(&self.bwsm.body, expr);
                    if let Expr::Lambda { body, .. } = &self.bwsm.body.exprs[literal] {
                        tasks.push(Task::PopFrame);
                        tasks.push(Task::Visit(*body));
                        tasks.push(Task::PushFrame(self.lambda_frame(literal, call, index)));
                    } else {
                        tasks.push(Task::Visit(expr));
                    }
                }
                Task::PushFrame(frame) => frames.push(frame),
                Task::PopFrame => {
                    frames.pop();
                }
                Task::CheckJump {
                    expr,
                    label,
                    is_break,
                } => self.check_jump(expr, label, &frames, is_break),
                Task::CheckReturn(expr) => self.check_return(expr, &frames),
            }
        }
    }

    fn schedule_expr(&self, expr: ExprId<'db>, tasks: &mut Vec<Task<'db>>) {
        // Push tasks in reverse execution order so a frame encloses exactly
        // its own descendants and a jump's value is visited before its check.
        match &self.bwsm.body.exprs[expr] {
            Expr::Loop { body, step, label } => {
                tasks.push(Task::PopFrame);
                tasks.extend(step.map(Task::Visit));
                tasks.push(Task::Visit(*body));
                tasks.push(Task::PushFrame(Frame::Loop(*label)));
            }
            Expr::Break { label, value } => {
                tasks.push(Task::CheckJump {
                    expr,
                    label: *label,
                    is_break: true,
                });
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Continue { label } => tasks.push(Task::CheckJump {
                expr,
                label: *label,
                is_break: false,
            }),
            Expr::Return { value, target } => {
                // A labeled return to a loop belongs to the structural
                // K19006 check. A return to a lambda's label is local to it.
                // Resolution handles other labels, including implicit call
                // labels that this frame-only walk cannot resolve.
                if target.is_none()
                    && !self
                        .bwsm
                        .source_map
                        .unresolved_jump_labels
                        .contains_key(&expr)
                {
                    tasks.push(Task::CheckReturn(expr));
                }
                tasks.extend(value.map(Task::Visit));
            }
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                tasks.extend(args.iter().enumerate().rev().map(|(index, &arg)| {
                    Task::VisitArgument {
                        expr: arg,
                        call: expr,
                        index,
                    }
                }));
                tasks.extend(receiver.map(Task::Visit));
                tasks.extend(outer.map(Task::Visit));
            }
            Expr::Lambda { .. } => {
                let frame = if self.is_local_function_literal(expr) {
                    Frame::LocalFunction
                } else {
                    Frame::Lambda { transparent: false }
                };
                tasks.push(Task::PopFrame);
                // Standalone literals visit parameter defaults before the body.
                self.schedule_children(HirNode::Expr(expr), tasks);
                tasks.push(Task::PushFrame(frame));
            }
            _ => self.schedule_children(HirNode::Expr(expr), tasks),
        }
    }

    fn schedule_children(&self, node: HirNode<'db>, tasks: &mut Vec<Task<'db>>) {
        let start = tasks.len();
        each_child(&self.bwsm.body, node, |child| {
            tasks.push(match child {
                HirNode::Expr(expr) => Task::Visit(expr),
                HirNode::Stmt(stmt) => Task::VisitStmt(stmt),
            });
        });
        tasks[start..].reverse();
    }

    /// The frame to push for a lambda-literal argument (`arg`) at position
    /// `arg_index` of the call `call_expr`: [`Frame::LocalFunction`] for an
    /// anonymous function-expression literal (`fun() { ... }`), which is
    /// never inline-transparent regardless of the parameter it binds to,
    /// otherwise [`Frame::Lambda`] with transparency from the resolved
    /// callee's `inline`/`noinline`/`crossinline` modifiers.
    fn lambda_frame(&self, arg: ExprId<'db>, call_expr: ExprId<'db>, arg_index: usize) -> Frame {
        if self.is_local_function_literal(arg) {
            return Frame::LocalFunction;
        }
        let transparent = self
            .lambda_arg_is_inline_transparent(call_expr, arg_index)
            .unwrap_or(false);
        Frame::Lambda { transparent }
    }

    /// Whether `expr` (a HIR `Expr::Lambda`) was lowered from a Kotlin
    /// `KT_ANONYMOUS_FUN_EXPR` (`fun() { ... }`) or a local named function
    /// declaration (`KT_FUN_DECL` as a block statement, lowered as `let name =
    /// fun(...) { ... }`) rather than a lambda literal (`{ ... }`) — all three
    /// shapes lower to the same `Expr::Lambda` node, so the distinction is
    /// read back from the body source map's CST pointer.
    fn is_local_function_literal(&self, expr: ExprId<'db>) -> bool {
        self.bwsm
            .source_map
            .expr_map_back
            .get(expr)
            .and_then(|p| p.as_ref())
            .is_some_and(|ptr| {
                matches!(
                    ptr.kind,
                    SyntaxKind::KT_ANONYMOUS_FUN_EXPR | SyntaxKind::KT_FUN_DECL
                )
            })
    }

    /// Flag a `break`/`continue` whose target loop can only be reached by
    /// crossing a non-inline-transparent lambda boundary.
    fn check_jump(
        &mut self,
        jump: ExprId<'db>,
        label: Option<LabelId>,
        frames: &[Frame],
        is_break: bool,
    ) {
        let mut crossed_opaque = false;
        let mut crossed_inline = false;
        let mut found_target = false;
        for frame in frames.iter().rev() {
            match frame {
                Frame::Lambda { transparent } => {
                    if *transparent {
                        crossed_inline = true;
                    } else {
                        crossed_opaque = true;
                    }
                }
                // A local named function or anonymous function-expression
                // boundary is never crossed by break/continue — a loop
                // outside it is unreachable, same as reaching no loop at all
                // (handled by the structural K19001/K19002 outside-loop
                // checks, not here).
                Frame::LocalFunction => break,
                Frame::Loop(loop_label) => {
                    // Unlabeled jump → nearest loop; labeled jump → the loop
                    // carrying that label.
                    if label.is_none() || label == *loop_label {
                        found_target = true;
                        break;
                    }
                }
            }
        }

        // No enclosing loop at all is a "jump outside loop" — reported by the
        // syntax analysis (K19001/K19002), not here.
        let gated = crossed_inline
            && !resolve_target_versions(self.db, self.func.file(self.db))
                .kotlin_feature_enabled("BreakContinueInInlineLambdas");
        let kind = match (crossed_opaque, is_break) {
            _ if !found_target => return,
            (true, true) => DiagnosticKind::KNonLocalBreakInNonInlineLambda,
            (true, false) => DiagnosticKind::KNonLocalContinueInNonInlineLambda,
            (false, _) if gated => DiagnosticKind::KBreakContinueInInlineLambdaBelowMinVersion,
            (false, _) => return,
        };
        if let Some(range) = self.expr_range(jump) {
            self.out.push(Diagnostic::new(kind, range));
        }
    }

    /// Flag an unlabeled `return` (K19009 `KReturnNotAllowed`) that resolves
    /// to no targetable enclosing function frame: walking the frame stack
    /// from innermost outward, the walk stops as soon as it finds a legal
    /// target — a local named/anonymous function-expression boundary (a local
    /// return to that function itself) or the bottom of the stack (a
    /// non-local return to the enclosing named function, legal only because
    /// every lambda frame crossed to get there was inline-transparent) — or,
    /// first, a non-transparent lambda frame, which makes the return illegal.
    ///
    /// Reads a clean body only (`self.clean_parse`).
    fn check_return(&mut self, ret: ExprId<'db>, frames: &[Frame]) {
        if !self.clean_parse {
            return;
        }
        for frame in frames.iter().rev() {
            match frame {
                // A local return to the enclosing named/anonymous function
                // itself: always legal.
                Frame::LocalFunction => return,
                Frame::Lambda { transparent: true } => continue,
                Frame::Lambda { transparent: false } => {
                    if let Some(range) = self.expr_range(ret) {
                        self.out
                            .push(Diagnostic::new(DiagnosticKind::KReturnNotAllowed, range));
                    }
                    return;
                }
                Frame::Loop(_) => {}
            }
        }
        // Every frame crossed (if any) was an inline-transparent lambda: a
        // legal non-local return to the enclosing function.
    }

    fn expr_range(&self, expr: ExprId<'db>) -> Option<rowan::TextRange> {
        self.bwsm
            .source_map
            .expr_map_back
            .get(expr)
            .and_then(|p| p.as_ref())
            .map(|ptr| ptr.range)
    }

    fn lambda_arg_is_inline_transparent(
        &self,
        call_expr: ExprId<'db>,
        arg_index: usize,
    ) -> Option<bool> {
        let selected = self.infer.call_resolutions.get(call_expr).and_then(|def| {
            if let vlie_hir::DefKind::Function(member) = &def.kind {
                Some((member.owner, member.index))
            } else {
                None
            }
        });
        vlie_infer::inline_argument_is_transparent(
            self.db,
            self.func.file(self.db),
            self.bwsm,
            call_expr,
            arg_index,
            selected,
            |expr| self.infer.expr_types.get(expr),
        )
    }
}
