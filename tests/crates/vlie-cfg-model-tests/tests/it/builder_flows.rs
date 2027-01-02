// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! End-to-end tests exercising `vlie-cfg-model`'s builder alongside
//! reachability, liveness, dominators, dominance frontiers, SSA, and
//! DOT/display rendering on lowered Java and Kotlin control-flow constructs.

use rustc_hash::{FxHashMap, FxHashSet};

use vlie_cfg_model::builder::KotlinInputs;
use vlie_cfg_model::{
    BasicBlockId, Cfg, CfgOp, DeadStore, DominanceFrontiers, Dominators, SsaForm, SsaOp,
    SwitchCoverage, Terminator, UnreadLocal, definite_assignment, liveness, never_run_exprs,
    reachable_blocks, reaching_definition, unreachable_blocks, unreachable_code,
};
use vlie_hir_queries::{
    BindingId, BodyWithSourceMap, Expr, ExprId, ExprTypeMap, InferenceExtras, InferenceResult, Pat,
    SparseMap, SparseSet, Stmt,
};
use vlie_name_resolution::constant::BodyConstants;

use crate::support::{
    binding_named, java_cfg, java_cfg_with_infer, kotlin_cfg_default, kotlin_cfg_with, with_java,
    with_java_skeleton, with_kotlin_skeleton,
};

fn unread<'db>(binding: BindingId<'db>, assignments: Vec<ExprId<'db>>) -> UnreadLocal<'db> {
    UnreadLocal {
        binding,
        assignments,
    }
}

fn dead_store<'db>(
    binding: BindingId<'db>,
    write_expr: ExprId<'db>,
    initializer: bool,
) -> DeadStore<'db> {
    DeadStore {
        binding,
        write_expr,
        initializer,
    }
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

fn let_initializer<'db>(bwsm: &BodyWithSourceMap<'db>, binding: BindingId<'db>) -> ExprId<'db> {
    bwsm.body
        .stmts
        .iter()
        .find_map(|(_, stmt)| match *stmt {
            Stmt::Let {
                pat,
                initializer: Some(init),
                ..
            } if matches!(bwsm.body.pats[pat], Pat::Bind { binding: b, .. } if b == binding) => {
                Some(init)
            }
            _ => None,
        })
        .unwrap_or_else(|| {
            panic!(
                "initializer for `{}` missing",
                bwsm.body.bindings[binding].name
            )
        })
}

fn find_assigns_to<'db>(bwsm: &BodyWithSourceMap<'db>, name: &str) -> Vec<ExprId<'db>> {
    bwsm.body
        .exprs
        .iter()
        .filter_map(|(id, e)| match *e {
            Expr::Assign { target, .. } => match &bwsm.body.exprs[target] {
                Expr::Path(p) if p.segments.len() == 1 && p.segments[0].as_str() == name => {
                    Some(id)
                }
                Expr::LocalRef(b) if bwsm.body.bindings[*b].name.as_str() == name => Some(id),
                _ => None,
            },
            _ => None,
        })
        .collect()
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

fn all_expr_blocks<'db>(graph: &Cfg<'db>, expr: ExprId<'db>) -> Vec<BasicBlockId<'db>> {
    let mut blocks: Vec<_> = graph
        .expr_block_map
        .get(&expr)
        .copied()
        .into_iter()
        .collect();
    if let Some(copies) = graph.expr_copy_blocks.get(&expr) {
        blocks.extend(copies.iter().copied());
    }
    blocks
}

fn count_phis_for<'db>(graph: &Cfg<'db>, ssa: &SsaForm<'db>, binding: BindingId<'db>) -> usize {
    let Some(local) = graph.local_idx(binding) else {
        return 0;
    };
    graph
        .blocks
        .iter()
        .filter(|&(id, _)| ssa.blocks[id].phis.iter().any(|p| p.dest.local == local))
        .count()
}

