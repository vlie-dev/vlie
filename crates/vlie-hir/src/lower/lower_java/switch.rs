// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_parser::ast::java;
use vlie_parser::{AstNode, SyntaxNode};

use super::LoweringCtx;
use super::introduced_when;
use super::lower_expr;
use super::lower_pattern_node;
use super::lower_stmt_or_expr;
use super::node_ident_range;
use super::open_introduced_scopes;
use super::ptr_of;
use crate::scopes::ScopeKind;
use crate::{BindingId, Expr, ExprId, MatchArm, Pat, PatId, Stmt, StmtId};

/// The switch scrutinee: the first child that is not a switch-structural node.
///
/// A raw walk, not `SwitchStmt::selector()`/`SwitchExpr::selector()`: those filter
/// to `Expr`-castable children and skip an `ERROR` recovery node, dropping its
/// pointer for a malformed selector. Skipping the structural arm/body nodes also
/// avoids mistaking them for the scrutinee when the selector is empty
/// (`switch () {}`).
fn selector_node(node: &SyntaxNode) -> Option<SyntaxNode> {
    node.children().find(|c| {
        !matches!(
            c.kind(),
            SyntaxKind::SWITCH_BODY | SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
        )
    })
}

/// Whether a Java `switch` is lowered as a statement (whose arrow-rule
/// expressions are expression statements, JLS 14.11.1) or an expression
/// (whose arrow-rule expressions produce values).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SwitchKind {
    Statement,
    Expression,
}

pub(super) fn lower_switch_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let scrutinee = selector_node(node)
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    ctx.switch_depth += 1;
    let arms = lower_switch_body(ctx, node, SwitchKind::Statement);
    ctx.switch_depth -= 1;

    ctx.alloc_expr_with_ptr(
        Expr::Match {
            scrutinee,
            arms: arms.into_boxed_slice(),
            is_expression: false,
        },
        node,
    )
}

