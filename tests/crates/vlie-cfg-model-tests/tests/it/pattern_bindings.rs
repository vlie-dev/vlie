// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for pattern binding extraction through the public
//! [`vlie_cfg_model::builder::cfg`] API, covering deep `Pat::Destructure`
//! stack safety and source order, `Pat::Or` first-alternative selection,
//! `Pat::Bind` subpatterns, `Pat::TypeTest`, and non-binding patterns.

use smol_str::SmolStr;
use vlie_cfg_model::builder::cfg;
use vlie_cfg_model::{Cfg, CfgOp, SwitchCoverage};
use vlie_hir_queries::{
    Binding, BindingId, Body, BodyScopes, Expr, ExprId, Literal, LiteralKind, Pat, PatId, Stmt,
    TypeRef,
};
use vlie_item_tree::Name;
use vlie_name_resolution::constant::BodyConstants;

/// Nesting depth used to prove pattern-binding extraction is iterative and
/// does not overflow the native call stack.
const DEEP_PATTERN_DEPTH: usize = 20_000;

/// Allocate a `Pat::Bind` with no subpattern for `binding`.
fn bind_pat<'db>(body: &mut Body<'db>, binding: BindingId<'db>) -> PatId<'db> {
    body.pats.alloc(Pat::Bind {
        binding,
        subpat: None,
    })
}

/// Allocate a plain immutable binding named `name` in `body`.
fn alloc_binding<'db>(body: &mut Body<'db>, name: &str) -> BindingId<'db> {
    body.bindings.alloc(Binding {
        name: SmolStr::new(name),
        is_mutable: false,
        annotations: Box::new([]),
    })
}

/// Wrap `pat` in a single `Stmt::Let` inside `body.body_expr` and lower the
/// body through [`vlie_cfg_model::builder::cfg`].
fn lower_let_pat<'db>(
    body: &mut Body<'db>,
    pat: PatId<'db>,
    initializer: Option<ExprId<'db>>,
) -> Cfg<'db> {
    let stmt = body.stmts.alloc(Stmt::Let {
        pat,
        type_ref: None,
        initializer,
        delegate: None,
        is_mutable: false,
    });
    let block = body.exprs.alloc(Expr::Block {
        stmts: Box::new([stmt]),
        tail: None,
        label: None,
    });
    body.body_expr = Some(block);
    cfg(
        body,
        &BodyScopes::empty(),
        &BodyConstants::default(),
        &SwitchCoverage::default(),
    )
}

/// Lower `body` with `params` set to `[pat]` and no body expression.
fn lower_param_pat<'db>(body: &mut Body<'db>, pat: PatId<'db>) -> Cfg<'db> {
    body.params = Box::new([pat]);
    body.body_expr = None;
    cfg(
        body,
        &BodyScopes::empty(),
        &BodyConstants::default(),
        &SwitchCoverage::default(),
    )
}

/// Collect every [`CfgOp::Declare`] emitted along `cfg.rpo()` in execution order.
fn declared_bindings<'db>(graph: &Cfg<'db>) -> Vec<BindingId<'db>> {
    let mut out = Vec::new();
    for block in graph.rpo() {
        for op in &graph.blocks[block].ops {
            if let CfgOp::Declare(b) = *op {
                out.push(b);
            }
        }
    }
    out
}

#[test]
fn deeply_nested_destructure_pattern_collects_bindings_in_source_order_without_stack_overflow() {
    let mut body = Body::default();
    let innermost = alloc_binding(&mut body, "leaf");
    let mut pat = bind_pat(&mut body, innermost);

    // Place left/right sibling bindings at evenly spaced depths so source order
    // must visit outer-left -> inner-left -> leaf -> inner-right -> outer-right.
    let mut left_from_inner = Vec::new();
    let mut right_from_inner = Vec::new();
    for level in 0..DEEP_PATTERN_DEPTH {
        pat = if level.is_multiple_of(2_000) {
            let left_b = alloc_binding(&mut body, &format!("l_{level}"));
            let right_b = alloc_binding(&mut body, &format!("r_{level}"));
            left_from_inner.push(left_b);
            right_from_inner.push(right_b);
            let left_pat = bind_pat(&mut body, left_b);
            let right_pat = bind_pat(&mut body, right_b);
            body.pats.alloc(Pat::Destructure {
                type_ref: None,
                fields: Box::new([left_pat, pat, right_pat]),
            })
        } else {
            body.pats.alloc(Pat::Destructure {
                type_ref: None,
                fields: Box::new([pat]),
            })
        };
    }

    let mut expected_order: Vec<BindingId<'_>> = left_from_inner.iter().rev().copied().collect();
    expected_order.push(innermost);
    expected_order.extend(right_from_inner.iter().copied());

    let graph = lower_let_pat(&mut body, pat, None);
    assert_eq!(declared_bindings(&graph), expected_order);

    // Parameter collection over the same 20,000-deep pattern is also stack-safe.
    let param_graph = lower_param_pat(&mut body, pat);
    let mut expected_param_indices: Vec<usize> = expected_order
        .iter()
        .map(|&b| param_graph.local_idx(b).expect("binding must be tracked"))
        .collect();
    expected_param_indices.sort_unstable();
    assert_eq!(&*param_graph.params, expected_param_indices.as_slice());
}