fn assert_cfg_graph_consistency<'db>(graph: &Cfg<'db>) {
    assert!(
        graph.predecessors(graph.entry).is_empty(),
        "entry must have no predecessors"
    );
    assert!(
        graph.successors(graph.exit).is_empty(),
        "exit must have no successors"
    );

    let mut expected_preds: FxHashMap<BasicBlockId<'db>, Vec<BasicBlockId<'db>>> = graph
        .blocks
        .iter()
        .map(|(id, _)| (id, Vec::new()))
        .collect();
    let mut expected_dead: FxHashMap<BasicBlockId<'db>, Vec<BasicBlockId<'db>>> =
        FxHashMap::default();
    for (id, block) in graph.blocks.iter() {
        for succ in graph.successors(id) {
            let list = expected_preds
                .get_mut(&succ)
                .expect("successor must exist in arena");
            if list.last() != Some(&id) {
                list.push(id);
            }
        }
        if let Some(dead) = block.dead_successor {
            expected_dead.entry(dead).or_default().push(id);
        }
    }

    for (id, _) in graph.blocks.iter() {
        assert_eq!(
            graph.predecessors(id),
            expected_preds[&id].as_slice(),
            "preds for {id:?}"
        );
        let dead_want: &[BasicBlockId<'db>] = expected_dead.get(&id).map_or(&[], Vec::as_slice);
        assert_eq!(
            graph.dead_predecessors(id),
            dead_want,
            "dead preds for {id:?}"
        );
    }

    let traversal = graph.traversal();
    let all_blocks: FxHashSet<_> = graph.blocks.iter().map(|(id, _)| id).collect();
    assert_eq!(traversal.postorder.len(), graph.blocks.len());
    assert_eq!(
        traversal
            .postorder
            .iter()
            .copied()
            .collect::<FxHashSet<_>>(),
        all_blocks
    );
    let reach = reachable_blocks(graph);
    assert_eq!(traversal.reachable, reach);

    let rpo = graph.rpo();
    assert_eq!(rpo.len(), reach.len());
    assert_eq!(graph.po().len(), reach.len());
    assert_eq!(rpo.first().copied(), Some(graph.entry));
    assert_eq!(rpo.iter().copied().collect::<FxHashSet<_>>(), reach);
}

fn assert_ssa_and_dominance_invariants<'db>(graph: &Cfg<'db>, ssa: &SsaForm<'db>) {
    let doms = Dominators::compute(graph);
    let frontiers = DominanceFrontiers::compute(graph, &doms);
    let reach = reachable_blocks(graph);

    for (block, _) in graph.blocks.iter() {
        if !reach.contains(&block) {
            assert_eq!(doms.immediate_dominator(block), None);
            assert!(ssa.blocks[block].phis.is_empty() && ssa.blocks[block].ops.is_empty());
            continue;
        }
        assert!(doms.dominates(graph.entry, block));
        assert_eq!(
            doms.immediate_dominator(block),
            ssa.doms.immediate_dominator(block)
        );
        assert_eq!(
            doms.immediate_dominator(block).is_none(),
            block == graph.entry
        );

        let computed_df: FxHashSet<_> = frontiers.frontier(block).collect();
        let ssa_df: FxHashSet<_> = ssa.frontiers.frontier(block).collect();
        assert_eq!(computed_df, ssa_df);
        for &target in &computed_df {
            assert!(reach.contains(&target));
            assert!(
                graph
                    .predecessors(target)
                    .iter()
                    .any(|&p| reach.contains(&p) && doms.dominates(block, p)),
                "{block:?} in DF must dominate some reachable predecessor of {target:?}"
            );
            assert!(!(block != target && doms.dominates(block, target)));
        }

        for phi in &ssa.blocks[block].phis {
            assert_eq!(reaching_definition(ssa, phi.dest), Some(block));
            for &(pred, arg_var) in &phi.args {
                assert!(reach.contains(&pred) && graph.predecessors(block).contains(&pred));
                if let Some(arg_def) = reaching_definition(ssa, arg_var) {
                    assert!(doms.dominates(arg_def, pred));
                }
            }
        }

        for (op_idx, op) in ssa.blocks[block].ops.iter().enumerate() {
            let SsaOp::Read(var, _) = *op else {
                continue;
            };
            let def_blk = reaching_definition(ssa, var)
                .unwrap_or_else(|| panic!("read of {var:?} in {block:?} lacks reaching def"));
            let is_param =
                var.version == 0 && def_blk == graph.entry && graph.params.contains(&var.local);
            let is_phi = ssa.blocks[def_blk].phis.iter().any(|p| p.dest == var);
            let write_pos = ssa.blocks[def_blk]
                .ops
                .iter()
                .position(|d| matches!(d, SsaOp::Write(w, _) if *w == var));
            assert!(is_param || is_phi || write_pos.is_some());
            assert!(doms.dominates(def_blk, block));
            if def_blk == block && !is_param && !is_phi {
                assert!(write_pos.expect("checked write_pos") < op_idx);
            }
        }
    }
}