fn lower_switch_body<'db>(
    ctx: &mut LoweringCtx<'db>,
    switch_node: &SyntaxNode,
    kind: SwitchKind,
) -> Vec<MatchArm<'db>> {
    // Both SWITCH_STMT and SWITCH_EXPR wrap their arms in a SWITCH_BODY child node
    // (`SwitchStmt`/`SwitchExpr = … SwitchBody`). Whether the body holds
    // rules or colon-form groups drives the lowering shape.
    let arm_parent = switch_node
        .children()
        .find(|c| c.kind() == SyntaxKind::SWITCH_BODY);
    let arm_parent_node = arm_parent.as_ref().unwrap_or(switch_node);
    let has_groups = arm_parent_node
        .children()
        .any(|c| c.kind() == SyntaxKind::SWITCH_CASE);

    // JLS §6.3: a local declared in a switch block is in scope only for the
    // remainder of that block. Colon-form cases have no `BLOCK` node of their
    // own, so without a scope here their declarations leaked into the enclosing
    // block — a later same-named declaration after the switch (`CoercionAction
    // act` in jackson's `StdDeserializer`) then resolved back to the
    // case-scoped binding, which is assigned only on a path that never leaves
    // the switch, and every read of it reported J21001.
    let switch_scope = ctx.push_scope(ScopeKind::Block);

    // A switch of rules, statement or expression: each rule is its own arm.
    if !has_groups {
        let arms = arm_parent_node
            .children()
            .filter(|c| c.kind() == SyntaxKind::SWITCH_RULE)
            .filter_map(|c| lower_switch_rule(ctx, &c, kind))
            .collect();
        ctx.pop_scope();
        return arms;
    }

    // A switch of colon-form groups, statement or expression: control falls
    // from a group into the next one in both (JLS 14.11.3, 15.28.2). Each
    // group is one arm holding its own statements alone, marked as falling
    // through to the next arm; whether control does is the flow graph's and
    // the reachability walk's question, not the lowering's.
    //
    // Phase 1 — collect each group's labels, guard and statements. A case
    // with nothing after its colon shares the next case's group, so its
    // labels merge into that group's pattern. An empty statement `;` is a
    // statement of its group, as javac counts it.
    let mut raw_cases: Vec<RawGroup<'db>> = Vec::new();
    let mut label_pats: Vec<PatId<'db>> = Vec::new();
    let mut pending_bindings: SmallVec<[BindingId<'db>; 4]> = SmallVec::new();
    let mut first_keyword: Option<rowan::TextRange> = None;
    // Whether the case before the current one has no statements, so control
    // always falls from it into the current one; the first case has none
    // before it.
    let mut after_empty_case = false;

    for child in arm_parent_node.children() {
        match child.kind() {
            SyntaxKind::SWITCH_RULE => {
                // Arrow-form rule inside a statement switch — self-contained, no fallthrough.
                label_pats.clear();
                pending_bindings.clear();
                first_keyword = None;
            }
            SyntaxKind::SWITCH_CASE => {
                let (case_pat, bindings) = lower_case_labels(ctx, &child);
                pending_bindings.extend(bindings);
                first_keyword = first_keyword.or_else(|| case_keyword(&child));
                let guard_node = extract_case_guard(&child);
                let body_nodes = collect_case_body_nodes(&child);
                let pattern_head = binding_pattern_head(&child, guard_node.as_ref())
                    .filter(|_| !body_nodes.is_empty())
                    .map(|range| (range, after_empty_case));
                after_empty_case = body_nodes.is_empty();

                if body_nodes.is_empty() && guard_node.is_none() {
                    // Label-only (`case 1:` with no body or guard): accumulate for Pat::Or merging.
                    label_pats.push(case_pat);
                } else {
                    // Has body or guard: merge accumulated label-only patterns.
                    let merged_pat = if label_pats.is_empty() {
                        case_pat
                    } else {
                        label_pats.push(case_pat);
                        ctx.alloc_pat(
                            Pat::Or(std::mem::take(&mut label_pats).into_boxed_slice()),
                            None,
                        )
                    };
                    raw_cases.push(RawGroup {
                        pat: merged_pat,
                        guard: guard_node,
                        statements: body_nodes,
                        bindings: std::mem::take(&mut pending_bindings),
                        keyword: first_keyword.take(),
                        pattern_head,
                    });
                }
            }
            _ => {}
        }
    }
    // Trailing label-only cases still name labels the switch checks and
    // types, so they make one arm whose empty body leaves the switch.
    if !label_pats.is_empty() {
        let merged_pat = if label_pats.len() == 1 {
            label_pats[0]
        } else {
            ctx.alloc_pat(Pat::Or(label_pats.into_boxed_slice()), None)
        };
        raw_cases.push(RawGroup {
            pat: merged_pat,
            guard: None,
            statements: Vec::new(),
            bindings: std::mem::take(&mut pending_bindings),
            keyword: first_keyword.take(),
            pattern_head: None,
        });
    }

    // Phase 2 — lower each group's statements once. A local declared in a
    // switch block is in scope from its declaration to the end of the block,
    // later groups included (JLS 6.3): its declaration opens a scope for the
    // rest of its group, as a block statement's does, and the groups after
    // it start in a scope that holds it again, outside the scopes its own
    // group opened for pattern variables. A name used before the declaration
    // keeps naming whatever it named there, such as a field.
    //
    // A guard is lowered first, so its group's statements see what it
    // introduces when true (JLS 6.3.3), and a statement introduces pattern
    // variables into the statements after it in its group, as a block
    // statement does into the rest of its block (JLS 6.3.2.1); javac 25
    // keeps them out of a group the first falls into. A case's labels'
    // pattern variables are in scope in its guard and its group alone.
    let n = raw_cases.len();
    let mut arms: Vec<MatchArm<'db>> = Vec::with_capacity(n);
    let guards: Vec<Option<ExprId<'db>>> = raw_cases
        .iter()
        .map(|group| (&group.guard, &group.bindings))
        .map(|(guard_node, bindings)| {
            guard_node.as_ref().map(|g| {
                let pushed = ctx.push_pattern_scope(bindings);
                let guard = lower_expr(ctx, g);
                ctx.pop_pattern_scope(pushed);
                guard
            })
        })
        .collect();
    let mut carried = 0usize;
    for (i, group) in raw_cases.iter().enumerate() {
        if carried > 0 {
            ctx.nest_under_current(&group.bindings, switch_scope);
        }
        let when_true = guards[i]
            .map(|g| introduced_when(ctx, g, true))
            .unwrap_or_default();
        let mut opened = usize::from(ctx.push_pattern_scope(&group.bindings));
        opened += usize::from(ctx.push_pattern_scope(&when_true));
        let mut stmts: Vec<StmtId<'db>> = Vec::with_capacity(group.statements.len());
        let mut declared: Vec<BindingId<'db>> = Vec::new();
        for c in &group.statements {
            let e = if c.kind() == SyntaxKind::LOCAL_VAR_DECL {
                ctx.push_scope(ScopeKind::Declaration);
                opened += 1;
                let (e, locals) = ctx.declared_by(|ctx| lower_stmt_or_expr(ctx, c));
                declared.extend(locals);
                e
            } else {
                lower_stmt_or_expr(ctx, c)
            };
            stmts.push(ctx.alloc_stmt(Stmt::Expr(e), None));
            opened += open_introduced_scopes(ctx, e);
        }
        for _ in 0..opened {
            ctx.pop_scope();
        }
        if !declared.is_empty() {
            ctx.push_declaration_scope_holding(&declared);
            carried += 1;
        }
        let body = ctx.alloc_expr(
            Expr::Block {
                stmts: stmts.into_boxed_slice(),
                tail: None,
                label: None,
            },
            None,
        );
        if let Some(keyword) = group.keyword {
            ctx.source_map.statement_keywords.insert(body, keyword);
        }
        if let Some(head) = group.pattern_head {
            ctx.source_map.binding_pattern_heads.insert(body, head);
        }
        arms.push(MatchArm {
            pat: group.pat,
            guard: guards[i],
            body,
            falls_through: i + 1 < n,
        });
    }

    // Also lower any SWITCH_RULE nodes (rare in stmt switches but valid in Java 21+).
    for child in arm_parent_node.children() {
        if child.kind() == SyntaxKind::SWITCH_RULE
            && let Some(arm) = lower_switch_rule(ctx, &child, kind)
        {
            arms.push(arm);
        }
    }

    for _ in 0..carried {
        ctx.pop_scope();
    }
    ctx.pop_scope();
    arms
}

