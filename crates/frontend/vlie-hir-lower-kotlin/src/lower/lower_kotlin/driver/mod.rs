// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed lowering stack for Kotlin CST → HIR lowering
//! (`REQ-9889`).
//!
//! All mutually recursive Kotlin expression, statement, block, loop, `if`,
//! `when`, `try`, lambda, local-function, call, and string-template lowering
//! runs in one loop over `Vec<KtLowerTask>`.

mod call;
mod expr;
mod expr_primary;
mod stmt;
mod stmt_control;

use rowan::TextRange;
use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::LoweringCtx;
use crate::{
    AnnotationRef, BinaryOp, BindingId, CatchClause, ConventionSiteKind, Expr, ExprId, LabelId,
    MatchArm, PatId, StmtId, UnaryOp,
};

#[derive(Copy, Clone)]
pub(super) enum KtUnaryKind {
    PreInc,
    PreDec,
    Op(UnaryOp),
}

#[derive(Copy, Clone)]
pub(super) enum KtPostfixKind {
    NotNull,
    PostInc,
    PostDec,
}

pub(super) struct KtBinaryChainState {
    pub(super) spine: Vec<(SyntaxNode, BinaryOp)>,
    pub(super) index: usize,
}

pub(super) struct KtCallState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) target_node: Option<SyntaxNode>,
    pub(super) method_name: SmolStr,
    pub(super) site: Option<(TextRange, ConventionSiteKind)>,
    pub(super) type_args: Box<[TypeRef]>,
    pub(super) dot_function: Option<SyntaxNode>,
    pub(super) is_safe: bool,
    pub(super) receiver: Option<ExprId<'db>>,
    pub(super) leading_argument: Option<ExprId<'db>>,
    pub(super) safe_on: Option<ExprId<'db>>,
    pub(super) value_args: Vec<(Option<SyntaxNode>, SyntaxNode, Option<SmolStr>)>,
    pub(super) trailing_lambda: Option<SyntaxNode>,
    pub(super) has_trailing_lambda: bool,
}

#[derive(Clone, Copy)]
pub(super) enum CallReceiverMode {
    SimpleExpr,
    DotOrSafe,
}

pub(super) struct KtLambdaState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) label: Option<LabelId>,
    pub(super) params: Box<[PatId<'db>]>,
    pub(super) param_types: Box<[Option<TypeRef>]>,
    pub(super) destructure_stmts: Vec<StmtId<'db>>,
    pub(super) body_block: Option<SyntaxNode>,
}

pub(super) struct KtFunState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) label: Option<LabelId>,
    pub(super) return_type: Option<TypeRef>,
    pub(super) outer_defaults: usize,
    pub(super) param_nodes: Vec<SyntaxNode>,
    pub(super) param_index: usize,
    pub(super) params: Vec<PatId<'db>>,
    pub(super) context_params: Box<[(PatId<'db>, TypeRef)]>,
    pub(super) param_types: Box<[Option<TypeRef>]>,
    pub(super) has_expression_body: bool,
    pub(super) is_expr_position: bool,
    pub(super) signature: Option<Box<crate::FunctionSignature<'db>>>,
}

pub(super) struct KtObjectLiteralState {
    pub(super) node: SyntaxNode,
    pub(super) superclass: Option<SyntaxNode>,
    pub(super) class_body: Option<SyntaxNode>,
    pub(super) base_type: TypeRef,
    pub(super) other_supertypes: Box<[TypeRef]>,
    pub(super) arg_count: usize,
}

pub(super) struct KtStringTemplateState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) raw: bool,
    pub(super) items: Vec<rowan::NodeOrToken<SyntaxNode, vlie_parse_queries::SyntaxToken>>,
    pub(super) index: usize,
    pub(super) parts: Vec<ExprId<'db>>,
}

pub(super) type KtAnnotationEntryArgs = (SmolStr, Vec<(Option<SyntaxNode>, SyntaxNode)>);

pub(super) struct KtAnnotatedState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) inner: Option<ExprId<'db>>,
    pub(super) entries: Vec<KtAnnotationEntryArgs>,
    pub(super) entry_index: usize,
    pub(super) annotations: Vec<AnnotationRef<'db>>,
}