fn assert_dot_and_ssa_display_structure<'db>(graph: &Cfg<'db>, ssa: &SsaForm<'db>) {
    let dot = graph.to_dot();
    assert!(dot.starts_with("digraph cfg {\n  node [shape=box];\n") && dot.ends_with("}\n"));

    let mut expected_dashed = 0usize;
    for (id, block) in graph.blocks.iter() {
        let idx = id.into_raw().into_u32();
        assert!(dot.contains(&format!("  bb{idx} [label=\"bb{idx}\\l")));
        for succ in block.successors() {
            assert!(dot.contains(&format!("  bb{idx} -> bb{};\n", succ.into_raw().into_u32())));
        }
        if let Some(dead) = block.dead_successor {
            expected_dashed += 1;
            let edge = format!(
                "  bb{idx} -> bb{} [style=dashed];\n",
                dead.into_raw().into_u32()
            );
            assert!(dot.contains(&edge), "missing dashed edge `{edge}`");
        }
    }
    assert_eq!(dot.matches("[style=dashed]").count(), expected_dashed);

    let text = ssa.display();
    let mut prev_pos = 0usize;
    for (id, _) in graph.blocks.iter() {
        let header = format!("bb{}:\n", id.into_raw().into_u32());
        let rel = text[prev_pos..]
            .find(&header)
            .unwrap_or_else(|| panic!("missing SSA header `{header}` in:\n{text}"));
        prev_pos += rel + header.len();
        for phi in &ssa.blocks[id].phis {
            let args: Vec<String> = phi
                .args
                .iter()
                .map(|(p, v)| format!("bb{}: v{}.{}", p.into_raw().into_u32(), v.local, v.version))
                .collect();
            let d = phi.dest;
            let line = format!(
                "    v{}.{} = phi({})\n",
                d.local,
                d.version,
                args.join(", ")
            );
            assert!(text.contains(&line), "missing SSA phi `{line}`");
        }
        for op in &ssa.blocks[id].ops {
            let line = match *op {
                SsaOp::Read(v, _) => format!("    read v{}.{}\n", v.local, v.version),
                SsaOp::Write(v, _) => format!("    write v{}.{}\n", v.local, v.version),
                SsaOp::Other(e) => format!("    expr e{}\n", e.into_raw().into_u32()),
            };
            assert!(text.contains(&line), "missing SSA op `{line}`");
        }
    }
}

#[test]
fn java_liveness_reports_unread_locals_for_zero_writes_init_only_and_post_decl_assigns() {
    let src = "class S { int f(int p) { \
        int bare; int initOnly = 1; int multi = 2; multi = 3; multi = 4; return p; } }";
    with_java(src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let (bare, init_only, multi) = (
            binding_named(bwsm, "bare"),
            binding_named(bwsm, "initOnly"),
            binding_named(bwsm, "multi"),
        );
        let assigns = find_assigns_to(bwsm, "multi");
        assert_eq!(assigns.len(), 2);

        let all = liveness(&graph, |_| true);
        assert!(all.dead_stores.is_empty());
        assert_eq!(
            all.unread_locals,
            vec![
                unread(bare, vec![]),
                unread(init_only, vec![]),
                unread(multi, assigns.clone())
            ]
        );
        let filtered = liveness(&graph, |b| b != bare);
        assert_eq!(
            filtered.unread_locals,
            vec![unread(init_only, vec![]), unread(multi, assigns)]
        );
    });
}