/// Extract the `when` guard expression from a colon-form SWITCH_CASE, if present.
/// Returns the guard node (the expression between the `when` token and the `:` token).
pub(super) fn extract_case_guard(case_node: &SyntaxNode) -> Option<SyntaxNode> {
    use rowan::NodeOrToken;
    let mut after_when = false;
    for item in case_node.children_with_tokens() {
        match item {
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "when" => {
                after_when = true;
            }
            NodeOrToken::Token(t) if after_when && t.kind() == SyntaxKind::COLON => {
                break; // guard section ends at colon
            }
            NodeOrToken::Node(n) if after_when => {
                return Some(n); // first node after `when` = guard expression
            }
            _ => {}
        }
    }
    None
}

/// Collect the statement/expression child nodes of a SWITCH_CASE (body only, no label/pattern).
/// Also skips a `when` guard expression if present (`case String s when cond:`).
pub(super) fn collect_case_body_nodes(case_node: &SyntaxNode) -> Vec<SyntaxNode> {
    use rowan::NodeOrToken;
    // Walk children_with_tokens to detect the `when` guard separator.
    // Sections: [pattern] [when-token [guard-expr]] [colon-token] [body-stmts...]
    let mut after_colon = false;
    let mut after_when = false;
    let mut body: Vec<SyntaxNode> = Vec::new();

    for item in case_node.children_with_tokens() {
        match item {
            NodeOrToken::Token(t) => {
                match t.kind() {
                    SyntaxKind::COLON => {
                        after_colon = true;
                        after_when = false; // guard section ends at colon
                    }
                    _ if !after_colon && t.kind() == SyntaxKind::IDENT && t.text() == "when" => {
                        after_when = true;
                    }
                    _ => {}
                }
            }
            // JLS 14.11.1. Recovery keeps a statement after a missing colon
            // inside its case. It starts the body just as a written colon does.
            NodeOrToken::Node(n) if after_colon || java::Stmt::can_cast(n.kind()) => {
                after_colon = true;
                body.push(n);
            }
            NodeOrToken::Node(_) if after_when => {
                // This is the guard expression — skip it.
            }
            NodeOrToken::Node(_) => {}
        }
    }
    body
}

/// The labels of a `SWITCH_CASE` or `SWITCH_RULE`: every node before the
/// `when`, `:` or `->` that ends them, and whether `default` is among them,
/// as in `case null, default`.
///
/// A label is found by its position and never by its kind, because a case
/// constant is any constant expression (JLS 14.11.1): `-1`, `(byte) 3` and
/// `A + 1` are labels as much as `1` is.
fn case_labels(case_node: &SyntaxNode) -> (Vec<SyntaxNode>, bool) {
    use rowan::NodeOrToken;
    let mut labels = Vec::new();
    let mut default = false;
    for item in case_node.children_with_tokens() {
        match item {
            NodeOrToken::Token(t)
                if matches!(
                    t.kind(),
                    SyntaxKind::COLON | SyntaxKind::ARROW | SyntaxKind::SEMICOLON
                ) || (t.kind() == SyntaxKind::IDENT && t.text() == "when") =>
            {
                break;
            }
            NodeOrToken::Node(n) if n.kind() == SyntaxKind::EMPTY_STMT => {
                // Parser recovery after a missing `:` (e.g. `case any;`) can
                // place a statement node inside `SWITCH_CASE`; it is not a label.
                break;
            }
            NodeOrToken::Token(t) if t.kind() == SyntaxKind::DEFAULT_KW => default = true,
            NodeOrToken::Node(n) if java::Stmt::can_cast(n.kind()) => break,
            NodeOrToken::Node(n) => labels.push(n),
            NodeOrToken::Token(_) => {}
        }
    }
    (labels, default)
}

