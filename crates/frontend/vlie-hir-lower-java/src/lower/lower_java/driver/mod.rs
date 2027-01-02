// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed lowering stack for Java CST → HIR lowering (`REQ-9889`).
//!
//! All mutually recursive Java expression, statement, block, loop, `if`,
//! `try`, and `switch` lowering runs in one loop over `Vec<JavaLowerTask>`.
//! Allocation order, `BodySourceMap` entries, and `BodyScopes` match the
//! source-order walk identically while keeping native stack usage constant.

mod expr;
mod expr_call;
mod stmt;
mod stmt_loop;
mod stmt_try;
mod switch;

use la_arena::Idx;
use rowan::TextRange;
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::LoweringCtx;
use super::switch::{RawGroup, SwitchKind};
use crate::scopes::ScopeData;
use crate::{BinaryOp, BindingId, CatchClause, ExprId, LabelId, MatchArm, PatId, StmtId, UnaryOp};

#[derive(Copy, Clone)]
pub(super) enum UnaryLowerKind {
    PreInc,
    PreDec,
    Op(UnaryOp),
}

pub(super) struct BinaryChainState {
    pub(super) spine: Vec<(SyntaxNode, (BinaryOp, TextRange))>,
    /// Next spine index to finish (counts down from `spine.len() - 1` to `0`).
    pub(super) index: usize,
}

pub(super) struct TernaryLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) then_node: Option<SyntaxNode>,
    pub(super) else_node: Option<SyntaxNode>,
    pub(super) condition: Option<ExprId<'db>>,
    pub(super) then_branch: Option<ExprId<'db>>,
    pub(super) when_false: SmallVec<[BindingId<'db>; 4]>,
    pub(super) pushed: bool,
}

pub(super) struct CallLowerState {
    pub(super) node: SyntaxNode,
    pub(super) has_outer: bool,
    pub(super) has_receiver: bool,
    pub(super) arg_count: usize,
    pub(super) method_name: SmolStr,
    pub(super) name_range: Option<TextRange>,
    pub(super) selection_dot: Option<TextRange>,
}

pub(super) struct NewLowerState {
    pub(super) node: SyntaxNode,
    pub(super) has_outer: bool,
    pub(super) arg_count: usize,
    pub(super) type_ref: TypeRef,
    pub(super) class_body: Option<SyntaxNode>,
}

pub(super) struct NewArrayLowerState {
    pub(super) node: SyntaxNode,
    pub(super) element_type: TypeRef,
    pub(super) child_count: usize,
    pub(super) init_index: Option<usize>,
}

pub(super) struct LambdaLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) params: Box<[PatId<'db>]>,
    pub(super) param_types: Box<[Option<TypeRef>]>,
}

pub(super) struct BlockLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) children: Vec<SyntaxNode>,
    pub(super) index: usize,
    pub(super) opened_for_locals: usize,
    pub(super) insert: Option<(SyntaxNode, StmtId<'db>)>,
}

pub(super) struct LocalVarLowerState {
    pub(super) node: SyntaxNode,
    pub(super) type_ref: Option<TypeRef>,
    pub(super) is_final: bool,
    pub(super) declarators: Vec<SyntaxNode>,
    pub(super) index: usize,
}

pub(super) struct IfLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) then_node: Option<SyntaxNode>,
    pub(super) else_node: Option<SyntaxNode>,
    pub(super) condition: Option<ExprId<'db>>,
    pub(super) then_branch: Option<ExprId<'db>>,
    pub(super) when_true: SmallVec<[BindingId<'db>; 4]>,
    pub(super) when_false: SmallVec<[BindingId<'db>; 4]>,
    pub(super) pushed: bool,
}

pub(super) struct WhileLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) condition: Option<ExprId<'db>>,
    pub(super) pushed: bool,
}

pub(super) struct DoWhileLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) cond_node: Option<SyntaxNode>,
    pub(super) body_inner: Option<ExprId<'db>>,
}

