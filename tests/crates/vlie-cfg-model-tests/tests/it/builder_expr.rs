// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for expression, statement, safe-call, assignment, pattern, and
//! typed-exit lowering in `vlie-cfg-model`'s builder.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_cfg_model::builder::{KotlinInputs, cfg, cfg_with_flow};
use vlie_cfg_model::{BasicBlockId, Cfg, CfgOp, SwitchCoverage, Terminator, unreachable_blocks};
use vlie_hir_queries::flow::FlowSkeleton;
use vlie_hir_queries::{
    BinaryOp, Binding, BindingId, Body, BodyScopes, BodyWithSourceMap, ClassRefTarget, Expr,
    ExprId, ExprTypeMap, ForEachOp, InferenceExtras, InferenceResult, Literal, LiteralKind,
    MatchArm, Pat, SparseMap, SparseSet, TypeRef, TypedFlow, UnaryOp,
};
use vlie_name_resolution::constant::BodyConstants;

use crate::support::{
    binding_named, java_cfg, kotlin_cfg_default, kotlin_cfg_with, with_java, with_kotlin_skeleton,
};

fn build_raw_cfg<'db>(body: &Body<'db>, kotlin: bool) -> Cfg<'db> {
    let scopes = BodyScopes::empty();
    let skeleton = FlowSkeleton::of_raw_body(body, kotlin);
    let infer = InferenceResult::empty();
    cfg_with_flow(
        body,
        &scopes,
        &BodyConstants::default(),
        &SwitchCoverage::default(),
        TypedFlow::new(&skeleton, &infer),
    )
}

fn alloc_local<'db>(body: &mut Body<'db>, name: &str) -> BindingId<'db> {
    body.bindings.alloc(Binding {
        name: SmolStr::new(name),
        is_mutable: true,
        annotations: Box::new([]),
    })
}

fn alloc_ref<'db>(body: &mut Body<'db>, name: &str) -> (BindingId<'db>, ExprId<'db>) {
    let b = alloc_local(body, name);
    let e = body.exprs.alloc(Expr::LocalRef(b));
    (b, e)
}

fn find_expr<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    pred: impl Fn(&Expr<'db>) -> bool,
    label: &str,
) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, e)| pred(e).then_some(id))
        .unwrap_or_else(|| panic!("expression `{label}` not found"))
}

fn find_call<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> ExprId<'db> {
    find_expr(
        bwsm,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == name),
        name,
    )
}

fn op_pos<'db>(ops: &[CfgOp<'db>], pred: impl Fn(&CfgOp<'db>) -> bool, label: &str) -> usize {
    ops.iter()
        .position(pred)
        .unwrap_or_else(|| panic!("expected op `{label}` in {ops:?}"))
}

fn read_pos<'db>(ops: &[CfgOp<'db>], binding: BindingId<'db>, label: &str) -> usize {
    op_pos(
        ops,
        |op| matches!(op, CfgOp::Read(b, _) if *b == binding),
        label,
    )
}

fn infer_with_dead_exits<'db>(dead: Vec<ExprId<'db>>) -> InferenceResult<'db> {
    let extras = InferenceExtras {
        dead_normal_exits: SparseSet::from_keys(dead),
        ..InferenceExtras::default()
    };
    InferenceResult::new(
        ExprTypeMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        SparseMap::empty(),
        Vec::new(),
        extras,
    )
}

fn all_ops_in_rpo<'db>(g: &Cfg<'db>) -> Vec<CfgOp<'db>> {
    g.rpo()
        .into_iter()
        .flat_map(|b| g.blocks[b].ops.iter().copied())
        .collect()
}

fn block_of<'db>(g: &Cfg<'db>, expr: ExprId<'db>) -> BasicBlockId<'db> {
    g.expr_block_map[&expr]
}

fn read_count<'db>(g: &Cfg<'db>, binding: BindingId<'db>) -> usize {
    all_ops_in_rpo(g)
        .iter()
        .filter(|op| matches!(op, CfgOp::Read(b, _) if *b == binding))
        .count()
}

fn assert_strictly_increasing(positions: &[usize], context: &str) {
    for pair in positions.windows(2) {
        assert!(
            pair[0] < pair[1],
            "{context}: expected increasing order, got {positions:?}"
        );
    }
}