/// Lower one case label: a pattern as a pattern, anything else as a case
/// constant.
fn lower_case_label<'db>(ctx: &mut LoweringCtx<'db>, label: &SyntaxNode) -> PatId<'db> {
    match label.kind() {
        SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN | SyntaxKind::UNNAMED_PATTERN => {
            lower_pattern_node(ctx, label)
        }
        _ => {
            let expr = lower_expr(ctx, label);
            ctx.alloc_pat(Pat::Literal(expr), Some(ptr_of(label)))
        }
    }
}

/// Lower a case's labels to one pattern: `Wild` for a bare `default`, the
/// label's own pattern for one label, and `Or` for several, with `Wild`
/// among them where `default` is.
///
/// The labels' pattern variables are declared in a `Pattern` scope of their
/// own and returned, because JLS 6.3.3 puts them in scope only in the case's
/// guard and in its rule's body or its group's statements, which push them
/// again; declared in the switch block, a later group saw them.
fn lower_case_labels<'db>(
    ctx: &mut LoweringCtx<'db>,
    case_node: &SyntaxNode,
) -> (PatId<'db>, SmallVec<[BindingId<'db>; 4]>) {
    let (labels, default) = case_labels(case_node);
    ctx.in_pattern_scope(|ctx| {
        let mut pats: Vec<PatId<'db>> = labels.iter().map(|l| lower_case_label(ctx, l)).collect();
        if default || pats.is_empty() {
            pats.push(ctx.alloc_pat(Pat::Wild, None));
        }
        if pats.len() == 1 {
            pats[0]
        } else {
            ctx.alloc_pat(Pat::Or(pats.into_boxed_slice()), None)
        }
    })
}

/// One colon-form group before its statements are lowered: its labels'
/// merged pattern, its guard, its statements, the pattern variables its
/// labels declare, and the `case` or `default` that opens it.
struct RawGroup<'db> {
    pat: PatId<'db>,
    guard: Option<SyntaxNode>,
    statements: Vec<SyntaxNode>,
    bindings: SmallVec<[BindingId<'db>; 4]>,
    keyword: Option<rowan::TextRange>,
    /// See [`crate::BodySourceMap::binding_pattern_heads`].
    pattern_head: Option<(rowan::TextRange, bool)>,
}

/// The first label of the colon-form case `case_node` when it is a pattern
/// and it or the case's `guard` declares a pattern variable, as javac's
/// `Check.checkSwitchCaseStructure` asks through `hasBindings`. An unnamed
/// variable `_` declares nothing.
fn binding_pattern_head(
    case_node: &SyntaxNode,
    guard: Option<&SyntaxNode>,
) -> Option<rowan::TextRange> {
    let is_pattern = |n: &SyntaxNode| {
        matches!(
            n.kind(),
            SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN | SyntaxKind::UNNAMED_PATTERN
        )
    };
    let binds = |pattern: &SyntaxNode| {
        pattern
            .descendants()
            .filter(|d| d.kind() == SyntaxKind::NAME)
            .any(|name| {
                name.descendants_with_tokens()
                    .filter_map(|t| t.into_token())
                    .any(|t| t.kind() == SyntaxKind::IDENT && t.text() != "_")
            })
    };
    let (labels, _) = case_labels(case_node);
    let head = labels.first().filter(|l| is_pattern(l))?;
    let guard_binds = guard.is_some_and(|g| g.descendants().filter(is_pattern).any(|p| binds(&p)));
    (binds(head) || guard_binds).then(|| head.text_range())
}

/// The `case` or `default` keyword that opens a `SWITCH_CASE`, where javac
/// reports a diagnostic about the group it starts.
fn case_keyword(case_node: &SyntaxNode) -> Option<rowan::TextRange> {
    case_node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| matches!(t.kind(), SyntaxKind::CASE_KW | SyntaxKind::DEFAULT_KW))
        .map(|t| t.text_range())
}

