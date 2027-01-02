// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Non-recursive HIR traversal primitive.
//!
//! [`HirNode`] names a visitable node in a [`Body`] (an expression or a
//! statement), and [`each_child`] yields a node's direct children in source
//! order. Together they let an analysis walk a body with an explicit worklist
//! instead of call recursion, so traversal depth never tracks expression-nesting
//! depth. See `project/specs/SPC-0640-analysis-framework.md`
//! § Non-recursive HIR traversal.
//!
//! This module is the shared traversal shape referenced by the design: Layer-2
//! HIR analyses walk it read-only, and a Layer-1 model builder can drive the same
//! worklist with its own interleaved tasks.

use rustc_hash::FxHashSet;

use crate::{Body, ClassRefTarget, Expr, ExprId, Pat, PatId, Stmt, StmtId};

/// A visitable node in a [`Body`]: an expression or a statement.
///
/// Patterns and bindings are reached through their owning statement or
/// expression; expressions embedded inside patterns (such as [`Pat::Literal`]
/// conditions in a `when` arm) are yielded as [`HirNode::Expr`] children of
/// the owning expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HirNode<'db> {
    Expr(ExprId<'db>),
    Stmt(StmtId<'db>),
}

impl<'db> HirNode<'db> {
    /// The expression id, if this node is an expression.
    pub fn as_expr(self) -> Option<ExprId<'db>> {
        match self {
            HirNode::Expr(id) => Some(id),
            HirNode::Stmt(_) => None,
        }
    }
}

fn in_body(body: &Body<'_>, node: HirNode<'_>) -> bool {
    match node {
        HirNode::Expr(id) => (id.into_raw().into_u32() as usize) < body.exprs.len(),
        HirNode::Stmt(id) => (id.into_raw().into_u32() as usize) < body.stmts.len(),
    }
}

/// Invoke `f` for each direct child of `node`, in source order.
///
/// Exhaustive over every [`Expr`] and [`Stmt`] variant so the walk visits every
/// reachable expression and statement in the body. A `Block`'s statements are
/// yielded as [`HirNode::Stmt`]s before its tail expression; a `Let`'s
/// initializer and a statement-expression's expression are yielded as
/// [`HirNode::Expr`]s. Edges outside the owning arenas are ignored.
pub fn each_child<'db>(body: &Body<'db>, node: HirNode<'db>, mut f: impl FnMut(HirNode<'db>)) {
    if !in_body(body, node) {
        return;
    }
    let mut visit = |child| {
        if in_body(body, child) {
            f(child);
        }
    };
    match node {
        HirNode::Stmt(stmt_id) => match &body.stmts[stmt_id] {
            Stmt::Let {
                initializer,
                delegate,
                ..
            } => {
                if let Some(init) = initializer {
                    visit(HirNode::Expr(*init));
                }
                if let Some(d) = delegate {
                    visit(HirNode::Expr(*d));
                }
            }
            Stmt::Expr(expr) => visit(HirNode::Expr(*expr)),
        },
        HirNode::Expr(expr_id) => each_expr_child(body, expr_id, visit),
    }
}

/// Invoke `f` for each expression embedded inside `pat` (such as
/// [`Pat::Literal`] arm conditions), in source order without call recursion.
/// Pattern or expression IDs outside their owning arenas are ignored.
pub fn each_pat_expr<'db>(body: &Body<'db>, pat: PatId<'db>, mut f: impl FnMut(ExprId<'db>)) {
    if (pat.into_raw().into_u32() as usize) >= body.pats.len() {
        return;
    }
    let mut visit = |expr| {
        if in_body(body, HirNode::Expr(expr)) {
            f(expr);
        }
    };
    match &body.pats[pat] {
        Pat::Literal(expr) => {
            visit(*expr);
            return;
        }
        Pat::Missing | Pat::Wild | Pat::Bind { subpat: None, .. } | Pat::TypeTest { .. } => return,
        Pat::Bind {
            subpat: Some(_), ..
        }
        | Pat::Destructure { .. }
        | Pat::Or(_) => {}
    }
    let mut stack = vec![pat];
    let mut visited = FxHashSet::default();
    while let Some(id) = stack.pop() {
        if (id.into_raw().into_u32() as usize) >= body.pats.len() || !visited.insert(id) {
            continue;
        }
        match &body.pats[id] {
            Pat::Literal(expr) => visit(*expr),
            Pat::Bind {
                subpat: Some(sub), ..
            } => stack.push(*sub),
            Pat::Destructure { fields, .. } => {
                stack.extend(fields.iter().rev().copied());
            }
            Pat::Or(pats) => {
                stack.extend(pats.iter().rev().copied());
            }
            Pat::Missing | Pat::Wild | Pat::Bind { subpat: None, .. } | Pat::TypeTest { .. } => {}
        }
    }
}