#[test]
fn leaf_expressions_emit_expr_op_and_record_block() {
    type LeafBuilder = fn() -> Expr<'static>;
    let cases: &[(&str, LeafBuilder)] = &[
        ("Missing", || Expr::Missing),
        ("Literal", || {
            Expr::Literal(Literal {
                kind: LiteralKind::Int(42),
            })
        }),
        ("This", || Expr::This { qualifier: None }),
        ("Super", || Expr::Super {
            qualifier: None,
            supertype: None,
        }),
        ("ClassLiteral", || Expr::ClassLiteral(TypeRef::Error)),
        ("ClassRef(Type)", || {
            Expr::ClassRef(ClassRefTarget::Type(TypeRef::Error))
        }),
        ("MethodRef(None)", || Expr::MethodRef {
            receiver: None,
            type_ref: Some(TypeRef::Error),
            method_name: SmolStr::new_inline("toString"),
            type_args: Box::new([]),
        }),
    ];
    for &(label, make_expr) in cases {
        let mut body = Body::default();
        let leaf = body.exprs.alloc(make_expr());
        body.body_expr = Some(leaf);
        let g = build_raw_cfg(&body, false);
        assert_eq!(
            g.blocks[block_of(&g, leaf)].ops.as_slice(),
            &[CfgOp::Expr(leaf)],
            "{label}"
        );
    }
}

#[test]
fn single_operand_wrappers_evaluate_operand_before_wrapper_expr() {
    type UnaryBuilder = fn(ExprId<'static>, ExprId<'static>) -> Expr<'static>;
    let cases: &[(&str, UnaryBuilder)] = &[
        ("MethodRef(Some)", |inner, _| Expr::MethodRef {
            receiver: Some(inner),
            type_ref: None,
            method_name: SmolStr::new_inline("toString"),
            type_args: Box::new([]),
        }),
        ("ClassRef(Expr)", |inner, _| {
            Expr::ClassRef(ClassRefTarget::Expr(inner))
        }),
        ("FieldAccess", |inner, _| Expr::FieldAccess {
            receiver: inner,
            name: SmolStr::new_inline("f"),
        }),
        ("Cast", |inner, _| Expr::Cast {
            expr: inner,
            target_type: TypeRef::Error,
            safe: false,
        }),
        ("NotNullAssert", |inner, _| Expr::NotNullAssert(inner)),
        ("Spread", |inner, _| Expr::Spread(inner)),
        ("Annotated", |inner, _| Expr::Annotated {
            expr: inner,
            annotations: Box::new([]),
        }),
        ("UnaryOp", |inner, _| Expr::UnaryOp {
            expr: inner,
            op: UnaryOp::Neg,
        }),
        ("WhenIn", |inner, subject| Expr::WhenIn {
            subject,
            container: inner,
            negated: false,
        }),
        ("ForEach", |inner, _| Expr::ForEach {
            source: inner,
            op: ForEachOp::Start,
        }),
    ];
    for &(label, make_wrapper) in cases {
        let mut body = Body::default();
        let (x, inner) = alloc_ref(&mut body, "x");
        let (_, subject) = alloc_ref(&mut body, "subj");
        let wrapper = body.exprs.alloc(make_wrapper(inner, subject));
        body.body_expr = Some(wrapper);
        let g = build_raw_cfg(&body, false);
        assert_eq!(
            g.blocks[block_of(&g, wrapper)].ops.as_slice(),
            &[CfgOp::Read(x, inner), CfgOp::Expr(wrapper)],
            "{label}: operand must evaluate before wrapper CfgOp::Expr"
        );
    }
}

#[test]
fn call_evaluates_outer_receiver_value_callee_read_args_then_call() {
    let mut body = Body::default();
    let (b_o, outer) = alloc_ref(&mut body, "o");
    let (b_r, recv) = alloc_ref(&mut body, "r");
    let (b_a1, arg1) = alloc_ref(&mut body, "a1");
    let (b_a2, arg2) = alloc_ref(&mut body, "a2");
    let call = body.exprs.alloc(Expr::Call {
        receiver: Some(recv),
        method_name: SmolStr::new_inline("m"),
        args: Box::new([arg1, arg2]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: Some(outer),
    });
    body.body_expr = Some(call);
    let g = build_raw_cfg(&body, false);
    assert_eq!(
        g.blocks[block_of(&g, call)].ops.as_slice(),
        &[
            CfgOp::Read(b_o, outer),
            CfgOp::Read(b_r, recv),
            CfgOp::Read(b_a1, arg1),
            CfgOp::Read(b_a2, arg2),
            CfgOp::Expr(call),
        ]
    );

    let src = "fun f(r: Any, fnVal: Any, a: Int, b: Int) { r.fnVal(a, b) }";
    with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
        let (r, fn_val, a, b) = (
            binding_named(bwsm, "r"),
            binding_named(bwsm, "fnVal"),
            binding_named(bwsm, "a"),
            binding_named(bwsm, "b"),
        );
        let call_id = find_call(bwsm, "fnVal");
        let mut value_callees = FxHashMap::default();
        value_callees.insert(call_id, fn_val);
        let inputs = KotlinInputs { value_callees };
        let g = kotlin_cfg_with(
            bwsm,
            skeleton,
            &InferenceResult::empty(),
            &inputs,
            &|_, _| true,
        );

        let ops = &g.blocks[block_of(&g, call_id)].ops;
        assert_strictly_increasing(
            &[
                read_pos(ops, r, "r"),
                op_pos(
                    ops,
                    |op| *op == CfgOp::Read(fn_val, call_id),
                    "value_callee",
                ),
                read_pos(ops, a, "a"),
                read_pos(ops, b, "b"),
                op_pos(ops, |op| *op == CfgOp::Expr(call_id), "Expr(call)"),
            ],
            "kotlin call with value_callee",
        );
    });
}