pub(super) struct ForLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) init_nodes: Vec<SyntaxNode>,
    pub(super) init_index: usize,
    pub(super) opened_for_locals: usize,
    pub(super) cond_node: Option<SyntaxNode>,
    pub(super) condition: Option<ExprId<'db>>,
    pub(super) update_nodes: Vec<SyntaxNode>,
    pub(super) update_index: usize,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) pushed: bool,
}

pub(super) struct ForEachLowerState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) loop_label: Option<LabelId>,
    pub(super) name_node: Option<SyntaxNode>,
    pub(super) var_name: SmolStr,
    pub(super) iterable_node: Option<SyntaxNode>,
    pub(super) iterable_expr: Option<ExprId<'db>>,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) binding_pat: Option<PatId<'db>>,
}

pub(super) struct TryResourceInfo<'db> {
    pub(super) binding: BindingId<'db>,
    pub(super) site: SyntaxNode,
    pub(super) value: Option<ExprId<'db>>,
}

pub(super) struct TryResourcesState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) resources: Vec<SyntaxNode>,
    pub(super) res_index: usize,
    pub(super) cur_declarators: Vec<SyntaxNode>,
    pub(super) cur_decl_index: usize,
    pub(super) cur_type_ref: Option<TypeRef>,
    pub(super) lowered: Vec<TryResourceInfo<'db>>,
    pub(super) resource_stmts: Vec<StmtId<'db>>,
}

pub(super) struct TryClausesState {
    pub(super) node: SyntaxNode,
    pub(super) catch_nodes: Vec<SyntaxNode>,
    pub(super) catch_index: usize,
    pub(super) finally_block: Option<SyntaxNode>,
}

pub(super) struct CatchLowerState<'db> {
    pub(super) binding: BindingId<'db>,
    pub(super) exception_types: Box<[TypeRef]>,
}

pub(super) struct SwitchRulesState {
    pub(super) node: SyntaxNode,
    pub(super) is_expression: bool,
    pub(super) kind: SwitchKind,
    pub(super) rules: Vec<SyntaxNode>,
    pub(super) index: usize,
}

pub(super) struct SwitchRuleOneState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) kind: SwitchKind,
    pub(super) guard_node: Option<SyntaxNode>,
    pub(super) body_node: Option<SyntaxNode>,
    pub(super) pat: Option<PatId<'db>>,
    pub(super) guard: Option<ExprId<'db>>,
    pub(super) label_pushed: bool,
    pub(super) guard_pushed: bool,
}

pub(super) struct CaseLabelsState<'db> {
    pub(super) case_node: SyntaxNode,
    pub(super) labels: Vec<SyntaxNode>,
    pub(super) index: usize,
    pub(super) default: bool,
    pub(super) scope_idx: Idx<ScopeData<'db>>,
    pub(super) pats: Vec<PatId<'db>>,
}