#[test]
fn or_pattern_collects_bindings_from_first_alternative_only() {
    let mut body = Body::default();
    let pre = alloc_binding(&mut body, "pre");
    let first_a = alloc_binding(&mut body, "first_a");
    let first_b = alloc_binding(&mut body, "first_b");
    let second_c = alloc_binding(&mut body, "second_c");
    let third_d = alloc_binding(&mut body, "third_d");
    let post = alloc_binding(&mut body, "post");

    let p_pre = bind_pat(&mut body, pre);
    let p_first_a = bind_pat(&mut body, first_a);
    let p_first_b = bind_pat(&mut body, first_b);
    let alt_first = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([p_first_a, p_first_b]),
    });
    let alt_second = bind_pat(&mut body, second_c);
    let alt_third = bind_pat(&mut body, third_d);
    let or_pat = body
        .pats
        .alloc(Pat::Or(Box::new([alt_first, alt_second, alt_third])));
    let p_post = bind_pat(&mut body, post);
    let root = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([p_pre, or_pat, p_post]),
    });

    let graph = lower_let_pat(&mut body, root, None);
    assert_eq!(declared_bindings(&graph), vec![pre, first_a, first_b, post]);

    let param_graph = lower_param_pat(&mut body, or_pat);
    assert_eq!(
        &*param_graph.params,
        &[
            param_graph.local_idx(first_a).expect("first_a tracked"),
            param_graph.local_idx(first_b).expect("first_b tracked"),
        ]
    );

    // An empty Or pattern introduces zero bindings without panicking.
    let mut empty_or_body = Body::default();
    let empty_or = empty_or_body.pats.alloc(Pat::Or(Box::new([])));
    let empty_graph = lower_let_pat(&mut empty_or_body, empty_or, None);
    assert!(declared_bindings(&empty_graph).is_empty());
}

#[test]
fn non_binding_patterns_emit_no_declarations_alone_or_inside_destructure() {
    for kind in ["missing", "wild", "literal"] {
        let mut body = Body::default();
        let pat = match kind {
            "missing" => body.pats.alloc(Pat::Missing),
            "wild" => body.pats.alloc(Pat::Wild),
            _ => {
                let lit = body.exprs.alloc(Expr::Literal(Literal {
                    kind: LiteralKind::Int(42),
                }));
                body.pats.alloc(Pat::Literal(lit))
            }
        };
        let graph = lower_let_pat(&mut body, pat, None);
        assert!(
            declared_bindings(&graph).is_empty(),
            "standalone Pat::{kind} must not declare any binding"
        );
        let param_graph = lower_param_pat(&mut body, pat);
        assert!(
            param_graph.params.is_empty(),
            "standalone Pat::{kind} param must be empty"
        );
    }

    // Interleaved with real bindings inside a Destructure, only real bindings emit.
    let mut body = Body::default();
    let a = alloc_binding(&mut body, "a");
    let b = alloc_binding(&mut body, "b");
    let lit = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Bool(true),
    }));
    let p_missing = body.pats.alloc(Pat::Missing);
    let p_a = bind_pat(&mut body, a);
    let p_wild = body.pats.alloc(Pat::Wild);
    let p_lit = body.pats.alloc(Pat::Literal(lit));
    let p_b = bind_pat(&mut body, b);
    let root = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([p_missing, p_a, p_wild, p_lit, p_b]),
    });

    let graph = lower_let_pat(&mut body, root, None);
    assert_eq!(declared_bindings(&graph), vec![a, b]);
}