#[test]
fn java_liveness_classifies_initializer_assign_compound_and_increment_dead_stores() {
    let src = "class S { int f(int a) { \
        int x = 1; x = a; int y; y = 10; y = a; \
        int z = a; z += 2; int w = a; w++; return x + y; } }";
    with_java(src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let (x, y, z, w) = (
            binding_named(bwsm, "x"),
            binding_named(bwsm, "y"),
            binding_named(bwsm, "z"),
            binding_named(bwsm, "w"),
        );
        let mut expected = vec![
            dead_store(x, let_initializer(bwsm, x), true),
            dead_store(y, find_assigns_to(bwsm, "y")[0], false),
            dead_store(
                z,
                find_expr(
                    bwsm,
                    |e| matches!(e, Expr::CompoundAssign { .. }),
                    "Compound",
                ),
                false,
            ),
            dead_store(
                w,
                find_expr(bwsm, |e| matches!(e, Expr::PostIncrement { .. }), "PostInc"),
                false,
            ),
        ];
        expected.sort_by_key(|d| (d.write_expr, d.binding));
        let res = liveness(&graph, |_| true);
        assert!(res.unread_locals.is_empty());
        assert_eq!(res.dead_stores, expected);
    });
}

#[test]
fn java_liveness_shared_assignment_expr_separates_inner_write_from_outer_initializer() {
    let x_dead = "class S { int f() { int x = 0; int keep = x; int y = x = 1; return keep + y; } }";
    with_java(x_dead, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let (x, y) = (binding_named(bwsm, "x"), binding_named(bwsm, "y"));
        let shared = let_initializer(bwsm, y);
        assert_eq!(find_assigns_to(bwsm, "x"), vec![shared]);
        let res = liveness(&graph, |_| true);
        assert!(res.unread_locals.is_empty());
        assert_eq!(res.dead_stores, vec![dead_store(x, shared, false)]);
    });

    let y_dead = "class S { int g() { int x = 0; int y = x = 1; y = 2; return x + y; } }";
    with_java(y_dead, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        let (x, y) = (binding_named(bwsm, "x"), binding_named(bwsm, "y"));
        let (x_init, shared) = (let_initializer(bwsm, x), let_initializer(bwsm, y));
        assert_eq!(find_assigns_to(bwsm, "x"), vec![shared]);
        let mut expected = vec![dead_store(x, x_init, true), dead_store(y, shared, true)];
        expected.sort_by_key(|d| (d.write_expr, d.binding));
        let res = liveness(&graph, |_| true);
        assert!(res.unread_locals.is_empty());
        assert_eq!(res.dead_stores, expected);
    });
}

#[test]
fn java_liveness_try_catch_and_finally_preserve_handler_reads_and_merge_finally_copies() {
    let catch_src = "class S { void risky() {} int f() { int caught = 0; int ignored; \
        try { caught = 1; ignored = 1; risky(); caught = 2; ignored = 2; } \
        catch (RuntimeException e) { return e != null ? caught : 0; } \
        return caught + ignored; } }";
    with_java(catch_src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let ignored = binding_named(bwsm, "ignored");
        let first = find_assigns_to(bwsm, "ignored")[0];
        let res = liveness(&graph, |_| true);
        assert!(res.unread_locals.is_empty());
        assert_eq!(res.dead_stores, vec![dead_store(ignored, first, false)]);
    });

    let finally_src = "class S { void risky() {} void use(int v) {} int g() { \
        int saved = 0; int dropped; \
        try { saved = 1; dropped = 1; risky(); saved = 2; dropped = 2; } \
        finally { use(saved); } return saved + dropped; } }";
    with_java(finally_src, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        let dropped = binding_named(bwsm, "dropped");
        let first = find_assigns_to(bwsm, "dropped")[0];
        let res = liveness(&graph, |_| true);
        assert!(res.unread_locals.is_empty());
        assert_eq!(res.dead_stores, vec![dead_store(dropped, first, false)]);
    });

    let dup_finally_src = "class S { int h(boolean early) { int x = 0; int y = 0; \
        int init = x + y; try { if (early) { return init; } } \
        finally { x = 10; y = 20; } return init + x; } }";
    with_java(dup_finally_src, "h", |bwsm| {
        let graph = java_cfg(bwsm);
        let y = binding_named(bwsm, "y");
        let (x_assign, y_assign) = (find_assigns_to(bwsm, "x")[0], find_assigns_to(bwsm, "y")[0]);
        assert!(graph.expr_copy_blocks.contains_key(&x_assign));
        assert!(graph.expr_copy_blocks.contains_key(&y_assign));
        let res = liveness(&graph, |_| true);
        assert!(res.unread_locals.is_empty());
        assert_eq!(res.dead_stores, vec![dead_store(y, y_assign, false)]);
    });
}

