// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_hir_model::HirNode::{Expr as E, Stmt as S};
use vlie_hir_model::WalkStep::{Enter, Exit};
use vlie_hir_model::{
    BinaryOp, Body, Expr, HirNode, MatchArm, Pat, Stmt, TypeRef, WalkStep, each_pat_expr, walk_body,
};

fn trace<'db>(body: &Body<'db>) -> Vec<WalkStep<'db>> {
    let mut steps = Vec::new();
    walk_body(body, |step| steps.push(step));
    steps
}

#[test]
fn nested_binary_enters_and_exits_in_source_order() {
    let mut body = Body::default();
    let a = body.exprs.alloc(Expr::Missing);
    let b = body.exprs.alloc(Expr::Missing);
    let c = body.exprs.alloc(Expr::Missing);
    let sum = body.exprs.alloc(Expr::BinaryOp {
        lhs: a,
        rhs: b,
        op: BinaryOp::Add,
    });
    let product = body.exprs.alloc(Expr::BinaryOp {
        lhs: sum,
        rhs: c,
        op: BinaryOp::Mul,
    });
    body.body_expr = Some(product);
    assert_eq!(
        trace(&body),
        [
            Enter(E(product)),
            Enter(E(sum)),
            Enter(E(a)),
            Exit(E(a)),
            Enter(E(b)),
            Exit(E(b)),
            Exit(E(sum)),
            Enter(E(c)),
            Exit(E(c)),
            Exit(E(product)),
        ]
    );
}

#[test]
fn block_lets_and_tail_complete_before_following_siblings() {
    let mut body = Body::default();
    let pat = body.pats.alloc(Pat::Wild);
    let initializer = body.exprs.alloc(Expr::Missing);
    let delegate = body.exprs.alloc(Expr::Missing);
    let tail = body.exprs.alloc(Expr::Missing);
    let first = body.stmts.alloc(Stmt::Let {
        pat,
        type_ref: None,
        initializer: Some(initializer),
        delegate: None,
        is_mutable: false,
    });
    let second = body.stmts.alloc(Stmt::Let {
        pat,
        type_ref: None,
        initializer: None,
        delegate: Some(delegate),
        is_mutable: false,
    });
    let block = body.exprs.alloc(Expr::Block {
        stmts: Box::new([first, second]),
        tail: Some(tail),
        label: None,
    });
    body.body_expr = Some(block);
    assert_eq!(
        trace(&body),
        [
            Enter(E(block)),
            Enter(S(first)),
            Enter(E(initializer)),
            Exit(E(initializer)),
            Exit(S(first)),
            Enter(S(second)),
            Enter(E(delegate)),
            Exit(E(delegate)),
            Exit(S(second)),
            Enter(E(tail)),
            Exit(E(tail)),
            Exit(E(block)),
        ]
    );
}

#[test]
fn call_receiver_and_arguments_are_ordered() {
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let first = body.exprs.alloc(Expr::Missing);
    let second = body.exprs.alloc(Expr::Missing);
    let call = body.exprs.alloc(Expr::Call {
        receiver: Some(receiver),
        method_name: "f".into(),
        args: Box::new([first, second]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: None,
    });
    body.body_expr = Some(call);
    assert_eq!(
        trace(&body),
        [
            Enter(E(call)),
            Enter(E(receiver)),
            Exit(E(receiver)),
            Enter(E(first)),
            Exit(E(first)),
            Enter(E(second)),
            Exit(E(second)),
            Exit(E(call)),
        ]
    );
}

#[test]
fn qualified_creations_enter_outer_before_arguments() {
    let db = vlie_salsa::VlieDatabase::new();
    let mut body = Body::default();
    let outer = body.exprs.alloc(Expr::Missing);
    let a = body.exprs.alloc(Expr::Missing);
    let b = body.exprs.alloc(Expr::Missing);
    let ty = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("Inner"));
    let func = vlie_hir_model::FunctionLoc::script(&db, vlie_core::FileId::new(1));
    let anonymous_type_id = vlie_hir_model::anonymous_class_type_id(&db, func, 0);
    let new = body.exprs.alloc(Expr::New {
        type_ref: ty.clone(),
        args: Box::new([a, b]),
        type_args: Box::new([]),
        outer: Some(outer),
        diamond: false,
    });
    let anon = body.exprs.alloc(Expr::NewAnonymous {
        base_type: ty,
        args: Box::new([a, b]),
        type_args: Box::new([]),
        outer: Some(outer),
        anonymous_type_id,
    });
    for root in [new, anon] {
        body.body_expr = Some(root);
        assert_eq!(
            trace(&body),
            [
                Enter(E(root)),
                Enter(E(outer)),
                Exit(E(outer)),
                Enter(E(a)),
                Exit(E(a)),
                Enter(E(b)),
                Exit(E(b)),
                Exit(E(root)),
            ]
        );
    }
}