pub(super) struct KtBlockState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) children: Vec<SyntaxNode>,
    pub(super) index: usize,
    pub(super) opened_for_locals: usize,
    pub(super) tail: Option<ExprId<'db>>,
    pub(super) wrap_expr: bool,
    /// Present when this block is the body of a `do`-`while` loop: its
    /// condition lowers before the block's local scopes close.
    pub(super) do_while: Option<KtDoWhileBlockTail>,
}

pub(super) struct KtDoWhileBlockTail {
    pub(super) loop_node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) cond_node: Option<SyntaxNode>,
}

pub(super) struct KtPropertyState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) is_member: bool,
    pub(super) is_var: bool,
    pub(super) name: SmolStr,
    pub(super) type_ref: Option<TypeRef>,
    pub(super) initializer: Option<ExprId<'db>>,
    pub(super) delegate_node: Option<SyntaxNode>,
}

pub(super) struct KtForState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) iterable_node: Option<SyntaxNode>,
    pub(super) param_node: Option<SyntaxNode>,
    pub(super) destr_node: Option<SyntaxNode>,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) let_iter: Option<StmtId<'db>>,
}

pub(super) struct KtWhileState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) cond: Option<ExprId<'db>>,
}

pub(super) struct KtDoWhileState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) cond_node: Option<SyntaxNode>,
    pub(super) body_inner: Option<ExprId<'db>>,
}

pub(super) struct KtIfState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) then_node: Option<SyntaxNode>,
    pub(super) else_node: Option<SyntaxNode>,
    pub(super) condition: Option<ExprId<'db>>,
    pub(super) then_branch: Option<ExprId<'db>>,
}

pub(super) struct KtTryState {
    pub(super) node: SyntaxNode,
    pub(super) catch_nodes: Vec<SyntaxNode>,
    pub(super) catch_index: usize,
    pub(super) finally_block: Option<SyntaxNode>,
}

pub(super) struct KtCatchState<'db> {
    pub(super) binding: BindingId<'db>,
    pub(super) exception_types: Box<[TypeRef]>,
}

pub(super) struct KtWhenState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) declares_subject: bool,
    pub(super) is_destructuring: bool,
    pub(super) subject_node: Option<SyntaxNode>,
    pub(super) scrutinee: Option<ExprId<'db>>,
    pub(super) entries: Vec<SyntaxNode>,
    pub(super) entry_index: usize,
}

pub(super) struct KtWhenEntryState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) subject: ExprId<'db>,
    pub(super) cond_nodes: Vec<SyntaxNode>,
    pub(super) cond_index: usize,
    pub(super) cond_pats: Vec<PatId<'db>>,
    pub(super) guard_node: Option<SyntaxNode>,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) pat: Option<PatId<'db>>,
    pub(super) guard: Option<ExprId<'db>>,
}