#[test]
fn safe_call_selectors_reuse_receiver_and_preserve_selector_order() {
    with_kotlin_skeleton("fun f(a: Any?) { a?.p }", "f", |bwsm, skeleton| {
        let g = kotlin_cfg_default(bwsm, skeleton);
        let a = binding_named(bwsm, "a");
        let safe_id = find_expr(bwsm, |e| matches!(e, Expr::SafeCall { .. }), "SafeCall");
        let Expr::SafeCall { call: selector, .. } = bwsm.body.exprs[safe_id] else {
            panic!("expected SafeCall");
        };
        assert_eq!(
            read_count(&g, a),
            1,
            "safe-call property evaluates receiver once"
        );
        assert_eq!(
            g.blocks[block_of(&g, selector)].ops.as_slice(),
            &[CfgOp::Expr(selector)]
        );
    });

    let method_src = "fun f(a: Any?, m: Any, b: Int, c: Int) { a?.m(b, c) }";
    with_kotlin_skeleton(method_src, "f", |bwsm, skeleton| {
        let (a, m) = (binding_named(bwsm, "a"), binding_named(bwsm, "m"));
        let (b, c) = (binding_named(bwsm, "b"), binding_named(bwsm, "c"));
        let safe_id = find_expr(bwsm, |e| matches!(e, Expr::SafeCall { .. }), "SafeCall");
        let Expr::SafeCall { call: selector, .. } = bwsm.body.exprs[safe_id] else {
            panic!("expected SafeCall");
        };
        let mut value_callees = FxHashMap::default();
        value_callees.insert(selector, m);
        let inputs = KotlinInputs { value_callees };
        let g = kotlin_cfg_with(
            bwsm,
            skeleton,
            &InferenceResult::empty(),
            &inputs,
            &|_, _| true,
        );
        assert_eq!(
            read_count(&g, a),
            1,
            "safe-call method evaluates receiver once"
        );
        let ops = &g.blocks[block_of(&g, selector)].ops;
        assert_strictly_increasing(
            &[
                op_pos(
                    ops,
                    |op| *op == CfgOp::Read(m, selector),
                    "Read(m, selector)",
                ),
                read_pos(ops, b, "b"),
                read_pos(ops, c, "c"),
                op_pos(ops, |op| *op == CfgOp::Expr(selector), "Expr(selector)"),
            ],
            "SafeSelector::Method",
        );
    });

    let mut body = Body::default();
    let (b_a, recv) = alloc_ref(&mut body, "a");
    let passed = body.exprs.alloc(Expr::NotNullAssert(recv));
    let ((b_fn, fn_expr), (b_arg, arg_expr)) =
        (alloc_ref(&mut body, "fn"), alloc_ref(&mut body, "arg"));
    let invoke = body.exprs.alloc(Expr::Call {
        receiver: Some(fn_expr),
        method_name: SmolStr::new_inline("invoke"),
        args: Box::new([passed, arg_expr]),
        arg_names: Box::new([]),
        type_args: Box::new([]),
        outer: None,
    });
    body.body_expr = Some(body.exprs.alloc(Expr::SafeCall {
        receiver: recv,
        call: invoke,
    }));
    let g = build_raw_cfg(&body, true);
    assert_eq!(
        read_count(&g, b_a),
        1,
        "SafeSelector::Invoke must not re-evaluate receiver"
    );
    assert_eq!(
        g.blocks[block_of(&g, invoke)].ops.as_slice(),
        &[
            CfgOp::Read(b_fn, fn_expr),
            CfgOp::Expr(passed),
            CfgOp::Read(b_arg, arg_expr),
            CfgOp::Expr(invoke),
        ]
    );
}