#[test]
fn java_liveness_dead_code_after_return_and_throw_ignores_dead_decls_and_suppresses_dead_reads() {
    let src = "class S { int f(boolean fail) { \
        int suppressed = 1; suppressed = 2; int unreadLive = 3; unreadLive = 4; \
        if (fail) { throw new RuntimeException(); } else { return 0; } \
        int deadOnly = 5; unreadLive = 6; return suppressed + deadOnly; } }";
    with_java(src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let unread_live = binding_named(bwsm, "unreadLive");
        let live_assigns = find_assigns_to(bwsm, "unreadLive");
        assert_eq!(live_assigns.len(), 2);
        let res = liveness(&graph, |_| true);
        assert!(res.dead_stores.is_empty());
        assert_eq!(
            res.unread_locals,
            vec![unread(unread_live, vec![live_assigns[0]])]
        );
    });
}

#[test]
fn java_liveness_lambda_capture_suppresses_outer_dead_stores_and_reports_inner_locals() {
    let src = "class S { void use(int v) {} Runnable f() { int captured = 1; captured = 2; \
        return () -> { int unusedInner = 10; int deadInner = captured; \
                       deadInner = 20; use(deadInner); }; } }";
    with_java(src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let (unused, dead) = (
            binding_named(bwsm, "unusedInner"),
            binding_named(bwsm, "deadInner"),
        );
        let res = liveness(&graph, |_| true);
        assert_eq!(res.unread_locals, vec![unread(unused, vec![])]);
        assert_eq!(
            res.dead_stores,
            vec![dead_store(dead, let_initializer(bwsm, dead), true)]
        );
    });
}

#[test]
fn kotlin_liveness_value_callees_mark_direct_and_safe_call_locals_read_with_dead_init() {
    let src = "fun invoke(a: Any?) { \
        var direct = 1; direct = 2; direct(); val safeFn = 3; a?.safeFn() }";
    with_kotlin_skeleton(src, "invoke", |bwsm, skeleton| {
        let (direct, safe_fn) = (binding_named(bwsm, "direct"), binding_named(bwsm, "safeFn"));
        let safe_call = find_expr(bwsm, |e| matches!(e, Expr::SafeCall { .. }), "SafeCall");
        let Expr::SafeCall { call: selector, .. } = bwsm.body.exprs[safe_call] else {
            panic!("expected Expr::SafeCall");
        };

        let res_without = liveness(&kotlin_cfg_default(bwsm, skeleton), |_| true);
        assert!(res_without.dead_stores.is_empty());
        assert_eq!(
            res_without.unread_locals,
            vec![
                unread(direct, find_assigns_to(bwsm, "direct")),
                unread(safe_fn, vec![])
            ]
        );

        let mut value_callees = FxHashMap::default();
        value_callees.insert(find_call(bwsm, "direct"), direct);
        value_callees.insert(selector, safe_fn);
        let inputs = KotlinInputs { value_callees };
        let with_callees = kotlin_cfg_with(
            bwsm,
            skeleton,
            &InferenceResult::empty(),
            &inputs,
            &|_, _| true,
        );
        let res_with = liveness(&with_callees, |_| true);
        assert!(res_with.unread_locals.is_empty());
        assert_eq!(
            res_with.dead_stores,
            vec![dead_store(direct, let_initializer(bwsm, direct), true)]
        );
    });
}

#[test]
fn kotlin_liveness_compound_rebind_reports_dead_store_while_operator_mutation_does_not() {
    let src = "fun mutate(delta: Int) { var acc = 1; acc += delta }";
    with_kotlin_skeleton(src, "mutate", |bwsm, skeleton| {
        let acc = binding_named(bwsm, "acc");
        let comp = find_expr(
            bwsm,
            |e| matches!(e, Expr::CompoundAssign { .. }),
            "Compound",
        );
        let (infer, inputs) = (InferenceResult::empty(), KotlinInputs::default());

        let rebinds = kotlin_cfg_with(bwsm, skeleton, &infer, &inputs, &|_, _| true);
        let res_rebind = liveness(&rebinds, |_| true);
        assert!(res_rebind.unread_locals.is_empty());
        assert_eq!(res_rebind.dead_stores, vec![dead_store(acc, comp, false)]);

        let mutates = kotlin_cfg_with(bwsm, skeleton, &infer, &inputs, &|_, _| false);
        let res_mutate = liveness(&mutates, |_| true);
        assert!(res_mutate.unread_locals.is_empty() && res_mutate.dead_stores.is_empty());
    });
}