fn each_expr_child<'db>(body: &Body<'db>, expr_id: ExprId<'db>, mut f: impl FnMut(HirNode<'db>)) {
    let mut e = |id: ExprId<'db>| f(HirNode::Expr(id));
    match &body.exprs[expr_id] {
        // Leaves — no child expressions.
        Expr::Missing
        | Expr::Literal(_)
        | Expr::LocalRef(_)
        | Expr::Path(_)
        | Expr::This { .. }
        | Expr::Super { .. }
        | Expr::ClassLiteral(_)
        | Expr::ClassRef(ClassRefTarget::Type(_))
        | Expr::Continue { .. } => {}

        Expr::Call {
            receiver,
            args,
            outer,
            ..
        } => {
            if let Some(o) = outer {
                e(*o);
            }
            if let Some(r) = receiver {
                e(*r);
            }
            for a in args.iter() {
                e(*a);
            }
        }
        Expr::FieldAccess { receiver, .. } => e(*receiver),
        Expr::Index { base, index } => {
            e(*base);
            e(*index);
        }
        Expr::MethodRef { receiver, .. } => {
            if let Some(r) = receiver {
                e(*r);
            }
        }
        Expr::BinaryOp { lhs, rhs, .. } => {
            e(*lhs);
            e(*rhs);
        }
        Expr::UnaryOp { expr, .. } => e(*expr),
        Expr::Assign { target, value } | Expr::CompoundAssign { target, value, .. } => {
            e(*target);
            e(*value);
        }
        Expr::PreIncrement { target }
        | Expr::PreDecrement { target }
        | Expr::PostIncrement { target }
        | Expr::PostDecrement { target } => e(*target),
        Expr::If {
            condition,
            then_branch,
            else_branch,
        } => {
            e(*condition);
            e(*then_branch);
            if let Some(eb) = else_branch {
                e(*eb);
            }
        }
        Expr::Loop { body: b, step, .. } => {
            e(*b);
            if let Some(step) = step {
                e(*step);
            }
        }
        Expr::Assert { condition, message } => {
            e(*condition);
            if let Some(message) = message {
                e(*message);
            }
        }
        Expr::ForEach { source, .. } => e(*source),
        Expr::Break { value, .. } => {
            if let Some(v) = value {
                e(*v);
            }
        }
        Expr::Return { value, .. } => {
            if let Some(v) = value {
                e(*v);
            }
        }
        Expr::Yield { value } => e(*value),
        Expr::Throw(inner) | Expr::NotNullAssert(inner) | Expr::Spread(inner) => e(*inner),
        Expr::Block { stmts, tail, .. } => {
            for s in stmts.iter() {
                f(HirNode::Stmt(*s));
            }
            if let Some(t) = tail {
                f(HirNode::Expr(*t));
            }
        }
        Expr::Match {
            scrutinee, arms, ..
        } => {
            e(*scrutinee);
            for arm in arms.iter() {
                each_pat_expr(body, arm.pat, &mut e);
                if let Some(guard) = arm.guard {
                    e(guard);
                }
                e(arm.body);
            }
        }
        Expr::Cast { expr, .. } => e(*expr),
        Expr::TypeCheck { expr, pattern, .. } => {
            e(*expr);
            if let Some(pat) = pattern {
                each_pat_expr(body, *pat, &mut e);
            }
        }
        Expr::New { outer, args, .. } | Expr::NewAnonymous { outer, args, .. } => {
            if let Some(o) = outer {
                e(*o);
            }
            for a in args.iter() {
                e(*a);
            }
        }
        Expr::ArrayNew {
            dimensions,
            initializer,
            ..
        } => {
            for d in dimensions.iter().chain(initializer.iter()) {
                e(*d);
            }
        }
        Expr::ArrayInit { elements, .. } => {
            for el in elements.iter() {
                e(*el);
            }
        }
        Expr::Lambda {
            body: b, signature, ..
        } => {
            for (_, default) in signature.iter().flat_map(|s| s.param_defaults.iter()) {
                e(*default);
            }
            e(*b);
        }
        // The `when` that holds the condition holds its subject.
        Expr::WhenIn { container, .. } => e(*container),
        // A valid selector holds the receiver, as its own or in the first
        // argument of `x?.(f)()`. A malformed selector may lose that edge.
        Expr::SafeCall { receiver, call } => {
            if body.safe_selector(*receiver, *call).is_none() {
                e(*receiver);
            }
            e(*call);
        }
        Expr::Elvis { expr, fallback } => {
            e(*expr);
            e(*fallback);
        }
        Expr::Try {
            body: b,
            catches,
            finally,
            resource: _,
        } => {
            e(*b);
            for c in catches.iter() {
                e(c.body);
            }
            if let Some(fin) = finally {
                e(*fin);
            }
        }
        Expr::Synchronized { lock, body: b } => {
            e(*lock);
            e(*b);
        }
        Expr::ClassRef(ClassRefTarget::Expr(expr)) => e(*expr),
        Expr::StringConcat(parts) => {
            for p in parts.iter() {
                e(*p);
            }
        }
        Expr::Annotated { expr, annotations } => {
            e(*expr);
            for ann in annotations.iter() {
                for arg in ann.arguments.iter() {
                    e(*arg);
                }
            }
        }
    }
}