#[test]
fn composite_expressions_preserve_left_to_right_operand_order() {
    let java_src = "\
class Outer {
    class Inner { Inner(int a, int b) {} }
    void f(Outer o, int a, int b, int[] arr) {
        o.new Inner(a, b); o.new Inner(a, b) {};
        int x = arr[a]; int[] ys = new int[] { a, b }; int z = a + b;
    }
}";
    with_java(java_src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (o, a, b, arr) = (
            binding_named(bwsm, "o"),
            binding_named(bwsm, "a"),
            binding_named(bwsm, "b"),
            binding_named(bwsm, "arr"),
        );
        let new_id = find_expr(bwsm, |e| matches!(e, Expr::New { .. }), "New");
        let anon_id = find_expr(bwsm, |e| matches!(e, Expr::NewAnonymous { .. }), "NewAnon");
        let idx_id = find_expr(bwsm, |e| matches!(e, Expr::Index { .. }), "Index");
        let init_id = find_expr(bwsm, |e| matches!(e, Expr::ArrayInit { .. }), "ArrayInit");
        let add_id = find_expr(
            bwsm,
            |e| {
                matches!(
                    e,
                    Expr::BinaryOp {
                        op: BinaryOp::Add,
                        ..
                    }
                )
            },
            "Add",
        );

        let ops = &g.blocks[block_of(&g, new_id)].ops;
        let p_new = op_pos(ops, |op| *op == CfgOp::Expr(new_id), "New");
        let p_anon = op_pos(ops, |op| *op == CfgOp::Expr(anon_id), "NewAnonymous");
        let p_idx = op_pos(ops, |op| *op == CfgOp::Expr(idx_id), "Index");
        let p_init = op_pos(ops, |op| *op == CfgOp::Expr(init_id), "ArrayInit");
        let p_add = op_pos(ops, |op| *op == CfgOp::Expr(add_id), "Add");

        let (s1, s2) = (&ops[..=p_new], &ops[p_new + 1..=p_anon]);
        assert_strictly_increasing(
            &[
                read_pos(s1, o, "o"),
                read_pos(s1, a, "a"),
                read_pos(s1, b, "b"),
            ],
            "New",
        );
        assert_strictly_increasing(
            &[
                read_pos(s2, o, "o"),
                read_pos(s2, a, "a"),
                read_pos(s2, b, "b"),
            ],
            "NewAnonymous",
        );
        let s3 = &ops[p_anon + 1..=p_idx];
        assert!(read_pos(s3, arr, "arr") < read_pos(s3, a, "a"));
        let s4 = &ops[p_idx + 1..=p_init];
        assert!(read_pos(s4, a, "a") < read_pos(s4, b, "b"));
        let s5 = &ops[p_init + 1..=p_add];
        assert!(read_pos(s5, a, "a") < read_pos(s5, b, "b"));
    });

    with_kotlin_skeleton(
        "fun f(a: Int, b: Int): String = \"$a-$b\"",
        "f",
        |bwsm, sk| {
            let g = kotlin_cfg_default(bwsm, sk);
            let (a, b) = (binding_named(bwsm, "a"), binding_named(bwsm, "b"));
            let concat = find_expr(bwsm, |e| matches!(e, Expr::StringConcat(_)), "StringConcat");
            let ops = &g.blocks[block_of(&g, concat)].ops;
            let p_c = op_pos(ops, |op| *op == CfgOp::Expr(concat), "StringConcat");
            assert_strictly_increasing(
                &[read_pos(ops, a, "a"), read_pos(ops, b, "b"), p_c],
                "concat",
            );
        },
    );

    // Synthetic ArrayNew with dimensions before initializer.
    let mut body = Body::default();
    let ((d1, d1_e), (d2, d2_e)) = (alloc_ref(&mut body, "d1"), alloc_ref(&mut body, "d2"));
    let (elem, elem_e) = alloc_ref(&mut body, "elem");
    let init_e = body.exprs.alloc(Expr::ArrayInit {
        element_type: None,
        elements: Box::new([elem_e]),
    });
    let arr_new = body.exprs.alloc(Expr::ArrayNew {
        element_type: TypeRef::Error,
        dimensions: Box::new([d1_e, d2_e]),
        initializer: Some(init_e),
    });
    body.body_expr = Some(arr_new);
    let g = build_raw_cfg(&body, false);
    assert_eq!(
        g.blocks[block_of(&g, arr_new)].ops.as_slice(),
        &[
            CfgOp::Read(d1, d1_e),
            CfgOp::Read(d2, d2_e),
            CfgOp::Read(elem, elem_e),
            CfgOp::Expr(init_e),
            CfgOp::Expr(arr_new),
        ]
    );
}