#[test]
fn kotlin_liveness_when_ignores_dead_arm_local_and_reports_reachable_arm_local() {
    let src = "fun fail(): Nothing = throw RuntimeException()\n\
        fun dispatch(x: Int) { when (x) { \
        1 -> { val liveUnused = 10 }; \
        fail() -> { val deadInArm = 20 }; \
        else -> { val deadElse = 30 } } }";
    with_kotlin_skeleton(src, "dispatch", |bwsm, skeleton| {
        let infer = infer_with_dead_exits(vec![find_call(bwsm, "fail")]);
        let graph = kotlin_cfg_with(bwsm, skeleton, &infer, &KotlinInputs::default(), &|_, _| {
            true
        });
        let unreach = unreachable_blocks(&graph);
        for name in ["deadInArm", "deadElse"] {
            let init = let_initializer(bwsm, binding_named(bwsm, name));
            assert!(
                unreach.contains(&graph.expr_block_map[&init]),
                "`{name}` must be unreachable"
            );
        }
        let res = liveness(&graph, |_| true);
        assert!(res.dead_stores.is_empty());
        assert_eq!(
            res.unread_locals,
            vec![unread(binding_named(bwsm, "liveUnused"), vec![])]
        );
    });
}

#[test]
fn kotlin_liveness_stored_lambda_write_reports_outer_local_unread_with_lambda_assignment() {
    let src = "fun build(): () -> Unit { var count = 0; return { count = 2 } }";
    with_kotlin_skeleton(src, "build", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let count = binding_named(bwsm, "count");
        let assigns = find_assigns_to(bwsm, "count");
        assert_eq!(assigns.len(), 1);
        assert_eq!(graph.nested.len(), 1);
        assert!(!graph.nested[0].invoked_in_place);
        let res = liveness(&graph, |_| true);
        assert!(res.dead_stores.is_empty());
        assert_eq!(res.unread_locals, vec![unread(count, assigns)]);
    });
}

#[test]
fn java_reachability_vacuous_if_false_with_lambda_and_abrupt_only_finally_copies() {
    let vacuous_src = "class S { void consume(int v) {} void f(int x) { int live = x + 1; \
        if (false) { int skipped = 42; \
            Runnable r = () -> { int inside = 99; consume(inside); }; \
            consume(skipped); r.run(); } consume(live); } }";
    with_java(vacuous_src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        assert!(
            graph
                .blocks
                .iter()
                .any(|(_, b)| b.ops.contains(&CfgOp::Vacuous))
        );
        assert_eq!(graph.nested.len(), 1);
        let unreach = unreachable_code(&graph);
        assert!(unreach.blocks.is_empty() && unreach.exprs.is_empty());

        let never = never_run_exprs(&graph);
        assert!(!never.contains(&let_initializer(bwsm, binding_named(bwsm, "live"))));
        assert!(never.contains(&let_initializer(bwsm, binding_named(bwsm, "skipped"))));
        assert!(never.contains(&let_initializer(bwsm, binding_named(bwsm, "inside"))));
        assert!(never.contains(&find_expr(
            bwsm,
            |e| matches!(e, Expr::Lambda { .. }),
            "Lambda"
        )));
        for expr_id in graph.nested[0].graph.expr_block_map.keys() {
            assert!(
                never.contains(expr_id),
                "lambda expr {expr_id:?} must be never-run"
            );
        }
    });

    let finally_src = "class S { void cleanup() {} void deadAfter() {} int g() { \
        try { return 1; } finally { cleanup(); } deadAfter(); } }";
    with_java(finally_src, "g", |bwsm| {
        let graph = java_cfg(bwsm);
        let (cleanup, dead_after) = (find_call(bwsm, "cleanup"), find_call(bwsm, "deadAfter"));
        let (reach, unreach) = (reachable_blocks(&graph), unreachable_code(&graph));
        let copies = all_expr_blocks(&graph, cleanup);
        assert!(copies.len() >= 2 && copies.iter().any(|b| reach.contains(b)));
        assert!(copies.iter().any(|b| unreach.blocks.contains(b)));
        assert!(unreach.exprs.contains(&dead_after) && !unreach.exprs.contains(&cleanup));
        let never = never_run_exprs(&graph);
        assert!(never.contains(&dead_after) && !never.contains(&cleanup));
    });
}