/// One step of the non-recursive walk: enter a node, or exit it after all its
/// children have been visited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkStep<'db> {
    Enter(HirNode<'db>),
    Exit(HirNode<'db>),
}

/// Drive a pre/post-order walk of `body` from its root expressions
/// ([`Body::roots`]), in order, with an explicit worklist — no call recursion.
///
/// `on_step` fires once with [`WalkStep::Enter`] before a node's children and
/// once with [`WalkStep::Exit`] after them. `enter` gives pre-order (top-down);
/// `exit` gives post-order (bottom-up), at which point every child has been
/// visited. Invalid IDs and edges to a node already on the active path are
/// ignored. Shared children on separate paths retain their source-order
/// visits. A body with no root (abstract / declaration-only) yields no steps.
pub fn walk_body<'db>(body: &Body<'db>, mut on_step: impl FnMut(WalkStep<'db>)) {
    let mut stack: Vec<_> = body
        .roots()
        .map(|root| WalkStep::Enter(HirNode::Expr(root)))
        .collect();
    stack.reverse();
    let mut children = Vec::new();
    let mut active = FxHashSet::default();
    while let Some(step) = stack.pop() {
        match step {
            WalkStep::Exit(node) => {
                active.remove(&node);
                on_step(WalkStep::Exit(node));
            }
            WalkStep::Enter(node) => {
                if !in_body(body, node) || !active.insert(node) {
                    continue;
                }
                on_step(WalkStep::Enter(node));
                stack.push(WalkStep::Exit(node));
                // Push children in reverse so they are entered in source order,
                // each fully (enter…exit) before the next sibling.
                children.clear();
                each_child(body, node, |child| children.push(child));
                for child in children.drain(..).rev() {
                    stack.push(WalkStep::Enter(child));
                }
            }
        }
    }
}
