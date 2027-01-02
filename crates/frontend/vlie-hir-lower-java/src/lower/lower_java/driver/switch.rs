// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Switch statement and switch expression lowering steps for [`JavaLowerDriver`].

use smallvec::SmallVec;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use super::stmt::local_declaration_scope_count;
use super::{
    CaseLabelsState, JavaLowerDriver, JavaLowerTask, SwitchColonState, SwitchRuleOneState,
    SwitchRulesState,
};
use crate::lower::lower_java::switch::{
    RawGroup, SwitchKind, binding_pattern_head, case_keyword, case_labels, collect_case_body_nodes,
    extract_case_guard, selector_node,
};
use crate::lower::lower_java::{
    introduced_when, lower_pattern_node, open_introduced_scopes, ptr_of,
};
use crate::scopes::ScopeKind;
use crate::{Expr, MatchArm, Pat, Stmt};

impl<'db> JavaLowerDriver<'_, 'db> {
    pub(super) fn start_switch(&mut self, node: &SyntaxNode, is_expression: bool) {
        let selector = selector_node(node);
        self.tasks.push(JavaLowerTask::SwitchAfterSelector {
            node: node.clone(),
            is_expression,
        });
        self.push_expr_or_absent(selector, node);
    }

    pub(super) fn step_switch_after_selector(&mut self, node: SyntaxNode, is_expression: bool) {
        let switch_scope = self.ctx.push_scope(ScopeKind::Block);
        self.arms.push(Vec::new());

        let arm_parent = node
            .children()
            .find(|c| c.kind() == SyntaxKind::SWITCH_BODY)
            .unwrap_or_else(|| node.clone());
        let has_groups = arm_parent
            .children()
            .any(|c| c.kind() == SyntaxKind::SWITCH_CASE);
        let kind = if is_expression {
            SwitchKind::Expression
        } else {
            SwitchKind::Statement
        };

        if !has_groups {
            let rules: Vec<SyntaxNode> = arm_parent
                .children()
                .filter(|c| c.kind() == SyntaxKind::SWITCH_RULE)
                .collect();
            let state = Box::new(SwitchRulesState {
                node,
                is_expression,
                kind,
                rules,
                index: 0,
            });
            self.step_switch_rules(state);
            return;
        }

        let children: Vec<SyntaxNode> = arm_parent.children().collect();
        let state = Box::new(SwitchColonState {
            node,
            arm_parent,
            is_expression,
            kind,
            switch_scope,
            children,
            child_index: 0,
            raw_cases: Vec::new(),
            label_pats: Vec::new(),
            pending_bindings: SmallVec::new(),
            pending_label_scopes: SmallVec::new(),
            first_keyword: None,
            after_empty_case: false,
            guard_index: 0,
            guard_pushed: false,
            guards: Vec::new(),
            group_index: 0,
            stmt_index: 0,
            carried: 0,
            opened: 0,
            declared: Vec::new(),
            trailing_rules: Vec::new(),
            rule_index: 0,
        });
        self.step_switch_colon_phase1(state);
    }

    pub(super) fn step_switch_rules(&mut self, mut state: Box<SwitchRulesState>) {
        if state.index < state.rules.len() {
            let rule = state.rules[state.index].clone();
            let kind = state.kind;
            state.index += 1;
            self.tasks.push(JavaLowerTask::SwitchRulesStep(state));
            self.start_switch_rule(&rule, kind);
            return;
        }
        self.ctx.pop_scope(); // switch_scope
        let arms = self
            .arms
            .pop()
            .expect("invariant: Switch has active arms buffer");
        let scrutinee = self.pop_expr();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Match {
                scrutinee,
                arms: arms.into_boxed_slice(),
                is_expression: state.is_expression,
            },
            &state.node,
        );
        self.exprs.push(id);
    }

    fn start_switch_rule(&mut self, node: &SyntaxNode, kind: SwitchKind) {
        use rowan::NodeOrToken;
        let mut guard_node: Option<SyntaxNode> = None;
        let mut body_node: Option<SyntaxNode> = None;
        let mut after_arrow = false;
        let mut after_when = false;

        for item in node.children_with_tokens() {
            match item {
                NodeOrToken::Token(t) if t.kind() == SyntaxKind::ARROW => {
                    after_arrow = true;
                    after_when = false;
                }
                NodeOrToken::Token(t)
                    if !after_arrow && t.kind() == SyntaxKind::IDENT && t.text() == "when" =>
                {
                    after_when = true;
                }
                NodeOrToken::Node(n) if after_arrow && body_node.is_none() => {
                    body_node = Some(n);
                }
                NodeOrToken::Node(n) if after_when => {
                    guard_node = Some(n);
                }
                _ => {}
            }
        }

        let rule_state = Box::new(SwitchRuleOneState {
            node: node.clone(),
            kind,
            guard_node,
            body_node,
            pat: None,
            guard: None,
            label_pushed: false,
            guard_pushed: false,
        });
        self.tasks
            .push(JavaLowerTask::SwitchRuleAfterLabels(rule_state));
        self.start_case_labels(node);
    }

    pub(super) fn step_switch_rule_after_labels(
        &mut self,
        mut state: Box<SwitchRuleOneState<'db>>,
    ) {
        let (pat, label_bindings, _) = self
            .last_case_labels
            .take()
            .expect("invariant: CaseLabelsStep populates last_case_labels");
        state.pat = Some(pat);
        state.label_pushed = self.ctx.push_pattern_scope(&label_bindings);
        if let Some(guard_node) = state.guard_node.take() {
            self.tasks.push(JavaLowerTask::SwitchRuleAfterGuard(state));
            self.tasks.push(JavaLowerTask::Expr(guard_node));
        } else {
            self.enter_switch_rule_body(state, None);
        }
    }

    pub(super) fn step_switch_rule_after_guard(&mut self, state: Box<SwitchRuleOneState<'db>>) {
        let guard = self.pop_expr();
        self.enter_switch_rule_body(state, Some(guard));
    }

    fn enter_switch_rule_body(
        &mut self,
        mut state: Box<SwitchRuleOneState<'db>>,
        guard: Option<crate::ExprId<'db>>,
    ) {
        state.guard = guard;
        let when_true = guard
            .map(|g| introduced_when(self.ctx, g, true))
            .unwrap_or_default();
        state.guard_pushed = self.ctx.push_pattern_scope(&when_true);
        if let Some(body) = state.body_node.clone() {
            self.tasks.push(JavaLowerTask::SwitchRuleAfterBody(state));
            self.tasks.push(JavaLowerTask::StmtOrExpr(body));
        } else {
            let absent = self.ctx.absent_expr(&state.node);
            self.exprs.push(absent);
            self.step_switch_rule_after_body(&state);
        }
    }

    pub(super) fn step_switch_rule_after_body(&mut self, state: &SwitchRuleOneState<'db>) {
        let body = self.pop_expr();
        if let Some(c) = state.body_node.as_ref()
            && state.kind == SwitchKind::Statement
            && !matches!(
                c.kind(),
                SyntaxKind::BLOCK | SyntaxKind::THROW_STMT | SyntaxKind::EXPR_STMT
            )
        {
            self.ctx.statement_exprs.push(body);
        }
        self.ctx.pop_pattern_scope(state.guard_pushed);
        self.ctx.pop_pattern_scope(state.label_pushed);
        let pat = state
            .pat
            .expect("invariant: pat set in SwitchRuleAfterLabels");
        self.arms
            .last_mut()
            .expect("invariant: Switch has active arms buffer")
            .push(MatchArm {
                pat,
                guard: state.guard,
                body,
                falls_through: false,
            });
    }

    fn start_case_labels(&mut self, case_node: &SyntaxNode) {
        let (labels, default) = case_labels(case_node);
        let scope_idx = self.ctx.push_scope(ScopeKind::Pattern);
        let state = Box::new(CaseLabelsState {
            case_node: case_node.clone(),
            labels,
            index: 0,
            default,
            scope_idx,
            pats: Vec::new(),
        });
        self.step_case_labels(state);
    }

    pub(super) fn step_case_labels(&mut self, mut state: Box<CaseLabelsState<'db>>) {
        while state.index < state.labels.len() {
            let label = state.labels[state.index].clone();
            state.index += 1;
            match label.kind() {
                SyntaxKind::TYPE_PATTERN
                | SyntaxKind::RECORD_PATTERN
                | SyntaxKind::UNNAMED_PATTERN => {
                    let pat = lower_pattern_node(self.ctx, &label);
                    state.pats.push(pat);
                }
                _ => {
                    self.tasks.push(JavaLowerTask::CaseLabelsAfterConst(state));
                    self.tasks.push(JavaLowerTask::Expr(label));
                    return;
                }
            }
        }
        if state.default {
            state.pats.push(self.ctx.alloc_pat(Pat::Wild, None));
        } else if state.pats.is_empty() {
            state.pats.push(self.ctx.absent_pat(&state.case_node));
        }
        let pat = if state.pats.len() == 1 {
            state.pats[0]
        } else {
            self.ctx
                .alloc_pat(Pat::Or(state.pats.into_boxed_slice()), None)
        };
        let bindings = self.ctx.scope_bindings(state.scope_idx);
        self.ctx.pop_scope();
        self.last_case_labels = Some((pat, bindings, state.scope_idx));
    }

    pub(super) fn step_case_labels_after_const(&mut self, mut state: Box<CaseLabelsState<'db>>) {
        let expr = self.pop_expr();
        let label = &state.labels[state.index - 1];
        let pat = self.ctx.alloc_pat(Pat::Literal(expr), Some(ptr_of(label)));
        state.pats.push(pat);
        self.step_case_labels(state);
    }

    // ── Colon-form switch groups ──────────────────────────────────────────

    pub(super) fn step_switch_colon_phase1(&mut self, mut state: Box<SwitchColonState<'db>>) {
        while state.child_index < state.children.len() {
            let child = state.children[state.child_index].clone();
            state.child_index += 1;
            match child.kind() {
                SyntaxKind::SWITCH_RULE => {
                    state.label_pats.clear();
                    state.pending_bindings.clear();
                    state.pending_label_scopes.clear();
                    state.first_keyword = None;
                }
                SyntaxKind::SWITCH_CASE => {
                    self.tasks.push(JavaLowerTask::SwitchColonAfterCaseLabels {
                        state,
                        case_node: child.clone(),
                    });
                    self.start_case_labels(&child);
                    return;
                }
                _ => {}
            }
        }
        if !state.label_pats.is_empty() {
            let merged_pat = if state.label_pats.len() == 1 {
                state.label_pats[0]
            } else {
                let pats = std::mem::take(&mut state.label_pats);
                self.ctx.alloc_pat(Pat::Or(pats.into_boxed_slice()), None)
            };
            state.raw_cases.push(RawGroup {
                pat: merged_pat,
                guard: None,
                statements: Vec::new(),
                bindings: std::mem::take(&mut state.pending_bindings),
                label_scopes: std::mem::take(&mut state.pending_label_scopes),
                keyword: state.first_keyword.take(),
                pattern_head: None,
                case_range: None,
            });
        }
        state.guards = Vec::with_capacity(state.raw_cases.len());
        self.step_switch_colon_guards(state);
    }

    pub(super) fn step_switch_colon_after_case_labels(
        &mut self,
        mut state: Box<SwitchColonState<'db>>,
        case_node: &SyntaxNode,
    ) {
        let (case_pat, bindings, label_scope) = self
            .last_case_labels
            .take()
            .expect("invariant: CaseLabelsStep populates last_case_labels");
        if !bindings.is_empty() {
            state.pending_bindings.extend(bindings);
            state.pending_label_scopes.push(label_scope);
        }
        state.first_keyword = state.first_keyword.or_else(|| case_keyword(case_node));
        let guard_node = extract_case_guard(case_node);
        let body_nodes = collect_case_body_nodes(case_node);
        let pattern_head = binding_pattern_head(case_node, guard_node.as_ref())
            .filter(|_| !body_nodes.is_empty())
            .map(|range| (range, state.after_empty_case));
        state.after_empty_case = body_nodes.is_empty();

        if body_nodes.is_empty() && guard_node.is_none() {
            state.label_pats.push(case_pat);
        } else {
            let merged_pat = if state.label_pats.is_empty() {
                case_pat
            } else {
                state.label_pats.push(case_pat);
                let pats = std::mem::take(&mut state.label_pats);
                self.ctx.alloc_pat(Pat::Or(pats.into_boxed_slice()), None)
            };
            state.raw_cases.push(RawGroup {
                pat: merged_pat,
                guard: guard_node,
                statements: body_nodes,
                bindings: std::mem::take(&mut state.pending_bindings),
                label_scopes: std::mem::take(&mut state.pending_label_scopes),
                keyword: state.first_keyword.take(),
                pattern_head,
                case_range: Some(case_node.text_range()),
            });
        }
        self.step_switch_colon_phase1(state);
    }

    pub(super) fn step_switch_colon_guards(&mut self, mut state: Box<SwitchColonState<'db>>) {
        while state.guard_index < state.raw_cases.len() {
            let i = state.guard_index;
            state.guard_index += 1;
            if let Some(g) = state.raw_cases[i].guard.clone() {
                state.guard_pushed = self.ctx.push_pattern_scope(&state.raw_cases[i].bindings);
                self.tasks.push(JavaLowerTask::SwitchColonAfterGuard(state));
                self.tasks.push(JavaLowerTask::Expr(g));
                return;
            }
            state.guards.push(None);
        }
        self.step_switch_colon_groups(state);
    }

    pub(super) fn step_switch_colon_after_guard(&mut self, mut state: Box<SwitchColonState<'db>>) {
        let guard = self.pop_expr();
        self.ctx.pop_pattern_scope(state.guard_pushed);
        state.guards.push(Some(guard));
        self.step_switch_colon_guards(state);
    }

    pub(super) fn step_switch_colon_groups(&mut self, mut state: Box<SwitchColonState<'db>>) {
        if state.group_index >= state.raw_cases.len() {
            state.trailing_rules = state
                .arm_parent
                .children()
                .filter(|c| c.kind() == SyntaxKind::SWITCH_RULE)
                .collect();
            state.rule_index = 0;
            self.step_switch_colon_trailing_rules(state);
            return;
        }
        let i = state.group_index;
        if state.carried > 0 {
            self.ctx
                .nest_under_current(&state.raw_cases[i].label_scopes, state.switch_scope);
        }
        let when_true = state.guards[i]
            .map(|g| introduced_when(self.ctx, g, true))
            .unwrap_or_default();
        state.opened = usize::from(self.ctx.push_pattern_scope(&state.raw_cases[i].bindings));
        state.opened += usize::from(self.ctx.push_pattern_scope(&when_true));
        state.stmt_index = 0;
        state.declared.clear();
        self.stmts
            .push(Vec::with_capacity(state.raw_cases[i].statements.len()));
        self.step_switch_colon_group_stmt(state);
    }

    pub(super) fn step_switch_colon_group_stmt(&mut self, mut state: Box<SwitchColonState<'db>>) {
        let i = state.group_index;
        if state.stmt_index < state.raw_cases[i].statements.len() {
            let c = state.raw_cases[i].statements[state.stmt_index].clone();
            state.stmt_index += 1;
            let declaration = c.kind() == SyntaxKind::LOCAL_VAR_DECL;
            if declaration {
                state.opened += local_declaration_scope_count(&c);
            }
            self.tasks.push(JavaLowerTask::SwitchColonAfterGroupStmt {
                state,
                child: c.clone(),
            });
            if declaration {
                self.start_local_var_expr(c, true);
            } else {
                self.tasks.push(JavaLowerTask::StmtOrExpr(c));
            }
            return;
        }

        for _ in 0..state.opened {
            self.ctx.pop_scope();
        }
        if !state.declared.is_empty() {
            self.ctx.push_declaration_scope_holding(&state.declared);
            state.carried += 1;
        }
        let stmts = self
            .stmts
            .pop()
            .expect("invariant: SwitchColonGroup has active stmt buffer");
        let group = &state.raw_cases[i];
        let body = self.ctx.alloc_expr(
            Expr::Block {
                stmts: stmts.into_boxed_slice(),
                tail: None,
                label: None,
            },
            None,
        );
        if let Some(range) = group.case_range {
            self.ctx.source_map.switch_group_ranges.insert(body, range);
        }
        if let Some(keyword) = group.keyword {
            self.ctx.source_map.statement_keywords.insert(body, keyword);
        }
        if let Some(head) = group.pattern_head {
            self.ctx.source_map.binding_pattern_heads.insert(body, head);
        }
        let falls_through = i + 1 < state.raw_cases.len();
        self.arms
            .last_mut()
            .expect("invariant: Switch has active arms buffer")
            .push(MatchArm {
                pat: group.pat,
                guard: state.guards[i],
                body,
                falls_through,
            });
        state.group_index += 1;
        self.tasks.push(JavaLowerTask::SwitchColonGroups(state));
    }

    pub(super) fn step_switch_colon_after_group_stmt(
        &mut self,
        mut state: Box<SwitchColonState<'db>>,
        child: &SyntaxNode,
    ) {
        let e = self.pop_expr();
        if child.kind() == SyntaxKind::LOCAL_VAR_DECL
            && let Expr::Block { stmts, .. } = &self.ctx.exprs[e]
        {
            // Every declarator's binding belongs to the switch block, even
            // though each declaration opens a distinct continuation scope.
            state.declared.extend(stmts.iter().filter_map(|&stmt| {
                let Stmt::Let { pat, .. } = &self.ctx.stmts[stmt] else {
                    return None;
                };
                let Pat::Bind { binding, .. } = &self.ctx.pats[*pat] else {
                    return None;
                };
                Some(*binding)
            }));
        }
        let stmt = self.ctx.alloc_stmt_with_ptr(Stmt::Expr(e), child);
        self.stmts
            .last_mut()
            .expect("invariant: SwitchColonGroup has active stmt buffer")
            .push(stmt);
        state.opened += open_introduced_scopes(self.ctx, e);
        self.step_switch_colon_group_stmt(state);
    }

    pub(super) fn step_switch_colon_trailing_rules(
        &mut self,
        mut state: Box<SwitchColonState<'db>>,
    ) {
        if state.rule_index < state.trailing_rules.len() {
            let rule = state.trailing_rules[state.rule_index].clone();
            let kind = state.kind;
            state.rule_index += 1;
            self.tasks
                .push(JavaLowerTask::SwitchColonTrailingRulesStep(state));
            self.start_switch_rule(&rule, kind);
            return;
        }
        for _ in 0..state.carried {
            self.ctx.pop_scope();
        }
        self.ctx.pop_scope(); // switch_scope
        let arms = self
            .arms
            .pop()
            .expect("invariant: Switch has active arms buffer");
        let scrutinee = self.pop_expr();
        let id = self.ctx.alloc_expr_with_ptr(
            Expr::Match {
                scrutinee,
                arms: arms.into_boxed_slice(),
                is_expression: state.is_expression,
            },
            &state.node,
        );
        self.exprs.push(id);
    }
}