#[test]
fn match_pattern_guard_and_arm_are_ordered() {
    let mut body = Body::default();
    let subject = body.exprs.alloc(Expr::Missing);
    let left = body.exprs.alloc(Expr::Missing);
    let right = body.exprs.alloc(Expr::Missing);
    let guard = body.exprs.alloc(Expr::Missing);
    let result = body.exprs.alloc(Expr::Missing);
    let left_pat = body.pats.alloc(Pat::Literal(left));
    let right_pat = body.pats.alloc(Pat::Literal(right));
    let alternatives = body.pats.alloc(Pat::Or(Box::new([left_pat, right_pat])));
    let root = body.exprs.alloc(Expr::Match {
        scrutinee: subject,
        is_expression: true,
        arms: Box::new([MatchArm {
            pat: alternatives,
            guard: Some(guard),
            body: result,
            falls_through: false,
        }]),
    });
    body.body_expr = Some(root);
    assert_eq!(
        trace(&body),
        [
            Enter(E(root)),
            Enter(E(subject)),
            Exit(E(subject)),
            Enter(E(left)),
            Exit(E(left)),
            Enter(E(right)),
            Exit(E(right)),
            Enter(E(guard)),
            Exit(E(guard)),
            Enter(E(result)),
            Exit(E(result)),
            Exit(E(root)),
        ]
    );
}

#[test]
fn default_roots_precede_body_and_unreachable_nodes_are_not_visited() {
    let mut body = Body::default();
    assert!(trace(&body).is_empty());
    let pat = body.pats.alloc(Pat::Wild);
    let first = body.exprs.alloc(Expr::Missing);
    let second = body.exprs.alloc(Expr::Missing);
    let main = body.exprs.alloc(Expr::Missing);
    let _unused = body.exprs.alloc(Expr::Missing);
    body.param_defaults = Box::new([(pat, first), (pat, second)]);
    body.body_expr = Some(main);
    assert_eq!(
        trace(&body),
        [
            Enter(E(first)),
            Exit(E(first)),
            Enter(E(second)),
            Exit(E(second)),
            Enter(E(main)),
            Exit(E(main))
        ]
    );
    assert_eq!(HirNode::Expr(main).as_expr(), Some(main));
    let stmt = body.stmts.alloc(Stmt::Expr(main));
    assert_eq!(HirNode::Stmt(stmt).as_expr(), None);
}

#[test]
fn cyclic_pattern_with_dangling_child_visits_literal_once() {
    let mut body = Body::default();
    let literal = body.exprs.alloc(Expr::Missing);
    let leaf = body.pats.alloc(Pat::Literal(literal));
    let cycle = body.pats.alloc(Pat::Missing);
    let dangling = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(99));
    body.pats[cycle] = Pat::Or(Box::new([cycle, dangling, leaf]));
    let mut seen = Vec::new();
    each_pat_expr(&body, cycle, |expr| seen.push(expr));
    assert_eq!(seen, [literal]);
    each_pat_expr(&body, dangling, |_| {
        panic!("a dangling pattern has no expressions")
    });
}

#[test]
fn safe_call_and_when_subject_are_evaluated_once() {
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let selector = body.exprs.alloc(Expr::FieldAccess {
        receiver,
        name: "p".into(),
    });
    let safe = body.exprs.alloc(Expr::SafeCall {
        receiver,
        call: selector,
    });
    let container = body.exprs.alloc(Expr::Missing);
    let membership = body.exprs.alloc(Expr::WhenIn {
        subject: safe,
        container,
        negated: false,
    });
    let pat = body.pats.alloc(Pat::Literal(membership));
    let result = body.exprs.alloc(Expr::Missing);
    let root = body.exprs.alloc(Expr::Match {
        scrutinee: safe,
        is_expression: true,
        arms: Box::new([MatchArm {
            pat,
            guard: None,
            body: result,
            falls_through: false,
        }]),
    });
    body.body_expr = Some(root);
    assert_eq!(
        trace(&body),
        [
            Enter(E(root)),
            Enter(E(safe)),
            Enter(E(selector)),
            Enter(E(receiver)),
            Exit(E(receiver)),
            Exit(E(selector)),
            Exit(E(safe)),
            Enter(E(membership)),
            Enter(E(container)),
            Exit(E(container)),
            Exit(E(membership)),
            Enter(E(result)),
            Exit(E(result)),
            Exit(E(root)),
        ]
    );
}