#[test]
fn bind_pattern_with_subpattern_declares_outer_before_inner_and_records_writes() {
    let mut body = Body::default();
    let outer = alloc_binding(&mut body, "outer");
    let inner_left = alloc_binding(&mut body, "inner_left");
    let inner_right = alloc_binding(&mut body, "inner_right");
    let deepest = alloc_binding(&mut body, "deepest");

    let p_deepest = bind_pat(&mut body, deepest);
    let p_left = body.pats.alloc(Pat::Bind {
        binding: inner_left,
        subpat: Some(p_deepest),
    });
    let p_right = bind_pat(&mut body, inner_right);
    let sub_destructure = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([p_left, p_right]),
    });
    let root = body.pats.alloc(Pat::Bind {
        binding: outer,
        subpat: Some(sub_destructure),
    });
    let init = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(7),
    }));

    let graph = lower_let_pat(&mut body, root, Some(init));
    let expected = vec![outer, inner_left, deepest, inner_right];
    assert_eq!(declared_bindings(&graph), expected);

    // Every binding in the initialized let gets Declare followed by Write and
    // is recorded in `declared_with_value`.
    let ops = &graph.blocks[graph.entry].ops;
    let mut expected_ops = vec![CfgOp::Expr(init)];
    for &b in &expected {
        expected_ops.push(CfgOp::Declare(b));
        expected_ops.push(CfgOp::Write(b, init));
        assert!(graph.declared_with_value.contains(&b));
    }
    assert_eq!(ops.as_slice(), expected_ops.as_slice());

    let param_graph = lower_param_pat(&mut body, root);
    assert_eq!(param_graph.params.len(), 4);
}

#[test]
fn type_test_pattern_declares_binding_when_present_and_skips_when_absent() {
    let mut body = Body::default();
    let b_pos = alloc_binding(&mut body, "s");
    let b_neg = alloc_binding(&mut body, "not_s");
    let string_ty = TypeRef::named([], Name::new("String"));

    let p_pos = body.pats.alloc(Pat::TypeTest {
        type_ref: string_ty.clone(),
        binding: Some(b_pos),
        negated: false,
    });
    let p_none = body.pats.alloc(Pat::TypeTest {
        type_ref: string_ty.clone(),
        binding: None,
        negated: false,
    });
    let p_neg = body.pats.alloc(Pat::TypeTest {
        type_ref: string_ty.clone(),
        binding: Some(b_neg),
        negated: true,
    });
    let combined = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([p_pos, p_none, p_neg]),
    });

    let graph = lower_let_pat(&mut body, combined, None);
    assert_eq!(declared_bindings(&graph), vec![b_pos, b_neg]);

    // Standalone TypeTest with binding: None declares nothing.
    let mut empty_body = Body::default();
    let lone_none = empty_body.pats.alloc(Pat::TypeTest {
        type_ref: string_ty.clone(),
        binding: None,
        negated: false,
    });
    let empty_graph = lower_let_pat(&mut empty_body, lone_none, None);
    assert!(declared_bindings(&empty_graph).is_empty());

    // Expr::TypeCheck with both a direct binding and a record destructure pattern
    // declares and assigns every binding before emitting the type-check expr.
    let mut tc_body = Body::default();
    let top_b = alloc_binding(&mut tc_body, "p");
    let f0 = alloc_binding(&mut tc_body, "x");
    let f1 = alloc_binding(&mut tc_body, "y");
    let p_f0 = bind_pat(&mut tc_body, f0);
    let p_f1 = bind_pat(&mut tc_body, f1);
    let rec_pat = tc_body.pats.alloc(Pat::Destructure {
        type_ref: Some(TypeRef::named([], Name::new("Point"))),
        fields: Box::new([p_f0, p_f1]),
    });
    let scrutinee = tc_body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Null,
    }));
    let tc_expr = tc_body.exprs.alloc(Expr::TypeCheck {
        expr: scrutinee,
        target_type: string_ty,
        negated: false,
        binding: Some(top_b),
        pattern: Some(rec_pat),
    });
    tc_body.body_expr = Some(tc_expr);

    let tc_graph = cfg(
        &tc_body,
        &BodyScopes::empty(),
        &BodyConstants::default(),
        &SwitchCoverage::default(),
    );
    assert_eq!(declared_bindings(&tc_graph), vec![top_b, f0, f1]);
    for b in [top_b, f0, f1] {
        assert!(tc_graph.declared_with_value.contains(&b));
    }
    assert_eq!(
        tc_graph.blocks[tc_graph.entry].ops.as_slice(),
        &[
            CfgOp::Expr(scrutinee),
            CfgOp::Declare(top_b),
            CfgOp::Write(top_b, tc_expr),
            CfgOp::Declare(f0),
            CfgOp::Write(f0, tc_expr),
            CfgOp::Declare(f1),
            CfgOp::Write(f1, tc_expr),
            CfgOp::Expr(tc_expr),
        ]
    );
}