#[test]
fn plain_assign_distinguishes_local_rebind_non_rebind_and_nonlocal_store() {
    with_java("class C { void f(int y) { int x; x = y; } }", "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (x, y) = (binding_named(bwsm, "x"), binding_named(bwsm, "y"));
        let assign = find_expr(bwsm, |e| matches!(e, Expr::Assign { .. }), "Assign");
        let ops = &g.blocks[block_of(&g, assign)].ops;
        assert!(
            !ops.iter()
                .any(|op| matches!(op, CfgOp::Read(id, _) if *id == x))
        );
        assert!(read_pos(ops, y, "y") < op_pos(ops, |op| *op == CfgOp::Write(x, assign), "Write"));
    });

    with_kotlin_skeleton("fun f(y: Int) { var x = 0; x = y }", "f", |bwsm, sk| {
        let (x, y) = (binding_named(bwsm, "x"), binding_named(bwsm, "y"));
        let assign = find_expr(bwsm, |e| matches!(e, Expr::Assign { .. }), "Assign");
        let g = kotlin_cfg_with(
            bwsm,
            sk,
            &InferenceResult::empty(),
            &KotlinInputs::default(),
            &|_, _| false,
        );
        let ops = &g.blocks[block_of(&g, assign)].ops;
        assert!(
            !ops.contains(&CfgOp::Write(x, assign)),
            "must omit Write: {ops:?}"
        );
        assert!(read_pos(ops, x, "x") < read_pos(ops, y, "y"));
    });

    let nonlocal = "class C { int f; void m(C o, int[] a, int i, int v) { o.f = v; a[i] = v; } }";
    with_java(nonlocal, "m", |bwsm| {
        let g = java_cfg(bwsm);
        let (o, a, i, v) = (
            binding_named(bwsm, "o"),
            binding_named(bwsm, "a"),
            binding_named(bwsm, "i"),
            binding_named(bwsm, "v"),
        );
        let assigns: Vec<_> = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::Assign { .. }).then_some(id))
            .collect();
        assert_eq!(assigns.len(), 2);
        let ops = &g.blocks[block_of(&g, assigns[0])].ops;
        assert!(!ops.iter().any(|op| matches!(op, CfgOp::Write(..))));
        let s0 = op_pos(ops, |op| *op == CfgOp::Store(assigns[0]), "Store(field)");
        assert!(read_pos(&ops[..s0], o, "o") < read_pos(&ops[..s0], v, "v"));
        let s1 = op_pos(ops, |op| *op == CfgOp::Store(assigns[1]), "Store(array)");
        let tail = &ops[s0 + 1..=s1];
        assert_strictly_increasing(
            &[
                read_pos(tail, a, "a"),
                read_pos(tail, i, "i"),
                read_pos(tail, v, "v"),
            ],
            "array Store",
        );
    });
}

#[test]
fn compound_assign_distinguishes_local_rebind_non_rebind_and_nonlocal_store() {
    with_kotlin_skeleton("fun f(y: Int) { var x = 1; x += y }", "f", |bwsm, sk| {
        let (x, y) = (binding_named(bwsm, "x"), binding_named(bwsm, "y"));
        let comp = find_expr(
            bwsm,
            |e| matches!(e, Expr::CompoundAssign { .. }),
            "Compound",
        );
        let infer = InferenceResult::empty();

        let g_r = kotlin_cfg_with(bwsm, sk, &infer, &KotlinInputs::default(), &|_, _| true);
        let ops_r = &g_r.blocks[block_of(&g_r, comp)].ops;
        let pw = op_pos(ops_r, |op| *op == CfgOp::Write(x, comp), "Write(x)");
        assert_strictly_increasing(
            &[read_pos(ops_r, x, "x"), read_pos(ops_r, y, "y"), pw],
            "ca",
        );

        let g_nr = kotlin_cfg_with(bwsm, sk, &infer, &KotlinInputs::default(), &|_, _| false);
        let ops_nr = &g_nr.blocks[block_of(&g_nr, comp)].ops;
        assert!(!ops_nr.contains(&CfgOp::Write(x, comp)));
        assert!(!ops_nr.iter().any(|op| matches!(op, CfgOp::Store(_))));
    });

    with_java(
        "class C { int f; void m(C obj, int y) { obj.f += y; } }",
        "m",
        |bwsm| {
            let g = java_cfg(bwsm);
            let (obj, y) = (binding_named(bwsm, "obj"), binding_named(bwsm, "y"));
            let comp = find_expr(
                bwsm,
                |e| matches!(e, Expr::CompoundAssign { .. }),
                "Compound",
            );
            let ops = &g.blocks[block_of(&g, comp)].ops;
            let ps = op_pos(ops, |op| *op == CfgOp::Store(comp), "Store");
            assert_strictly_increasing(
                &[read_pos(ops, obj, "obj"), read_pos(ops, y, "y"), ps],
                "ca",
            );
        },
    );
}