#[test]
fn direct_child_order_covers_unary_binary_and_control_operands() {
    use vlie_hir_model::{ClassRefTarget, ForEachOp, UnaryOp, each_child};
    let mut body = Body::default();
    let a = body.exprs.alloc(Expr::Missing);
    let b = body.exprs.alloc(Expr::Missing);
    let c = body.exprs.alloc(Expr::Missing);
    let ty = TypeRef::named(Vec::new(), vlie_item_tree::Name::new("T"));
    let cases: Vec<(_, Vec<_>)> = vec![
        (Expr::ClassRef(ClassRefTarget::Expr(a)), vec![a]),
        (Expr::ClassRef(ClassRefTarget::Type(ty.clone())), vec![]),
        (Expr::ClassLiteral(ty.clone()), vec![]),
        (Expr::This { qualifier: None }, vec![]),
        (
            Expr::Super {
                qualifier: None,
                supertype: None,
            },
            vec![],
        ),
        (
            Expr::Path(vlie_hir_model::Path {
                segments: Box::new(["p".into()]),
            }),
            vec![],
        ),
        (Expr::Continue { label: None }, vec![]),
        (
            Expr::FieldAccess {
                receiver: a,
                name: "x".into(),
            },
            vec![a],
        ),
        (Expr::Index { base: a, index: b }, vec![a, b]),
        (
            Expr::MethodRef {
                receiver: Some(a),
                type_ref: None,
                method_name: "f".into(),
                type_args: Box::new([]),
            },
            vec![a],
        ),
        (
            Expr::MethodRef {
                receiver: None,
                type_ref: Some(ty.clone()),
                method_name: "f".into(),
                type_args: Box::new([]),
            },
            vec![],
        ),
        (
            Expr::UnaryOp {
                expr: a,
                op: UnaryOp::Neg,
            },
            vec![a],
        ),
        (
            Expr::Assign {
                target: a,
                value: b,
            },
            vec![a, b],
        ),
        (
            Expr::CompoundAssign {
                target: a,
                value: b,
                op: BinaryOp::Add,
            },
            vec![a, b],
        ),
        (Expr::PreIncrement { target: a }, vec![a]),
        (Expr::PreDecrement { target: a }, vec![a]),
        (Expr::PostIncrement { target: a }, vec![a]),
        (Expr::PostDecrement { target: a }, vec![a]),
        (
            Expr::If {
                condition: a,
                then_branch: b,
                else_branch: Some(c),
            },
            vec![a, b, c],
        ),
        (
            Expr::If {
                condition: a,
                then_branch: b,
                else_branch: None,
            },
            vec![a, b],
        ),
        (
            Expr::Loop {
                body: a,
                step: Some(b),
                label: None,
            },
            vec![a, b],
        ),
        (
            Expr::Loop {
                body: a,
                step: None,
                label: None,
            },
            vec![a],
        ),
        (
            Expr::Assert {
                condition: a,
                message: Some(b),
            },
            vec![a, b],
        ),
        (
            Expr::Assert {
                condition: a,
                message: None,
            },
            vec![a],
        ),
        (
            Expr::ForEach {
                source: a,
                op: ForEachOp::Start,
            },
            vec![a],
        ),
        (
            Expr::Break {
                value: Some(a),
                label: None,
            },
            vec![a],
        ),
        (
            Expr::Break {
                value: None,
                label: None,
            },
            vec![],
        ),
        (
            Expr::Return {
                value: Some(a),
                target: None,
            },
            vec![a],
        ),
        (
            Expr::Return {
                value: None,
                target: None,
            },
            vec![],
        ),
        (Expr::Yield { value: a }, vec![a]),
        (Expr::Throw(a), vec![a]),
        (Expr::NotNullAssert(a), vec![a]),
        (Expr::Spread(a), vec![a]),
        (
            Expr::Cast {
                expr: a,
                target_type: ty.clone(),
                safe: true,
            },
            vec![a],
        ),
        (
            Expr::ArrayNew {
                element_type: ty,
                dimensions: Box::new([a, b]),
                initializer: Some(c),
            },
            vec![a, b, c],
        ),
        (
            Expr::ArrayInit {
                element_type: None,
                elements: Box::new([a, b, c]),
            },
            vec![a, b, c],
        ),
        (
            Expr::Elvis {
                expr: a,
                fallback: b,
            },
            vec![a, b],
        ),
        (Expr::Synchronized { lock: a, body: b }, vec![a, b]),
        (Expr::StringConcat(Box::new([a, b, c])), vec![a, b, c]),
    ];
    for (expr, expected) in cases {
        let root = body.exprs.alloc(expr);
        let mut actual = Vec::new();
        each_child(&body, E(root), |node| actual.push(node));
        assert_eq!(
            actual,
            expected.into_iter().map(E).collect::<Vec<_>>(),
            "expression {root:?}"
        );
    }
}