fn lower_switch_rule<'db>(
    ctx: &mut LoweringCtx<'db>,
    node: &SyntaxNode,
    kind: SwitchKind,
) -> Option<MatchArm<'db>> {
    use rowan::NodeOrToken;

    // case X -> expr  or  default -> expr  or  case String s when guard -> expr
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

    // JLS 6.3.3: a rule's pattern variables are in scope in its guard and
    // its body alone, never in a sibling rule, so sibling rules that reuse a
    // binding name (`case Circle v -> …; case Square v -> …`) each resolve
    // `v` to their own.
    let (pat, label_bindings) = lower_case_labels(ctx, node);
    let label_pushed = ctx.push_pattern_scope(&label_bindings);

    let guard = guard_node.map(|g| lower_expr(ctx, &g));

    // JLS 6.3.3: the rule's body sees what its guard introduces when true.
    let when_true = guard
        .map(|g| introduced_when(ctx, g, true))
        .unwrap_or_default();
    let pushed = ctx.push_pattern_scope(&when_true);
    let body = body_node
        .map(|c| {
            let body = lower_stmt_or_expr(ctx, &c);
            // A switch statement's rule expression is an expression
            // statement (JLS 14.11.1); a switch expression's is its value.
            if kind == SwitchKind::Statement
                && !matches!(
                    c.kind(),
                    SyntaxKind::BLOCK | SyntaxKind::THROW_STMT | SyntaxKind::EXPR_STMT
                )
            {
                ctx.statement_exprs.push(body);
            }
            body
        })
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.pop_pattern_scope(pushed);
    ctx.pop_pattern_scope(label_pushed);

    Some(MatchArm {
        pat,
        guard,
        body,
        falls_through: false,
    })
}

pub(super) fn lower_switch_expr<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let scrutinee = selector_node(node)
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));

    ctx.switch_depth += 1;
    let arms = lower_switch_body(ctx, node, SwitchKind::Expression);
    ctx.switch_depth -= 1;

    ctx.alloc_expr_with_ptr(
        Expr::Match {
            scrutinee,
            arms: arms.into_boxed_slice(),
            is_expression: true,
        },
        node,
    )
}

/// Lower a yield statement or its legacy unqualified method-call form.
pub(super) fn lower_yield_stmt<'db>(ctx: &mut LoweringCtx<'db>, node: &SyntaxNode) -> ExprId<'db> {
    let value = node.children().next();
    // JLS 3.9 and 14.21: before Java 14, the ambiguous parenthesized
    // spelling calls a method named `yield` outside a switch expression.
    // The parser keeps the same CST for every release.
    if let Some(paren) = value
        .as_ref()
        .filter(|c| c.kind() == SyntaxKind::PAREN_EXPR)
        && vlie_salsa::resolve_target_versions(ctx.db, ctx.func.file(ctx.db)).java
            < vlie_common::JavaVersion(14)
        && !node
            .ancestors()
            .skip(1)
            .take_while(|ancestor| {
                !matches!(
                    ancestor.kind(),
                    SyntaxKind::METHOD_DECL
                        | SyntaxKind::CONSTRUCTOR_DECL
                        | SyntaxKind::LAMBDA_EXPR
                        | SyntaxKind::CLASS_BODY
                )
            })
            .any(|ancestor| ancestor.kind() == SyntaxKind::SWITCH_EXPR)
    {
        let argument = paren
            .children()
            .next()
            .map(|child| lower_expr(ctx, &child))
            .unwrap_or_else(|| ctx.absent_expr(paren));
        let call = ctx.alloc_expr_with_ptr(
            Expr::Call {
                receiver: None,
                method_name: SmolStr::new_inline("yield"),
                args: Box::new([argument]),
                arg_names: Box::new([None]),
                type_args: Box::new([]),
                outer: None,
            },
            node,
        );
        if let Some(range) = node_ident_range(node) {
            ctx.source_map.member_names.insert(call, range);
        }
        if let Some(open) = paren
            .children_with_tokens()
            .filter_map(|element| element.into_token())
            .find(|token| token.kind() == SyntaxKind::L_PAREN)
        {
            ctx.source_map
                .invocation_sites
                .insert(call, open.text_range());
        }
        ctx.statement_exprs.push(call);
        return call;
    }

    // yield-outside-switch (J19005) and missing-value (J01064) are caught
    // by syntax analysis.
    let value = value
        .map(|c| lower_expr(ctx, &c))
        .unwrap_or_else(|| ctx.absent_expr(node));
    ctx.alloc_expr_with_ptr(Expr::Yield { value }, node)
}