#[test]
fn kotlin_reachability_return_dead_successor_stays_unreachable_while_feeding_da() {
    let src = "fun consume(v: Int) {}\n\
        fun earlyExit(flag: Boolean): Int { var x: Int; \
        if (flag) { x = 1; return x; val afterRet = x + 1; consume(afterRet) }; \
        x = 2; return x }";
    with_kotlin_skeleton(src, "earlyExit", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert_cfg_graph_consistency(&graph);

        let consume_call = find_call(bwsm, "consume");
        let dead_block = graph.expr_block_map[&consume_call];
        let dead_preds = graph.dead_predecessors(dead_block);
        assert_eq!(dead_preds.len(), 1);
        assert!(matches!(
            graph.blocks[dead_preds[0]].terminator,
            Terminator::Return { .. }
        ));
        assert!(reachable_blocks(&graph).contains(&dead_preds[0]));
        assert!(unreachable_blocks(&graph).contains(&dead_block));

        let unreach = unreachable_code(&graph);
        assert!(unreach.blocks.contains(&dead_block) && unreach.exprs.contains(&consume_call));
        assert!(never_run_exprs(&graph).contains(&consume_call));
        assert!(definite_assignment(&graph).errors.is_empty());
        assert!(liveness(&graph, |_| true).unread_locals.is_empty());
    });
}

#[test]
fn lowered_java_and_kotlin_control_flow_satisfy_dominance_and_ssa_reaching_def_invariants() {
    let java_cases = [
        (
            "diamond",
            "x",
            1,
            "class C { int f(boolean c) { int x = 0; \
            if (c) { x = 1; } else { x = 2; } return x; } }",
        ),
        (
            "while_loop",
            "sum",
            1,
            "class C { int f(int n) { int sum = 0; int i = 0; \
            while (i < n) { sum = sum + i; i = i + 1; } return sum; } }",
        ),
        (
            "nested_for",
            "acc",
            2,
            "class C { int f(int n) { int acc = 0; \
            for (int i = 0; i < n; i++) { for (int j = 0; j < n; j++) { \
            acc = acc + i + j; } } return acc; } }",
        ),
        (
            "switch_stmt",
            "res",
            1,
            "class C { int f(int k) { int res = 0; \
            switch (k) { case 1: res = 10; break; case 2: res = 20; break; \
            default: res = 30; break; } return res; } }",
        ),
        (
            "try_catch",
            "val",
            1,
            "class C { int risky(int n) { return n; } int f(int n) { \
            int val = 0; try { val = risky(n); } catch (RuntimeException e) { val = -1; } \
            return val; } }",
        ),
    ];

    for (label, merged_local, min_phis, src) in java_cases {
        with_java(src, "f", |bwsm| {
            let graph = java_cfg(bwsm);
            assert_cfg_graph_consistency(&graph);
            let ssa = SsaForm::compute(&graph);
            assert_ssa_and_dominance_invariants(&graph, &ssa);
            let phis = count_phis_for(&graph, &ssa, binding_named(bwsm, merged_local));
            assert!(
                phis >= min_phis,
                "case `{label}` expected >= {min_phis} phi(s), got {phis}"
            );
        });
    }

    let kotlin_src = "fun loopWhen(n: Int): Int { var acc = 0; var i = 0; \
        while (i < n) { when (i) { 0 -> acc = acc + 1; else -> acc = acc + i }; i = i + 1 }; \
        return acc }";
    with_kotlin_skeleton(kotlin_src, "loopWhen", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert_cfg_graph_consistency(&graph);
        let ssa = SsaForm::compute(&graph);
        assert_ssa_and_dominance_invariants(&graph, &ssa);
        assert!(count_phis_for(&graph, &ssa, binding_named(bwsm, "acc")) >= 2);
    });
}