#[test]
fn lambda_defaults_and_annotation_arguments_follow_their_owner() {
    use vlie_hir_model::{AnnotationRef, FunctionSignature};
    let mut body = Body::default();
    let param = body.pats.alloc(Pat::Wild);
    let default = body.exprs.alloc(Expr::Missing);
    let result = body.exprs.alloc(Expr::Missing);
    let arg = body.exprs.alloc(Expr::Missing);
    let lambda = body.exprs.alloc(Expr::Lambda {
        params: Box::new([param]),
        param_types: Box::new([None]),
        return_type: None,
        label: None,
        body: result,
        signature: Some(Box::new(FunctionSignature {
            receiver_type: None,
            context_params: Box::new([]),
            type_params: Box::new([]),
            param_defaults: Box::new([(param, default)]),
            vararg: None,
        })),
    });
    let root = body.exprs.alloc(Expr::Annotated {
        expr: lambda,
        annotations: Box::new([AnnotationRef {
            name: "A".into(),
            qualifier: None,
            arguments: Box::new([arg]),
        }]),
    });
    body.body_expr = Some(root);
    assert_eq!(
        trace(&body),
        [
            Enter(E(root)),
            Enter(E(lambda)),
            Enter(E(default)),
            Exit(E(default)),
            Enter(E(result)),
            Exit(E(result)),
            Exit(E(lambda)),
            Enter(E(arg)),
            Exit(E(arg)),
            Exit(E(root))
        ]
    );
}

#[test]
fn walk_skips_active_cycles_but_preserves_shared_child_occurrences() {
    let mut body = Body::default();
    let shared = body.exprs.alloc(Expr::Missing);
    let root = body.exprs.alloc(Expr::Missing);
    let cycle = body.exprs.alloc(Expr::NotNullAssert(root));
    body.exprs[root] = Expr::ArrayInit {
        element_type: None,
        elements: Box::new([shared, cycle, shared]),
    };
    body.body_expr = Some(root);
    let expected = [
        Enter(E(root)),
        Enter(E(shared)),
        Exit(E(shared)),
        Enter(E(cycle)),
        Exit(E(cycle)),
        Enter(E(shared)),
        Exit(E(shared)),
        Exit(E(root)),
    ];
    let mut actual = Vec::new();
    walk_body(&body, |step| {
        assert!(actual.len() < expected.len(), "walk followed a cycle");
        actual.push(step);
    });
    assert_eq!(actual, expected);
}

#[test]
fn walk_ignores_dangling_expression_and_statement_edges() {
    let mut body = Body::default();
    let missing = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(99));
    let valid = body.exprs.alloc(Expr::Missing);
    let stmt = body.stmts.alloc(Stmt::Expr(valid));
    let dangling_stmt = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(99));
    let root = body.exprs.alloc(Expr::Block {
        stmts: Box::new([dangling_stmt, stmt]),
        tail: Some(missing),
        label: None,
    });
    body.body_expr = Some(root);
    assert_eq!(
        trace(&body),
        [
            Enter(E(root)),
            Enter(S(stmt)),
            Enter(E(valid)),
            Exit(E(valid)),
            Exit(S(stmt)),
            Exit(E(root))
        ]
    );
    let mut children = Vec::new();
    vlie_hir_model::each_child(&body, E(root), |node| children.push(node));
    assert_eq!(children, [S(stmt)]);
    for node in [E(missing), S(dangling_stmt)] {
        vlie_hir_model::each_child(&body, node, |_| panic!("a dangling owner has no children"));
    }
    body.body_expr = Some(missing);
    assert!(trace(&body).is_empty());
}

#[test]
fn pattern_expression_projection_omits_foreign_literal_ids() {
    let mut body = Body::default();
    let first_expr = body.exprs.alloc(Expr::Missing);
    let last_expr = body.exprs.alloc(Expr::Missing);
    let foreign = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let missing = body.pats.alloc(Pat::Literal(foreign));
    let first = body.pats.alloc(Pat::Literal(first_expr));
    let last = body.pats.alloc(Pat::Literal(last_expr));
    let combined = body.pats.alloc(Pat::Or(Box::new([first, missing, last])));
    each_pat_expr(&body, missing, |_| panic!("foreign expression"));
    let mut operands = Vec::new();
    each_pat_expr(&body, combined, |expr| operands.push(expr));
    assert_eq!(operands, [first_expr, last_expr]);
}

#[test]
fn dangling_safe_selector_does_not_hide_the_receiver_from_walk() {
    let mut body = Body::default();
    let receiver = body.exprs.alloc(Expr::Missing);
    let missing = la_arena::Idx::from_raw(la_arena::RawIdx::from_u32(u32::MAX));
    let safe = body.exprs.alloc(Expr::SafeCall {
        receiver,
        call: missing,
    });
    body.body_expr = Some(safe);
    assert_eq!(
        trace(&body),
        [
            Enter(E(safe)),
            Enter(E(receiver)),
            Exit(E(receiver)),
            Exit(E(safe))
        ]
    );
}