#[test]
fn increment_and_decrement_emit_read_write_for_locals_and_store_for_nonlocals() {
    for (label, local_stmt, nonlocal_stmt) in [
        ("pre_inc", "++x;", "++obj.f;"),
        ("pre_dec", "--x;", "--obj.f;"),
        ("post_inc", "x++;", "obj.f++;"),
        ("post_dec", "x--;", "obj.f--;"),
    ] {
        let src =
            format!("class C {{ int f; void m(int x, C obj) {{ {local_stmt} {nonlocal_stmt} }} }}");
        with_java(&src, "m", |bwsm| {
            let g = java_cfg(bwsm);
            let (x, obj) = (binding_named(bwsm, "x"), binding_named(bwsm, "obj"));
            let updates: Vec<_> = bwsm
                .body
                .exprs
                .iter()
                .filter_map(|(id, e)| {
                    matches!(
                        e,
                        Expr::PreIncrement { .. }
                            | Expr::PreDecrement { .. }
                            | Expr::PostIncrement { .. }
                            | Expr::PostDecrement { .. }
                    )
                    .then_some(id)
                })
                .collect();
            assert_eq!(updates.len(), 2, "{label}");
            let ops = &g.blocks[block_of(&g, updates[0])].ops;
            assert_eq!(
                op_pos(ops, |op| *op == CfgOp::Write(x, updates[0]), "Write"),
                read_pos(ops, x, "x") + 1,
                "{label}: local update Read then Write"
            );
            assert!(
                read_pos(ops, obj, "obj") < op_pos(ops, |op| *op == CfgOp::Store(updates[1]), "St"),
                "{label}: non-local target before Store"
            );
        });
    }
}

#[test]
fn type_check_declares_pattern_and_record_bindings_with_value_before_expr() {
    let src = "\
record Point(int x, int y) {}
class C {
    boolean checkType(Object o) { return o instanceof String s; }
    boolean checkRecord(Object o) { return o instanceof Point(int x, int y); }
}";
    with_java(src, "checkType", |bwsm| {
        let g = java_cfg(bwsm);
        let (o, s) = (binding_named(bwsm, "o"), binding_named(bwsm, "s"));
        let tc = find_expr(bwsm, |e| matches!(e, Expr::TypeCheck { .. }), "TypeCheck");
        let ops = &g.blocks[block_of(&g, tc)].ops;
        assert_strictly_increasing(
            &[
                read_pos(ops, o, "o"),
                op_pos(ops, |op| *op == CfgOp::Declare(s), "Declare(s)"),
                op_pos(ops, |op| *op == CfgOp::Write(s, tc), "Write(s)"),
                op_pos(ops, |op| *op == CfgOp::Expr(tc), "Expr(tc)"),
            ],
            "instanceof pattern",
        );
        assert!(g.declared_with_value.contains(&s));
    });

    with_java(src, "checkRecord", |bwsm| {
        let g = java_cfg(bwsm);
        let (o, x, y) = (
            binding_named(bwsm, "o"),
            binding_named(bwsm, "x"),
            binding_named(bwsm, "y"),
        );
        let tc = find_expr(
            bwsm,
            |e| matches!(e, Expr::TypeCheck { .. }),
            "record TypeCheck",
        );
        let ops = &g.blocks[block_of(&g, tc)].ops;
        assert_strictly_increasing(
            &[
                read_pos(ops, o, "o"),
                op_pos(ops, |op| *op == CfgOp::Declare(x), "Declare(x)"),
                op_pos(ops, |op| *op == CfgOp::Write(x, tc), "Write(x)"),
                op_pos(ops, |op| *op == CfgOp::Declare(y), "Declare(y)"),
                op_pos(ops, |op| *op == CfgOp::Write(y, tc), "Write(y)"),
                op_pos(ops, |op| *op == CfgOp::Expr(tc), "Expr(tc)"),
            ],
            "record pattern",
        );
        assert!(g.declared_with_value.contains(&x) && g.declared_with_value.contains(&y));
    });
}

#[test]
fn synchronized_evaluates_lock_before_body() {
    let src =
        "class C { void w(int x) {} void f(Object lk, int x) { synchronized (lk) { w(x); } } }";
    with_java(src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (lk, work) = (binding_named(bwsm, "lk"), find_call(bwsm, "w"));
        let ops = all_ops_in_rpo(&g);
        assert!(read_pos(&ops, lk, "lk") < op_pos(&ops, |op| *op == CfgOp::Expr(work), "w"));
    });
}