pub(super) enum KtLowerTask<'db> {
    // ── Expressions ───────────────────────────────────────────────────────
    Expr(SyntaxNode),
    AbsentExpr(SyntaxNode),
    BinaryChainStep(Box<KtBinaryChainState>),
    BinaryAfterRhs {
        state: Box<KtBinaryChainState>,
        lhs: ExprId<'db>,
    },
    FinishBinary {
        node: SyntaxNode,
        op: BinaryOp,
    },
    FinishAssign {
        node: SyntaxNode,
    },
    FinishUnary {
        node: SyntaxNode,
        kind: KtUnaryKind,
    },
    FinishPostfix {
        node: SyntaxNode,
        kind: KtPostfixKind,
    },
    FinishAs {
        node: SyntaxNode,
        target_type: Box<TypeRef>,
        safe: bool,
    },
    FinishIs {
        node: SyntaxNode,
        target_type: Box<TypeRef>,
        negated: bool,
    },
    FinishElvis {
        node: SyntaxNode,
    },
    FinishInfix {
        node: SyntaxNode,
    },
    FinishRange {
        node: SyntaxNode,
    },
    FinishSpread {
        node: SyntaxNode,
    },
    FinishDot {
        node: SyntaxNode,
    },
    FinishSafeAccess {
        node: SyntaxNode,
    },
    FinishIndex {
        node: SyntaxNode,
        index_count: usize,
    },
    FinishCollection {
        node: SyntaxNode,
        count: usize,
    },
    FinishClassRef {
        node: SyntaxNode,
    },
    FinishMethodRef {
        node: SyntaxNode,
    },
    StringTemplateAfterPart(Box<KtStringTemplateState<'db>>),
    AnnotatedAfterInner(Box<KtAnnotatedState<'db>>),
    AnnotatedAfterEntry {
        state: Box<KtAnnotatedState<'db>>,
        name: SmolStr,
        arg_count: usize,
    },

    // ── Calls, lambdas, functions, objects, params ────────────────────────
    CallAfterReceiver {
        state: Box<KtCallState<'db>>,
        mode: CallReceiverMode,
    },
    CallAfterDotFn(Box<KtCallState<'db>>),
    FinishCall(Box<KtCallState<'db>>),
    FinishLambda(Box<KtLambdaState<'db>>),
    FinishLambdaDestructured(Box<KtLambdaState<'db>>),
    FunAfterParamDefault {
        state: Box<KtFunState<'db>>,
        pat: PatId<'db>,
    },
    FinishFun(Box<KtFunState<'db>>),
    FinishObjectLiteral(Box<KtObjectLiteralState>),

    // ── Statements, blocks, control flow ──────────────────────────────────
    StmtOrExpr(SyntaxNode),
    StmtOrBlock(SyntaxNode),
    Block(SyntaxNode),
    BlockContents(SyntaxNode),
    BlockStep(Box<KtBlockState<'db>>),
    BlockAfterDeclAnn {
        state: Box<KtBlockState<'db>>,
        child: SyntaxNode,
    },
    PushAnnotationValue,
    BlockAfterProp(Box<KtBlockState<'db>>),
    BlockAfterLocalFun {
        state: Box<KtBlockState<'db>>,
        node: SyntaxNode,
        binding: BindingId<'db>,
    },
    BlockAfterStmt {
        state: Box<KtBlockState<'db>>,
        child: SyntaxNode,
        is_last: bool,
    },
    BlockDoWhileAfterCond {
        state: Box<KtBlockState<'db>>,
        tail: Box<KtDoWhileBlockTail>,
    },
    PropertyAfterInit(Box<KtPropertyState<'db>>),
    PropertyAfterDelegate(Box<KtPropertyState<'db>>),
    DestructuringAfterValue {
        node: SyntaxNode,
        value_node: SyntaxNode,
        is_var: bool,
        wrapped_in_prop: bool,
    },
    ForAfterIterable(Box<KtForState<'db>>),
    ForAfterBody(Box<KtForState<'db>>),
    WhileAfterCond(Box<KtWhileState<'db>>),
    WhileAfterBody(Box<KtWhileState<'db>>),
    DoWhileAfterBody(Box<KtDoWhileState<'db>>),
    DoWhileAfterCond(Box<KtDoWhileState<'db>>),
    IfAfterCond(Box<KtIfState<'db>>),
    IfAfterThen(Box<KtIfState<'db>>),
    IfAfterElse(Box<KtIfState<'db>>),
    TryClausesStep(Box<KtTryState>),
    TryCatchAfterBody(Box<KtCatchState<'db>>),
    TryFinish {
        node: SyntaxNode,
        has_finally: bool,
    },
    FinishJumpReturn {
        node: SyntaxNode,
        label: Option<LabelId>,
        unresolved: Option<SmolStr>,
    },
    FinishJumpThrow {
        node: SyntaxNode,
    },
    FinishLabeled {
        prev_pending: Option<LabelId>,
    },
    WhenAfterSubject(Box<KtWhenState<'db>>),
    WhenEntriesStep(Box<KtWhenState<'db>>),
    WhenEntryCondAfterExpr {
        state: Box<KtWhenEntryState<'db>>,
        cond_node: SyntaxNode,
        is_in: bool,
        negated: bool,
    },
    WhenEntryAfterGuard(Box<KtWhenEntryState<'db>>),
    WhenEntryAfterBody(Box<KtWhenEntryState<'db>>),
}

const _: () = assert!(size_of::<KtLowerTask<'static>>() <= 64);

pub(super) struct KtLowerDriver<'a, 'db> {
    pub(super) ctx: &'a mut LoweringCtx<'db>,
    pub(super) tasks: Vec<KtLowerTask<'db>>,
    pub(super) exprs: Vec<ExprId<'db>>,
    pub(super) stmts: Vec<Vec<StmtId<'db>>>,
    pub(super) catches: Vec<Vec<CatchClause<'db>>>,
    pub(super) arms: Vec<Vec<MatchArm<'db>>>,
    pub(super) last_tail: Option<Option<ExprId<'db>>>,
    pub(super) last_binding: Option<BindingId<'db>>,
}

impl<'a, 'db> KtLowerDriver<'a, 'db> {
    pub(super) fn new(ctx: &'a mut LoweringCtx<'db>) -> Self {
        Self {
            ctx,
            tasks: Vec::with_capacity(32),
            exprs: Vec::with_capacity(16),
            stmts: Vec::new(),
            catches: Vec::new(),
            arms: Vec::new(),
            last_tail: None,
            last_binding: None,
        }
    }

    pub(super) fn pop_expr(&mut self) -> ExprId<'db> {
        self.exprs
            .pop()
            .expect("invariant: KtLowerDriver task expected a lowered ExprId")
    }

    pub(super) fn push_expr_or_absent(&mut self, child: Option<SyntaxNode>, owner: &SyntaxNode) {
        if let Some(c) = child {
            self.tasks.push(KtLowerTask::Expr(c));
        } else {
            self.tasks.push(KtLowerTask::AbsentExpr(owner.clone()));
        }
    }

    pub(super) fn push_kotlin_ann_args(&mut self, args: Vec<(Option<SyntaxNode>, SyntaxNode)>) {
        for (expr_opt, arg_node) in args.into_iter().rev() {
            self.tasks.push(KtLowerTask::PushAnnotationValue);
            self.push_expr_or_absent(expr_opt, &arg_node);
        }
    }

    pub(super) fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                KtLowerTask::Expr(node) => self.step_expr(node),
                KtLowerTask::AbsentExpr(owner) => {
                    let id = self.ctx.absent_expr(&owner);
                    self.exprs.push(id);
                }
                KtLowerTask::BinaryChainStep(state) => self.step_binary_chain(state),
                KtLowerTask::BinaryAfterRhs { state, lhs } => {
                    self.step_binary_after_rhs(state, lhs);
                }
                KtLowerTask::FinishBinary { node, op } => {
                    let rhs = self.pop_expr();
                    let lhs = self.pop_expr();
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(Expr::BinaryOp { lhs, rhs, op }, &node);
                    self.exprs.push(id);
                }
                KtLowerTask::FinishAssign { node } => self.step_finish_assign(&node),
                KtLowerTask::FinishUnary { node, kind } => self.step_finish_unary(&node, kind),
                KtLowerTask::FinishPostfix { node, kind } => self.step_finish_postfix(&node, kind),
                KtLowerTask::FinishAs {
                    node,
                    target_type,
                    safe,
                } => {
                    let expr = self.pop_expr();
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::Cast {
                            expr,
                            target_type: *target_type,
                            safe,
                        },
                        &node,
                    );
                    self.exprs.push(id);
                }
                KtLowerTask::FinishIs {
                    node,
                    target_type,
                    negated,
                } => {
                    let expr = self.pop_expr();
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::TypeCheck {
                            expr,
                            target_type: *target_type,
                            negated,
                            binding: None,
                            pattern: None,
                        },
                        &node,
                    );
                    self.exprs.push(id);
                }
                KtLowerTask::FinishElvis { node } => {
                    let fallback = self.pop_expr();
                    let expr = self.pop_expr();
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(Expr::Elvis { expr, fallback }, &node);
                    self.exprs.push(id);
                }
                KtLowerTask::FinishInfix { node } => self.step_finish_infix(&node),
                KtLowerTask::FinishRange { node } => self.step_finish_range(&node),
                KtLowerTask::FinishSpread { node } => {
                    let inner = self.pop_expr();
                    let id = self.ctx.alloc_expr_with_ptr(Expr::Spread(inner), &node);
                    self.exprs.push(id);
                }
                KtLowerTask::FinishDot { node } => self.step_finish_dot(&node),
                KtLowerTask::FinishSafeAccess { node } => self.step_finish_safe_access(&node),
                KtLowerTask::FinishIndex { node, index_count } => {
                    self.step_finish_index(&node, index_count);
                }
                KtLowerTask::FinishCollection { node, count } => {
                    let start = self.exprs.len() - count;
                    let elements: Box<[ExprId<'db>]> = self.exprs.drain(start..).collect();
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::ArrayInit {
                            element_type: None,
                            elements,
                        },
                        &node,
                    );
                    self.exprs.push(id);
                }
                KtLowerTask::FinishClassRef { node } => {
                    let expr = self.pop_expr();
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::ClassRef(crate::ClassRefTarget::Expr(expr)),
                        &node,
                    );
                    self.exprs.push(id);
                }
                KtLowerTask::FinishMethodRef { node } => self.step_finish_method_ref(&node),
                KtLowerTask::StringTemplateAfterPart(state) => {
                    self.step_string_template_after_part(state);
                }
                KtLowerTask::AnnotatedAfterInner(state) => self.step_annotated_after_inner(state),
                KtLowerTask::AnnotatedAfterEntry {
                    state,
                    name,
                    arg_count,
                } => self.step_annotated_after_entry(state, name, arg_count),

                KtLowerTask::CallAfterReceiver { state, mode } => {
                    self.step_call_after_receiver(state, mode);
                }
                KtLowerTask::CallAfterDotFn(state) => self.step_call_after_dot_fn(state),
                KtLowerTask::FinishCall(state) => self.step_finish_call(*state),
                KtLowerTask::FinishLambda(state) => self.step_finish_lambda(*state),
                KtLowerTask::FinishLambdaDestructured(state) => {
                    self.step_finish_lambda_destructured(*state);
                }
                KtLowerTask::FunAfterParamDefault { state, pat } => {
                    self.step_fun_after_param_default(state, pat);
                }
                KtLowerTask::FinishFun(state) => self.step_finish_fun(*state),
                KtLowerTask::FinishObjectLiteral(state) => self.step_finish_object_literal(*state),

                KtLowerTask::StmtOrExpr(node) => self.step_stmt_or_expr(node),
                KtLowerTask::StmtOrBlock(node) => {
                    if node.kind() == SyntaxKind::KT_BLOCK {
                        self.start_block(node, true, None);
                    } else {
                        self.step_stmt_or_expr(node);
                    }
                }
                KtLowerTask::Block(node) => self.start_block(node, true, None),
                KtLowerTask::BlockContents(node) => self.start_block(node, false, None),
                KtLowerTask::BlockStep(state) => self.step_block_loop(state),
                KtLowerTask::BlockAfterDeclAnn { state, child } => {
                    self.step_block_decl(state, child);
                }
                KtLowerTask::PushAnnotationValue => {
                    let id = self.pop_expr();
                    self.ctx.annotation_values.push(id);
                }
                KtLowerTask::BlockAfterProp(state) => self.step_block_loop(state),
                KtLowerTask::BlockAfterLocalFun {
                    state,
                    node,
                    binding,
                } => self.step_block_after_local_fun(state, &node, binding),
                KtLowerTask::BlockAfterStmt {
                    state,
                    child,
                    is_last,
                } => self.step_block_after_stmt(state, &child, is_last),
                KtLowerTask::BlockDoWhileAfterCond { state, tail } => {
                    self.step_block_do_while_after_cond(&state, &tail);
                }
                KtLowerTask::PropertyAfterInit(state) => self.step_property_after_init(state),
                KtLowerTask::PropertyAfterDelegate(state) => {
                    self.step_property_after_delegate(*state);
                }
                KtLowerTask::DestructuringAfterValue {
                    node,
                    value_node,
                    is_var,
                    wrapped_in_prop,
                } => {
                    self.step_destructuring_after_value(&node, value_node, is_var, wrapped_in_prop);
                }
                KtLowerTask::ForAfterIterable(state) => self.step_for_after_iterable(state),
                KtLowerTask::ForAfterBody(state) => self.step_for_after_body(&state),
                KtLowerTask::WhileAfterCond(state) => self.step_while_after_cond(state),
                KtLowerTask::WhileAfterBody(state) => self.step_while_after_body(&state),
                KtLowerTask::DoWhileAfterBody(state) => self.step_do_while_after_body(state),
                KtLowerTask::DoWhileAfterCond(state) => self.step_do_while_after_cond(&state),
                KtLowerTask::IfAfterCond(state) => self.step_if_after_cond(state),
                KtLowerTask::IfAfterThen(state) => self.step_if_after_then(state),
                KtLowerTask::IfAfterElse(state) => self.step_if_after_else(&state),
                KtLowerTask::TryClausesStep(state) => self.step_try_clauses(state),
                KtLowerTask::TryCatchAfterBody(state) => self.step_try_catch_after_body(*state),
                KtLowerTask::TryFinish { node, has_finally } => {
                    self.step_try_finish(&node, has_finally);
                }
                KtLowerTask::FinishJumpReturn {
                    node,
                    label,
                    unresolved,
                } => {
                    let value = Some(self.pop_expr());
                    let id = self.ctx.alloc_expr_with_ptr(
                        Expr::Return {
                            value,
                            target: label,
                        },
                        &node,
                    );
                    if let Some(name) = unresolved {
                        self.ctx.source_map.unresolved_jump_labels.insert(id, name);
                    }
                    self.exprs.push(id);
                }
                KtLowerTask::FinishJumpThrow { node } => {
                    let expr = self.pop_expr();
                    let id = self.ctx.alloc_expr_with_ptr(Expr::Throw(expr), &node);
                    self.exprs.push(id);
                }
                KtLowerTask::FinishLabeled { prev_pending } => {
                    self.ctx.pending_label = prev_pending;
                    self.ctx.named_labels.pop();
                }
                KtLowerTask::WhenAfterSubject(state) => self.step_when_after_subject(state),
                KtLowerTask::WhenEntriesStep(state) => self.step_when_entries(state),
                KtLowerTask::WhenEntryCondAfterExpr {
                    state,
                    cond_node,
                    is_in,
                    negated,
                } => self.step_when_entry_cond_after_expr(state, &cond_node, is_in, negated),
                KtLowerTask::WhenEntryAfterGuard(state) => self.step_when_entry_after_guard(state),
                KtLowerTask::WhenEntryAfterBody(state) => self.step_when_entry_after_body(&state),
            }
        }
    }
}

// ── Public driver entry points ────────────────────────────────────────────────

pub(crate) fn run_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut d = KtLowerDriver::new(ctx);
    d.tasks.push(KtLowerTask::Expr(node.clone()));
    d.run();
    d.pop_expr()
}

pub fn run_stmt_or_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut d = KtLowerDriver::new(ctx);
    d.tasks.push(KtLowerTask::StmtOrExpr(node.clone()));
    d.run();
    d.pop_expr()
}

pub fn run_block<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut d = KtLowerDriver::new(ctx);
    d.tasks.push(KtLowerTask::Block(node.clone()));
    d.run();
    d.pop_expr()
}

pub(crate) fn run_block_contents<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
) -> (Vec<StmtId<'db>>, Option<ExprId<'db>>) {
    let mut d = KtLowerDriver::new(ctx);
    d.tasks.push(KtLowerTask::BlockContents(node.clone()));
    d.run();
    let stmts = d
        .stmts
        .pop()
        .expect("invariant: BlockContents produces stmts buffer");
    let tail = d
        .last_tail
        .take()
        .expect("invariant: BlockContents records tail");
    (stmts, tail)
}

pub(crate) fn run_property_decl<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) -> BindingId<'db> {
    let mut d = KtLowerDriver::new(ctx);
    d.stmts.push(Vec::new());
    d.start_property_decl(node.clone());
    d.run();
    if let Some(mut produced) = d.stmts.pop() {
        stmts.append(&mut produced);
    }
    d.last_binding
        .expect("invariant: PropertyDecl records binding")
}

pub(crate) fn run_destructuring_decl<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    stmts: &mut Vec<StmtId<'db>>,
) -> usize {
    let before = ctx.scope_depth();
    let mut d = KtLowerDriver::new(ctx);
    d.stmts.push(Vec::new());
    if node.kind() == SyntaxKind::KT_PROPERTY_DECL {
        d.start_property_destructuring(node.clone());
    } else {
        d.start_destructuring_decl(node.clone());
    }
    d.run();
    if let Some(mut produced) = d.stmts.pop() {
        stmts.append(&mut produced);
    }
    ctx.scope_depth().saturating_sub(before)
}

pub fn run_annotation_args<'db>(
    ctx: &mut LoweringCtx<'db>,
    args: Vec<(Option<SyntaxNode>, SyntaxNode)>,
) -> Vec<ExprId<'db>> {
    let count = args.len();
    let mut d = KtLowerDriver::new(ctx);
    for (expr_opt, arg_node) in args.into_iter().rev() {
        d.push_expr_or_absent(expr_opt, &arg_node);
    }
    d.run();
    debug_assert_eq!(d.exprs.len(), count);
    d.exprs
}