pub(super) struct SwitchColonState<'db> {
    pub(super) node: SyntaxNode,
    pub(super) arm_parent: SyntaxNode,
    pub(super) is_expression: bool,
    pub(super) kind: SwitchKind,
    pub(super) switch_scope: Idx<ScopeData<'db>>,
    // Phase 1 collection state
    pub(super) children: Vec<SyntaxNode>,
    pub(super) child_index: usize,
    pub(super) raw_cases: Vec<RawGroup<'db>>,
    pub(super) label_pats: Vec<PatId<'db>>,
    pub(super) pending_bindings: SmallVec<[BindingId<'db>; 4]>,
    pub(super) pending_label_scopes: SmallVec<[Idx<ScopeData<'db>>; 2]>,
    pub(super) first_keyword: Option<TextRange>,
    pub(super) after_empty_case: bool,
    // Phase 2a guards
    pub(super) guard_index: usize,
    pub(super) guard_pushed: bool,
    pub(super) guards: Vec<Option<ExprId<'db>>>,
    // Phase 2b group bodies
    pub(super) group_index: usize,
    pub(super) stmt_index: usize,
    pub(super) carried: usize,
    pub(super) opened: usize,
    pub(super) declared: Vec<BindingId<'db>>,
    // Phase 2c trailing rules
    pub(super) trailing_rules: Vec<SyntaxNode>,
    pub(super) rule_index: usize,
}

pub(super) enum JavaLowerTask<'db> {
    // ── Expressions ───────────────────────────────────────────────────────
    Expr(SyntaxNode),
    AbsentExpr(SyntaxNode),
    FinishParen {
        range: TextRange,
    },
    BinaryChainStep(Box<BinaryChainState>),
    BinaryAfterRhs {
        state: Box<BinaryChainState>,
        lhs: ExprId<'db>,
        pushed: bool,
    },
    FinishUnary {
        node: SyntaxNode,
        kind: UnaryLowerKind,
    },
    FinishPostfix {
        node: SyntaxNode,
        is_inc: bool,
    },
    FinishAssign {
        node: SyntaxNode,
        op_kind: Option<SyntaxKind>,
    },
    TernaryAfterCond(Box<TernaryLowerState<'db>>),
    TernaryAfterThen(Box<TernaryLowerState<'db>>),
    TernaryAfterElse(Box<TernaryLowerState<'db>>),
    FinishCast {
        node: SyntaxNode,
        target_type: Box<TypeRef>,
    },
    FinishInstanceof {
        node: SyntaxNode,
        right: Option<SyntaxNode>,
    },
    FinishCall(Box<CallLowerState>),
    FinishFieldAccess {
        node: SyntaxNode,
    },
    FinishArrayAccess {
        node: SyntaxNode,
    },
    FinishNew(Box<NewLowerState>),
    FinishNewArray(Box<NewArrayLowerState>),
    FinishArrayInit {
        node: SyntaxNode,
        count: usize,
    },
    FinishLambda(Box<LambdaLowerState<'db>>),
    FinishMethodRef {
        node: SyntaxNode,
    },

    // ── Statements & blocks ───────────────────────────────────────────────
    StmtOrExpr(SyntaxNode),
    StmtOrBlock(SyntaxNode),
    ExprOrBlock(SyntaxNode),
    Block {
        node: SyntaxNode,
        insert: Option<Box<(SyntaxNode, StmtId<'db>)>>,
    },
    BlockAfterStmt {
        state: Box<BlockLowerState<'db>>,
        child: SyntaxNode,
    },
    BlockAfterLocalVar {
        state: Box<BlockLowerState<'db>>,
        child: SyntaxNode,
    },
    LocalVarContinue(SyntaxNode),
    LocalVarAfterInit {
        state: Box<LocalVarLowerState>,
        decl: SyntaxNode,
        flat: bool,
    },
    PushAnnotationValue,
    LambdaAfterAnn(SyntaxNode),
    ForEachContinue(Box<ForEachLowerState<'db>>),
    TryResourcesContinue {
        state: Box<TryResourcesState<'db>>,
        resource: SyntaxNode,
    },
    CatchContinue(SyntaxNode),
    SwitchColonGroups(Box<SwitchColonState<'db>>),
    FinishLocalVarDeclExpr {
        node: SyntaxNode,
        pop_scopes: usize,
    },
    FinishExprStmt,
    IfAfterCond(Box<IfLowerState<'db>>),
    IfAfterThen(Box<IfLowerState<'db>>),
    IfAfterElse(Box<IfLowerState<'db>>),
    WhileAfterCond(Box<WhileLowerState<'db>>),
    WhileAfterBody(Box<WhileLowerState<'db>>),
    DoWhileAfterBody(Box<DoWhileLowerState<'db>>),
    DoWhileAfterCond(Box<DoWhileLowerState<'db>>),
    ForInitStep(Box<ForLowerState<'db>>),
    ForInitAfterExpr {
        state: Box<ForLowerState<'db>>,
        init_node: SyntaxNode,
    },
    ForAfterCond(Box<ForLowerState<'db>>),
    ForUpdateAfterExpr {
        state: Box<ForLowerState<'db>>,
        update_node: SyntaxNode,
    },
    ForAfterBody(Box<ForLowerState<'db>>),
    ForEachAfterIterable(Box<ForEachLowerState<'db>>),
    ForEachAfterBody(Box<ForEachLowerState<'db>>),
    FinishReturn {
        node: SyntaxNode,
        has_value: bool,
    },
    FinishThrow {
        node: SyntaxNode,
    },
    FinishAssert {
        node: SyntaxNode,
        has_msg: bool,
    },
    FinishSynchronized {
        node: SyntaxNode,
    },
    FinishLabeled {
        node: SyntaxNode,
        label_id: LabelId,
        prev_pending: Option<LabelId>,
    },
    FinishYieldCall {
        node: SyntaxNode,
        paren: SyntaxNode,
    },
    FinishYield {
        node: SyntaxNode,
    },

    // ── Try / catch / finally ─────────────────────────────────────────────
    TryResourcesAfterExpr {
        state: Box<TryResourcesState<'db>>,
        resource: SyntaxNode,
    },
    TryResourcesAfterDeclInit {
        state: Box<TryResourcesState<'db>>,
        decl: SyntaxNode,
    },
    TryResourcesAfterBody(Box<TryResourcesState<'db>>),
    TryClausesStep(Box<TryClausesState>),
    TryCatchAfterBody(Box<CatchLowerState<'db>>),
    TryFinish {
        node: SyntaxNode,
        has_finally: bool,
    },

    // ── Switch ────────────────────────────────────────────────────────────
    SwitchAfterSelector {
        node: SyntaxNode,
        is_expression: bool,
    },
    SwitchRulesStep(Box<SwitchRulesState>),
    SwitchRuleAfterLabels(Box<SwitchRuleOneState<'db>>),
    SwitchRuleAfterGuard(Box<SwitchRuleOneState<'db>>),
    SwitchRuleAfterBody(Box<SwitchRuleOneState<'db>>),
    CaseLabelsAfterConst(Box<CaseLabelsState<'db>>),
    SwitchColonAfterCaseLabels {
        state: Box<SwitchColonState<'db>>,
        case_node: SyntaxNode,
    },
    SwitchColonAfterGuard(Box<SwitchColonState<'db>>),
    SwitchColonAfterGroupStmt {
        state: Box<SwitchColonState<'db>>,
        child: SyntaxNode,
    },
    SwitchColonTrailingRulesStep(Box<SwitchColonState<'db>>),
}

const _: () = assert!(size_of::<JavaLowerTask<'static>>() <= 64);

pub(super) struct JavaLowerDriver<'a, 'db> {
    pub(super) ctx: &'a mut LoweringCtx<'db>,
    pub(super) tasks: Vec<JavaLowerTask<'db>>,
    pub(super) exprs: Vec<ExprId<'db>>,
    pub(super) stmts: Vec<Vec<StmtId<'db>>>,
    pub(super) catches: Vec<Vec<CatchClause<'db>>>,
    pub(super) arms: Vec<Vec<MatchArm<'db>>>,
    pub(super) last_case_labels: Option<(
        PatId<'db>,
        SmallVec<[BindingId<'db>; 4]>,
        Idx<ScopeData<'db>>,
    )>,
}

impl<'a, 'db> JavaLowerDriver<'a, 'db> {
    pub(super) fn push_java_ann_exprs(&mut self, exprs: Vec<SyntaxNode>) {
        for expr in exprs.into_iter().rev() {
            self.tasks.push(JavaLowerTask::PushAnnotationValue);
            self.tasks.push(JavaLowerTask::Expr(expr));
        }
    }

    pub(super) fn new(ctx: &'a mut LoweringCtx<'db>) -> Self {
        Self {
            ctx,
            tasks: Vec::with_capacity(32),
            exprs: Vec::with_capacity(16),
            stmts: Vec::new(),
            catches: Vec::new(),
            arms: Vec::new(),
            last_case_labels: None,
        }
    }

    pub(super) fn pop_expr(&mut self) -> ExprId<'db> {
        self.exprs
            .pop()
            .expect("invariant: JavaLowerDriver task expected a lowered ExprId")
    }

    pub(super) fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                JavaLowerTask::Expr(node) => self.step_expr(node),
                JavaLowerTask::AbsentExpr(owner) => {
                    let id = self.ctx.absent_expr(&owner);
                    self.exprs.push(id);
                }
                JavaLowerTask::FinishParen { range } => {
                    let inner = *self
                        .exprs
                        .last()
                        .expect("invariant: FinishParen has an inner expr");
                    self.ctx.source_map.parenthesized.insert(inner, range);
                }
                JavaLowerTask::BinaryChainStep(state) => self.step_binary_chain(state),
                JavaLowerTask::BinaryAfterRhs { state, lhs, pushed } => {
                    self.step_binary_after_rhs(state, lhs, pushed);
                }
                JavaLowerTask::FinishUnary { node, kind } => self.step_finish_unary(&node, kind),
                JavaLowerTask::FinishPostfix { node, is_inc } => {
                    self.step_finish_postfix(&node, is_inc);
                }
                JavaLowerTask::FinishAssign { node, op_kind } => {
                    self.step_finish_assign(&node, op_kind);
                }
                JavaLowerTask::TernaryAfterCond(state) => self.step_ternary_after_cond(state),
                JavaLowerTask::TernaryAfterThen(state) => self.step_ternary_after_then(state),
                JavaLowerTask::TernaryAfterElse(state) => self.step_ternary_after_else(&state),
                JavaLowerTask::FinishCast { node, target_type } => {
                    self.step_finish_cast(&node, *target_type);
                }
                JavaLowerTask::FinishInstanceof { node, right } => {
                    self.step_finish_instanceof(&node, right.as_ref());
                }
                JavaLowerTask::FinishCall(state) => self.step_finish_call(*state),
                JavaLowerTask::FinishFieldAccess { node } => self.step_finish_field_access(&node),
                JavaLowerTask::FinishArrayAccess { node } => self.step_finish_array_access(&node),
                JavaLowerTask::FinishNew(state) => self.step_finish_new(*state),
                JavaLowerTask::FinishNewArray(state) => self.step_finish_new_array(*state),
                JavaLowerTask::FinishArrayInit { node, count } => {
                    self.step_finish_array_init(&node, count);
                }
                JavaLowerTask::FinishLambda(state) => self.step_finish_lambda(*state),
                JavaLowerTask::FinishMethodRef { node } => self.step_finish_method_ref(&node),

                JavaLowerTask::StmtOrExpr(node) => self.step_stmt_or_expr(node),
                JavaLowerTask::StmtOrBlock(node) => {
                    if node.kind() == SyntaxKind::BLOCK {
                        self.step_block(node, None);
                    } else {
                        self.step_stmt_or_expr(node);
                    }
                }
                JavaLowerTask::ExprOrBlock(node) => match node.kind() {
                    SyntaxKind::BLOCK => self.step_block(node, None),
                    SyntaxKind::THROW_STMT => self.step_throw_stmt(node),
                    _ => self.step_expr(node),
                },
                JavaLowerTask::Block { node, insert } => {
                    self.step_block(node, insert.map(|b| *b));
                }
                JavaLowerTask::BlockAfterStmt { state, child } => {
                    self.step_block_after_stmt(state, &child);
                }
                JavaLowerTask::BlockAfterLocalVar { state, child } => {
                    self.step_block_after_local_var(state, &child);
                }
                JavaLowerTask::LocalVarContinue(node) => self.continue_local_var_decl(node),
                JavaLowerTask::LocalVarAfterInit { state, decl, flat } => {
                    self.step_local_var_after_init(state, &decl, flat);
                }
                JavaLowerTask::PushAnnotationValue => {
                    let id = self.pop_expr();
                    self.ctx.annotation_values.push(id);
                }
                JavaLowerTask::LambdaAfterAnn(node) => self.continue_lambda_expr(&node),
                JavaLowerTask::ForEachContinue(state) => self.enter_for_each_body(state, None),
                JavaLowerTask::TryResourcesContinue { state, resource } => {
                    self.continue_try_resource(state, resource);
                }
                JavaLowerTask::CatchContinue(node) => self.continue_catch_clause(&node),
                JavaLowerTask::SwitchColonGroups(state) => self.step_switch_colon_groups(state),
                JavaLowerTask::FinishLocalVarDeclExpr { node, pop_scopes } => {
                    let stmts = self
                        .stmts
                        .pop()
                        .expect("invariant: FinishLocalVarDeclExpr has stmts buffer");
                    let id = self.ctx.alloc_expr_with_ptr(
                        crate::Expr::Block {
                            stmts: stmts.into_boxed_slice(),
                            tail: None,
                            label: None,
                        },
                        &node,
                    );
                    for _ in 0..pop_scopes {
                        self.ctx.pop_scope();
                    }
                    self.exprs.push(id);
                }
                JavaLowerTask::FinishExprStmt => {
                    let expr = *self
                        .exprs
                        .last()
                        .expect("invariant: FinishExprStmt has lowered expr");
                    self.ctx.statement_exprs.push(expr);
                }
                JavaLowerTask::IfAfterCond(state) => self.step_if_after_cond(state),
                JavaLowerTask::IfAfterThen(state) => self.step_if_after_then(state),
                JavaLowerTask::IfAfterElse(state) => self.step_if_after_else(*state),
                JavaLowerTask::WhileAfterCond(state) => self.step_while_after_cond(state),
                JavaLowerTask::WhileAfterBody(state) => self.step_while_after_body(&state),
                JavaLowerTask::DoWhileAfterBody(state) => self.step_do_while_after_body(state),
                JavaLowerTask::DoWhileAfterCond(state) => self.step_do_while_after_cond(&state),
                JavaLowerTask::ForInitStep(state) => self.step_for_init(state),
                JavaLowerTask::ForInitAfterExpr { state, init_node } => {
                    self.step_for_init_after_expr(state, &init_node);
                }
                JavaLowerTask::ForAfterCond(state) => self.step_for_after_cond(state),
                JavaLowerTask::ForUpdateAfterExpr { state, update_node } => {
                    self.step_for_update_after_expr(state, &update_node);
                }
                JavaLowerTask::ForAfterBody(state) => self.step_for_after_body(&state),
                JavaLowerTask::ForEachAfterIterable(state) => {
                    self.step_for_each_after_iterable(state);
                }
                JavaLowerTask::ForEachAfterBody(state) => self.step_for_each_after_body(&state),
                JavaLowerTask::FinishReturn { node, has_value } => {
                    let value = has_value.then(|| self.pop_expr());
                    let id = self.ctx.alloc_expr_with_ptr(
                        crate::Expr::Return {
                            value,
                            target: None,
                        },
                        &node,
                    );
                    self.exprs.push(id);
                }
                JavaLowerTask::FinishThrow { node } => {
                    let expr = self.pop_expr();
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(crate::Expr::Throw(expr), &node);
                    self.exprs.push(id);
                }
                JavaLowerTask::FinishAssert { node, has_msg } => {
                    let message = has_msg.then(|| self.pop_expr());
                    let condition = self.pop_expr();
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(crate::Expr::Assert { condition, message }, &node);
                    self.exprs.push(id);
                }
                JavaLowerTask::FinishSynchronized { node } => self.step_finish_synchronized(&node),
                JavaLowerTask::FinishLabeled {
                    node,
                    label_id,
                    prev_pending,
                } => self.step_finish_labeled(&node, label_id, prev_pending),
                JavaLowerTask::FinishYieldCall { node, paren } => {
                    self.step_finish_yield_call(&node, &paren);
                }
                JavaLowerTask::FinishYield { node } => {
                    let value = self.pop_expr();
                    let id = self
                        .ctx
                        .alloc_expr_with_ptr(crate::Expr::Yield { value }, &node);
                    self.exprs.push(id);
                }

                JavaLowerTask::TryResourcesAfterExpr { state, resource } => {
                    self.step_try_resources_after_expr(state, resource);
                }
                JavaLowerTask::TryResourcesAfterDeclInit { state, decl } => {
                    self.step_try_resources_after_decl_init(state, &decl);
                }
                JavaLowerTask::TryResourcesAfterBody(state) => {
                    self.step_try_resources_after_body(*state);
                }
                JavaLowerTask::TryClausesStep(state) => self.step_try_clauses(state),
                JavaLowerTask::TryCatchAfterBody(state) => self.step_try_catch_after_body(*state),
                JavaLowerTask::TryFinish { node, has_finally } => {
                    self.step_try_finish(&node, has_finally);
                }

                JavaLowerTask::SwitchAfterSelector {
                    node,
                    is_expression,
                } => self.step_switch_after_selector(node, is_expression),
                JavaLowerTask::SwitchRulesStep(state) => self.step_switch_rules(state),
                JavaLowerTask::SwitchRuleAfterLabels(state) => {
                    self.step_switch_rule_after_labels(state);
                }
                JavaLowerTask::SwitchRuleAfterGuard(state) => {
                    self.step_switch_rule_after_guard(state);
                }
                JavaLowerTask::SwitchRuleAfterBody(state) => {
                    self.step_switch_rule_after_body(&state);
                }
                JavaLowerTask::CaseLabelsAfterConst(state) => {
                    self.step_case_labels_after_const(state);
                }
                JavaLowerTask::SwitchColonAfterCaseLabels { state, case_node } => {
                    self.step_switch_colon_after_case_labels(state, &case_node);
                }
                JavaLowerTask::SwitchColonAfterGuard(state) => {
                    self.step_switch_colon_after_guard(state);
                }
                JavaLowerTask::SwitchColonAfterGroupStmt { state, child } => {
                    self.step_switch_colon_after_group_stmt(state, &child);
                }
                JavaLowerTask::SwitchColonTrailingRulesStep(state) => {
                    self.step_switch_colon_trailing_rules(state);
                }
            }
        }
    }
}

// ── Public driver entry points ────────────────────────────────────────────────

pub(crate) fn run_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut d = JavaLowerDriver::new(ctx);
    d.tasks.push(JavaLowerTask::Expr(node.clone()));
    d.run();
    d.pop_expr()
}

/// Lower a detached statement or expression in the supplied context.
pub fn run_stmt_or_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let mut d = JavaLowerDriver::new(ctx);
    d.tasks.push(JavaLowerTask::StmtOrExpr(node.clone()));
    d.run();
    d.pop_expr()
}

pub fn run_block_inserting<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    insert: Option<&(SyntaxNode, StmtId<'db>)>,
) -> ExprId<'db> {
    let mut d = JavaLowerDriver::new(ctx);
    d.tasks.push(JavaLowerTask::Block {
        node: node.clone(),
        insert: insert.map(|pair| Box::new(pair.clone())),
    });
    d.run();
    d.pop_expr()
}

pub fn run_annotation_exprs<'db>(
    ctx: &mut LoweringCtx<'db>,
    exprs: Vec<SyntaxNode>,
) -> Vec<ExprId<'db>> {
    let count = exprs.len();
    let mut d = JavaLowerDriver::new(ctx);
    for expr in exprs.into_iter().rev() {
        d.tasks.push(JavaLowerTask::Expr(expr));
    }
    d.run();
    debug_assert_eq!(d.exprs.len(), count);
    d.exprs
}