#[test]
fn let_declarations_cover_uninitialized_initialized_foreach_and_kotlin_delegate() {
    let java_src = "class C { void f(int a, int[] xs) { int u; int v = a; for (int e : xs) {} } }";
    with_java(java_src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (a, u, v, e) = (
            binding_named(bwsm, "a"),
            binding_named(bwsm, "u"),
            binding_named(bwsm, "v"),
            binding_named(bwsm, "e"),
        );
        let ops = all_ops_in_rpo(&g);
        assert!(ops.contains(&CfgOp::Declare(u)));
        assert!(
            !ops.iter()
                .any(|op| matches!(op, CfgOp::Write(b, _) if *b == u))
        );
        assert!(!g.declared_with_value.contains(&u));

        assert_strictly_increasing(
            &[
                read_pos(&ops, a, "a"),
                op_pos(&ops, |op| *op == CfgOp::Declare(v), "Declare(v)"),
                op_pos(
                    &ops,
                    |op| matches!(op, CfgOp::Write(b, _) if *b == v),
                    "Write(v)",
                ),
            ],
            "initialized let",
        );
        assert!(g.declared_with_value.contains(&v));
        assert!(ops.contains(&CfgOp::Declare(e)));
        assert!(
            ops.iter()
                .any(|op| matches!(op, CfgOp::Write(b, _) if *b == e))
        );
        assert!(!g.declared_with_value.contains(&e));
    });

    with_kotlin_skeleton("fun f(p: Any) { val d by p }", "f", |bwsm, sk| {
        let g = kotlin_cfg_default(bwsm, sk);
        let (p, d) = (binding_named(bwsm, "p"), binding_named(bwsm, "d"));
        let ops = all_ops_in_rpo(&g);
        assert_strictly_increasing(
            &[
                read_pos(&ops, p, "p"),
                op_pos(&ops, |op| *op == CfgOp::Declare(d), "Declare(d)"),
                op_pos(
                    &ops,
                    |op| matches!(op, CfgOp::Write(b, _) if *b == d),
                    "Write(d)",
                ),
            ],
            "kotlin delegate",
        );
        assert!(g.declared_with_value.contains(&d));
    });
}

#[test]
fn yield_targets_enclosing_switch_expression_and_orphaned_yield_is_unreachable() {
    let java_src = "\
class C {
    int f(int k, int a) {
        int r = switch (k) { case 1 -> { yield a; } default -> 0; };
        return r;
    }
}";
    with_java(java_src, "f", |bwsm| {
        let g = java_cfg(bwsm);
        let (a, r) = (binding_named(bwsm, "a"), binding_named(bwsm, "r"));
        let yield_id = find_expr(bwsm, |e| matches!(e, Expr::Yield { .. }), "Yield");
        let y_block = block_of(&g, yield_id);
        let ops = &g.blocks[y_block].ops;
        assert!(read_pos(ops, a, "a") < op_pos(ops, |op| *op == CfgOp::Expr(yield_id), "yield"));
        let Terminator::Goto(join) = g.blocks[y_block].terminator else {
            panic!("yield inside switch expression must Goto switch join");
        };
        assert!(g.blocks[join].ops.contains(&CfgOp::Declare(r)));
        assert!(g.switch_no_result.is_empty());
    });

    let mut body = Body::default();
    let val = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Int(9),
    }));
    let orphan = body.exprs.alloc(Expr::Yield { value: val });
    body.body_expr = Some(orphan);
    let g = build_raw_cfg(&body, false);
    let block = block_of(&g, orphan);
    assert_eq!(
        g.blocks[block].ops.as_slice(),
        &[CfgOp::Expr(val), CfgOp::Expr(orphan)]
    );
    assert_eq!(g.blocks[block].terminator, Terminator::Unreachable);
}

#[test]
fn typed_value_exception_emits_throw_and_kotlin_dead_successor() {
    let src = "fun fail(): Nothing = throw RuntimeException()\nfun after(x: Int) {}\n\
               fun f(x: Int) { fail(); after(x) }";
    with_kotlin_skeleton(src, "f", |bwsm, sk| {
        let (fail_call, after_call) = (find_call(bwsm, "fail"), find_call(bwsm, "after"));
        let infer = infer_with_dead_exits(vec![fail_call]);
        let g = kotlin_cfg_with(bwsm, sk, &infer, &KotlinInputs::default(), &|_, _| true);
        let (fail_b, after_b) = (block_of(&g, fail_call), block_of(&g, after_call));
        assert!(g.blocks[fail_b].ops.contains(&CfgOp::Expr(fail_call)));
        assert_eq!(
            g.blocks[fail_b].terminator,
            Terminator::Throw { target: g.exit }
        );
        assert_eq!(g.blocks[fail_b].dead_successor, Some(after_b));
        assert!(unreachable_blocks(&g).contains(&after_b));
    });

    let try_src = "fun fail(): Nothing = throw RuntimeException()\nfun after() {}\n\
                   fun recover() {}\n\
                   fun f() { try { fail(); after() } catch (e: Exception) { recover() } }";
    with_kotlin_skeleton(try_src, "f", |bwsm, sk| {
        let (fail_call, after_call) = (find_call(bwsm, "fail"), find_call(bwsm, "after"));
        let infer = infer_with_dead_exits(vec![fail_call]);
        let g = kotlin_cfg_with(bwsm, sk, &infer, &KotlinInputs::default(), &|_, _| true);
        let fail_b = block_of(&g, fail_call);
        let Terminator::Throw { target } = g.blocks[fail_b].terminator else {
            panic!("expected Throw from fail()");
        };
        assert_ne!(
            target, g.exit,
            "typed exit inside try must target catch dispatch"
        );
        assert_eq!(
            g.blocks[fail_b].dead_successor,
            Some(block_of(&g, after_call))
        );
    });
}