#[test]
fn lowered_java_loop_branch_and_kotlin_when_dead_edge_format_dot_and_ssa_display() {
    let java_src = "class S { int loopBranch(int n) { int s = 0; int i = 0; \
        while (i < n) { if (i > 0) { s = s + i; } else { s = s + 1; } i = i + 1; } \
        return s; } }";
    with_java(java_src, "loopBranch", |bwsm| {
        let graph = java_cfg(bwsm);
        let ssa = SsaForm::compute(&graph);
        assert_dot_and_ssa_display_structure(&graph, &ssa);

        let dot = graph.to_dot();
        assert!(!dot.contains("[style=dashed]") && dot.matches("branch -> ").count() >= 2);
        let has_back_edge = graph.blocks.iter().any(|(src, _)| {
            graph
                .successors(src)
                .into_iter()
                .any(|dst| ssa.doms.dominates(dst, src))
        });
        assert!(
            has_back_edge,
            "lowered while loop must contain a dominator back-edge"
        );

        let ssa_text = ssa.display();
        let s_idx = graph
            .local_idx(binding_named(bwsm, "s"))
            .expect("indexed `s`");
        let i_idx = graph
            .local_idx(binding_named(bwsm, "i"))
            .expect("indexed `i`");
        assert!(ssa_text.contains(&format!("    v{s_idx}.")));
        assert!(ssa_text.contains(&format!("    v{i_idx}.")));
        assert!(ssa_text.contains(" = phi("));
    });

    let kotlin_src = "fun route(x: Int): Int { var acc = 0; \
        when (x) { 1 -> { acc = 10; return acc; acc = 99 }; else -> { acc = 20 } }; \
        return acc }";
    with_kotlin_skeleton(kotlin_src, "route", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let ssa = SsaForm::compute(&graph);
        assert_ssa_and_dominance_invariants(&graph, &ssa);
        assert_dot_and_ssa_display_structure(&graph, &ssa);

        let dot = graph.to_dot();
        assert!(dot.contains("switch -> ") && dot.contains("[style=dashed]"));

        let assigns = find_assigns_to(bwsm, "acc");
        assert_eq!(assigns.len(), 3);
        let dead_block = graph.expr_block_map[&assigns[1]];
        assert!(unreachable_blocks(&graph).contains(&dead_block));
        let dead_line = format!("    dead -> bb{}\n", dead_block.into_raw().into_u32());
        assert!(graph.display().contains(&dead_line));
        assert!(ssa.blocks[dead_block].phis.is_empty() && ssa.blocks[dead_block].ops.is_empty());
    });
}

#[test]
fn nested_java_switch_expr_try_with_resources_finally_and_labeled_loop_preserve_cfg_invariants() {
    let src = "class Pipeline { \
        AutoCloseable open() { return null; } int codeOf(AutoCloseable r) { return 0; } \
        int process(int[] items, boolean abortEarly) { int total = 0; \
        outer: for (int i = 0; i < items.length; i++) { \
            try (AutoCloseable res = open()) { int base = codeOf(res); \
                int step = switch (items[i]) { case 0 -> base; \
                    case 1 -> { int bonus = base + i; yield bonus; } \
                    default -> { yield items[i] + base; } }; \
                if (step == 0) { continue outer; } \
                if (abortEarly && step > 10) { total += step; break outer; } \
                total += step; \
            } catch (RuntimeException e) { total = e != null ? -1 : -2; break outer; } \
            finally { total += 1; } } return total; } }";
    with_java_skeleton(src, "process", |bwsm, skeleton| {
        let sw = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }), "switch expr");
        let infer = InferenceResult::empty().with_match_flow(Vec::new(), vec![sw]);
        let switches = SwitchCoverage {
            expected_exhaustive: FxHashSet::from_iter([sw]),
            uncovered_groups: FxHashSet::default(),
        };
        let graph =
            java_cfg_with_infer(bwsm, skeleton, &BodyConstants::default(), &switches, &infer);

        assert_cfg_graph_consistency(&graph);
        assert!(graph.completes_normally() && graph.switch_no_result.is_empty());
        assert!(definite_assignment(&graph).errors.is_empty());

        let updates: Vec<_> = bwsm
            .body
            .exprs
            .iter()
            .filter_map(|(id, e)| matches!(e, Expr::CompoundAssign { .. }).then_some(id))
            .collect();
        assert_eq!(updates.len(), 3);
        assert!(graph.expr_copy_blocks.contains_key(&updates[2]));

        let ssa = SsaForm::compute(&graph);
        assert_ssa_and_dominance_invariants(&graph, &ssa);
        assert_dot_and_ssa_display_structure(&graph, &ssa);
        assert!(count_phis_for(&graph, &ssa, binding_named(bwsm, "total")) >= 1);
    });
}