#[test]
fn pattern_exprs_lower_literal_or_destructure_bind_subpat_and_diverging_operand() {
    let mut body = Body::default();
    let (_, scrut) = alloc_ref(&mut body, "s");
    let ((a_b, lit_a), (b_b, lit_b)) = (alloc_ref(&mut body, "a"), alloc_ref(&mut body, "b"));
    let ((c_b, lit_c), (d_b, lit_d)) = (alloc_ref(&mut body, "c"), alloc_ref(&mut body, "d"));
    let (e_b, lit_e) = alloc_ref(&mut body, "e");
    let bind_b = alloc_local(&mut body, "bound");
    let (after_b, after_div) = alloc_ref(&mut body, "afterDiv");
    let null_e = body.exprs.alloc(Expr::Literal(Literal {
        kind: LiteralKind::Null,
    }));
    let diverge = body.exprs.alloc(Expr::Throw(null_e));

    let (pat_a, pat_b) = (
        body.pats.alloc(Pat::Literal(lit_a)),
        body.pats.alloc(Pat::Literal(lit_b)),
    );
    let pat_or = body.pats.alloc(Pat::Or(Box::new([pat_a, pat_b])));
    let (pat_c, pat_d) = (
        body.pats.alloc(Pat::Literal(lit_c)),
        body.pats.alloc(Pat::Literal(lit_d)),
    );
    let pat_destr = body.pats.alloc(Pat::Destructure {
        type_ref: None,
        fields: Box::new([pat_c, pat_d]),
    });
    let pat_e = body.pats.alloc(Pat::Literal(lit_e));
    let pat_bind = body.pats.alloc(Pat::Bind {
        binding: bind_b,
        subpat: Some(pat_e),
    });
    let pat_div = body.pats.alloc(Pat::Literal(diverge));
    let pat_after = body.pats.alloc(Pat::Literal(after_div));
    let pat_div_or = body.pats.alloc(Pat::Or(Box::new([pat_div, pat_after])));

    let mut make_arm = |pat, n| MatchArm {
        pat,
        guard: None,
        body: body.exprs.alloc(Expr::Literal(Literal {
            kind: LiteralKind::Int(n),
        })),
        falls_through: false,
    };
    let (a1, a2) = (make_arm(pat_or, 1), make_arm(pat_destr, 2));
    let (a3, a4) = (make_arm(pat_bind, 3), make_arm(pat_div_or, 4));
    let arm4_body = a4.body;
    body.body_expr = Some(body.exprs.alloc(Expr::Match {
        scrutinee: scrut,
        arms: Box::new([a1, a2, a3, a4]),
        is_expression: false,
    }));

    let g = cfg(
        &body,
        &BodyScopes::empty(),
        &BodyConstants::default(),
        &SwitchCoverage::default(),
    );
    let or_ops = &g.blocks[block_of(&g, lit_a)].ops;
    assert!(read_pos(or_ops, a_b, "a") < read_pos(or_ops, b_b, "b"));
    let destr_ops = &g.blocks[block_of(&g, lit_c)].ops;
    assert!(read_pos(destr_ops, c_b, "c") < read_pos(destr_ops, d_b, "d"));
    assert!(
        g.blocks[block_of(&g, lit_e)]
            .ops
            .contains(&CfgOp::Read(e_b, lit_e))
    );

    let (div_block, after_block) = (block_of(&g, diverge), block_of(&g, after_div));
    assert!(matches!(
        g.blocks[div_block].terminator,
        Terminator::Throw { .. }
    ));
    assert_ne!(
        div_block, after_block,
        "diverging pattern must continue in fresh block"
    );
    assert!(
        g.blocks[after_block]
            .ops
            .contains(&CfgOp::Read(after_b, after_div))
    );
    assert!(g.expr_block_map.contains_key(&arm4_body));
}
